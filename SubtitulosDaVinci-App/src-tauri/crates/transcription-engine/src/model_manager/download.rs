//! Fetches one pinned file at a time, picking up where an earlier attempt stopped.
//!
//! Unfinished files live in one hidden folder of the cache and are named after
//! the SHA-256 they must end up with. A model folder therefore only ever holds
//! complete, checked files, and a part can't be continued with another version.

use super::error::ModelError;
use super::verify::{Cancel, HashIndex, copy_hashed, hex, is_cancelled};
use crate::manifest::PinnedFile;
use futures::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, HeaderValue, RANGE};
use sha2::{Digest, Sha256};
use std::error::Error as _;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::future::Future;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Says nothing about the app, its version or the computer.
const USER_AGENT: &str = "model-downloader";
/// How often a wait looks at the cancel flag and the stall limit.
const POLL: Duration = Duration::from_millis(200);
/// A part nobody continued for this long is given up.
const ABANDONED_AFTER: Duration = Duration::from_secs(30 * 24 * 3600);

/// Tries after the connection worked, each waiting twice as long as the last.
const TRIES: u32 = 6;
/// Tries while the server was never reached, so being offline is reported soon.
const TRIES_OFFLINE: u32 = 2;

#[derive(Debug, Clone)]
pub(super) struct Timing {
    /// Longest wait without a single byte before a connection counts as dead.
    pub stall: Duration,
    /// Wait before the second try.
    pub backoff: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self { stall: Duration::from_secs(60), backoff: Duration::from_secs(1) }
    }
}

enum Failure {
    /// Worth another try: the connection failed, not the file.
    Retry(ModelError),
    Fatal(ModelError),
}

pub(super) struct Downloader<'a> {
    client: reqwest::Client,
    endpoint: &'a str,
    partials: PathBuf,
    index: HashIndex<'a>,
    timing: &'a Timing,
}

