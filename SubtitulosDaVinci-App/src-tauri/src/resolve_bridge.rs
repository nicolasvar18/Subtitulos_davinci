//! File mailbox between the app and the Subtítulos DaVinci script inside DaVinci Resolve.
//! The other side is `resources/modules/mailbox.lua`.
//!
//! Resolve 21.1 took sockets and most of `io` away from the scripts in its menu,
//! so the two sides leave each other files in one folder:
//!
//! * `request.json`: app to script, one request at a time.
//! * `ack.json`: script to app, "I have it", then progress while it runs.
//! * `response.json`: script to app, the result.
//! * `cancel-<id>`: app to script, stop the request that is running.
//!
//! `request.json` and `response.json` have a JSON header on the first line, with
//! the protocol version, the request id and the length of the body, and the JSON
//! body on the lines after it. The body is cut anywhere, because `ReadLine`, the
//! only way to read a file on Resolve 21.1.2, returns at most 65535 bytes of a
//! line. The length tells a finished file from one that is still being written.
//! Everything is ASCII: we escape other characters as `\uXXXX`, and the script
//! writes bytes it can't name as `\uE0xx` markers.
//!
//! If the script can't write its files it puts the same messages, in base64, in
//! `Fusion.prefs` as `Ack` and `Response`.
//!
//! The mailbox directory is `<data_local_dir>/com.subtitulosdavinci/resolve-bridge`
//! (LOCALAPPDATA on Windows, ~/Library/Application Support on macOS,
//! XDG_DATA_HOME or ~/.local/share on Linux), matching `bootstrap.lua`.

use std::fmt;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::Emitter;
use tokio::sync::Mutex;

const PROTOCOL: u64 = 2;

const OFFLINE_MESSAGE: &str = "DaVinci Resolve is not running or the SubtitulosDaVinci bridge is unavailable. \
     Open DaVinci Resolve and run Workspace → Scripts → SubtitulosDaVinci \
     (once per Resolve session).";
const HELD_MESSAGE: &str = "DaVinci Resolve is not answering. It keeps its scripts waiting while a \
     timeline plays or one of its windows is open.";

/// How long the script has to say it took a request before we call it gone.
const ACK_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
/// `Fusion.prefs` is the fallback channel and a big file, so look less often.
const PREFS_EVERY: u32 = 10;

/// A script working on an earlier request leaves ours waiting: that is busy, not
/// gone. Each sight of it gives the ack this much longer. A script that Resolve itself
/// keeps waiting gets it once.
const BUSY_HOLD: Duration = Duration::from_secs(10);
/// An unanswered request without a sign of life for this long was left by a script that
/// died. While it adds or restyles captions it gives one about every second.
const BUSY_MAX_AGE_MS: u64 = 120_000;
/// A script that dies while it works leaves the same traces as a busy one, so
/// waiting for it ends at some point.
const MAX_BUSY_WAIT: Duration = Duration::from_secs(60);
/// How often to look whether the script is still open while it works in silence.
const GONE_CHECK: Duration = Duration::from_secs(2);

/// Longest line of `request.json`. Well under what `ReadLine` returns.
const LINE_BYTES: usize = 32 * 1024;
const MAX_HEADER_BYTES: u64 = 4 * 1024;
const MAX_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;

const REQUEST_FILE: &str = "request.json";
const ACK_FILE: &str = "ack.json";
const RESPONSE_FILE: &str = "response.json";
const CANCEL_PREFIX: &str = "cancel-";
/// Files of earlier versions of the mailbox.
const LEGACY_FILES: [&str; 4] = ["request.lua", "request.lua.tmp", "ack.txt", "response.txt"];
/// The script writes render presets for a moment to read them, each with its own name.
const PRESET_SUFFIX: &str = ".xml";

/// Event with the progress of the request that is running.
const PROGRESS_EVENT: &str = "resolve-progress";

/// Payload fields that hold a path the script or Resolve opens.
const PATH_FIELDS: [&str; 4] = ["outputDir", "defaultRenderDir", "exportDir", "srtDir"];

