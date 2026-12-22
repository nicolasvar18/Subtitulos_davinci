//! Installs models from a folder, for computers without internet.
//!
//! Files are recognised by what is in them, so any layout works: a downloaded
//! repo, a Hugging Face cache, this app's own model folder or loose files with
//! other names. Nothing in the folder is changed.

use super::download::{check_space, partials_dir, publish};
use super::error::ModelError;
use super::verify::{Cancel, copy_hashed, hex, is_cancelled};
use super::{Bundle, ModelManager, link_or_copy, unpack_encoder};
use crate::manifest::{self, PinnedFile};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// Deep enough for `hub/models--x/snapshots/<commit>/onnx/merged/tiny/float`.
const MAX_DEPTH: usize = 16;
/// A folder with more files than this isn't a folder of models.
const MAX_FILES: usize = 50_000;
/// Enough to explain what went wrong without filling the screen.
const MAX_SKIPPED: usize = 100;

const ARCHIVES: [&str; 9] = ["zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar"];
const MODEL_FILES: [&str; 11] =
    ["onnx", "onnx_data", "data", "weights", "bin", "gguf", "safetensors", "nemo", "pt", "pth", "ckpt"];

/// What an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    /// Models installed from the folder.
    pub imported: Vec<String>,
    /// Models in the folder that were already there.
    pub already_installed: Vec<String>,
    pub skipped: Vec<SkippedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedFile {
    /// Path inside the chosen folder.
    pub file: String,
    pub reason: SkipReason,
    /// For [`SkipReason::IncompleteModel`]: the files that aren't in the folder.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// Named like a file of a supported model but cut off or of another version.
    WrongSize,
    /// The right size, but damaged or changed.
    WrongHash,
    /// Correct, but other files of its model are missing.
    IncompleteModel,
    /// A placeholder left by cloning a repo without Git LFS.
    GitLfsPointer,
    /// Has to be unpacked first.
    Archive,
    /// A model file the app doesn't use.
    NotSupported,
    Unreadable,
}

struct Found {
    path: PathBuf,
    /// Path inside the chosen folder.
    shown: String,
    size: u64,
}

impl ModelManager {
    /// Installs every supported model that is complete in `folder`.
    ///
    /// Each file is copied, checked while copying, and moved into place in one
    /// step. `progress` gets a percentage. Works without permission to download.
    pub fn import_folder(
        &self,
        folder: &Path,
        progress: Option<&(dyn Fn(i32) + Send + Sync)>,
        cancel: Cancel<'_>,
    ) -> Result<ImportReport, ModelError> {
        let bundles = &self.catalog;
        let files = scan(folder, cancel)?;
        let mut meter = Meter { progress, last: -1 };

        // Only a file with the size of a known one can be one, so nothing else is read.
        let known: Vec<&PinnedFile> = bundles.iter().flat_map(|b| b.files.iter().chain(&b.coreml)).collect();
        let sizes: HashSet<u64> = known.iter().map(|f| f.size).collect();
        let hashes: HashSet<&str> = known.iter().map(|f| f.sha256.as_str()).collect();
        let to_read: u64 = files.iter().map(|f| f.size).filter(|size| sizes.contains(size)).sum();
        let mut content: HashMap<String, &Found> = HashMap::new();
        let mut skipped = Vec::new();
        let mut read = 0;
        for file in &files {
            if !sizes.contains(&file.size) {
                skipped.extend(unknown_file(file, &known));
                continue;
            }
            let mut hasher = Sha256::new();
            let hashed = File::open(&file.path).and_then(|mut reader| {
                let count = |chunk: &[u8]| {
                    read += chunk.len() as u64;
                    meter.set(read, to_read, 0);
                    Ok(())
                };
                copy_hashed(&mut reader, &mut hasher, count, cancel)
            });
            match hashed {
                Ok(Some(_)) => {
                    let hash = hex(&hasher.finalize());
                    if hashes.contains(hash.as_str()) {
                        content.entry(hash).or_insert(file);
                    } else {
                        skipped.extend(unknown_file(file, &known));
                    }
                }
                Ok(None) => return Err(ModelError::Cancelled),
                Err(e) => {
                    tracing::warn!("Could not read {}: {e}", file.path.display());
                    skipped.push(skip(file, SkipReason::Unreadable));
                }
            }
        }

        let mut report = ImportReport::default();
        let mut ready = Vec::new();
        let mut incomplete: Vec<(&Bundle, u64, Vec<String>)> = Vec::new();
        let mut used: HashSet<&str> = HashSet::new();
        for bundle in bundles.iter() {
            let here: Vec<&PinnedFile> = bundle.files.iter().filter(|f| content.contains_key(&f.sha256)).collect();
            if here.is_empty() {
                continue;
            }
            let missing: Vec<String> = bundle
                .files
                .iter()
                .filter(|f| !content.contains_key(&f.sha256) && self.find_copy(bundle, f).is_none())
                .map(|f| f.path.clone())
                .collect();
            if self.installed(bundle).is_some() {
                report.already_installed.push(bundle.id.clone());
            } else if missing.is_empty() {
                ready.push(bundle);
            } else {
                incomplete.push((bundle, here.iter().map(|f| f.size).sum(), missing));
                continue;
            }
            used.extend(bundle.files.iter().chain(&bundle.coreml).map(|f| f.sha256.as_str()));
        }

        self.install_from(&ready, &content, &mut meter, cancel)?;
        report.imported = ready.iter().map(|bundle| bundle.id.clone()).collect();
        for id in report.imported.iter().chain(&report.already_installed) {
            // The user brought it, so it stays when the automatic model is deleted.
            self.set_auto_part(id, false);
        }
        for entry in manifest::MANIFEST.models.iter().filter(|e| e.is_composite()) {
            let parts = self.parts(entry)?;
            let gained_a_part = parts.iter().any(|part| report.imported.contains(&part.id));
            if gained_a_part && parts.iter().all(|part| self.installed(part).is_some()) {
                report.imported.push(entry.id.clone());
            }
        }

        // Explain the correct files that didn't make a model, once each.
        incomplete.sort_by_key(|(_, bytes, _)| std::cmp::Reverse(*bytes));
        for (bundle, _, missing) in &incomplete {
            for file in &bundle.files {
                if let Some(found) = content.get(&file.sha256).filter(|_| used.insert(&file.sha256)) {
                    let reason = SkipReason::IncompleteModel;
                    skipped.push(SkippedFile { missing: missing.clone(), ..skip(found, reason) });
                }
            }
        }
        skipped.sort_by(|a, b| a.file.cmp(&b.file));
        skipped.truncate(MAX_SKIPPED);
        report.skipped = skipped;
        meter.set(1, 1, 50);
        Ok(report)
    }

