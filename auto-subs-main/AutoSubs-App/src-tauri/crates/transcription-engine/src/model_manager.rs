//! Finds, downloads, imports and deletes the models listed in the manifest.
//!
//! Nothing is downloaded unless the manager was built with
//! [`ModelManager::with_downloads`]: without it, a missing model is an error that
//! lists what a download would fetch, so the app can ask first. A file is only
//! used after its size and SHA-256 matched the manifest, whether it was
//! downloaded, imported or left by an earlier version.
//!
//! New files go to `<cache>/<engine>/<model>-<pin>/`. Earlier versions used a
//! Hugging Face cache (`models--owner--name/`) or folders without a pin. Those
//! are still read where the content matches, and are only removed when the user
//! deletes the model.

mod download;
mod error;
mod import;
mod verify;

pub use error::{MissingModel, ModelError};
pub use import::{ImportReport, SkipReason, SkippedFile};

use crate::engine::EngineConfig;
use crate::manifest::{self, AuxModel, Engine as MEngine, ModelEntry, ModelLicense, PinnedFile, Source};
use crate::types::{DiarizeBackend, LabeledProgressFn, ProgressType, TranscribeOptions};
use download::{Downloader, Timing};
use eyre::Result;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use verify::{Cancel, HashIndex, hex, is_cancelled};

const DEFAULT_ENDPOINT: &str = "https://huggingface.co";
/// Models that were downloaded as a part of the automatic mode and never on their own.
const AUTO_PARTS_FILE: &str = "auto-parts.json";
/// Whether this build runs Whisper's encoder through Core ML when it's there.
const USES_COREML: bool = cfg!(all(target_os = "macos", feature = "coreml"));

const LABEL_ASR: &str = "progressSteps.prepare.asr";
const LABEL_VAD: &str = "progressSteps.prepare.vad";
const LABEL_DIARIZE: &str = "progressSteps.prepare.diarize";
const LABEL_ALIGNER: &str = "progressSteps.prepare.aligner";

/// Every model of the manifest that has files.
static CATALOG: Lazy<Arc<[Bundle]>> = Lazy::new(|| {
    let models = manifest::MANIFEST.models.iter().filter_map(Bundle::of_model);
    let aux = [manifest::vad(), manifest::diarize(), manifest::diarize_sortformer(), manifest::aligner()];
    models.chain(aux.map(Bundle::of_aux)).collect()
});

#[derive(Clone)]
pub struct ModelManager {
    cache_dir: PathBuf,
    catalog: Arc<[Bundle]>,
    allow_download: bool,
    endpoint: String,
    timing: Timing,
}

/// Where the parts of the automatic model are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoModelPaths {
    /// Folder with the Parakeet files.
    pub parakeet_dir: PathBuf,
    /// Whisper base, for language detection and for what Parakeet can't do.
    pub whisper_model: PathBuf,
    pub vad_model: PathBuf,
}

/// What deleting a model did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DeleteReport {
    pub deleted: Vec<String>,
    /// Parts of the automatic model that the user also has on their own.
    pub kept: Vec<String>,
}

impl ModelManager {
    /// A manager that never downloads.
    pub fn new(cache_dir: PathBuf) -> Self {
        // A mirror for places where Hugging Face is blocked. It can't change what
        // is installed: every file must match its hash.
        let endpoint = std::env::var("HF_ENDPOINT").ok().filter(|url| !url.trim().is_empty());
        Self {
            cache_dir,
            catalog: CATALOG.clone(),
            allow_download: false,
            endpoint: endpoint.as_deref().unwrap_or(DEFAULT_ENDPOINT).trim().trim_end_matches('/').to_string(),
            timing: Timing::default(),
        }
    }

    /// Sets whether missing models may be downloaded. Pass `true` only after the
    /// user agreed to it.
    pub fn with_downloads(mut self, allow: bool) -> Self {
        self.allow_download = allow;
        self
    }