impl<'a> Downloader<'a> {
    pub fn new(root: &'a Path, endpoint: &'a str, timing: &'a Timing) -> Result<Self, ModelError> {
        // rustls takes one crypto backend per process. Someone having set it
        // already is fine.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .referer(false)
            // A mirror may be plain HTTP, but HTTPS never falls back to it.
            .https_only(endpoint.starts_with("https://"))
            .connect_timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| ModelError::NoNetwork { host: endpoint.to_string(), detail: reason(e) })?;
        Ok(Self { client, endpoint, partials: partials_dir(root), index: HashIndex::new(root), timing })
    }

    /// Downloads `file` to `dest`. `on_bytes` gets the bytes of this file that are
    /// on disk, which can go back to zero when a part turns out to be useless.
    ///
    /// Cancelling keeps the part, so the next call continues it. Content that
    /// doesn't match the pin is removed and reported as [`ModelError::BadHash`].
    pub async fn fetch(
        &self,
        file: &PinnedFile,
        dest: &Path,
        cancel: Cancel<'_>,
        on_bytes: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), ModelError> {
        fs::create_dir_all(&self.partials).map_err(|e| ModelError::io("create", &self.partials, &e))?;
        let _lock = self.lock(file, cancel).await?;
        // Another window or process may have finished it while this one waited.
        if self.index.matches(dest, file.size, &file.sha256) {
            on_bytes(file.size);
            return Ok(());
        }

        let mut part = Part::open(part_path(&self.partials, file), file.size, cancel)?;
        let mut continued = part.len > 0;
        let mut connected = false;
        let mut failures = 0;
        on_bytes(part.len);
        loop {
            let before = part.len;
            match self.transfer(file, &mut part, cancel, on_bytes, &mut connected).await {
                Ok(()) => {
                    let actual = part.finish()?;
                    if actual == file.sha256 {
                        publish(&part.path, dest).map_err(|e| ModelError::io("write", dest, &e))?;
                        self.index.remember(dest, actual);
                        return Ok(());
                    }
                    if !continued {
                        part.discard();
                        return Err(ModelError::BadHash {
                            file: file.path.clone(),
                            detail: format!("its SHA-256 is {actual} instead of {}", file.sha256),
                        });
                    }
                    // The kept part may be the damaged half: start over once.
                    tracing::warn!("The kept part of {} was damaged; downloading it again", file.path);
                    part.restart()?;
                    on_bytes(0);
                    continued = false;
                }
                Err(Failure::Fatal(error)) => {
                    if matches!(error, ModelError::BadHash { .. }) {
                        part.discard();
                    }
                    return Err(error);
                }
                Err(Failure::Retry(error)) => {
                    // Slow progress over a bad connection is still progress.
                    if part.len > before {
                        failures = 0;
                    }
                    failures += 1;
                    let tries = if connected { TRIES } else { TRIES_OFFLINE };
                    if failures >= tries {
                        return Err(error);
                    }
                    let wait = self.timing.backoff * 2u32.pow(failures - 1);
                    tracing::warn!("{error}; trying again in {wait:?}");
                    self.pause(wait, cancel).await?;
                }
            }
        }
    }

    /// One request, appended to `part`.
    async fn transfer(
        &self,
        file: &PinnedFile,
        part: &mut Part,
        cancel: Cancel<'_>,
        on_bytes: &mut (dyn FnMut(u64) + Send),
        connected: &mut bool,
    ) -> Result<(), Failure> {
        if part.len == file.size {
            return Ok(());
        }
        let url = file.url(self.endpoint);
        let mut request = self.client.get(&url);
        if part.len > 0 {
            request = request.header(RANGE, format!("bytes={}-", part.len));
        }
        let response =
            self.watch(request.send(), file, cancel).await?.map_err(|e| Failure::Retry(self.unreachable(e)))?;
        *connected = true;

        match response.status() {
            StatusCode::PARTIAL_CONTENT if starts_at(response.headers().get(CONTENT_RANGE), part.len) => {}
            // The server ignored the range, or sent another one: take it all again.
            StatusCode::OK => {
                if part.len > 0 {
                    part.restart().map_err(Failure::Fatal)?;
                    on_bytes(0);
                }
            }
            StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
                part.restart().map_err(Failure::Fatal)?;
                on_bytes(0);
                return Err(Failure::Retry(self.refused(&response, file)));
            }
            status => {
                let error = self.refused(&response, file);
                let passing = status.is_server_error()
                    || matches!(status, StatusCode::REQUEST_TIMEOUT | StatusCode::TOO_MANY_REQUESTS);
                return Err(if passing { Failure::Retry(error) } else { Failure::Fatal(error) });
            }
        }
        // Tells a sign-in page of a hotel network from a model before saving it.
        if let Some(length) = response.content_length()
            && part.len + length != file.size
        {
            return Err(Failure::Fatal(ModelError::BadHash {
                file: file.path.clone(),
                detail: format!("the server offers {} bytes instead of {}", part.len + length, file.size),
            }));
        }

        let mut body = response.bytes_stream();
        while let Some(chunk) = self.watch(body.next(), file, cancel).await? {
            let chunk = chunk.map_err(|e| Failure::Retry(self.unreachable(e)))?;
            if part.len + chunk.len() as u64 > file.size {
                return Err(Failure::Fatal(ModelError::BadHash {
                    file: file.path.clone(),
                    detail: format!("it is longer than {} bytes", file.size),
                }));
            }
            part.append(&chunk).map_err(Failure::Fatal)?;
            on_bytes(part.len);
        }
        if part.len < file.size {
            return Err(Failure::Retry(ModelError::NoNetwork {
                host: self.host(),
                detail: "the connection closed early".to_string(),
            }));
        }
        Ok(())
    }

    /// Waits for `work`, giving up when the user cancels or nothing arrives.
    async fn watch<T>(
        &self,
        work: impl Future<Output = T>,
        file: &PinnedFile,
        cancel: Cancel<'_>,
    ) -> Result<T, Failure> {
        tokio::pin!(work);
        let started = Instant::now();
        loop {
            if is_cancelled(cancel) {
                return Err(Failure::Fatal(ModelError::Cancelled));
            }
            tokio::select! {
                biased;
                done = &mut work => return Ok(done),
                _ = tokio::time::sleep(POLL.min(self.timing.stall)) => {
                    if started.elapsed() >= self.timing.stall {
                        return Err(Failure::Retry(ModelError::Stalled {
                            file: file.path.clone(),
                            seconds: self.timing.stall.as_secs(),
                        }));
                    }
                }
            }
        }
    }

    async fn pause(&self, wait: Duration, cancel: Cancel<'_>) -> Result<(), ModelError> {
        let started = Instant::now();
        while started.elapsed() < wait {
            if is_cancelled(cancel) {
                return Err(ModelError::Cancelled);
            }
            tokio::time::sleep(POLL.min(wait)).await;
        }
        Ok(())
    }

    /// Keeps other windows and processes from writing the same part. The lock
    /// ends with the returned file, also when the app is killed.
    async fn lock(&self, file: &PinnedFile, cancel: Cancel<'_>) -> Result<File, ModelError> {
        let path = self.partials.join(format!("{}.lock", file.sha256));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(|e| ModelError::io("open", &path, &e))?;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) => self.pause(POLL, cancel).await?,
                // Some network drives have no locks. Two writers would then damage
                // the part, which the final check catches.
                Err(TryLockError::Error(e)) => {
                    tracing::warn!("Could not lock {}: {e}", path.display());
                    return Ok(lock);
                }
            }
        }
    }

    fn host(&self) -> String {
        reqwest::Url::parse(self.endpoint)
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_else(|| self.endpoint.to_string())
    }

    fn unreachable(&self, error: reqwest::Error) -> ModelError {
        ModelError::NoNetwork { host: self.host(), detail: reason(error) }
    }

    fn refused(&self, response: &reqwest::Response, file: &PinnedFile) -> ModelError {
        ModelError::Http {
            host: response.url().host_str().map_or_else(|| self.host(), str::to_string),
            file: file.path.clone(),
            status: response.status().as_u16(),
        }
    }
}

