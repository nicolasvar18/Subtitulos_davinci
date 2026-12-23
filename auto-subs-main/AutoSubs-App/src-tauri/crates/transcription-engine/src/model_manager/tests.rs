use super::*;
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

fn sha(content: &[u8]) -> String {
    hex(&Sha256::digest(content))
}

/// A small stand-in for the content of a file, different for every file.
fn content_of(path: &str) -> Vec<u8> {
    let seed = Sha256::digest(path);
    let len = 40_000 + usize::from(seed[0]) * 100;
    (0..len).map(|i| seed[i % 32] ^ (i / 32) as u8).collect()
}

/// The real catalog with tiny files, so whole models can be downloaded in a test.
fn small_catalog() -> Arc<[Bundle]> {
    let shrink = |file: &PinnedFile| {
        let content = content_of(&file.path);
        PinnedFile { size: content.len() as u64, sha256: sha(&content), ..file.clone() }
    };
    CATALOG
        .iter()
        .map(|bundle| Bundle {
            files: bundle.files.iter().map(shrink).collect(),
            // Its archive must unpack; `whisper_brings_its_coreml_encoder` covers it.
            coreml: None,
            ..bundle.clone()
        })
        .collect()
}

/// What the server does with a request, first to last; afterwards it behaves.
#[derive(Clone)]
enum Answer {
    /// Sends this many bytes of the body and closes.
    CutAfter(usize),
    /// Sends this many bytes and then nothing, with the connection open.
    HangAfter(usize),
    IgnoreRange,
    Status(u16),
    /// Sends something else with a correct length.
    Other(Vec<u8>),
}

#[derive(Default)]
struct ServerState {
    answers: Vec<Answer>,
    /// Header block of every request.
    requests: Vec<String>,
    /// Content by path, for files that aren't `content_of`.
    files: HashMap<String, Vec<u8>>,
}

#[derive(Clone)]
struct Server {
    address: String,
    state: Arc<Mutex<ServerState>>,
}

impl Server {
    async fn start(answers: Vec<Answer>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(ServerState { answers, ..Default::default() }));
        let shared = state.clone();
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                tokio::spawn(serve(socket, shared.clone()));
            }
        });
        Self { address, state }
    }

    fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }
}

async fn serve(mut socket: TcpStream, state: Arc<Mutex<ServerState>>) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if socket.read_exact(&mut byte).await.is_err() {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap().to_ascii_lowercase();
    // `/owner/name/resolve/<commit>/<path>`
    let path = head.split_whitespace().nth(1).unwrap().splitn(6, '/').nth(5).unwrap_or("").to_string();
    let (answer, body) = {
        let mut state = state.lock().unwrap();
        state.requests.push(head.clone());
        let answer = (!state.answers.is_empty()).then(|| state.answers.remove(0));
        (answer, state.files.get(&path).cloned().unwrap_or_else(|| content_of(&path)))
    };
    let range = head
        .lines()
        .find_map(|line| line.strip_prefix("range: bytes="))
        .map(|range| range.trim_end_matches('-').parse::<usize>().unwrap());
    let (status, body, start) = match (&answer, range) {
        (Some(Answer::Status(status)), _) => (*status, Vec::new(), 0),
        (Some(Answer::Other(other)), _) => (200, other.clone(), 0),
        (Some(Answer::IgnoreRange), _) | (_, None) => (200, body, 0),
        (_, Some(start)) if start >= body.len() => (416, Vec::new(), 0),
        (_, Some(start)) => (206, body, start),
    };
    let mut reply =
        format!("HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n", body.len() - start);
    if status == 206 {
        reply += &format!("Content-Range: bytes {start}-{}/{}\r\n", body.len() - 1, body.len());
    }
    reply += "\r\n";
    let _ = socket.write_all(reply.as_bytes()).await;
    let body = &body[start..];
    match answer {
        Some(Answer::CutAfter(bytes)) => {
            let _ = socket.write_all(&body[..bytes]).await;
        }
        Some(Answer::HangAfter(bytes)) => {
            let _ = socket.write_all(&body[..bytes]).await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
        _ => {
            let _ = socket.write_all(body).await;
        }
    }
    let _ = socket.shutdown().await;
}

struct Setup {
    _dir: tempfile::TempDir,
    server: Server,
    manager: ModelManager,
}

async fn setup(answers: Vec<Answer>) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(answers).await;
    let manager = ModelManager {
        cache_dir: dir.path().join("models"),
        catalog: small_catalog(),
        allow_download: true,
        endpoint: server.address.clone(),
        timing: Timing { stall: Duration::from_millis(600), backoff: Duration::from_millis(1) },
    };
    Setup { _dir: dir, server, manager }
}

fn entry(id: &str) -> &'static ModelEntry {
    manifest::get(id).unwrap()
}

fn code(error: &eyre::Report) -> &'static str {
    error.downcast_ref::<ModelError>().unwrap_or_else(|| panic!("not a ModelError: {error:?}")).code()
}

/// Writes a model into `folder` under the names `name` picks.
fn write_files(manager: &ModelManager, id: &str, folder: &Path, name: impl Fn(&PinnedFile) -> String) {
    for file in &manager.bundle(id).unwrap().files {
        let path = folder.join(name(file));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content_of(&file.path)).unwrap();
    }
}

fn install(manager: &ModelManager, id: &str) {
    let folder = manager.folder(manager.bundle(id).unwrap());
    write_files(manager, id, &folder, |file| file.dest.clone());
}