    // ---- Making models available ----

    /// Makes a model available and returns what its loader takes: the model file
    /// for Whisper, the folder for every other engine. For the automatic model
    /// that is the Parakeet folder; see [`ensure_auto_model`](Self::ensure_auto_model)
    /// for all of its parts.
    ///
    /// Reports progress only if something is downloaded.
    pub async fn ensure_model(
        &self,
        entry: &ModelEntry,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        if entry.is_composite() {
            return Ok(self.ensure_parts(entry, progress, is_cancelled).await?.swap_remove(0));
        }
        let bundle = self.bundle(&entry.id)?.clone();
        let folder = self.ensure(vec![bundle.clone()], progress, is_cancelled).await?.swap_remove(0);
        // From here on it's a model of its own, not just a part of `auto`.
        self.set_auto_part(&entry.id, false);
        Ok(bundle.loader_path(folder))
    }

    /// Makes everything the automatic model needs available.
    pub async fn ensure_auto_model(
        &self,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<AutoModelPaths> {
        let entry =
            manifest::get(manifest::DEFAULT_MODEL_ID).ok_or_else(|| unknown(manifest::DEFAULT_MODEL_ID))?;
        let mut paths = self.ensure_parts(entry, progress, is_cancelled).await?.into_iter();
        match (paths.next(), paths.next(), paths.next()) {
            (Some(parakeet_dir), Some(whisper_model), Some(vad_model)) => {
                Ok(AutoModelPaths { parakeet_dir, whisper_model, vad_model })
            }
            _ => Err(unknown(manifest::DEFAULT_MODEL_ID).into()),
        }
    }

    /// Makes any model of the manifest available by id, including the voice
    /// detection, speaker and alignment models that [`missing_models`](Self::missing_models)
    /// can list.
    pub async fn ensure_by_id(
        &self,
        id: &str,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        if let Some(entry) = manifest::get(id) {
            return self.ensure_model(entry, progress, is_cancelled).await;
        }
        let bundle = self.bundle(id)?.clone();
        let folder = self.ensure(vec![bundle.clone()], progress, is_cancelled).await?.swap_remove(0);
        Ok(bundle.loader_path(folder))
    }

    /// Makes a whisper.cpp model available by its name (`base`, `large-v3-turbo`).
    pub async fn ensure_whisper_model(
        &self,
        model: &str,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        let entry = whisper_entry(model).ok_or_else(|| unknown(model))?;
        self.ensure_model(entry, progress, is_cancelled).await
    }

    /// Makes the voice-activity model available and returns its file.
    pub async fn ensure_vad_model(
        &self,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        self.ensure_by_id(&manifest::vad().id, progress, is_cancelled).await
    }

    /// Makes the lighter speaker models available: `(segmentation, embedding)`.
    pub async fn ensure_diarize_models(
        &self,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<(PathBuf, PathBuf)> {
        let model = manifest::diarize();
        let folder = self.ensure_by_id(&model.id, progress, is_cancelled).await?;
        match model.files().as_slice() {
            [segmentation, embedding] => Ok((folder.join(&segmentation.dest), folder.join(&embedding.dest))),
            _ => Err(unknown(&model.id).into()),
        }
    }

    /// Makes the default speaker model available and returns its file.
    pub async fn ensure_diarize_sortformer_model(
        &self,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        self.ensure_by_id(&manifest::diarize_sortformer().id, progress, is_cancelled).await
    }

    /// Makes the forced-alignment model available and returns its folder, which
    /// keeps the layout of its repo (`onnx/model_int8.onnx`, `vocab.json`, …).
    pub async fn ensure_aligner_model(
        &self,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Cancel<'_>,
    ) -> Result<PathBuf> {
        self.ensure_by_id(&manifest::aligner().id, progress, is_cancelled).await
    }

    /// The parts of a composite entry in the order of the manifest, then the
    /// voice-activity model.
    async fn ensure_parts(
        &self,
        entry: &ModelEntry,
        progress: Option<&LabeledProgressFn>,
        cancel: Cancel<'_>,
    ) -> Result<Vec<PathBuf>, ModelError> {
        let bundles = self.parts(entry)?;
        if self.allow_download {
            // Marked before the download, so a cancelled or killed one counts too.
            for bundle in self.missing_of(bundles.clone()).await? {
                if entry.components().iter().any(|part| part.id == bundle.id) {
                    self.set_auto_part(&bundle.id, true);
                }
            }
        }
        let folders = self.ensure(bundles.clone(), progress, cancel).await?;
        Ok(bundles.iter().zip(folders).map(|(bundle, folder)| bundle.loader_path(folder)).collect())
    }

    /// The folder of each bundle, after downloading what is missing.
    async fn ensure(
        &self,
        bundles: Vec<Bundle>,
        progress: Option<&LabeledProgressFn>,
        cancel: Cancel<'_>,
    ) -> Result<Vec<PathBuf>, ModelError> {
        if is_cancelled(cancel) {
            return Err(ModelError::Cancelled);
        }
        let missing = self.missing_of(bundles.clone()).await?;
        if !missing.is_empty() {
            if !self.allow_download {
                let manager = self.clone();
                let models = blocking(move || missing.iter().map(|b| manager.describe(b)).collect()).await?;
                return Err(ModelError::ModelsMissing { models });
            }
            self.download(missing, progress, cancel).await?;
        }
        let manager = self.clone();
        blocking(move || {
            bundles
                .iter()
                .map(|bundle| manager.installed(bundle).unwrap_or_else(|| manager.folder(bundle)))
                .collect()
        })
        .await
    }

    async fn missing_of(&self, bundles: Vec<Bundle>) -> Result<Vec<Bundle>, ModelError> {
        let manager = self.clone();
        blocking(move || bundles.into_iter().filter(|b| manager.installed(b).is_none()).collect()).await
    }

    async fn download(
        &self,
        bundles: Vec<Bundle>,
        progress: Option<&LabeledProgressFn>,
        cancel: Cancel<'_>,
    ) -> Result<(), ModelError> {
        let root = self.cache_dir.as_path();
        fs::create_dir_all(root).map_err(|e| ModelError::io("create", root, &e))?;
        download::remove_abandoned_parts(root);

        let label = bundles[0].label;
        let manager = self.clone();
        let planned = bundles.clone();
        let wanted = blocking(move || manager.reuse_copies(&planned)).await??;
        let encoders: Vec<_> =
            bundles.iter().filter_map(|b| b.coreml.clone().map(|zip| (zip, self.folder(b)))).collect();

        let transfers = wanted.iter().map(|(file, _)| file).chain(encoders.iter().map(|(zip, _)| zip));
        let total: u64 = transfers.clone().map(|f| f.size).sum();
        let left: u64 = transfers.map(|f| f.size - download::saved_bytes(root, f)).sum();
        // The encoder is unpacked next to its archive.
        let unpacked: u64 = encoders.iter().map(|(zip, _)| zip.size).sum();
        download::check_space(root, left + unpacked)?;

        let downloader = Downloader::new(root, &self.endpoint, &self.timing)?;
        let mut last = -1;
        let mut report = |bytes: u64| {
            let percent = (bytes * 100 / total.max(1)) as i32;
            if percent != last {
                last = percent;
                if let Some(progress) = progress {
                    progress(percent, ProgressType::Prepare, label);
                }
            }
        };
        let mut before = 0;
        for (file, dest) in &wanted {
            downloader.fetch(file, dest, cancel, &mut |bytes| report(before + bytes)).await?;
            before += file.size;
        }
        for (zip, folder) in &encoders {
            let archive = download::partials_dir(root).join(&zip.dest);
            let result = downloader.fetch(zip, &archive, cancel, &mut |bytes| report(before + bytes)).await;
            before += zip.size;
            match result {
                Ok(()) => {
                    let (archive, folder) = (archive.clone(), folder.clone());
                    if let Err(e) = blocking(move || unpack_encoder(&archive, &folder)).await? {
                        tracing::warn!("Could not unpack {}: {e}. Whisper runs without it.", zip.dest);
                    }
                    let _ = fs::remove_file(download::partials_dir(root).join(&zip.dest));
                }
                Err(ModelError::Cancelled) => return Err(ModelError::Cancelled),
                Err(e) => tracing::warn!("Could not download {}: {e}. Whisper runs without it.", zip.dest),
            }
        }
        report(total);
        Ok(())
    }

    /// Puts files that an earlier version already has into the current folder and
    /// returns the ones left to download.
    fn reuse_copies(&self, bundles: &[Bundle]) -> Result<Vec<(PinnedFile, PathBuf)>, ModelError> {
        let index = self.index();
        let mut wanted = Vec::new();
        for bundle in bundles {
            for file in &bundle.files {
                let dest = self.folder(bundle).join(&file.dest);
                if index.matches(&dest, file.size, &file.sha256) {
                    continue;
                }
                match self.find_copy(bundle, file) {
                    Some(copy) => {
                        link_or_copy(&copy, &dest).map_err(|e| ModelError::io("write", &dest, &e))?;
                        index.remember(&dest, file.sha256.clone());
                    }
                    None => wanted.push((file.clone(), dest)),
                }
            }
        }
        Ok(wanted)
    }

    // ---- What is there and what is missing ----

    /// What a run with these options would have to download. Empty when it can start.
    ///
    /// Paths already set in `config` count as available, as they do in a run.
    pub fn missing_models(
        &self,
        options: &TranscribeOptions,
        config: &EngineConfig,
    ) -> Result<Vec<MissingModel>, ModelError> {
        let mut needed: Vec<Bundle> = Vec::new();
        let mut wants_vad = options.enable_vad.unwrap_or(true) && config.vad_model_path.is_none();
        if config.asr_model_path.is_none() {
            let entry = manifest::get(&options.model).ok_or_else(|| unknown(&options.model))?;
            if entry.is_composite() {
                needed.extend(self.parts(entry)?);
                wants_vad = false; // Already in the list.
            } else {
                needed.push(self.bundle(&entry.id)?.clone());
            }
        }
        if wants_vad {
            needed.push(self.bundle(&manifest::vad().id)?.clone());
        }
        if options.enable_diarize.unwrap_or(false) {
            match DiarizeBackend::resolve(options.diarize_backend, options.max_speakers) {
                DiarizeBackend::Sortformer if config.diarize_sortformer_model_path.is_none() => {
                    needed.push(self.bundle(&manifest::diarize_sortformer().id)?.clone());
                }
                DiarizeBackend::Pyannote
                    if config.diarize_segment_model_path.is_none()
                        || config.diarize_embedding_model_path.is_none() =>
                {
                    needed.push(self.bundle(&manifest::diarize().id)?.clone());
                }
                DiarizeBackend::Sortformer | DiarizeBackend::Pyannote => {}
            }
        }
        if options.enable_forced_alignment.unwrap_or(false) && config.aligner_model_dir.is_none() {
            needed.push(self.bundle(&manifest::aligner().id)?.clone());
        }
        Ok(needed.iter().filter(|b| self.installed(b).is_none()).map(|b| self.describe(b)).collect())
    }

    /// Ids of the installed models, sorted. The automatic model is listed when
    /// all of its parts are there. The voice-activity model isn't listed: nobody
    /// picks or deletes it.
    pub fn list_cached_models(&self) -> Result<Vec<String>> {
        let mut ids: BTreeSet<String> =
            self.catalog.iter().filter(|b| self.installed(b).is_some()).map(|b| b.id.clone()).collect();
        let has_vad = ids.remove(&manifest::vad().id);
        for entry in manifest::MANIFEST.models.iter().filter(|e| e.is_composite()) {
            if has_vad && entry.components().iter().all(|part| ids.contains(&part.id)) {
                ids.insert(entry.id.clone());
            }
        }
        Ok(ids.into_iter().collect())
    }

    fn describe(&self, bundle: &Bundle) -> MissingModel {
        let index = self.index();
        let folder = self.folder(bundle);
        let files = bundle.files.iter().filter(|f| {
            !index.matches(&folder.join(&f.dest), f.size, &f.sha256) && self.find_copy(bundle, f).is_none()
        });
        let encoder = bundle.coreml.as_ref().map_or(0, |zip| zip.size);
        let main = &bundle.files[0];
        MissingModel {
            id: bundle.id.clone(),
            size_bytes: files.map(|f| f.size).sum::<u64>() + encoder,
            source: format!("{DEFAULT_ENDPOINT}/{}/tree/{}", main.repo, main.revision),
            license: bundle.license.spdx.clone(),
            license_url: bundle.license.url.clone(),
            attribution: bundle.license.attribution.clone(),
            commercial_use: bundle.license.commercial_use,
        }
    }

    /// The folder that holds every file of a model, checked.
    fn installed(&self, bundle: &Bundle) -> Option<PathBuf> {
        let index = self.index();
        self.folders(bundle).into_iter().find(|folder| {
            let path = |f: &PinnedFile| folder.join(&f.dest);
            // Sizes first: no need to hash 600 MB when a small file is missing.
            bundle.files.iter().all(|f| fs::metadata(path(f)).is_ok_and(|m| m.len() == f.size))
                && bundle.files.iter().all(|f| index.matches(&path(f), f.size, &f.sha256))
        })
    }

    fn bundle(&self, id: &str) -> Result<&Bundle, ModelError> {
        self.catalog.iter().find(|bundle| bundle.id == id).ok_or_else(|| unknown(id))
    }

    /// What a composite entry needs: its parts, then the voice-activity model. The
    /// parts go without the Core ML encoder, whose first load takes longer than
    /// detecting a language does.
    fn parts(&self, entry: &ModelEntry) -> Result<Vec<Bundle>, ModelError> {
        let ids = entry.components().into_iter().map(|part| part.id.as_str());
        ids.chain([manifest::vad().id.as_str()])
            .map(|id| Ok(Bundle { coreml: None, ..self.bundle(id)?.clone() }))
            .collect()
    }

    fn folder(&self, bundle: &Bundle) -> PathBuf {
        bundle.folder(&self.cache_dir)
    }

    fn index(&self) -> HashIndex<'_> {
        HashIndex::new(&self.cache_dir)
    }

    /// Every folder that may hold the whole model, the current one first.
    fn folders(&self, bundle: &Bundle) -> Vec<PathBuf> {
        let mut folders = vec![self.folder(bundle), self.cache_dir.join(bundle.subdir).join(&bundle.base)];
        // A snapshot keeps the names of the repo.
        let repo = &bundle.files[0].repo;
        if bundle.files.iter().all(|f| f.repo == *repo && f.dest == f.path) {
            folders.extend(self.snapshots(repo));
        }
        folders
    }

    fn find_copy(&self, bundle: &Bundle, file: &PinnedFile) -> Option<PathBuf> {
        let index = self.index();
        let same_name = self.folders(bundle).into_iter().map(|folder| folder.join(&file.dest));
        let in_repo = self.snapshots(&file.repo).into_iter().map(|folder| folder.join(&file.path));
        same_name.chain(in_repo).find(|path| index.matches(path, file.size, &file.sha256))
    }

    /// Snapshot folders of a repo in the Hugging Face cache of earlier versions.
    fn snapshots(&self, repo: &str) -> Vec<PathBuf> {
        subfolders(&self.hub_repo(repo).join("snapshots"))
    }

    fn hub_repo(&self, repo: &str) -> PathBuf {
        self.cache_dir.join(format!("models--{}", repo.replace('/', "--")))
    }

    // ---- Deleting ----

    /// Deletes a model and frees its disk space.
    ///
    /// The automatic model only removes the parts that were downloaded for it and
    /// never downloaded, imported or used on their own. The voice-activity model
    /// stays: every model uses it and it takes less than 1 MB.
    pub fn delete_model(&self, id: &str) -> Result<DeleteReport, ModelError> {
        let mut report = DeleteReport::default();
        if let Some(entry) = manifest::get(id).filter(|e| e.is_composite()) {
            let parts = self.auto_parts();
            for part in entry.components() {
                let bundle = self.bundle(&part.id)?;
                if !parts.contains(&part.id) {
                    if self.installed(bundle).is_some() {
                        report.kept.push(part.id.clone());
                    }
                } else if self.remove(bundle)? {
                    report.deleted.push(part.id.clone());
                }
                self.set_auto_part(&part.id, false);
            }
            return Ok(report);
        }
        let bundle = self.bundle(id)?;
        if self.remove(bundle)? {
            report.deleted.push(bundle.id.clone());
        }
        self.set_auto_part(&bundle.id, false);
        Ok(report)
    }

    /// Deletes a model by id. Returns whether anything was removed.
    pub fn delete_cached_model(&self, id: &str) -> bool {
        match self.delete_model(id) {
            Ok(report) => !report.deleted.is_empty(),
            Err(e) => {
                tracing::warn!("Could not delete model '{id}': {e}");
                false
            }
        }
    }

    pub fn delete_whisper_model(&self, model: &str) -> Result<()> {
        let entry = whisper_entry(model).ok_or_else(|| unknown(model))?;
        if self.delete_model(&entry.id)?.deleted.is_empty() {
            eyre::bail!("No files found for model '{model}'");
        }
        Ok(())
    }

    /// Removes every copy of a model, including those of earlier versions.
    fn remove(&self, bundle: &Bundle) -> Result<bool, ModelError> {
        for file in bundle.files.iter().chain(&bundle.coreml) {
            download::remove_part(&self.cache_dir, file);
        }
        let mut folders = vec![self.folder(bundle), self.cache_dir.join(bundle.subdir).join(&bundle.base)];
        // Folders of the same model with an older pin.
        folders.extend(
            subfolders(&self.cache_dir.join(bundle.subdir)).into_iter().filter(|f| bundle.is_older_pin(f)),
        );
        let repo = &bundle.files[0].repo;
        let shared = self.catalog.iter().any(|other| other.id != bundle.id && other.files[0].repo == *repo);
        let mut removed = false;
        if shared {
            removed |= self.remove_from_snapshots(bundle)?;
        } else {
            folders.push(self.hub_repo(repo));
        }
        for folder in folders {
            match fs::remove_dir_all(&folder) {
                Ok(()) => {
                    removed = true;
                    tracing::info!("Deleted {}", folder.display());
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(ModelError::io("delete", &folder, &e)),
            }
        }
        Ok(removed)
    }

    /// Removes one model from a repo whose snapshots hold several, such as the
    /// Whisper sizes. A blob goes with the last link to it.
    fn remove_from_snapshots(&self, bundle: &Bundle) -> Result<bool, ModelError> {
        let repo = self.hub_repo(&bundle.files[0].repo);
        let mut blobs = Vec::new();
        let mut removed = false;
        let mut remove = |path: PathBuf| {
            let Ok(metadata) = fs::symlink_metadata(&path) else { return Ok(()) };
            if metadata.is_symlink() {
                blobs.extend(fs::canonicalize(&path).ok());
            }
            let result = if metadata.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
            removed = true;
            result.map_err(|e| ModelError::io("delete", &path, &e))
        };
        for snapshot in subfolders(&repo.join("snapshots")) {
            for file in &bundle.files {
                remove(snapshot.join(&file.path))?;
            }
            if let Some(encoder) = &bundle.encoder {
                remove(snapshot.join(encoder))?;
                remove(snapshot.join(format!("{encoder}.zip")))?;
            }
        }
        let links = linked_files(&repo.join("snapshots"));
        for blob in blobs {
            // Only ever a file of this cache, whatever the link pointed to.
            let ours = fs::canonicalize(repo.join("blobs")).is_ok_and(|blobs| blob.starts_with(blobs));
            if ours && !links.contains(&blob) {
                fs::remove_file(&blob).map_err(|e| ModelError::io("delete", &blob, &e))?;
            }
        }
        if removed && links.is_empty() {
            fs::remove_dir_all(&repo).map_err(|e| ModelError::io("delete", &repo, &e))?;
        }
        Ok(removed)
    }

    fn auto_parts(&self) -> BTreeSet<String> {
        fs::read(self.cache_dir.join(AUTO_PARTS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AutoParts>(&bytes).ok())
            .unwrap_or_default()
            .parts
    }

    fn set_auto_part(&self, id: &str, is_part: bool) {
        let mut parts = self.auto_parts();
        let changed = if is_part { parts.insert(id.to_string()) } else { parts.remove(id) };
        if !changed {
            return;
        }
        let saved = fs::create_dir_all(&self.cache_dir)
            .and_then(|()| verify::write_json(&self.cache_dir, AUTO_PARTS_FILE, &AutoParts { parts }));
        // Without the note the model counts as the user's own and is kept.
        if let Err(e) = saved {
            tracing::warn!("Could not save {AUTO_PARTS_FILE}: {e}");
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct AutoParts {
    parts: BTreeSet<String>,
}

/// The files of one installable model and where they go.
#[derive(Debug, Clone)]
struct Bundle {
    id: String,
    /// Progress step its download is reported as.
    label: &'static str,
    subdir: &'static str,
    /// Folder name without the pin.
    base: String,
    files: Vec<PinnedFile>,
    license: ModelLicense,
    /// Archive with the Core ML encoder, downloaded along with a Whisper model on
    /// builds that can use it.
    coreml: Option<PinnedFile>,
    /// Folder name of the unpacked Core ML encoder, which may be there on any build.
    encoder: Option<String>,
    /// Whether the loader takes the single file rather than the folder.
    single_file: bool,
}

impl Bundle {
    /// `None` for a composite entry, which has no files of its own.
    fn of_model(entry: &ModelEntry) -> Option<Self> {
        let license = entry.license.clone()?;
        let (subdir, base) = match entry.engine {
            MEngine::Moonshine => {
                ("moonshine", entry.moonshine_variant.clone().unwrap_or_else(|| entry.id.clone()))
            }
            MEngine::Canary => ("canary", entry.id.clone()),
            MEngine::Gigaam => ("gigaam", entry.id.clone()),
            MEngine::Cohere => ("cohere", entry.id.clone()),
            MEngine::SenseVoice => ("sense_voice", entry.id.clone()),
            MEngine::Parakeet => ("parakeet", entry.id.clone()),
            MEngine::OmniAsr => ("omni_asr", entry.id.clone()),
            MEngine::Whisper => ("whisper", entry.id.clone()),
        };
        let encoder = entry.coreml_encoder();
        Some(Self {
            id: entry.id.clone(),
            label: LABEL_ASR,
            subdir,
            base,
            files: entry.files(),
            license,
            encoder: encoder.as_ref().map(|zip| zip.dest.trim_end_matches(".zip").to_string()),
            coreml: encoder.filter(|_| USES_COREML),
            single_file: matches!(entry.source, Source::WhisperGgml { .. }),
        })
    }

    fn of_aux(model: &AuxModel) -> Self {
        let (label, subdir) = if model.id == manifest::vad().id {
            (LABEL_VAD, "vad")
        } else if model.id == manifest::aligner().id {
            (LABEL_ALIGNER, "aligner")
        } else {
            (LABEL_DIARIZE, "diarize")
        };
        let files = model.files();
        Self {
            id: model.id.clone(),
            label,
            subdir,
            base: model.id.clone(),
            single_file: files.len() == 1,
            files,
            license: model.license.clone(),
            coreml: None,
            encoder: None,
        }
    }

    /// `<cache>/<subdir>/<base>-<pin>`. The pin covers where each file comes from
    /// and what it is called, so a changed entry never mixes with older files.
    /// The voice-activity model keeps the plain folder it always had: its file
    /// name carries the version.
    fn folder(&self, root: &Path) -> PathBuf {
        if self.id == manifest::vad().id {
            return root.join(self.subdir);
        }
        let mut digest = Sha256::new();
        for file in &self.files {
            for value in [&file.repo, &file.path, &file.dest, &file.revision] {
                digest.update((value.len() as u64).to_le_bytes());
                digest.update(value.as_bytes());
            }
        }
        root.join(self.subdir).join(format!("{}-{}", self.base, hex(&digest.finalize())))
    }

    /// Whether a folder is `<base>-<64 hex digits>`. The full length keeps a model
    /// whose name only starts the same (Moonshine's `tiny` and `tiny-ar`) out.
    fn is_older_pin(&self, folder: &Path) -> bool {
        let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.strip_prefix(&self.base)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|pin| pin.len() == 64 && pin.bytes().all(|b| b.is_ascii_hexdigit()))
    }

    fn loader_path(&self, folder: PathBuf) -> PathBuf {
        if self.single_file { folder.join(&self.files[0].dest) } else { folder }
    }
}

fn whisper_entry(model: &str) -> Option<&'static ModelEntry> {
    manifest::MANIFEST
        .models
        .iter()
        .find(|entry| matches!(&entry.source, Source::WhisperGgml { model: name, .. } if name == model))
}

fn unknown(id: &str) -> ModelError {
    ModelError::UnknownModel { id: id.to_string() }
}

/// Runs slow file work off the async threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, ModelError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| ModelError::Io {
        action: "check",
        path: PathBuf::from("the models"),
        detail: e.to_string(),
    })
}

fn subfolders(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect()
}

/// Every file below `dir`, with links resolved.
fn linked_files(dir: &Path) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(target) = fs::canonicalize(&path) {
                files.insert(target);
            }
        }
    }
    files
}

