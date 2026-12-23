//! Compile-time model manifest.
//!
//! The single source of truth for *where to download each model from*, what its
//! files must contain and how the UI presents it is `SubtitulosDaVinci-App/models.json`.
//! That file is embedded into the binary at build time via [`include_str!`] and
//! parsed once into [`MANIFEST`]. The same JSON is imported directly by the
//! frontend (`src/lib/models.ts`) so the two never drift.
//!
//! Every file is pinned to a commit, a size and a SHA-256: an entry without
//! them doesn't parse, so an unverifiable model can't be added by accident.
//!
//! To add a model hosted on Hugging Face, add an entry to `models.json`. For
//! engines that already have a wrapper this requires no Rust changes.

use once_cell::sync::Lazy;
use serde::Deserialize;

/// Raw manifest JSON, embedded at compile time.
///
/// Path is relative to this source file:
/// `crates/transcription-engine/src/` → `../../../../models.json` is
/// `SubtitulosDaVinci-App/models.json` (shared by the Rust crate and the Vite frontend).
pub const MANIFEST_JSON: &str = include_str!("../../../../models.json");

/// Id of the model new users start with: language detection plus the best of
/// Parakeet and Whisper for it.
pub const DEFAULT_MODEL_ID: &str = "auto";

/// Parsed manifest. Panics at first access if `models.json` is malformed, which,
/// together with the tests below, turns a bad manifest into a build/test
/// failure rather than a runtime surprise.
pub static MANIFEST: Lazy<Manifest> = Lazy::new(|| {
    serde_json::from_str(MANIFEST_JSON)
        .expect("SubtitulosDaVinci-App/models.json is malformed (compile-time model manifest)")
});

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    /// Where every `whisper-ggml` source comes from.
    #[serde(rename = "whisperGgml")]
    pub whisper_ggml: RepoPin,
    pub models: Vec<ModelEntry>,
    /// Voice-activity detection model (has no row in the picker).
    pub vad: AuxModel,
    /// Lightweight speaker diarization bundle (pyannote segmentation + embedding).
    pub diarize: AuxModel,
    /// Default speaker diarization model (Sortformer, a single ONNX file).
    #[serde(rename = "diarizeSortformer")]
    pub diarize_sortformer: AuxModel,
    /// Optional forced-alignment model.
    pub aligner: AuxModel,
}

/// A Hugging Face repo at a fixed commit.
#[derive(Debug, Clone, Deserialize)]
pub struct RepoPin {
    /// `owner/name`.
    pub repo: String,
    /// Full commit hash.
    pub revision: String,
}

/// A model that supports transcription rather than doing it: voice detection,
/// speaker diarization or forced alignment.
#[derive(Debug, Clone, Deserialize)]
pub struct AuxModel {
    /// Stable id used in cache list/delete (e.g. "speaker-diarize").
    pub id: String,
    /// `owner/name`.
    pub repo: String,
    /// Full commit hash.
    pub revision: String,
    pub files: Vec<FileSpec>,
    pub license: ModelLicense,
    #[serde(default)]
    pub ui: Option<Ui>,
}