/// Lays a model out like the Hugging Face cache of earlier versions.
fn install_in_hub(manager: &ModelManager, id: &str) -> PathBuf {
    let bundle = manager.bundle(id).unwrap();
    let repo = manager.hub_repo(&bundle.files[0].repo);
    let snapshot = repo.join("snapshots").join("0123abcd");
    fs::create_dir_all(repo.join("blobs")).unwrap();
    for file in &bundle.files {
        let blob = repo.join("blobs").join(&file.sha256);
        fs::write(&blob, content_of(&file.path)).unwrap();
        let link = snapshot.join(&file.path);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&blob, &link).unwrap();
        #[cfg(not(unix))]
        fs::rename(&blob, &link).unwrap();
    }
    snapshot
}

fn files_below(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = linked_files(dir)
        .into_iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---- Downloading ----

#[tokio::test]
async fn downloads_a_model_and_reports_real_progress() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let progress = move |percent: i32, _: ProgressType, label: &str| {
        assert_eq!(label, LABEL_ASR);
        log.lock().unwrap().push(percent);
    };
    let folder = manager.ensure_model(entry("parakeet"), Some(&progress), None).await.unwrap();
    for file in &manager.bundle("parakeet").unwrap().files {
        assert_eq!(fs::read(folder.join(&file.dest)).unwrap(), content_of(&file.path));
    }
    let seen = std::mem::take(&mut *seen.lock().unwrap());
    assert!(seen.is_sorted() && seen.len() > 5, "{seen:?}");
    assert_eq!(seen.last(), Some(&100));
    assert_eq!(server.requests().len(), 5);
    let left: Vec<_> = files_below(&download::partials_dir(&manager.cache_dir));
    assert!(left.iter().all(|name| name.ends_with(".lock")), "{left:?}");

    // Cached now: no request and no progress.
    let silent = |_: i32, _: ProgressType, _: &str| panic!("nothing to report");
    assert_eq!(manager.ensure_model(entry("parakeet"), Some(&silent), None).await.unwrap(), folder);
    assert_eq!(server.requests().len(), 5);
}

/// Nothing about the user, the app or the computer leaves with a request.
#[tokio::test]
async fn requests_carry_no_token_and_no_identity() {
    let Setup { manager, server, .. } = setup(vec![Answer::CutAfter(10)]).await;
    manager.ensure_vad_model(None, None).await.unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    for request in requests {
        let names: BTreeSet<_> =
            request.lines().skip(1).filter_map(|line| line.split_once(':')).map(|(name, _)| name).collect();
        assert!(
            names.is_subset(&BTreeSet::from(["accept", "host", "range", "user-agent"])),
            "unexpected headers: {names:?}"
        );
        assert!(request.contains("user-agent: model-downloader\r\n"));
    }
}

#[tokio::test]
async fn continues_after_the_connection_drops() {
    let Setup { manager, server, .. } = setup(vec![Answer::CutAfter(10_000), Answer::CutAfter(5_000)]).await;
    let path = manager.ensure_vad_model(None, None).await.unwrap();
    let file = &manager.bundle("silero-vad").unwrap().files[0];
    assert_eq!(fs::read(path).unwrap(), content_of(&file.path));
    let ranges: Vec<_> = server
        .requests()
        .iter()
        .map(|r| r.lines().find_map(|l| l.strip_prefix("range: ")).unwrap_or("none").to_string())
        .collect();
    assert_eq!(ranges, ["none", "bytes=10000-", "bytes=15000-"]);
}

/// Cancelling, or closing the app, keeps what was downloaded.
#[tokio::test]
async fn continues_after_a_restart() {
    let Setup { manager, server, .. } = setup(vec![Answer::HangAfter(20_000)]).await;
    let file = manager.bundle("silero-vad").unwrap().files[0].clone();
    let started = Instant::now();
    let cancelled = || download::saved_bytes(&manager.cache_dir, &file) == 20_000;
    let error = manager.ensure_vad_model(None, Some(&cancelled)).await.unwrap_err();
    assert_eq!(code(&error), "cancelled");
    assert!(started.elapsed() < Duration::from_secs(5), "cancelling waited for the server");
    assert_eq!(download::saved_bytes(&manager.cache_dir, &file), 20_000);
    assert!(manager.installed(manager.bundle("silero-vad").unwrap()).is_none());

    let first = Arc::new(Mutex::new(None));
    let log = first.clone();
    let progress = move |percent: i32, _: ProgressType, _: &str| {
        log.lock().unwrap().get_or_insert(percent);
    };
    let after_restart = manager.clone();
    let path = after_restart.ensure_vad_model(Some(&progress), None).await.unwrap();
    assert_eq!(fs::read(path).unwrap(), content_of(&file.path));
    assert!(server.requests()[1].contains("range: bytes=20000-"));
    // The bar starts where it stopped.
    assert_eq!(*first.lock().unwrap(), Some((20_000 * 100 / file.size) as i32));
}

#[tokio::test]
async fn starts_over_when_the_server_ignores_ranges() {
    let Setup { manager, .. } = setup(vec![Answer::CutAfter(10_000), Answer::IgnoreRange]).await;
    let path = manager.ensure_vad_model(None, None).await.unwrap();
    assert_eq!(fs::read(path).unwrap(), content_of("ggml-silero-v5.1.2.bin"));
}