/// Shares the content with an existing copy where the disk can, so an upgrade
/// doesn't take the space of a second model.
fn link_or_copy(from: &Path, dest: &Path) -> io::Result<()> {
    let from = fs::canonicalize(from)?;
    let parent = dest.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    match fs::remove_file(dest) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    if fs::hard_link(&from, dest).is_ok() {
        return Ok(());
    }
    let staged = tempfile::Builder::new().prefix(".tmp-").tempfile_in(parent)?;
    fs::copy(&from, staged.path())?;
    staged.persist(dest).map_err(|e| e.error)?;
    Ok(())
}

/// Unpacks `<name>.mlmodelc.zip` next to the model, where whisper.cpp looks for it.
fn unpack_encoder(archive: &Path, folder: &Path) -> io::Result<()> {
    let name = archive.file_stem().ok_or(io::ErrorKind::InvalidInput)?;
    let work = tempfile::tempdir_in(archive.parent().unwrap_or(Path::new(".")))?;
    zip::ZipArchive::new(fs::File::open(archive)?)
        .and_then(|mut zip| zip.extract(work.path()))
        .map_err(io::Error::other)?;
    let dest = folder.join(name);
    match fs::remove_dir_all(&dest) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::rename(work.path().join(name), dest)
}

#[cfg(test)]
mod tests;