impl AuxModel {
    /// The files this model needs on disk.
    pub fn files(&self) -> Vec<PinnedFile> {
        self.files.iter().map(|file| file.pinned(&self.repo, &self.revision)).collect()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelLicense {
    /// SPDX id, or `LicenseRef-…` for a licence without one.
    pub spdx: String,
    pub url: String,
    pub attribution: String,
    /// `None` when the licence text doesn't settle it.
    #[serde(rename = "commercialUse")]
    pub commercial_use: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelEntry {
    /// Stable identifier used everywhere: UI value, cache lookups, routing.
    pub id: String,
    /// Which transcribe-rs backend loads this model. For a composite entry, the
    /// backend of its main part.
    pub engine: Engine,
    /// Quantization handed to the ONNX loaders (ignored by the Whisper engine).
    #[serde(default)]
    pub quantization: Option<Quant>,
    /// Moonshine variant key (e.g. "tiny", "tiny-ar"). Only set for Moonshine.
    #[serde(rename = "moonshineVariant", default)]
    pub moonshine_variant: Option<String>,
    /// Where the model files come from.
    pub source: Source,
    /// Licence of the weights. A composite entry has none of its own: each part
    /// keeps the one of its entry.
    #[serde(default)]
    pub license: Option<ModelLicense>,
    /// Display metadata consumed by the frontend. Optional for backend-only use.
    #[serde(default)]
    pub ui: Option<Ui>,
}

impl ModelEntry {
    /// The Hugging Face `owner/name` repo, if this model is sourced from HF.
    pub fn hf_repo(&self) -> Option<&str> {
        match &self.source {
            Source::Hf { repo, .. } => Some(repo.as_str()),
            Source::WhisperGgml { .. } | Source::Composite { .. } => None,
        }
    }

    /// Whether this entry only combines other models and has no files of its own.
    pub fn is_composite(&self) -> bool {
        matches!(self.source, Source::Composite { .. })
    }

    /// The models a composite entry needs, in download order. Empty for others.
    pub fn components(&self) -> Vec<&'static ModelEntry> {
        match &self.source {
            Source::Composite { models } => models.iter().filter_map(|id| get(id)).collect(),
            Source::Hf { .. } | Source::WhisperGgml { .. } => Vec::new(),
        }
    }

    /// The files this model needs on disk. Empty for a composite entry.
    pub fn files(&self) -> Vec<PinnedFile> {
        match &self.source {
            Source::Hf { repo, revision, files } => {
                files.iter().map(|file| file.pinned(repo, revision)).collect()
            }
            Source::WhisperGgml { model, content, .. } => {
                vec![whisper_file(format!("ggml-{model}.bin"), content)]
            }
            Source::Composite { .. } => Vec::new(),
        }
    }

    /// The zipped Core ML encoder of a Whisper model. Whisper runs without it, so
    /// it's an optional extra on the macOS builds that can use it.
    pub fn coreml_encoder(&self) -> Option<PinnedFile> {
        match &self.source {
            Source::WhisperGgml { model, coreml, .. } => {
                Some(whisper_file(format!("ggml-{model}-encoder.mlmodelc.zip"), coreml))
            }
            Source::Hf { .. } | Source::Composite { .. } => None,
        }
    }
}

fn whisper_file(name: String, content: &Content) -> PinnedFile {
    let source = &MANIFEST.whisper_ggml;
    PinnedFile {
        repo: source.repo.clone(),
        revision: source.revision.clone(),
        path: name.clone(),
        dest: name,
        size: content.size,
        sha256: content.sha256.clone(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Whisper,
    Parakeet,
    Moonshine,
    Canary,
    Cohere,
    Gigaam,
    SenseVoice,
    OmniAsr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quant {
    Int8,
    Int4,
    Fp16,
    Fp32,
}

/// Where a model's files come from.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Source {
    /// Files fetched from a Hugging Face repo.
    Hf {
        /// `owner/name`.
        repo: String,
        /// Full commit hash, unless a file overrides it.
        revision: String,
        files: Vec<FileSpec>,
    },
    /// A whisper.cpp GGML model: `ggml-{model}.bin` from [`Manifest::whisper_ggml`],
    /// plus the optional Core ML encoder on macOS.
    WhisperGgml {
        model: String,
        #[serde(flatten)]
        content: Content,
        coreml: Content,
    },
    /// A mode built from other entries, which hold the files.
    Composite {
        /// Ids of the entries it needs.
        models: Vec<String>,
    },
}

/// What a file must contain.
#[derive(Debug, Clone, Deserialize)]
pub struct Content {
    /// Exact size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256.
    pub sha256: String,
}

/// A single file of a repo. `dest` renames it, and `repo`/`revision` take it from
/// a *different* place than the entry's source, e.g. Canary's `nemo128.onnx`
/// preprocessor, which only ships in the Parakeet repo.
#[derive(Debug, Clone, Deserialize)]
pub struct FileSpec {
    /// Repo-relative path to download.
    pub path: String,
    /// Path inside the model's folder. Defaults to the basename of `path`.
    #[serde(default)]
    pub dest: Option<String>,
    /// HF repo to fetch from, overriding the entry's source repo.
    #[serde(default)]
    pub repo: Option<String>,
    /// Full commit hash, overriding the entry's revision.
    #[serde(default)]
    pub revision: Option<String>,
    #[serde(flatten)]
    pub content: Content,
}

impl FileSpec {
    fn pinned(&self, repo: &str, revision: &str) -> PinnedFile {
        let basename = self.path.rsplit('/').next().unwrap_or(&self.path);
        PinnedFile {
            repo: self.repo.as_deref().unwrap_or(repo).to_string(),
            revision: self.revision.as_deref().unwrap_or(revision).to_string(),
            path: self.path.clone(),
            dest: self.dest.as_deref().unwrap_or(basename).to_string(),
            size: self.content.size,
            sha256: self.content.sha256.clone(),
        }
    }
}

/// One file a model needs, with all that's required to fetch and check it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedFile {
    /// `owner/name`.
    pub repo: String,
    /// Full commit hash.
    pub revision: String,
    /// Path inside the repo.
    pub path: String,
    /// Path inside the model's folder, `/`-separated.
    pub dest: String,
    /// Exact size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256.
    pub sha256: String,
}

impl PinnedFile {
    /// Download address on a Hugging Face endpoint (`https://huggingface.co` or a mirror).
    pub fn url(&self, endpoint: &str) -> String {
        format!("{endpoint}/{}/resolve/{}/{}", self.repo, self.revision, self.path)
    }
}

/// Display metadata for the model picker. The picker derives its entire sort
/// order from these fields, so they are data rather than presentation: see the
/// `_ui_comment` in `models.json` for what each one means.
#[derive(Debug, Clone, Deserialize)]
pub struct Ui {
    /// Download size, formatted for display (e.g. "700MB").
    pub size: String,
    /// Peak memory at load. Optional because the auxiliary diarize/aligner
    /// models have no picker row; every entry in `models` must set it, which
    /// `model_ui_metadata_is_wellformed` enforces.
    #[serde(rename = "ramMb", default)]
    pub ram_mb: Option<u32>,
    pub image: String,
    /// 1-5, 5 = best in class. Half steps (e.g. 2.5) are allowed to break ties
    /// between models the whole-number scale can't separate. None omits the
    /// meter when no broad rating has been established.
    #[serde(default)]
    pub accuracy: Option<f32>,
    /// 1-5, 5 = fastest. None omits the meter for unrated models.
    #[serde(default)]
    pub speed: Option<f32>,
    /// Languages this model is a proven strong choice for. Absent means
    /// "derive from `language_support`" — the frontend applies that default,
    /// so an empty vec here is not the same as an explicit empty list.
    #[serde(rename = "bestFor", default)]
    pub best_for: Option<Vec<String>>,
    #[serde(rename = "languageSupport")]
    pub language_support: LanguageSupport,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LanguageSupport {
    Multilingual,
    SingleLanguage { language: String },
    Restricted { languages: Vec<String> },
}

impl LanguageSupport {
    /// Whether this model can transcribe `lang` at all (an ISO-639-1 code).
    /// Mirrors `modelSupportsLanguage` in `src/lib/models.ts` for a concrete
    /// language; auto-detection is a frontend concern and is not modelled here.
    pub fn supports(&self, lang: &str) -> bool {
        match self {
            LanguageSupport::Multilingual => true,
            LanguageSupport::SingleLanguage { language } => language == lang,
            LanguageSupport::Restricted { languages } => languages.iter().any(|l| l == lang),
        }
    }
}

// ---- Lookups ----

impl Manifest {
    pub fn get(&self, id: &str) -> Option<&ModelEntry> {
        self.models.iter().find(|m| m.id == id)
    }
}

/// Look up a model entry by id from the embedded manifest.
pub fn get(id: &str) -> Option<&'static ModelEntry> {
    MANIFEST.get(id)
}

/// The engine that loads a given model id, if known.
pub fn engine_for(id: &str) -> Option<Engine> {
    MANIFEST.get(id).map(|m| m.engine)
}

/// The voice-activity detection model.
pub fn vad() -> &'static AuxModel {
    &MANIFEST.vad
}

/// The lightweight (pyannote) speaker-diarization bundle.
pub fn diarize() -> &'static AuxModel {
    &MANIFEST.diarize
}

/// The default (Sortformer) speaker-diarization model.
pub fn diarize_sortformer() -> &'static AuxModel {
    &MANIFEST.diarize_sortformer
}