#[tokio::test]
async fn a_wrong_hash_is_an_error_and_leaves_nothing() {
    let mut other = content_of("ggml-silero-v5.1.2.bin");
    other[100] ^= 1;
    let Setup { manager, server, .. } = setup(vec![Answer::Other(other)]).await;
    let error = manager.ensure_vad_model(None, None).await.unwrap_err();
    assert_eq!(code(&error), "bad_hash");
    assert!(error.to_string().contains("SHA-256"), "{error}");
    assert_eq!(server.requests().len(), 1, "the same file would fail again");
    let left = files_below(&manager.cache_dir);
    assert!(left.iter().all(|name| name.ends_with(".lock")), "{left:?}");
    assert!(manager.list_cached_models().unwrap().is_empty());
}

/// A login page of a hotel network must not end up as a model.
#[tokio::test]
async fn an_answer_of_another_length_is_refused_before_saving_it() {
    let Setup { manager, .. } = setup(vec![Answer::Other(b"<html>Sign in</html>".to_vec())]).await;
    let error = manager.ensure_vad_model(None, None).await.unwrap_err();
    assert_eq!(code(&error), "bad_hash");
    assert!(error.to_string().contains("20 bytes"), "{error}");
    assert_eq!(download::saved_bytes(&manager.cache_dir, &manager.bundle("silero-vad").unwrap().files[0]), 0);
}

#[tokio::test]
async fn a_damaged_part_is_downloaded_again() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    let file = manager.bundle("silero-vad").unwrap().files[0].clone();
    let partials = download::partials_dir(&manager.cache_dir);
    fs::create_dir_all(&partials).unwrap();
    fs::write(partials.join(format!("{}.part", file.sha256)), vec![0; 9_000]).unwrap();
    let path = manager.ensure_vad_model(None, None).await.unwrap();
    assert_eq!(fs::read(path).unwrap(), content_of(&file.path));
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn server_errors_are_told_apart() {
    let Setup { manager, server, .. } = setup(vec![Answer::Status(404)]).await;
    let error = manager.ensure_vad_model(None, None).await.unwrap_err();
    assert_eq!((code(&error), server.requests().len()), ("http_error", 1));
    assert!(error.to_string().contains("404"), "{error}");

    // Overloaded servers recover.
    let Setup { manager, server, .. } = setup(vec![Answer::Status(503), Answer::Status(429)]).await;
    manager.ensure_vad_model(None, None).await.unwrap();
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test]
async fn being_offline_is_reported_soon() {
    let Setup { mut manager, .. } = setup(vec![]).await;
    // A port that was free a moment ago and has no listener.
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
    manager.endpoint = format!("http://{free}");
    // Windows takes two seconds to say that nobody listens there.
    manager.timing.stall = Duration::from_secs(20);
    let started = Instant::now();
    let error = manager.ensure_model(entry("base"), None, None).await.unwrap_err();
    assert_eq!(code(&error), "no_network");
    assert!(error.to_string().contains("127.0.0.1"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn a_dead_connection_is_given_up() {
    let answers = vec![Answer::HangAfter(1_000); 7];
    let Setup { manager, .. } = setup(answers).await;
    let file = manager.bundle("silero-vad").unwrap().files[0].clone();
    // Progress resets the count, so hang without sending anything.
    let answers = vec![Answer::HangAfter(0); 7];
    let quiet = setup(answers).await;
    let error = quiet.manager.ensure_vad_model(None, None).await.unwrap_err();
    assert_eq!(code(&error), "download_stalled");
    // And one that delivers a little every time does finish.
    let path = manager.ensure_vad_model(None, None).await.unwrap();
    assert_eq!(fs::read(path).unwrap(), content_of(&file.path));
}

#[tokio::test]
async fn two_windows_download_a_file_once() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    let other = manager.clone();
    let (a, b) = tokio::join!(manager.ensure_vad_model(None, None), other.ensure_vad_model(None, None));
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn a_full_disk_has_its_own_error() {
    let dir = tempfile::tempdir().unwrap();
    let error = download::check_space(dir.path(), u64::MAX).unwrap_err();
    assert_eq!(error.code(), "disk_full");
    assert!(error.to_string().contains("MB free"), "{error}");
    download::check_space(dir.path(), 1).unwrap();
    // The disk can also fill up during the download.
    let full = ModelError::io("write", dir.path(), &io::ErrorKind::StorageFull.into());
    assert_eq!(full.code(), "disk_full");
    assert_eq!(ModelError::io("write", dir.path(), &io::ErrorKind::PermissionDenied.into()).code(), "io_error");
}

#[test]
fn abandoned_parts_are_removed_after_a_month() {
    let dir = tempfile::tempdir().unwrap();
    let partials = download::partials_dir(dir.path());
    fs::create_dir_all(&partials).unwrap();
    for (name, days) in [("old.part", 31), ("recent.part", 29)] {
        let file = fs::File::create(partials.join(name)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(days * 24 * 3600)).unwrap();
    }
    download::remove_abandoned_parts(dir.path());
    assert_eq!(files_below(&partials), ["recent.part"]);
}

/// Stops halfway and continues, against the real servers and the real pin.
/// Run with `cargo test -p transcription-engine --lib -- --ignored hugging_face`.
#[tokio::test]
#[ignore = "needs the network"]
async fn downloads_from_hugging_face() {
    let dir = tempfile::tempdir().unwrap();
    let manager = ModelManager::new(dir.path().to_path_buf()).with_downloads(true);
    let file = manager.bundle("silero-vad").unwrap().files[0].clone();
    let some = || (1..file.size).contains(&download::saved_bytes(dir.path(), &file));
    assert_eq!(code(&manager.ensure_vad_model(None, Some(&some)).await.unwrap_err()), "cancelled");
    let saved = download::saved_bytes(dir.path(), &file);
    assert!(saved > 0 && saved < file.size, "{saved}");
    let path = manager.ensure_vad_model(None, None).await.unwrap();
    assert_eq!(sha(&fs::read(path).unwrap()), file.sha256);
}

/// Lists a folder with real models: `AUTOSUBS_MODELS=<folder> cargo test … -- --ignored real_cache`.
#[test]
#[ignore = "needs AUTOSUBS_MODELS"]
fn lists_a_real_cache() {
    let root = PathBuf::from(std::env::var("AUTOSUBS_MODELS").expect("AUTOSUBS_MODELS"));
    let manager = ModelManager::new(root);
    for run in ["first", "second"] {
        let started = Instant::now();
        let models = manager.list_cached_models().unwrap();
        println!("{run}: {models:?} in {:?}", started.elapsed());
        assert!(!models.is_empty());
    }
}

// ---- Permission ----

#[tokio::test]
async fn nothing_is_downloaded_without_permission() {
    let Setup { mut manager, server, .. } = setup(vec![]).await;
    manager.allow_download = false;
    let error = manager.ensure_auto_model(None, None).await.unwrap_err();
    let Some(ModelError::ModelsMissing { models }) = error.downcast_ref::<ModelError>() else {
        panic!("{error:?}")
    };
    let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["parakeet", "base", "silero-vad"]);
    assert_eq!(code(&error), "models_missing");
    assert!(error.downcast_ref::<ModelError>().unwrap().ipc_message().starts_with("models_missing: "));

    for id in
        ["parakeet", "base", "silero-vad", "speaker-diarize", "speaker-diarize-sortformer", "mms-forced-aligner"]
    {
        assert_eq!(code(&manager.ensure_by_id(id, None, None).await.unwrap_err()), "models_missing");
    }
    assert!(server.requests().is_empty());
    assert!(!ModelManager::new(manager.cache_dir.clone()).allow_download, "the default must be safe");
}

#[tokio::test]
async fn unknown_models_are_an_error() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    assert_eq!(code(&manager.ensure_by_id("nope", None, None).await.unwrap_err()), "unknown_model");
    assert_eq!(code(&manager.ensure_whisper_model("nope", None, None).await.unwrap_err()), "unknown_model");
    assert_eq!(manager.delete_model("nope").unwrap_err().code(), "unknown_model");
    assert!(!manager.delete_cached_model("nope"));
    assert!(server.requests().is_empty());
}

// ---- The automatic model ----

#[tokio::test]
async fn auto_downloads_its_parts_and_nothing_twice() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    install(&manager, "base");
    let paths = manager.ensure_auto_model(None, None).await.unwrap();
    assert!(paths.parakeet_dir.join("encoder-model.int8.onnx").is_file());
    assert!(paths.whisper_model.ends_with("ggml-base.bin") && paths.whisper_model.is_file());
    assert!(paths.vad_model.is_file());
    assert!(server.requests().iter().all(|r| !r.contains("ggml-base.bin")));
    assert_eq!(manager.list_cached_models().unwrap(), ["auto", "base", "parakeet"]);
    // The generic entry point gives the part an engine of type "parakeet" loads.
    assert_eq!(manager.ensure_model(entry("auto"), None, None).await.unwrap(), paths.parakeet_dir);
}