    fn install_from(
        &self,
        bundles: &[&Bundle],
        content: &HashMap<String, &Found>,
        meter: &mut Meter<'_>,
        cancel: Cancel<'_>,
    ) -> Result<(), ModelError> {
        if bundles.is_empty() {
            return Ok(());
        }
        let work = partials_dir(&self.cache_dir);
        fs::create_dir_all(&work).map_err(|e| ModelError::io("create", &work, &e))?;
        let index = self.index();
        let mut copies: Vec<(&PinnedFile, PathBuf, &Found)> = Vec::new();
        let mut encoders = Vec::new();
        for bundle in bundles {
            for file in &bundle.files {
                let dest = self.folder(bundle).join(&file.dest);
                if index.matches(&dest, file.size, &file.sha256) {
                    continue;
                }
                match content.get(&file.sha256) {
                    Some(found) => copies.push((file, dest, found)),
                    None => {
                        let copy = self.find_copy(bundle, file).ok_or_else(|| ModelError::Io {
                            action: "find",
                            path: dest.clone(),
                            detail: "it was removed during the import".to_string(),
                        })?;
                        link_or_copy(&copy, &dest).map_err(|e| ModelError::io("write", &dest, &e))?;
                        index.remember(&dest, file.sha256.clone());
                    }
                }
            }
            if let Some((zip, found)) = bundle.coreml.as_ref().and_then(|z| Some((z, content.get(&z.sha256)?))) {
                encoders.push((zip, self.folder(bundle), found));
            }
        }

        let total: u64 = copies.iter().map(|(file, ..)| file.size).sum();
        let unpacked: u64 = encoders.iter().map(|(zip, ..)| zip.size * 2).sum();
        check_space(&self.cache_dir, total + unpacked)?;
        let mut done = 0;
        for (file, dest, found) in copies {
            self.copy_checked(file, found, &dest, cancel, &mut |bytes| meter.set(done + bytes, total, 50))?;
            done += file.size;
        }
        for (zip, folder, found) in encoders {
            let archive = work.join(&zip.dest);
            self.copy_checked(zip, found, &archive, cancel, &mut |_| {})?;
            if let Err(e) = unpack_encoder(&archive, &folder) {
                tracing::warn!("Could not unpack {}: {e}. Whisper runs without it.", zip.dest);
            }
            let _ = fs::remove_file(&archive);
        }
        Ok(())
    }

