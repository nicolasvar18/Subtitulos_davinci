//! Checks files against their SHA-256 without reading them every time.
//!
//! Hashing the models of a run takes about a second, which is too long for a
//! list that is refreshed on every start. The result is remembered per file
//! together with its size and modification time, and trusted until one of them
//! changes. That catches damaged, partial and replaced files; it isn't meant to
//! stop someone with write access to the folder.

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

const INDEX_FILE: &str = "checked-files.json";

/// Stops a long read. Returns true when the user cancelled.
pub(super) type Cancel<'a> = Option<&'a (dyn Fn() -> bool + Send + Sync)>;

pub(super) fn is_cancelled(cancel: Cancel<'_>) -> bool {
    cancel.is_some_and(|f| f())
}

pub(super) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// Reads `reader` to its end into `hasher` and `sink`. `Ok(None)` means cancelled.
pub(super) fn copy_hashed(
    reader: &mut impl Read,
    hasher: &mut Sha256,
    mut sink: impl FnMut(&[u8]) -> io::Result<()>,
    cancel: Cancel<'_>,
) -> io::Result<Option<u64>> {
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0;
    loop {
        if is_cancelled(cancel) {
            return Ok(None);
        }
        let read = match reader.read(&mut buffer) {
            Ok(0) => return Ok(Some(total)),
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buffer[..read]);
        sink(&buffer[..read])?;
        total += read as u64;
    }
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    copy_hashed(&mut File::open(path)?, &mut hasher, |_| Ok(()), None)?;
    Ok(hex(&hasher.finalize()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checked {
    size: u64,
    modified_ns: u64,
    sha256: String,
}

impl Checked {
    fn describes(&self, metadata: &Metadata) -> bool {
        self.size == metadata.len() && self.modified_ns == modified_ns(metadata)
    }
}

fn modified_ns(metadata: &Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos() as u64)
}

#[derive(Default, Serialize, Deserialize)]
struct IndexFile {
    /// Keyed by the path inside the cache, `/`-separated.
    files: BTreeMap<String, Checked>,
}

/// Results of this process, shared by every manager of the same cache.
static MEMORY: Lazy<Mutex<HashMap<PathBuf, Checked>>> = Lazy::new(|| Mutex::new(HashMap::new()));
/// Held while the index file is read, changed and written back.
static INDEX_WRITE: Mutex<()> = Mutex::new(());

/// The remembered hashes of one model cache.
pub(super) struct HashIndex<'a> {
    root: &'a Path,
}

impl<'a> HashIndex<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self { root }
    }

    /// Whether `path` is a file with exactly this content.
    pub fn matches(&self, path: &Path, size: u64, sha256: &str) -> bool {
        let Ok(metadata) = fs::metadata(path) else { return false };
        if !metadata.is_file() || metadata.len() != size {
            return false;
        }
        if let Some(checked) = self.recall(path, &metadata) {
            return checked.sha256 == sha256;
        }
        match hash_file(path) {
            Ok(actual) => {
                let matches = actual == sha256;
                if !matches {
                    tracing::warn!("{} has the right size but another SHA-256", path.display());
                }
                self.remember(path, actual);
                matches
            }
            Err(e) => {
                tracing::warn!("Could not read {}: {e}", path.display());
                false
            }
        }
    }

    /// Stores a hash that was computed while writing the file.
    pub fn remember(&self, path: &Path, sha256: String) {
        let Ok(metadata) = fs::metadata(path) else { return };
        let checked = Checked { size: metadata.len(), modified_ns: modified_ns(&metadata), sha256 };
        if let Ok(mut memory) = MEMORY.lock() {
            memory.insert(path.to_path_buf(), checked.clone());
        }
        // Without the index file the next start only has to hash again.
        if let Err(e) = self.store(path, checked) {
            tracing::warn!("Could not save {INDEX_FILE}: {e}");
        }
    }

    fn recall(&self, path: &Path, metadata: &Metadata) -> Option<Checked> {
        let known = MEMORY.lock().ok()?.get(path).cloned();
        if let Some(checked) = known.filter(|c| c.describes(metadata)) {
            return Some(checked);
        }
        let checked = self.load().files.remove(&self.key(path)?)?;
        if !checked.describes(metadata) {
            return None;
        }
        MEMORY.lock().ok()?.insert(path.to_path_buf(), checked.clone());
        Some(checked)
    }

    fn key(&self, path: &Path) -> Option<String> {
        let parts = path.strip_prefix(self.root).ok()?.components();
        Some(parts.map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
    }

    fn load(&self) -> IndexFile {
        fs::read(self.root.join(INDEX_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn store(&self, path: &Path, checked: Checked) -> io::Result<()> {
        let Some(key) = self.key(path) else { return Ok(()) };
        let _guard = INDEX_WRITE.lock();
        let mut index = self.load();
        index.files.retain(|name, _| self.root.join(name).exists());
        index.files.insert(key, checked);
        write_json(self.root, INDEX_FILE, &index)
    }
}

/// Replaces `dir/name` in one step, so a reader never sees half a file.
pub(super) fn write_json(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let mut staged = tempfile::Builder::new().prefix(".tmp-").tempfile_in(dir)?;
    staged.write_all(&serde_json::to_vec_pretty(value)?)?;
    staged.persist(dir.join(name)).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELLO: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    #[test]
    fn checks_the_content_and_not_only_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let index = HashIndex::new(dir.path());
        let path = dir.path().join("model.onnx");
        assert!(!index.matches(&path, 5, HELLO), "missing file");
        fs::write(&path, "hello").unwrap();
        assert!(index.matches(&path, 5, HELLO));
        assert!(!index.matches(&path, 6, HELLO), "wrong size");
        assert!(!index.matches(dir.path(), 5, HELLO), "a folder is not a model");
    }

    #[test]
    fn a_changed_file_is_hashed_again() {
        let dir = tempfile::tempdir().unwrap();
        let index = HashIndex::new(dir.path());
        let path = dir.path().join("model.onnx");
        fs::write(&path, "hello").unwrap();
        assert!(index.matches(&path, 5, HELLO));
        fs::write(&path, "hallo").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        File::options().write(true).open(&path).unwrap().set_modified(later).unwrap();
        assert!(!index.matches(&path, 5, HELLO));
    }

    /// The point of the index: a second start doesn't read the models again.
    #[test]
    fn results_survive_in_the_index_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("model.onnx");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "hello").unwrap();
        assert!(HashIndex::new(dir.path()).matches(&path, 5, HELLO));

        MEMORY.lock().unwrap().remove(&path);
        let stored = HashIndex::new(dir.path()).recall(&path, &fs::metadata(&path).unwrap()).unwrap();
        assert_eq!(stored.sha256, HELLO);

        // Entries of deleted files don't pile up.
        fs::remove_file(&path).unwrap();
        let other = dir.path().join("other.onnx");
        fs::write(&other, "hello").unwrap();
        HashIndex::new(dir.path()).remember(&other, HELLO.to_string());
        let names: Vec<_> = HashIndex::new(dir.path()).load().files.into_keys().collect();
        assert_eq!(names, ["other.onnx"]);
    }

    #[test]
    fn a_damaged_index_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(INDEX_FILE), "{ not json").unwrap();
        let path = dir.path().join("model.onnx");
        fs::write(&path, "hello").unwrap();
        assert!(HashIndex::new(dir.path()).matches(&path, 5, HELLO));
    }
}