#[tokio::test]
async fn auto_is_installed_only_with_all_of_its_parts() {
    let Setup { manager, .. } = setup(vec![]).await;
    for (id, listed) in [
        ("parakeet", vec!["parakeet"]),
        ("base", vec!["base", "parakeet"]),
        ("silero-vad", vec!["auto", "base", "parakeet"]),
    ] {
        install(&manager, id);
        assert_eq!(manager.list_cached_models().unwrap(), listed);
    }
}

#[tokio::test]
async fn deleting_auto_removes_only_what_was_downloaded_for_it() {
    // Both parts came with it.
    let Setup { manager, .. } = setup(vec![]).await;
    manager.ensure_auto_model(None, None).await.unwrap();
    let report = manager.delete_model("auto").unwrap();
    assert_eq!(report.deleted, ["parakeet", "base"]);
    assert!(report.kept.is_empty() && manager.list_cached_models().unwrap().is_empty());
    assert!(manager.installed(manager.bundle("silero-vad").unwrap()).is_some(), "shared by every model");

    // The user had one of them before.
    let Setup { manager, .. } = setup(vec![]).await;
    manager.ensure_model(entry("base"), None, None).await.unwrap();
    manager.ensure_auto_model(None, None).await.unwrap();
    let report = manager.delete_model("auto").unwrap();
    assert_eq!((report.deleted, report.kept), (vec!["parakeet".into()], vec!["base".into()]));
    assert_eq!(manager.list_cached_models().unwrap(), ["base"]);

    // The user asked for one of them, or used it on its own, later.
    let Setup { manager, .. } = setup(vec![]).await;
    manager.ensure_auto_model(None, None).await.unwrap();
    let no_downloads = manager.clone().with_downloads(false);
    no_downloads.ensure_model(entry("parakeet"), None, None).await.unwrap();
    assert_eq!(manager.delete_model("auto").unwrap().kept, ["parakeet"]);

    // Models of an earlier version count as the user's own.
    let Setup { manager, .. } = setup(vec![]).await;
    for id in ["parakeet", "base", "silero-vad"] {
        install(&manager, id);
    }
    assert!(!manager.delete_cached_model("auto"));
    assert_eq!(manager.list_cached_models().unwrap(), ["auto", "base", "parakeet"]);
}