    /// Copies one file, checking what is written rather than what was read before:
    /// a failing USB stick can give other bytes the second time.
    fn copy_checked(
        &self,
        file: &PinnedFile,
        found: &Found,
        dest: &Path,
        cancel: Cancel<'_>,
        on_bytes: &mut dyn FnMut(u64),
    ) -> Result<(), ModelError> {
        let work = partials_dir(&self.cache_dir);
        let writing = |e: &std::io::Error| ModelError::io("write", dest, e);
        let mut source = File::open(&found.path).map_err(|e| ModelError::io("read", &found.path, &e))?;
        let mut staged = tempfile::Builder::new().prefix("import-").tempfile_in(&work).map_err(|e| writing(&e))?;
        let mut hasher = Sha256::new();
        let mut written = 0;
        let sink = |chunk: &[u8]| {
            staged.write_all(chunk)?;
            written += chunk.len() as u64;
            on_bytes(written);
            Ok(())
        };
        copy_hashed(&mut source, &mut hasher, sink, cancel)
            .map_err(|e| writing(&e))?
            .ok_or(ModelError::Cancelled)?;
        let actual = hex(&hasher.finalize());
        if actual != file.sha256 {
            return Err(ModelError::BadHash {
                file: found.shown.clone(),
                detail: format!("its SHA-256 is {actual} instead of {}", file.sha256),
            });
        }
        staged.as_file().sync_all().map_err(|e| writing(&e))?;
        // Removed on every way out except a successful move.
        let staged = staged.into_temp_path();
        publish(&staged, dest).map_err(|e| writing(&e))?;
        self.index().remember(dest, actual);
        Ok(())
    }
}

/// Turns bytes into a percentage: reading is the first half, copying the second.
struct Meter<'a> {
    progress: Option<&'a (dyn Fn(i32) + Send + Sync)>,
    last: i32,
}

impl Meter<'_> {
    fn set(&mut self, done: u64, total: u64, from: i32) {
        let percent = from + (done * 50 / total.max(1)).min(50) as i32;
        if percent > self.last {
            self.last = percent;
            if let Some(progress) = self.progress {
                progress(percent);
            }
        }
    }
}

/// Every file below `folder`, following links, each once.
fn scan(folder: &Path, cancel: Cancel<'_>) -> Result<Vec<Found>, ModelError> {
    let unusable = |detail: String| ModelError::NotAFolder { path: folder.to_path_buf(), detail };
    let root = fs::canonicalize(folder).map_err(|e| unusable(e.to_string()))?;
    fs::read_dir(&root).map_err(|e| unusable(e.to_string()))?;

    let mut files: BTreeMap<PathBuf, Found> = BTreeMap::new();
    let mut seen_folders = HashSet::from([root.clone()]);
    let mut pending = vec![(root.clone(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        if is_cancelled(cancel) {
            return Err(ModelError::Cancelled);
        }
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            // Git's own copies, this app's unfinished downloads, and the companion
            // files macOS writes to USB sticks.
            if name == ".git" || name == ".partial" || name.starts_with("._") {
                continue;
            }
            let Ok(target) = fs::canonicalize(&path) else { continue };
            let Ok(metadata) = fs::metadata(&target) else { continue };
            if metadata.is_dir() {
                if depth < MAX_DEPTH && seen_folders.insert(target) {
                    pending.push((path, depth + 1));
                }
            } else if metadata.is_file() {
                let shown = path.strip_prefix(&root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
                // A link in a snapshot says more than the blob it points to.
                let named = !path.ancestors().any(|dir| dir.ends_with("blobs"));
                let found = Found { path: target.clone(), shown, size: metadata.len() };
                if named || !files.contains_key(&target) {
                    files.insert(target, found);
                }
                if files.len() > MAX_FILES {
                    return Err(unusable(format!("it holds more than {MAX_FILES} files")));
                }
            }
        }
    }
    Ok(files.into_values().collect())
}

fn skip(file: &Found, reason: SkipReason) -> SkippedFile {
    SkippedFile { file: file.shown.clone(), reason, missing: Vec::new() }
}

/// Why a file that isn't part of a supported model was left out, or `None` for
/// files nobody expects to be imported, such as a readme.
fn unknown_file(file: &Found, known: &[&PinnedFile]) -> Option<SkippedFile> {
    let name = file.shown.rsplit('/').next().unwrap_or(&file.shown);
    let extension = name.rsplit_once('.').map_or(String::new(), |(_, ext)| ext.to_ascii_lowercase());
    if ARCHIVES.contains(&extension.as_str()) {
        return Some(skip(file, SkipReason::Archive));
    }
    // A wrong `vocab.txt` shows up as a file its model is missing.
    if !MODEL_FILES.contains(&extension.as_str()) {
        return None;
    }
    if is_lfs_pointer(file) {
        return Some(skip(file, SkipReason::GitLfsPointer));
    }
    let same_name: Vec<_> = known.iter().filter(|k| k.path.rsplit('/').next() == Some(name)).collect();
    Some(skip(
        file,
        if same_name.is_empty() {
            SkipReason::NotSupported
        } else if same_name.iter().any(|k| k.size == file.size) {
            SkipReason::WrongHash
        } else {
            SkipReason::WrongSize
        },
    ))
}

fn is_lfs_pointer(file: &Found) -> bool {
    const MAGIC: &[u8] = b"version https://git-lfs";
    let mut start = [0; MAGIC.len()];
    file.size < 1024
        && File::open(&file.path).and_then(|mut f| f.read_exact(&mut start)).is_ok()
        && start == *MAGIC
}