/// Requests that change nothing of the user's: it does no harm when the script gets to
/// one of them after we gave up.
const HARMLESS: [&str; 6] =
    ["GetVersion", "GetTimelineInfo", "GetTemplates", "GetExportProgress", "CheckNativeSubtitles", "Ping"];

/// Name of the audio the script exports (`FILE_PREFIX` in audio_export.lua).
const EXPORTED_AUDIO_PREFIX: &str = "subtitulos-davinci-exported-audio-";

// Codes the frontend maps to translated messages. The script adds its own.
const NOT_RUNNING: &str = "script_not_running";
const TIMED_OUT: &str = "bridge_timeout";
const BAD_PROTOCOL: &str = "bridge_protocol";
const FAILED: &str = "bridge_failed";

/// Only one request is in the mailbox at a time.
static REQUEST_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));
static REQUEST_COUNTER: AtomicU64 = AtomicU64::new(0);
/// Paths sent in another form (see `script_path`) with what they stand for.
static REWRITTEN_PATHS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
/// The request in the mailbox, for cancelling it.
static RUNNING: std::sync::Mutex<Option<Request>> = std::sync::Mutex::new(None);

#[derive(Debug, Deserialize)]
pub struct ResolveBridgeArgs {
    /// JSON object to send as the request body, with the function in `func`.
    pub payload: Value,
    /// Seconds without a sign of life before giving up. The default is 180:
    /// `ExportAudio` and others can hold up Resolve for a long time, especially
    /// on Windows.
    #[serde(default, rename = "timeoutSecs")]
    pub timeout_secs: Option<u64>,
}

/// Why a request got no result. What a handler of the script reports about its
/// own work is a result and comes back as one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BridgeError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl BridgeError {
    fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.to_owned(), message: message.into(), detail: None }
    }

    fn with(mut self, detail: impl fmt::Display) -> Self {
        self.detail = Some(detail.to_string());
        self
    }

    fn mailbox(detail: impl fmt::Display) -> Self {
        Self::new(FAILED, "The SubtitulosDaVinci folder shared with Resolve could not be used").with(detail)
    }
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{} ({})", self.message, detail),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for BridgeError {}

#[derive(Debug, Clone, PartialEq)]
struct Request {
    id: String,
    func: String,
}

/// How far the running request is.
#[derive(Debug, Clone, PartialEq)]
struct Progress {
    stage: String,
    done: u64,
    total: u64,
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Unique request id, always a decimal string on both sides. It starts with the
/// time it was made (see `id_millis`).
fn next_request_id() -> String {
    let counter = REQUEST_COUNTER.fetch_add(1, Ordering::Relaxed) % 1000;
    (unix_millis() * 1000 + counter).to_string()
}

fn id_millis(id: &str) -> Option<u64> {
    id.parse::<u64>().ok().map(|id| id / 1000)
}

/// `<data_local_dir>/com.subtitulosdavinci/resolve-bridge`, matching the Lua side.
pub(crate) fn mailbox_dir() -> Result<PathBuf, String> {
    dirs::data_local_dir()
        .map(|d| d.join("com.subtitulosdavinci").join("resolve-bridge"))
        .ok_or_else(|| "could not determine the local data directory".to_string())
}

/// Per-user Resolve support directory — the parent of `Fusion/Profiles` (where
/// we read prefs) and `Fusion/Scripts` (where resolve_scripts.rs installs the
/// launcher). None when Resolve's layout can't be determined.
pub(crate) fn fusion_support_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        // %APPDATA% (Roaming)\Blackmagic Design\DaVinci Resolve\Support
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .map(|p| p.join("Blackmagic Design").join("DaVinci Resolve").join("Support"))
    }
    #[cfg(target_os = "macos")]
    {
        dirs::home_dir().map(|p| {
            p.join("Library")
                .join("Application Support")
                .join("Blackmagic Design")
                .join("DaVinci Resolve")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        dirs::home_dir().map(|p| p.join(".local").join("share").join("DaVinciResolve"))
    }
}

/// Locate `Fusion/Profiles/*/Fusion.prefs`, most recently modified wins.
pub(crate) fn fusion_prefs_path() -> Option<PathBuf> {
    let profiles = fusion_support_dir()?.join("Fusion").join("Profiles");
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in fs::read_dir(profiles).ok()?.flatten() {
        let prefs = entry.path().join("Fusion.prefs");
        if !prefs.is_file() {
            continue;
        }
        let modified = prefs
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
            best = Some((modified, prefs));
        }
    }
    best.map(|(_, p)| p)
}