#[tokio::test]
async fn a_part_can_be_deleted_on_its_own() {
    let Setup { manager, .. } = setup(vec![]).await;
    manager.ensure_auto_model(None, None).await.unwrap();
    assert!(manager.delete_cached_model("base"));
    assert_eq!(manager.list_cached_models().unwrap(), ["parakeet"]);
    let options = TranscribeOptions { model: "auto".into(), ..Default::default() };
    let missing = manager.missing_models(&options, &EngineConfig::default()).unwrap();
    assert_eq!(missing.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["base"]);
}

#[tokio::test]
async fn a_cancelled_auto_download_can_still_be_deleted() {
    let Setup { manager, .. } = setup(vec![]).await;
    let bundle = manager.bundle("parakeet").unwrap().clone();
    let stop = manager.folder(&bundle).join(&bundle.files[4].dest);
    let cancelled = || stop.exists();
    assert_eq!(code(&manager.ensure_auto_model(None, Some(&cancelled)).await.unwrap_err()), "cancelled");
    assert_eq!(manager.list_cached_models().unwrap(), ["parakeet"]);
    assert_eq!(manager.delete_model("auto").unwrap().deleted, ["parakeet"]);
}

// ---- What a run needs ----

#[test]
fn missing_models_of_a_run() {
    let dir = tempfile::tempdir().unwrap();
    let manager = ModelManager::new(dir.path().to_path_buf());
    let config = EngineConfig::default();
    let missing = |options: &TranscribeOptions, config: &EngineConfig| {
        let models = manager.missing_models(options, config).unwrap();
        models.into_iter().map(|m| (m.id, m.size_bytes)).collect::<Vec<_>>()
    };
    let auto = TranscribeOptions { model: "auto".into(), enable_vad: Some(false), ..Default::default() };
    // It needs voice detection whatever the option says.
    assert_eq!(
        missing(&auto, &config),
        [
            ("parakeet".to_string(), 660_163_211),
            ("base".to_string(), 147_951_465),
            ("silero-vad".to_string(), 885_098)
        ]
    );
    let everything = TranscribeOptions {
        model: "parakeet".into(),
        enable_diarize: Some(true),
        enable_forced_alignment: Some(true),
        ..Default::default()
    };
    let ids = |models: Vec<(String, u64)>| models.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    assert_eq!(
        ids(missing(&everything, &config)),
        ["parakeet", "silero-vad", "speaker-diarize-sortformer", "mms-forced-aligner"]
    );
    let crowd = TranscribeOptions { max_speakers: Some(20), ..everything.clone() };
    assert!(ids(missing(&crowd, &config)).contains(&"speaker-diarize".to_string()));

    // An imported Whisper file needs no download, whatever it's called.
    let own = EngineConfig { asr_model_path: Some("/models/mine.bin".into()), ..Default::default() };
    let imported = TranscribeOptions { model: "imported:1".into(), ..Default::default() };
    assert_eq!(ids(missing(&imported, &own)), ["silero-vad"]);
    assert_eq!(manager.missing_models(&imported, &config).unwrap_err().code(), "unknown_model");
}

#[test]
fn missing_models_say_where_they_come_from_and_under_which_licence() {
    let dir = tempfile::tempdir().unwrap();
    let options = TranscribeOptions { model: "parakeet".into(), ..Default::default() };
    let missing =
        ModelManager::new(dir.path().to_path_buf()).missing_models(&options, &EngineConfig::default()).unwrap();
    let json = serde_json::to_value(&missing[0]).unwrap();
    assert_eq!(json["id"], "parakeet");
    assert_eq!(json["sizeBytes"], 660_163_211);
    assert_eq!(json["license"], "CC-BY-4.0");
    assert_eq!(json["commercialUse"], true);
    assert_eq!(
        json["source"],
        "https://huggingface.co/istupakov/parakeet-tdt-0.6b-v3-onnx/tree/2b137ccbd5ba5421c1e1391a227af0ab94a9beb5"
    );
}

// ---- Models of earlier versions ----

/// Computed with the code of 3.11.0.
const PINNED_FOLDERS_OF_3_11: [&str; 5] = [
    "parakeet/orukeet-9092087f01e47404cb22920cada92ac263a75d78e3173b48f1b356338a51d850",
    "gigaam/gigaam-v4-ctc-671162a4ca43f5aa0a1cfa9f89a0e13bc9030a26ff247dd6ac216f1158ae917f",
    "cohere/cohere-2-nano-2d8cbb54b55f42dca7533ec96e64cac470408c3ac6f5b12a197e75ac665547a2",
    "cohere/cohere-2-2024bc53ca4a54e0b3f42f0a52809981090868ac42c0b0b9ebc62589b1447696",
    "diarize/speaker-diarize-sortformer-df34b3a60b1edde45647bdb4068d8f684d3fb3db4424924beeb800b7bd0cf338",
];