/// The innermost cause ("dns error", "connection refused"), without the address:
/// download links carry a temporary signature that doesn't belong in a log.
fn reason(error: reqwest::Error) -> String {
    let error = error.without_url();
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(inner) = source {
        message = inner.to_string();
        source = inner.source();
    }
    message
}

/// Whether a `Content-Range: bytes 100-199/200` header starts at `offset`.
fn starts_at(header: Option<&HeaderValue>, offset: u64) -> bool {
    header
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().strip_prefix("bytes "))
        .and_then(|range| range.split('-').next())
        .and_then(|start| start.trim().parse::<u64>().ok())
        == Some(offset)
}

/// A file that isn't complete yet, with the hash of what it holds so far.
struct Part {
    path: PathBuf,
    file: File,
    hasher: Sha256,
    len: u64,
}

impl Part {
    /// Opens the part and hashes what an earlier attempt left in it.
    fn open(path: PathBuf, expected: u64, cancel: Cancel<'_>) -> Result<Self, ModelError> {
        let failed = |e: &io::Error| ModelError::io("write", &path, e);
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|e| failed(&e))?;
        let mut hasher = Sha256::new();
        let mut len = copy_hashed(&mut file, &mut hasher, |_| Ok(()), cancel)
            .map_err(|e| failed(&e))?
            .ok_or(ModelError::Cancelled)?;
        if len > expected {
            file.set_len(0).and_then(|()| file.seek(SeekFrom::Start(0))).map_err(|e| failed(&e))?;
            hasher = Sha256::new();
            len = 0;
        }
        Ok(Self { path, file, hasher, len })
    }

    fn append(&mut self, chunk: &[u8]) -> Result<(), ModelError> {
        if let Err(e) = self.file.write_all(chunk) {
            // Part of the chunk may be on disk; drop it so length and hash agree.
            let _ = self.file.set_len(self.len);
            let _ = self.file.seek(SeekFrom::Start(self.len));
            return Err(ModelError::io("write", &self.path, &e));
        }
        self.hasher.update(chunk);
        self.len += chunk.len() as u64;
        Ok(())
    }

    fn restart(&mut self) -> Result<(), ModelError> {
        self.file
            .set_len(0)
            .and_then(|()| self.file.seek(SeekFrom::Start(0)))
            .map_err(|e| ModelError::io("write", &self.path, &e))?;
        self.hasher = Sha256::new();
        self.len = 0;
        Ok(())
    }

    /// Puts the bytes safely on disk and returns their SHA-256.
    fn finish(&mut self) -> Result<String, ModelError> {
        self.file.sync_all().map_err(|e| ModelError::io("write", &self.path, &e))?;
        Ok(hex(&self.hasher.clone().finalize()))
    }

    fn discard(&self) {
        if let Err(e) = fs::remove_file(&self.path) {
            tracing::warn!("Could not remove {}: {e}", self.path.display());
        }
    }
}

pub(super) fn partials_dir(root: &Path) -> PathBuf {
    root.join(".partial")
}

fn part_path(partials: &Path, file: &PinnedFile) -> PathBuf {
    partials.join(format!("{}.part", file.sha256))
}

/// Bytes of `file` an earlier attempt already saved.
pub(super) fn saved_bytes(root: &Path, file: &PinnedFile) -> u64 {
    fs::metadata(part_path(&partials_dir(root), file)).map_or(0, |m| m.len()).min(file.size)
}

/// Removes what a cancelled download of `file` left behind.
pub(super) fn remove_part(root: &Path, file: &PinnedFile) {
    let _ = fs::remove_file(part_path(&partials_dir(root), file));
}

/// Removes parts that nobody continued for a month.
pub(super) fn remove_abandoned_parts(root: &Path) {
    let Ok(entries) = fs::read_dir(partials_dir(root)) else { return };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|time| SystemTime::now().duration_since(time).ok());
        if age.is_some_and(|age| age > ABANDONED_AFTER) {
            let path = entry.path();
            tracing::info!("Removing abandoned download {}", path.display());
            let _ = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        }
    }
}

/// Moves a complete file to its place in one step.
pub(super) fn publish(from: &Path, dest: &Path) -> io::Result<()> {
    let parent = dest.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    match fs::rename(from, dest) {
        // The model's folder is a link to another disk.
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {
            let mut staged = tempfile::Builder::new().prefix(".tmp-").tempfile_in(parent)?;
            io::copy(&mut File::open(from)?, &mut staged)?;
            staged.as_file().sync_all()?;
            staged.persist(dest).map_err(|e| e.error)?;
            fs::remove_file(from)
        }
        other => other,
    }
}

/// Fails before a transfer that can't fit. An unknown amount of free space is
/// not an error: the write itself reports a full disk.
pub(super) fn check_space(dir: &Path, needed: u64) -> Result<(), ModelError> {
    match fs4::available_space(dir) {
        Ok(available) if available < needed => {
            Err(ModelError::DiskFull { path: dir.to_path_buf(), needed: Some(needed), available: Some(available) })
        }
        Ok(_) => Ok(()),
        Err(e) => {
            tracing::warn!("Could not read the free space of {}: {e}", dir.display());
            Ok(())
        }
    }
}