/// Extract the value of `key = "..."` assignments from the prefs file text.
/// The key must start at a word boundary (the preceding char is not part of
/// an identifier) so e.g. `PlaybackAck` can't match `Ack`. Returns the last
/// match so a stale earlier section can't win.
pub(crate) fn pref_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{} = \"", key);
    let mut result = None;
    let mut offset = 0;
    while let Some(pos) = text[offset..].find(&needle) {
        let abs = offset + pos;
        let boundary = abs == 0
            || !matches!(text.as_bytes()[abs - 1], b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_');
        let start = abs + needle.len();
        match text[start..].find('"') {
            Some(len) => {
                if boundary {
                    result = Some(&text[start..start + len]);
                }
                offset = start + len;
            }
            None => break,
        }
    }
    result
}

/// Base of the `\uE0xx` private-use markers the Lua side writes for every
/// byte ≥0x80 in a response (see `to_ascii` in mailbox.lua).
const BYTE_MARKER_BASE: u32 = 0xE000;

fn is_byte_marker(c: char) -> bool {
    (BYTE_MARKER_BASE..=BYTE_MARKER_BASE + 0xFF).contains(&(c as u32))
}

/// Rebuild a JSON string's original bytes from its markers, then decode the
/// whole string: UTF-8 first (values the app sent get echoed back), else the
/// system ANSI code page (strings Resolve's API returns — names, paths — on
/// Windows). Decoding per string means a multi-byte DBCS char is handed to
/// `MultiByteToWideChar` whole instead of byte-at-a-time.
fn restore_json_string(s: &str) -> String {
    if !s.chars().any(is_byte_marker) {
        return s.to_owned();
    }
    let mut bytes = Vec::with_capacity(s.len());
    for c in s.chars() {
        let cp = c as u32;
        if (BYTE_MARKER_BASE..=BYTE_MARKER_BASE + 0xFF).contains(&cp) {
            bytes.push((cp - BYTE_MARKER_BASE) as u8);
        } else {
            let mut buf = [0u8; 4];
            bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
    }
    match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(e) => ansi_to_string(e.as_bytes()),
    }
}

/// Apply `restore_json_string` to every string in a parsed response,
/// including object keys (they can carry names).
fn restore_json_strings(value: &mut Value) {
    match value {
        Value::String(s) => *s = restore_json_string(s),
        Value::Array(items) => {
            items.iter_mut().for_each(restore_json_strings)
        }
        Value::Object(map) => {
            for (key, mut val) in std::mem::take(map) {
                restore_json_strings(&mut val);
                map.insert(restore_json_string(&key), val);
            }
        }
        _ => {}
    }
}

/// Decode ANSI code-page bytes as a string. Non-Windows builds never see
/// ANSI payloads; lossy keeps the response usable.
#[cfg(target_os = "windows")]
fn ansi_to_string(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
    // One UTF-16 unit per input byte is the worst case (DBCS pairs use one).
    let mut wide = vec![0u16; bytes.len()];
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            wide.len() as i32,
        )
    };
    if written > 0 {
        String::from_utf16_lossy(&wide[..written as usize])
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(not(target_os = "windows"))]
fn ansi_to_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// JSON without any character above 0x7F. Those only occur inside strings, where
/// an escape means the same.
fn ascii_json(value: &Value) -> String {
    let text = value.to_string();
    if text.is_ascii() {
        return text;
    }
    let mut out = String::with_capacity(text.len() * 2);
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// The content of `request.json`. `body` is ASCII, so it can be cut anywhere.
fn encode_request(id: &str, body: &str, created: u64, timeout: Duration) -> Vec<u8> {
    let header = json!({
        "protocol": PROTOCOL,
        "id": id,
        "bytes": body.len(),
        // A script that finds the request later than this leaves it alone: we have
        // stopped waiting, and running it would for example add captions twice.
        "created": created,
        "timeoutSecs": timeout.as_secs().max(1),
    });
    let mut text = header.to_string().into_bytes();
    text.push(b'\n');
    for piece in body.as_bytes().chunks(LINE_BYTES) {
        text.extend_from_slice(piece);
        text.push(b'\n');
    }
    text
}

#[derive(Debug, Deserialize)]
struct ResponseHeader {
    protocol: u64,
    id: String,
    #[serde(default)]
    bytes: usize,
    #[serde(default)]
    ok: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Deserialize)]