/// Pinned models of 3.11 are at these paths; another name would download them again.
#[test]
fn pinned_models_keep_their_folder() {
    let root = Path::new("");
    let folder = |id: &str| {
        let bundle = CATALOG.iter().find(|b| b.id == id).unwrap();
        bundle.folder(root).to_string_lossy().replace('\\', "/")
    };
    for expected in PINNED_FOLDERS_OF_3_11 {
        let id = match expected.split('/').next().unwrap() {
            "parakeet" => "orukeet",
            "gigaam" => "gigaam-v4-ctc",
            "diarize" => "speaker-diarize-sortformer",
            _ if expected.contains("nano") => "cohere-2-nano",
            _ => "cohere-2",
        };
        assert_eq!(folder(id), expected);
    }
    assert_eq!(folder("silero-vad"), "vad");
}

#[tokio::test]
async fn models_of_earlier_versions_are_used_where_they_are() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    let snapshot = install_in_hub(&manager, "parakeet");
    let whisper = install_in_hub(&manager, "tiny.en");
    let aligner = install_in_hub(&manager, "mms-forced-aligner");
    let moonshine = manager.cache_dir.join("moonshine/tiny-ar");
    write_files(&manager, "moonshine-tiny-ar", &moonshine, |file| file.dest.clone());

    assert_eq!(manager.ensure_model(entry("parakeet"), None, None).await.unwrap(), snapshot);
    assert_eq!(
        manager.ensure_model(entry("tiny.en"), None, None).await.unwrap(),
        whisper.join("ggml-tiny.en.bin")
    );
    assert_eq!(manager.ensure_model(entry("moonshine-tiny-ar"), None, None).await.unwrap(), moonshine);
    assert_eq!(manager.ensure_aligner_model(None, None).await.unwrap(), aligner);
    assert!(aligner.join("onnx/model_int8.onnx").exists());
    assert_eq!(
        manager.list_cached_models().unwrap(),
        ["mms-forced-aligner", "moonshine-tiny-ar", "parakeet", "tiny.en"]
    );
    assert!(server.requests().is_empty());
}

/// Earlier versions didn't always need the same files.
#[tokio::test]
async fn only_the_files_an_earlier_version_lacks_are_downloaded() {
    let Setup { manager, server, .. } = setup(vec![]).await;
    let snapshot = install_in_hub(&manager, "parakeet");
    fs::remove_file(snapshot.join("config.json")).unwrap();
    let options = TranscribeOptions { model: "parakeet".into(), enable_vad: Some(false), ..Default::default() };
    let missing = manager.missing_models(&options, &EngineConfig::default()).unwrap();
    assert_eq!(missing[0].size_bytes, content_of("config.json").len() as u64);

    let folder = manager.ensure_model(entry("parakeet"), None, None).await.unwrap();
    assert_eq!(folder, manager.folder(manager.bundle("parakeet").unwrap()));
    assert_eq!(server.requests().len(), 1);
    assert!(snapshot.join("vocab.txt").exists(), "another version may be using it");
}

#[tokio::test]
async fn a_damaged_model_is_not_installed() {
    let Setup { manager, .. } = setup(vec![]).await;
    install(&manager, "parakeet");
    let encoder = manager.folder(manager.bundle("parakeet").unwrap()).join("encoder-model.int8.onnx");
    let mut content = fs::read(&encoder).unwrap();
    content[5] ^= 1;
    fs::write(&encoder, content).unwrap();
    assert!(manager.list_cached_models().unwrap().is_empty());
    manager.ensure_model(entry("parakeet"), None, None).await.unwrap();
    assert_eq!(fs::read(&encoder).unwrap(), content_of("encoder-model.int8.onnx"));
}

// ---- Deleting ----

#[tokio::test]
async fn deleting_a_model_removes_every_copy() {
    let Setup { manager, .. } = setup(vec![]).await;
    install_in_hub(&manager, "parakeet");
    install(&manager, "parakeet");
    install(&manager, "orukeet");
    let parakeet = manager.cache_dir.join("parakeet");
    let older_pin = parakeet.join(format!("parakeet-{}", "0".repeat(64)));
    let unrelated = parakeet.join("parakeet-v2");
    for dir in [&older_pin, &unrelated] {
        fs::create_dir_all(dir).unwrap();
    }
    assert!(manager.delete_cached_model("parakeet"));
    assert!(!older_pin.exists() && unrelated.exists());
    assert!(!manager.hub_repo("istupakov/parakeet-tdt-0.6b-v3-onnx").exists());
    assert_eq!(manager.list_cached_models().unwrap(), ["orukeet"]);
    assert!(!manager.delete_cached_model("parakeet"), "nothing left to delete");
}

/// The sizes share one repo. Earlier versions removed only the link.
#[tokio::test]
async fn deleting_a_whisper_size_frees_its_space_and_keeps_the_others() {
    let Setup { manager, .. } = setup(vec![]).await;
    let snapshot = install_in_hub(&manager, "base");
    install_in_hub(&manager, "small");
    let encoder = snapshot.join("ggml-base-encoder.mlmodelc");
    fs::create_dir_all(encoder.join("weights")).unwrap();
    fs::write(encoder.join("weights/weight.bin"), "x").unwrap();

    manager.delete_whisper_model("base").unwrap();
    assert!(!encoder.exists());
    assert_eq!(manager.list_cached_models().unwrap(), ["small"]);
    let repo = manager.hub_repo("ggerganov/whisper.cpp");
    assert_eq!(linked_files(&repo).len(), 1, "the blob of base is still there");

    manager.delete_whisper_model("small").unwrap();
    assert!(!repo.exists());
    assert!(manager.delete_whisper_model("small").is_err());
}