/// The optional forced-alignment model.
pub fn aligner() -> &'static AuxModel {
    &MANIFEST.aligner
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// Every model with files of its own: its id, files and licence.
    fn all_file_sets() -> Vec<(&'static str, Vec<PinnedFile>, Option<&'static ModelLicense>)> {
        let m = &*MANIFEST;
        let mut sets: Vec<_> = m
            .models
            .iter()
            .filter(|e| !e.is_composite())
            .map(|e| (e.id.as_str(), e.files(), e.license.as_ref()))
            .collect();
        for aux in [&m.vad, &m.diarize, &m.diarize_sortformer, &m.aligner] {
            sets.push((aux.id.as_str(), aux.files(), Some(&aux.license)));
        }
        sets
    }

    fn is_hex(value: &str, len: usize) -> bool {
        value.len() == len && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    }

    fn ui_bytes(size: &str) -> f64 {
        let (number, unit) = size.split_at(size.len() - 2);
        let unit = match unit {
            "MB" => 1e6,
            "GB" => 1e9,
            other => panic!("unexpected unit in ui.size: {other}"),
        };
        number.parse::<f64>().expect("ui.size must be a number and MB or GB") * unit
    }

    #[test]
    fn manifest_parses_and_is_nonempty() {
        let m = &*MANIFEST;
        assert_eq!(m.schema_version, 2);
        assert!(!m.models.is_empty(), "manifest has no models");
    }

    #[test]
    fn model_ids_are_unique() {
        let m = &*MANIFEST;
        let mut seen = HashSet::new();
        let aux = [&m.vad, &m.diarize, &m.diarize_sortformer, &m.aligner];
        for id in m.models.iter().map(|e| &e.id).chain(aux.iter().map(|a| &a.id)) {
            assert!(seen.insert(id.as_str()), "duplicate model id: {id}");
        }
    }

    /// A download is only as trustworthy as its pin, so all of them must be exact.
    #[test]
    fn every_file_is_pinned_to_a_commit_a_size_and_a_hash() {
        for (id, files, _) in all_file_sets() {
            assert!(!files.is_empty(), "{id}: no files");
            let mut names = HashSet::new();
            for f in &files {
                assert_eq!(f.repo.split('/').count(), 2, "{id}: repo must be owner/name");
                assert!(is_hex(&f.revision, 40), "{id}: {} needs a full commit hash", f.path);
                assert!(is_hex(&f.sha256, 64), "{id}: {} needs a SHA-256", f.path);
                assert!(f.size > 0, "{id}: {} needs a size", f.path);
                assert!(names.insert(f.dest.as_str()), "{id}: two files named {}", f.dest);
                // `dest` is joined to the model's folder, so it must stay inside it.
                let inside = std::path::Path::new(&f.dest)
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)));
                assert!(inside && !f.dest.is_empty(), "{id}: bad dest {:?}", f.dest);
            }
        }
        for entry in &MANIFEST.models {
            if let Some(zip) = entry.coreml_encoder() {
                assert!(is_hex(&zip.sha256, 64) && zip.size > 0, "{}: Core ML pin", entry.id);
            }
        }
    }

    /// The same bytes must be described the same way everywhere, or a copy that
    /// satisfies one entry would be rejected by another.
    #[test]
    fn shared_files_agree_on_their_size() {
        let mut sizes = std::collections::HashMap::new();
        for (id, files, _) in all_file_sets() {
            for f in files {
                let size = *sizes.entry(f.sha256.clone()).or_insert(f.size);
                assert_eq!(size, f.size, "{id}: {} has another size elsewhere", f.path);
            }
        }
    }

    #[test]
    fn every_model_states_its_licence() {
        for (id, _, license) in all_file_sets() {
            let license = license.unwrap_or_else(|| panic!("{id}: missing license"));
            assert!(!license.spdx.is_empty(), "{id}: empty licence id");
            assert!(license.url.starts_with("https://"), "{id}: licence url");
            assert!(!license.attribution.is_empty(), "{id}: missing attribution");
        }
        let parakeet = get("parakeet").unwrap().license.as_ref().unwrap();
        assert_eq!(parakeet.spdx, "CC-BY-4.0");
        assert!(parakeet.attribution.contains("NVIDIA"));
        // Only the English Moonshine models are MIT.
        for entry in MANIFEST.models.iter().filter(|e| e.engine == Engine::Moonshine) {
            let license = entry.license.as_ref().unwrap();
            let english = matches!(entry.id.as_str(), "moonshine-tiny" | "moonshine-base");
            assert_eq!(license.commercial_use, Some(english), "{}", entry.id);
        }
    }

    /// The size shown before downloading must match what will be downloaded.
    #[test]
    fn displayed_sizes_match_the_files() {
        let check = |id: &str, ui: &Ui, bytes: u64| {
            let (shown, bytes) = (ui_bytes(&ui.size), bytes as f64);
            assert!((shown - bytes).abs() <= bytes * 0.06, "{id}: shows {}, is {bytes} bytes", ui.size);
        };
        let total = |files: Vec<PinnedFile>| files.iter().map(|f| f.size).sum::<u64>();
        let vad_bytes = total(vad().files());
        for entry in &MANIFEST.models {
            let bytes = if entry.is_composite() {
                entry.components().iter().map(|c| total(c.files())).sum::<u64>() + vad_bytes
            } else {
                total(entry.files())
            };
            check(&entry.id, entry.ui.as_ref().unwrap(), bytes);
        }
        for aux in [diarize(), diarize_sortformer(), aligner()] {
            check(&aux.id, aux.ui.as_ref().unwrap(), total(aux.files()));
        }
    }

    #[test]
    fn auto_is_the_last_entry_and_combines_parakeet_and_whisper_base() {
        // Settings store array indices, so it can't be moved to the front.
        let auto = MANIFEST.models.last().unwrap();
        assert_eq!(auto.id, DEFAULT_MODEL_ID);
        assert!(auto.is_composite() && auto.files().is_empty() && auto.license.is_none());
        let parts: Vec<_> = auto.components().iter().map(|c| c.id.as_str()).collect();
        assert_eq!(parts, ["parakeet", "base"]);
        // Language detection needs the multilingual Whisper, not base.en.
        assert!(matches!(
            get("base").unwrap().ui.as_ref().unwrap().language_support,
            LanguageSupport::Multilingual
        ));
        // It's recommended exactly for what Parakeet knows.
        let parakeet = get("parakeet").unwrap().ui.as_ref().unwrap();
        let LanguageSupport::Restricted { languages } = &parakeet.language_support else {
            panic!("parakeet lists its languages")
        };
        assert_eq!(auto.ui.as_ref().unwrap().best_for.as_ref(), Some(languages));
    }

    #[test]
    fn composite_parts_exist_and_have_files() {
        for entry in &MANIFEST.models {
            let Source::Composite { models } = &entry.source else { continue };
            assert!(!models.is_empty(), "{}: composite without parts", entry.id);
            let parts = entry.components();
            assert_eq!(parts.len(), models.len(), "{}: unknown part", entry.id);
            assert!(parts.iter().all(|p| !p.is_composite()), "{}: nested composite", entry.id);
        }
    }

    #[test]
    fn whisper_engine_uses_ggml_source() {
        for e in &MANIFEST.models {
            if e.engine == Engine::Whisper {
                assert!(
                    matches!(e.source, Source::WhisperGgml { .. }),
                    "{}: whisper engine expects a whisper-ggml source",
                    e.id
                );
                assert_eq!(e.files().len(), 1);
                assert!(e.coreml_encoder().is_some());
            }
        }
    }

    #[test]
    fn orukeet_ships_its_licence_and_notices() {
        let files = get("orukeet").unwrap().files();
        for required in [
            "config.json", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx", "nemo128.onnx",
            "vocab.txt", "LICENSE-WEIGHTS.txt", "NOTICE.txt", "LICENSE-PREPROCESSOR.txt", "LICENSE-CONVERTER.txt",
        ] {
            assert!(files.iter().any(|f| f.dest == required), "orukeet is missing {required}");
        }
    }

    #[test]
    fn canary_takes_its_preprocessor_from_the_parakeet_repo() {
        let canary = get("canary").unwrap().files();
        let parakeet = get("parakeet").unwrap().files();
        let nemo = |files: &[PinnedFile]| files.iter().find(|f| f.dest == "nemo128.onnx").cloned().unwrap();
        assert_eq!(nemo(&canary), nemo(&parakeet));
    }

    #[test]
    fn vad_and_diarize_are_wellformed() {
        assert_eq!(vad().files().len(), 1, "vad is a single file");
        assert_eq!(diarize().files().len(), 2, "segmentation and embedding");
        assert_eq!(diarize_sortformer().files().len(), 1, "sortformer is a single ONNX file");
    }

    #[test]
    fn aligner_is_wellformed() {
        let a = aligner();
        let files = a.files();
        // align.rs opens these names, including the folder.
        for required in ["onnx/model_int8.onnx", "vocab.json", "config.json", "preprocessor_config.json"] {
            assert!(files.iter().any(|f| f.dest == required), "aligner is missing {required}");
        }
        assert_eq!(files.iter().filter(|f| f.path.ends_with(".onnx")).count(), 1);
        assert_eq!(a.license.spdx, "CC-BY-NC-4.0");
        assert_eq!(a.license.commercial_use, Some(false));
        assert!(a.ui.as_ref().unwrap().ram_mb.is_some());
    }

    #[test]
    fn every_picture_exists() {
        let public = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../public");
        let m = &*MANIFEST;
        let models = m.models.iter().map(|e| (&e.id, &e.ui));
        let aux = [&m.diarize, &m.diarize_sortformer, &m.aligner].into_iter().map(|a| (&a.id, &a.ui));
        for (id, ui) in models.chain(aux) {
            let image = &ui.as_ref().unwrap().image;
            assert!(public.join(image).is_file(), "{id}: {image} must exist in public/");
        }
    }

    /// The picker's ordering is derived purely from `ui`, so a model missing
    /// `ramMb`/`speed` — or claiming to be "best for" a language it cannot
    /// transcribe — would sort wrongly at runtime with no other symptom.
    /// Catch both at build time instead.
    #[test]
    fn model_ui_metadata_is_wellformed() {
        // The meter draws five segments, so a rating has to land on a whole or
        // half step to be represented exactly. 2.5 renders as a half segment;
        // 2.6 would render identically to 2.5 while sorting differently.
        let is_half_step = |v: f32| (v * 2.0).fract() == 0.0;

        for e in &MANIFEST.models {
            let ui = e
                .ui
                .as_ref()
                .unwrap_or_else(|| panic!("{}: selectable models need a ui block", e.id));
            for rating in [ui.accuracy, ui.speed].into_iter().flatten() {
                assert!((1.0f32..=5.0).contains(&rating) && is_half_step(rating),
                    "{}: ratings must be 1-5 in steps of 0.5", e.id);
            }
            if ui.accuracy.is_none() || ui.speed.is_none() {
                assert_eq!(ui.best_for.as_deref(), Some([].as_slice()),
                    "{}: unrated models must not claim a bestFor language", e.id);
            }
            let ram = ui
                .ram_mb
                .unwrap_or_else(|| panic!("{}: missing ramMb", e.id));
            assert!(ram > 0, "{}: ramMb must be > 0", e.id);

            if let Some(best) = &ui.best_for {
                for lang in best {
                    assert!(
                        ui.language_support.supports(lang),
                        "{}: bestFor lists '{}', which languageSupport excludes",
                        e.id,
                        lang
                    );
                }
            }
        }
    }

    #[test]
    fn every_model_engine_has_a_wrapper() {
        // Engines wired up in engine.rs. Adding a manifest row for an engine
        // without a transcribe wrapper would fail transcription at runtime, so
        // guard it here. Update this set when a new engine wrapper lands.
        for e in &MANIFEST.models {
            assert!(
                matches!(
                    e.engine,
                    Engine::Whisper
                        | Engine::Parakeet
                        | Engine::Moonshine
                        | Engine::SenseVoice
                        | Engine::Canary
                        | Engine::Cohere
                        | Engine::Gigaam
                        | Engine::OmniAsr
                ),
                "model '{}' uses engine {:?} which has no wrapper yet",
                e.id,
                e.engine
            );
        }
    }

    #[test]
    fn moonshine_entries_have_a_variant() {
        for e in &MANIFEST.models {
            if e.engine == Engine::Moonshine {
                assert!(
                    e.moonshine_variant.is_some(),
                    "{}: moonshine entry needs a moonshineVariant",
                    e.id
                );
            }
        }
    }
}