struct Ack {
    protocol: u64,
    id: String,
    seq: u64,
    stage: Option<String>,
    done: Option<u64>,
    total: Option<u64>,
}

impl Ack {
    fn parse(bytes: &[u8]) -> Option<Self> {
        serde_json::from_slice::<Self>(bytes).ok().filter(|ack| ack.protocol == PROTOCOL)
    }

    fn progress(&self) -> Option<Progress> {
        Some(Progress {
            stage: self.stage.clone()?,
            done: self.done.unwrap_or(0),
            total: self.total.unwrap_or(0),
        })
    }
}

/// The result of request `id`, or None while the message is for another one or
/// isn't complete.
fn parse_response(mut message: impl BufRead, id: &str) -> Option<Result<Value, BridgeError>> {
    let mut line = Vec::new();
    message.by_ref().take(MAX_HEADER_BYTES).read_until(b'\n', &mut line).ok()?;
    let header: ResponseHeader = serde_json::from_slice(&line).ok()?;
    if header.id != id {
        return None;
    }
    if header.protocol != PROTOCOL {
        return Some(Err(BridgeError::new(
            BAD_PROTOCOL,
            "The SubtitulosDaVinci script in Resolve and the app are different versions",
        )
        .with(format!("the app speaks protocol {PROTOCOL}, the script answered in {}", header.protocol))));
    }
    let mut body = Vec::with_capacity(header.bytes.min(1 << 20));
    message.take(MAX_RESPONSE_BYTES).read_to_end(&mut body).ok()?;
    body.retain(|byte| !matches!(byte, b'\r' | b'\n'));
    if body.len() != header.bytes {
        return None;
    }
    let mut value: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(e) => {
            return Some(Err(BridgeError::new(
                BAD_PROTOCOL,
                "The SubtitulosDaVinci script in Resolve sent an answer the app could not read",
            )
            .with(e)))
        }
    };
    restore_json_strings(&mut value);
    if header.ok {
        return Some(Ok(value));
    }
    let text = |key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(Err(BridgeError {
        code: text("code").unwrap_or_else(|| FAILED.to_owned()),
        message: text("message").unwrap_or_else(|| "The SubtitulosDaVinci script in Resolve failed".to_owned()),
        detail: text("detail"),
    }))
}

/// What the script left for us, in its files or in `Fusion.prefs`.
struct Mailbox<'a> {
    dir: &'a Path,
    prefs: Option<&'a Path>,
    /// Whether the script is open in Resolve, answering or not.
    script_is_open: fn() -> bool,
}