#[tokio::test]
async fn deleting_a_model_also_removes_its_unfinished_download() {
    let Setup { manager, .. } = setup(vec![Answer::HangAfter(20_000)]).await;
    let file = manager.bundle("base").unwrap().files[0].clone();
    let cancelled = || download::saved_bytes(&manager.cache_dir, &file) > 0;
    assert_eq!(code(&manager.ensure_model(entry("base"), None, Some(&cancelled)).await.unwrap_err()), "cancelled");
    manager.delete_model("base").unwrap();
    assert_eq!(download::saved_bytes(&manager.cache_dir, &file), 0);
}

// ---- Core ML ----

fn encoder_zip() -> Vec<u8> {
    use std::io::Write;
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("ggml-tiny-encoder.mlmodelc/weights/weight.bin", options).unwrap();
    zip.write_all(b"weights").unwrap();
    zip.finish().unwrap().into_inner()
}

/// Adds the encoder to `tiny`, as in a macOS build with Core ML.
fn with_encoder(setup: &mut Setup, archive: &[u8]) {
    let name = "ggml-tiny-encoder.mlmodelc.zip".to_string();
    let tiny = setup.manager.bundle("tiny").unwrap().clone();
    let zip = PinnedFile {
        path: name.clone(),
        dest: name.clone(),
        size: archive.len() as u64,
        sha256: sha(archive),
        ..tiny.files[0].clone()
    };
    let catalog = setup
        .manager
        .catalog
        .iter()
        .map(|b| if b.id == "tiny" { Bundle { coreml: Some(zip.clone()), ..b.clone() } } else { b.clone() });
    setup.manager.catalog = catalog.collect();
    setup.server.state.lock().unwrap().files.insert(name, archive.to_vec());
}

#[tokio::test]
async fn whisper_brings_its_coreml_encoder() {
    let mut setup = setup(vec![]).await;
    let archive = encoder_zip();
    with_encoder(&mut setup, &archive);
    let manager = &setup.manager;
    let options = TranscribeOptions { model: "tiny".into(), enable_vad: Some(false), ..Default::default() };
    let missing = manager.missing_models(&options, &EngineConfig::default()).unwrap();
    let model_bytes = manager.bundle("tiny").unwrap().files[0].size;
    assert_eq!(missing[0].size_bytes, model_bytes + archive.len() as u64);

    let model = manager.ensure_model(entry("tiny"), None, None).await.unwrap();
    let encoder = model.parent().unwrap().join("ggml-tiny-encoder.mlmodelc/weights/weight.bin");
    assert_eq!(fs::read(encoder).unwrap(), b"weights");
    let left = files_below(&download::partials_dir(&manager.cache_dir));
    assert!(left.iter().all(|name| name.ends_with(".lock")), "{left:?}");
}

/// It's an extra: Whisper runs without it.
#[tokio::test]
async fn whisper_installs_without_the_encoder_when_it_fails() {
    let mut setup = setup(vec![]).await;
    with_encoder(&mut setup, b"not a zip");
    let model = setup.manager.ensure_model(entry("tiny"), None, None).await.unwrap();
    assert!(model.is_file());
    assert_eq!(setup.manager.list_cached_models().unwrap(), ["tiny"]);
}

// ---- Importing ----

/// A folder on a USB stick, say.
fn stick() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn import(manager: &ModelManager, folder: &Path) -> ImportReport {
    manager.clone().with_downloads(false).import_folder(folder, None, None).unwrap()
}

#[tokio::test]
async fn imports_the_layouts_people_have() {
    // A repo downloaded as it is, next to files nobody needs.
    let Setup { manager, server, .. } = setup(vec![]).await;
    let repo = stick();
    write_files(&manager, "moonshine-base", &repo.path().join("moonshine"), |file| file.path.clone());
    fs::write(repo.path().join("moonshine/README.md"), "# Moonshine").unwrap();
    let report = import(&manager, repo.path());
    assert_eq!((report.imported, report.skipped), (vec!["moonshine-base".to_string()], vec![]));

    // The Hugging Face cache and this app's own folder, copied from another computer.
    let elsewhere = setup(vec![]).await.manager;
    let cache = stick();
    let other_computer = ModelManager { cache_dir: cache.path().join("models"), ..elsewhere };
    install_in_hub(&other_computer, "parakeet");
    install_in_hub(&other_computer, "mms-forced-aligner");
    install(&other_computer, "speaker-diarize-sortformer");
    install(&other_computer, "silero-vad");
    let report = import(&manager, cache.path());
    assert_eq!(report.imported, ["parakeet", "silero-vad", "speaker-diarize-sortformer", "mms-forced-aligner"]);
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);

    // Loose files that a browser renamed.
    let downloads = stick();
    write_files(&manager, "base", downloads.path(), |_| "ggml-base (1).bin".into());
    let report = import(&manager, downloads.path());
    assert_eq!(report.imported, ["base", "auto"]);

    assert_eq!(
        manager.list_cached_models().unwrap(),
        ["auto", "base", "mms-forced-aligner", "moonshine-base", "parakeet", "speaker-diarize-sortformer"]
    );
    assert!(server.requests().is_empty());
    assert!(downloads.path().join("ggml-base (1).bin").exists(), "the source is left alone");
}

#[tokio::test]
async fn importing_makes_a_part_the_users_own() {
    let Setup { manager, .. } = setup(vec![]).await;
    manager.ensure_auto_model(None, None).await.unwrap();
    let folder = stick();
    write_files(&manager, "base", folder.path(), |file| file.dest.clone());
    let report = import(&manager, folder.path());
    assert_eq!((report.imported.len(), report.already_installed), (0, vec!["base".to_string()]));
    assert_eq!(manager.delete_model("auto").unwrap().kept, ["base"]);
}

#[tokio::test]
async fn import_explains_what_it_left_out() {
    let Setup { manager, .. } = setup(vec![]).await;
    let folder = stick();
    write_files(&manager, "parakeet", folder.path(), |file| file.dest.clone());
    fs::remove_file(folder.path().join("vocab.txt")).unwrap();
    let mut damaged = content_of("ggml-tiny.bin");
    damaged[7] ^= 1;
    for (name, content) in [
        ("ggml-tiny.bin", damaged.as_slice()),
        ("ggml-small.bin", b"cut off"),
        ("model.nemo", b"something else"),
        ("parakeet.tar.bz2", b"archive"),
        ("decoder-model.int8.onnx", b"version https://git-lfs.github.com/spec/v1\noid sha256:0\nsize 1\n"),
        ("notes.txt", b"not a model"),
    ] {
        fs::write(folder.path().join(name), content).unwrap();
    }
    let report = import(&manager, folder.path());
    assert!(report.imported.is_empty() && report.already_installed.is_empty());
    let reasons: Vec<_> = report.skipped.iter().map(|s| (s.file.as_str(), s.reason)).collect();
    use SkipReason::*;
    assert_eq!(
        reasons,
        [
            ("config.json", IncompleteModel),
            ("decoder-model.int8.onnx", GitLfsPointer),
            ("decoder_joint-model.int8.onnx", IncompleteModel),
            ("encoder-model.int8.onnx", IncompleteModel),
            ("ggml-small.bin", WrongSize),
            ("ggml-tiny.bin", WrongHash),
            ("model.nemo", NotSupported),
            ("nemo128.onnx", IncompleteModel),
            ("parakeet.tar.bz2", Archive),
        ]
    );
    assert_eq!(report.skipped[0].missing, ["vocab.txt"]);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["skipped"][0]["reason"], "incomplete_model");
    assert_eq!(
        json["skipped"][1],
        serde_json::json!({ "file": "decoder-model.int8.onnx", "reason": "git_lfs_pointer" })
    );
    assert!(manager.list_cached_models().unwrap().is_empty());
}

/// Two halves on two sticks make one model.
#[tokio::test]
async fn an_import_can_complete_an_unfinished_model() {
    let Setup { manager, .. } = setup(vec![]).await;
    install(&manager, "parakeet");
    let vocabulary = manager.folder(manager.bundle("parakeet").unwrap()).join("vocab.txt");
    fs::rename(&vocabulary, manager.cache_dir.join("vocab.txt")).unwrap();
    let folder = stick();
    fs::copy(manager.cache_dir.join("vocab.txt"), folder.path().join("vocab.txt")).unwrap();
    assert_eq!(import(&manager, folder.path()).imported, ["parakeet"]);
    assert!(vocabulary.exists());
}

#[tokio::test]
async fn import_can_be_cancelled_and_reports_progress() {
    let Setup { manager, .. } = setup(vec![]).await;
    let folder = stick();
    write_files(&manager, "base", folder.path(), |file| file.dest.clone());
    let stop = AtomicBool::new(false);
    let cancelled = || stop.load(Ordering::Relaxed);
    let halfway = |percent: i32| stop.store(percent > 50, Ordering::Relaxed);
    let error = manager.import_folder(folder.path(), Some(&halfway), Some(&cancelled)).unwrap_err();
    assert_eq!(error.code(), "cancelled");
    assert!(manager.list_cached_models().unwrap().is_empty());
    assert_eq!(files_below(&manager.cache_dir), Vec::<String>::new(), "a cancelled copy leaves nothing");

    let seen = Mutex::new(Vec::new());
    let progress = |percent: i32| seen.lock().unwrap().push(percent);
    manager.import_folder(folder.path(), Some(&progress), None).unwrap();
    let seen = seen.into_inner().unwrap();
    assert!(seen.is_sorted() && seen.last() == Some(&100), "{seen:?}");
}

#[test]
fn importing_from_nowhere_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let manager = ModelManager::new(dir.path().join("models"));
    for path in [dir.path().join("missing"), {
        let file = dir.path().join("file.txt");
        fs::write(&file, "x").unwrap();
        file
    }] {
        assert_eq!(manager.import_folder(&path, None, None).unwrap_err().code(), "not_a_folder");
    }
    // An empty folder is fine, there's just nothing in it.
    fs::create_dir(dir.path().join("empty")).unwrap();
    assert_eq!(manager.import_folder(&dir.path().join("empty"), None, None).unwrap(), ImportReport::default());
}

#[cfg(unix)]
#[tokio::test]
async fn links_that_go_in_circles_end() {
    let Setup { manager, .. } = setup(vec![]).await;
    let folder = stick();
    write_files(&manager, "base", &folder.path().join("a"), |file| file.dest.clone());
    std::os::unix::fs::symlink(folder.path(), folder.path().join("a/again")).unwrap();
    std::os::unix::fs::symlink("nowhere", folder.path().join("a/broken.onnx")).unwrap();
    assert_eq!(import(&manager, folder.path()).imported, ["base"]);
}