impl Mailbox<'_> {
    /// A message from `Fusion.prefs`. Resolve writes that file in the user's code
    /// page on Windows, so a path in it can make it invalid UTF-8; every key and
    /// value we look for is ASCII.
    fn from_prefs(&self, key: &str) -> Option<Vec<u8>> {
        let bytes = fs::read(self.prefs?).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        base64::engine::general_purpose::STANDARD.decode(pref_value(&text, key)?).ok()
    }

    /// The newest ack.
    fn ack(&self, look_in_prefs: bool) -> Option<Ack> {
        let file = fs::read(self.dir.join(ACK_FILE)).ok().and_then(|bytes| Ack::parse(&bytes));
        let prefs = if look_in_prefs { self.from_prefs("Ack").and_then(|b| Ack::parse(&b)) } else { None };
        file.into_iter()
            .chain(prefs)
            .max_by_key(|ack| (ack.id.parse::<u64>().unwrap_or(0), ack.seq))
    }

    fn response(&self, id: &str, look_in_prefs: bool) -> Option<Result<Value, BridgeError>> {
        let file = fs::File::open(self.dir.join(RESPONSE_FILE)).ok();
        file.and_then(|file| parse_response(BufReader::new(file), id)).or_else(|| {
            let bytes = self.from_prefs("Response").filter(|_| look_in_prefs)?;
            parse_response(bytes.as_slice(), id)
        })
    }

    /// Whether the script is still at work on an earlier request, one we stopped
    /// waiting for.
    fn is_busy(&self, ack: &Ack, id: &str) -> bool {
        let max_age = Duration::from_millis(BUSY_MAX_AGE_MS);
        let is_recent = |time: SystemTime| !is_older_than(time, max_age);
        let made = id_millis(&ack.id).map(|made| UNIX_EPOCH + Duration::from_millis(made));
        let written = fs::metadata(self.dir.join(ACK_FILE)).and_then(|file| file.modified()).ok();
        ack.id != id
            && (made.is_some_and(is_recent) || written.is_some_and(is_recent))
            && self.response(&ack.id, true).is_none()
    }
}

/// If the payload carries a string `filePath`, read that file and attach the
/// parsed JSON as `subtitleData` (the sandboxed Lua side cannot read files).
fn attach_subtitle_data(payload: &mut Value) -> Result<(), BridgeError> {
    let file_path = match payload.get("filePath").and_then(|v| v.as_str()) {
        Some(p) => p.to_string(),
        None => return Ok(()),
    };
    let failed = |e: &dyn fmt::Display| {
        BridgeError::new(FAILED, "The transcript could not be read").with(format!("{file_path}: {e}"))
    };
    let text = fs::read_to_string(&file_path).map_err(|e| failed(&e))?;
    let data: Value = serde_json::from_str(&text).map_err(|e| failed(&e))?;
    payload["subtitleData"] = data;
    Ok(())
}

/// Resolve's Lua functions on Windows take paths in the system code page, and we
/// send UTF-8. The short form of a path is ASCII, so it means the same in both.
#[cfg(target_os = "windows")]
fn script_path(path: &str) -> String {
    if path.is_ascii() {
        return path.to_owned();
    }
    crate::resolve_scripts::short_path(Path::new(path)).unwrap_or_else(|| path.to_owned())
}

#[cfg(not(target_os = "windows"))]
fn script_path(path: &str) -> String {
    path.to_owned()
}

fn rewritten_paths() -> std::sync::MutexGuard<'static, Vec<(String, String)>> {
    REWRITTEN_PATHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Put every path of a request in the form the script can use.
fn rewrite_paths(payload: &mut Value) {
    for field in PATH_FIELDS {
        if let Some(Value::String(path)) = payload.get_mut(field) {
            let rewritten = script_path(path);
            if rewritten != *path {
                let pair = (rewritten.clone(), std::mem::replace(path, rewritten));
                let mut known = rewritten_paths();
                if !known.contains(&pair) {
                    known.push(pair);
                }
            }
        }
    }
}

/// Undo `rewrite_paths` in an answer, so that the app sees the paths it knows. The
/// answer may be to a later request: an export reports its file when it ends.
fn original_paths(value: &mut Value, rewritten: &[(String, String)]) {
    match value {
        Value::String(text) => {
            for (sent, original) in rewritten {
                if let Some(rest) = text.strip_prefix(sent.as_str()) {
                    *text = format!("{original}{rest}");
                    return;
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| original_paths(item, rewritten)),
        Value::Object(map) => map.values_mut().for_each(|item| original_paths(item, rewritten)),
        _ => {}
    }
}

/// Delete a file that the other side may have open for a moment on Windows.
/// Returns whether it is gone.
fn delete_file(path: &Path) -> bool {
    for _ in 0..5 {
        if fs::remove_file(path).is_ok() || !path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Write next to the target and rename, so the script never reads half a request.
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path)
}

/// Files in `dir` whose name starts with `prefix`, with the time they were last
/// written.
fn files_named(dir: &Path, prefix: &str) -> Vec<(PathBuf, String, SystemTime)> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let meta = entry.metadata().ok()?;
            (name.starts_with(prefix) && meta.is_file())
                .then(|| (entry.path(), name, meta.modified().unwrap_or(UNIX_EPOCH)))
        })
        .collect()
}

fn is_older_than(time: SystemTime, age: Duration) -> bool {
    SystemTime::now().duration_since(time).is_ok_and(|passed| passed > age)
}

/// Remove what earlier sessions left in the mailbox, also because the newer versions
/// of Resolve don't let the script delete files. A cancel file stays for a while, since
/// the script may still be on its way to it.
fn clean_mailbox(dir: &Path) {
    for (path, name, written) in files_named(dir, "") {
        let ours = name.starts_with(CANCEL_PREFIX) || name.ends_with(PRESET_SUFFIX);
        if ours && is_older_than(written, Duration::from_secs(600)) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Drop a leftover request (e.g. one written just before the app quit) so a
/// script started later can't run it. Called once at app startup.
pub fn clear_stale_request() {
    if let Ok(dir) = mailbox_dir() {
        for name in LEGACY_FILES.iter().chain(&[REQUEST_FILE, "request.tmp"]) {
            let _ = fs::remove_file(dir.join(name));
        }
        clean_mailbox(&dir);
    }
}

/// Ask the script to stop and undo the request it is working on.
fn cancel(dir: &Path, id: &str) -> Result<(), BridgeError> {
    fs::write(dir.join(format!("{CANCEL_PREFIX}{id}")), b"\n").map_err(BridgeError::mailbox)
}

fn running() -> std::sync::MutexGuard<'static, Option<Request>> {
    RUNNING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Forgets the running request when it ends, also when its caller goes away.
struct RunningGuard;

impl Drop for RunningGuard {
    fn drop(&mut self) {
        *running() = None;
    }
}

/// Leave a request in the mailbox and wait for its result.
async fn exchange(
    mailbox: &Mailbox<'_>,
    payload: &Value,
    timeout: Duration,
    on_progress: impl Fn(&Request, Progress),
) -> Result<Value, BridgeError> {
    fs::create_dir_all(mailbox.dir).map_err(BridgeError::mailbox)?;
    clean_mailbox(mailbox.dir);

    let id = next_request_id();
    let func = payload.get("func").and_then(Value::as_str).unwrap_or_default().to_owned();
    let request = Request { id: id.clone(), func };
    let request_path = mailbox.dir.join(REQUEST_FILE);
    let guard = RunningGuard;
    *running() = Some(request.clone());
    write_atomically(&request_path, &encode_request(&id, &ascii_json(payload), unix_millis(), timeout))
        .map_err(BridgeError::mailbox)?;

    let result = wait_for_response(mailbox, &request, timeout, |progress| on_progress(&request, progress)).await;
    drop(guard);
    let gave_up = matches!(&result, Err(e) if e.code == TIMED_OUT || e.code == NOT_RUNNING);
    if gave_up && !HARMLESS.contains(&request.func.as_str()) {
        // The script may still get to it, or have just taken it. We report a failure, so
        // it must not add, say, the captions that the user will send again.
        if let Err(e) = cancel(mailbox.dir, &id) {
            tracing::warn!("could not cancel Resolve request {id}: {e}");
        }
    } else {
        delete_file(&mailbox.dir.join(format!("{CANCEL_PREFIX}{id}")));
    }
    // The sandboxed script can't delete files. A request nobody took goes too.
    delete_file(&request_path);
    result
}

async fn wait_for_response(
    mailbox: &Mailbox<'_>,
    request: &Request,
    timeout: Duration,
    on_progress: impl Fn(Progress),
) -> Result<Value, BridgeError> {
    let id = request.id.as_str();
    let not_running = || BridgeError::new(NOT_RUNNING, OFFLINE_MESSAGE);
    let started = Instant::now();
    let mut ack_deadline = started + ACK_TIMEOUT;
    let mut busy = false;
    let mut was_open = false;
    let mut next_check = started + GONE_CHECK;
    // The last sign of life of our own request.
    let mut seen: Option<(u64, Instant)> = None;

    for poll in 0u32.. {
        let look_in_prefs = poll % PREFS_EVERY == 0;
        if let Some(result) = mailbox.response(id, look_in_prefs) {
            return result;
        }
        if let Some(ack) = mailbox.ack(look_in_prefs) {
            if ack.id == id {
                if seen.is_none_or(|(seq, _)| seq != ack.seq) {
                    seen = Some((ack.seq, Instant::now()));
                    if let Some(progress) = ack.progress() {
                        on_progress(progress);
                    }
                }
            } else if seen.is_none() && look_in_prefs {
                busy = mailbox.is_busy(&ack, id) && (mailbox.script_is_open)();
                if busy {
                    ack_deadline = (Instant::now() + BUSY_HOLD).min(started + MAX_BUSY_WAIT);
                }
            }
        }

        let now = Instant::now();
        let silent_since = seen.map_or(started, |(_, at)| at);
        let unanswered = seen.is_none() && now >= ack_deadline;
        if unanswered && !busy {
            if !(mailbox.script_is_open)() {
                return Err(not_running());
            }
            ack_deadline = started + BUSY_HOLD;
            // What we only ask to know what is open is asked again soon anyway.
            if now >= ack_deadline || HARMLESS.contains(&request.func.as_str()) {
                return Err(BridgeError::new(TIMED_OUT, HELD_MESSAGE));
            }
        }
        // It took the request and then Resolve was closed, or crashed.
        if seen.is_some() && now >= next_check {
            next_check = now + GONE_CHECK;
            let is_open = (mailbox.script_is_open)();
            if was_open && !is_open {
                return Err(not_running());
            }
            was_open = is_open;
        }
        if (unanswered && busy) || now >= silent_since + timeout {
            return Err(BridgeError::new(
                TIMED_OUT,
                format!(
                    "DaVinci Resolve did not respond within {} seconds. It may be busy or \
                     unresponsive. Try again, or restart the SubtitulosDaVinci script in Resolve.",
                    (now - silent_since).as_secs()
                ),
            ));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    unreachable!("the wait only ends with a result")
}

/// Where the subtitle files for the native track go. Resolve keeps a clip of each
/// in the media pool, so they stay out of the mailbox and are not cleaned up.
fn default_srt_dir(mailbox: &Path) -> Option<String> {
    let dir = mailbox.parent()?.join("Subtitles");
    fs::create_dir_all(&dir).ok()?;
    dir.to_str().map(str::to_owned)
}

/// Send a request to the script in Resolve and return the result.
async fn send(
    mut payload: Value,
    timeout: Duration,
    on_progress: impl Fn(&Request, Progress),
) -> Result<Value, BridgeError> {
    // Waiting for an earlier request counts too, or polls would pile up behind it.
    let _guard = tokio::time::timeout(timeout, REQUEST_LOCK.lock()).await.map_err(|_| {
        BridgeError::new(TIMED_OUT, "DaVinci Resolve is still working on an earlier request")
    })?;

    let dir = mailbox_dir().map_err(BridgeError::mailbox)?;
    attach_subtitle_data(&mut payload)?;
    if payload.get("mode").is_some_and(|mode| mode == "native") && payload.get("srtDir").is_none() {
        payload["srtDir"] = json!(default_srt_dir(&dir));
    }
    rewrite_paths(&mut payload);

    let prefs = fusion_prefs_path();
    let mailbox =
        Mailbox { dir: &dir, prefs: prefs.as_deref(), script_is_open: crate::script_process::is_open };
    let mut answer = exchange(&mailbox, &payload, timeout, on_progress).await?;
    original_paths(&mut answer, &rewritten_paths());
    Ok(answer)
}

/// Send a request without following its progress. Used for version probes and hot
/// reloads; the command below is the frontend's way in.
pub async fn send_resolve_payload(payload: Value, timeout: Duration) -> Result<Value, BridgeError> {
    send(payload, timeout, |_, _| {}).await
}

/// The path of an audio file the script exported. Anything else is refused, so
/// this can't delete a file of the user.
fn exported_audio(path: &Path) -> Option<&Path> {
    let name = path.file_name()?.to_str()?;
    (name.starts_with(EXPORTED_AUDIO_PREFIX) && name.to_ascii_lowercase().ends_with(".wav")).then_some(path)
}

fn delete_exported_audio(path: &Path) -> Result<bool, BridgeError> {
    let path = exported_audio(path).ok_or_else(|| {
        BridgeError::new(FAILED, "Only audio exported by Subtítulos DaVinci can be deleted").with(path.display())
    })?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Ok(meta) if meta.is_file() && delete_file(path) => Ok(true),
        _ => Err(BridgeError::new(FAILED, "The exported audio could not be deleted").with(path.display())),
    }
}

/// Delete exported audio in `dir` that was left behind, all but `keep`. Returns
/// how many files went.
fn clean_exported_audio(dir: &Path, older_than: Duration, keep: Option<&Path>) -> usize {
    files_named(dir, EXPORTED_AUDIO_PREFIX)
        .iter()
        .filter(|(path, _, written)| {
            keep != Some(path.as_path())
                && is_older_than(*written, older_than)
                && matches!(delete_exported_audio(path), Ok(true))
        })
        .count()
}

/// Requests that need no answer from Resolve.
fn handle_here(payload: &Value) -> Option<Result<Value, BridgeError>> {
    let path = |key: &str| payload.get(key).and_then(Value::as_str).map(PathBuf::from);
    match payload.get("func")?.as_str()? {
        // Not behind the lock: it is for the request that holds it. `target` names
        // the function to cancel, so a poll that got in between isn't taken for it.
        "CancelRequest" => {
            let target = payload.get("target").and_then(Value::as_str);
            let request = running().clone().filter(|r| target.is_none_or(|func| func == r.func));
            let Some(request) = request else { return Some(Ok(json!({ "cancelled": false }))) };
            Some(
                mailbox_dir()
                    .map_err(BridgeError::mailbox)
                    .and_then(|dir| cancel(&dir, &request.id))
                    .map(|()| json!({ "cancelled": true })),
            )
        }
        "DeleteExportedAudio" => {
            Some(delete_exported_audio(&path("path")?).map(|deleted| json!({ "deleted": deleted })))
        }
        "CleanExportedAudio" => {
            let hours = payload.get("olderThanHours").and_then(Value::as_u64).unwrap_or(0);
            let deleted = clean_exported_audio(
                &path("dir")?,
                Duration::from_secs(hours * 3600),
                path("keep").as_deref(),
            );
            Some(Ok(json!({ "deleted": deleted })))
        }
        _ => None,
    }
}

/// Sends `args.payload` to the script in Resolve and returns what its handler
/// answered, as JSON text. While it runs, `resolve-progress` events carry
/// `{ id, func, stage, done, total }`.
#[tauri::command]
pub async fn resolve_bridge(app: tauri::AppHandle, args: ResolveBridgeArgs) -> Result<String, BridgeError> {
    if let Some(result) = handle_here(&args.payload) {
        return result.map(|value| value.to_string());
    }
    let timeout = Duration::from_secs(args.timeout_secs.unwrap_or(180).max(1));
    send(args.payload, timeout, |request, progress| {
        let _ = app.emit(
            PROGRESS_EVENT,
            json!({
                "id": request.id, "func": request.func,
                "stage": progress.stage, "done": progress.done, "total": progress.total,
            }),
        );
    })
    .await
    .map(|value| value.to_string())
}

/// Queries the Resolve server for its version. Returns `None` if the server
/// is reachable but does not report a version (i.e. it predates the
/// `GetVersion` endpoint).
pub async fn resolve_server_version() -> Result<Option<String>, BridgeError> {
    let answer = send_resolve_payload(json!({"func": "GetVersion"}), Duration::from_secs(2)).await?;
    Ok(answer.get("version").and_then(Value::as_str).map(str::to_owned))
}

/// Asks the running Resolve server to hot-reload itself from the updated
/// application resources. The server writes its response before it reloads,
/// so this returns as soon as the request completes.
pub async fn reload_resolve_server() -> Result<(), BridgeError> {
    send_resolve_payload(json!({"func": "ReloadServer"}), Duration::from_secs(3)).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
