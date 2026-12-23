use super::*;
use std::sync::mpsc;
use std::thread::JoinHandle;

// The same messages are read and written by tests/mock_resolve_test.lua.
const REQUEST_FIXTURE: &str = include_str!("../../../tests/fixtures/mailbox/request.json");
const RESPONSE_FIXTURE: &[u8] = include_bytes!("../../../tests/fixtures/mailbox/response.json");

fn split(message: &str) -> (Value, String) {
    let (head, body) = message.split_once('\n').unwrap();
    (serde_json::from_str(head).unwrap(), body.replace('\n', ""))
}

fn response(id: &str, ok: bool, body: &str) -> String {
    let head = json!({ "protocol": PROTOCOL, "id": id, "bytes": body.len(), "ok": ok });
    format!("{head}\n{body}\n")
}

fn ack(id: &str, seq: u64) -> String {
    format!("{}\n", json!({ "protocol": PROTOCOL, "id": id, "seq": seq }))
}

fn base64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// Plays the script: hands the next `turns` requests to `serve`.
fn script(
    dir: &Path,
    turns: usize,
    mut serve: impl FnMut(&Path, &str, Value) + Send + 'static,
) -> JoinHandle<()> {
    let dir = dir.to_owned();
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        for _ in 0..turns {
            let (head, body) = loop {
                assert!(Instant::now() < deadline, "no request came");
                if let Ok(text) = fs::read_to_string(dir.join(REQUEST_FILE)) {
                    fs::remove_file(dir.join(REQUEST_FILE)).unwrap();
                    break split(&text);
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(head["bytes"], body.len());
            serve(&dir, head["id"].as_str().unwrap(), serde_json::from_str(&body).unwrap());
        }
    })
}

/// A mailbox without a script behind it.
fn mailbox(dir: &Path) -> Mailbox<'_> {
    Mailbox { dir, prefs: None, script_is_open: || false }
}

async fn ask(dir: &Path, payload: Value, timeout: Duration) -> Result<Value, BridgeError> {
    exchange(&mailbox(dir), &payload, timeout, |_, _| {}).await
}

#[test]
fn a_request_is_what_the_script_expects() {
    let payload = json!({ "func": "Ping", "text": "Canción 日本 😀 \"x\" \\ --> ]] \n tab\t" });
    let body = ascii_json(&payload);
    assert!(body.is_ascii());
    let written = encode_request("1766430000000001", &body, 1766430000000, Duration::from_secs(60));

    let (head, body) = split(std::str::from_utf8(&written).unwrap());
    let (want_head, want_body) = split(REQUEST_FIXTURE);
    assert_eq!(head["bytes"], body.len());
    assert_eq!(head, want_head);
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap(),
        serde_json::from_str::<Value>(&want_body).unwrap()
    );
}

#[test]
fn a_long_request_has_short_lines_and_no_other_change() {
    let payload = json!({ "text": "日本語äöü😀\\\"]]".repeat(40_000) });
    let body = ascii_json(&payload);
    let text = String::from_utf8(encode_request("7", &body, 1, Duration::from_secs(1))).unwrap();
    assert!(text.lines().count() > 10);
    assert!(text.lines().all(|line| line.len() <= LINE_BYTES));
    assert!(text.ends_with('\n'));
    let (_, joined) = split(&text);
    assert_eq!(serde_json::from_str::<Value>(&joined).unwrap(), payload);
}

#[test]
fn an_answer_of_the_script_is_read_with_its_text() {
    let answer = parse_response(RESPONSE_FIXTURE, "1766430000000001").unwrap().unwrap();
    assert_eq!(answer, json!({ "message": "Canción 日本 😀", "n": 2, "list": [1, 2] }));
}

#[test]
fn an_unfinished_answer_is_not_an_answer() {
    let whole = response("7", true, &json!({ "text": "x".repeat(LINE_BYTES * 2) }).to_string());
    for cut in [0, 1, 20, 60, 100, whole.len() / 2, whole.len() - 2] {
        assert_eq!(parse_response(&whole.as_bytes()[..cut], "7"), None, "cut at {cut}");
    }
    assert!(parse_response(whole.as_bytes(), "7").unwrap().is_ok());
    assert_eq!(parse_response(whole.as_bytes(), "8"), None);
    // The line endings WriteLine makes on Windows don't count.
    let windows = whole.replace('\n', "\r\n");
    assert!(parse_response(windows.as_bytes(), "7").unwrap().is_ok());
}

#[test]
fn answers_that_are_errors() {
    let failed = response("7", false, r#"{"code":"handler_failed","message":"It failed","detail":"why"}"#);
    let error = parse_response(failed.as_bytes(), "7").unwrap().unwrap_err();
    assert_eq!(error, BridgeError::new("handler_failed", "It failed").with("why"));
    assert_eq!(error.to_string(), "It failed (why)");

    let other = "{\"protocol\":9,\"id\":\"7\"}\n{}\n";
    assert_eq!(parse_response(other.as_bytes(), "7").unwrap().unwrap_err().code, BAD_PROTOCOL);

    // Complete but broken: waiting for more would never end well.
    let broken = response("7", true, "{\"a\":");
    assert_eq!(parse_response(broken.as_bytes(), "7").unwrap().unwrap_err().code, BAD_PROTOCOL);

    // What a handler says about its own work is a result.
    let own = response("7", true, r#"{"error":true,"message":"No timeline","code":"no_timeline"}"#);
    assert_eq!(parse_response(own.as_bytes(), "7").unwrap().unwrap()["code"], "no_timeline");
}

#[test]
fn bytes_the_script_could_not_name_become_text() {
    // UTF-8 bytes come back as they were; code page bytes are decoded on Windows
    // and stay visible elsewhere.
    let text = response("7", true, r#"{"a":"caf\uE0C3\uE0A9","b":"\uE0C0\uE0D1","caf\uE0C3\uE0A9":1}"#);
    let answer = parse_response(text.as_bytes(), "7").unwrap().unwrap();
    assert_eq!(answer["a"], "café");
    assert_eq!(answer["café"], 1);
    assert!(answer["b"].is_string());
    assert_eq!(restore_json_string("café"), "café");
}

#[test]
fn pref_value_finds_last_assignment() {
    let text = "Ack = \"1\"\nPlaybackAck = \"9\"\nResponse = \"2:e30=\"\nAck = \"3\"";
    assert_eq!(pref_value(text, "Ack"), Some("3"));
    assert_eq!(pref_value(text, "Response"), Some("2:e30="));
    assert_eq!(pref_value(text, "Missing"), None);
}

#[tokio::test]
async fn a_request_gets_its_answer_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // Left by an earlier session.
    fs::write(dir.path().join(ACK_FILE), ack("1", 1)).unwrap();
    fs::write(dir.path().join(RESPONSE_FILE), response("1", true, "{}")).unwrap();
    let playing = script(dir.path(), 1, |dir, id, body| {
        fs::write(dir.join(ACK_FILE), ack(id, 1)).unwrap();
        fs::write(dir.join(RESPONSE_FILE), response(id, true, &json!({ "echo": body["x"] }).to_string())).unwrap();
    });
    let answer = ask(dir.path(), json!({ "func": "Echo", "x": 5 }), Duration::from_secs(5)).await;
    assert_eq!(answer.unwrap(), json!({ "echo": 5 }));
    playing.join().unwrap();
    assert!(!dir.path().join(REQUEST_FILE).exists());
}

/// The id of a request made too long ago to be under way by itself.
fn old_id() -> String {
    ((unix_millis() - BUSY_MAX_AGE_MS - 1000) * 1000).to_string()
}

/// The last sign of life of a script, `age` milliseconds ago.
fn leave_ack(dir: &Path, id: &str, age: u64) {
    let path = dir.join(ACK_FILE);
    fs::write(&path, ack(id, 1)).unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_millis(age)).unwrap();
}

#[tokio::test]
async fn what_nobody_took_is_not_carried_out_later() {
    let dir = tempfile::tempdir().unwrap();
    for (func, cancelled) in [("GetTimelineInfo", 0), ("AddSubtitles", 1)] {
        let error = ask(dir.path(), json!({ "func": func }), Duration::from_secs(30)).await.unwrap_err();
        assert_eq!(error.code, NOT_RUNNING);
        // Asked every few seconds while Resolve is closed, so it leaves no file.
        assert_eq!(files_named(dir.path(), CANCEL_PREFIX).len(), cancelled, "{func}");
    }
}

#[test]
fn a_script_that_works_for_minutes_is_busy() {
    let dir = tempfile::tempdir().unwrap();
    let mailbox = mailbox(dir.path());
    let is_busy = |age| {
        leave_ack(dir.path(), &old_id(), age);
        mailbox.is_busy(&mailbox.ack(false).unwrap(), "2")
    };
    assert!(is_busy(1500), "it has just said how far it is");
    assert!(!is_busy(BUSY_MAX_AGE_MS + 1000), "it said nothing for minutes");
    fs::write(dir.path().join(RESPONSE_FILE), response(&mailbox.ack(false).unwrap().id, true, "{}")).unwrap();
    leave_ack(dir.path(), &mailbox.ack(false).unwrap().id, 0);
    assert!(!mailbox.is_busy(&mailbox.ack(false).unwrap(), "2"), "it has answered");
}

#[tokio::test]
async fn nobody_there_is_noticed_soon() {
    let dir = tempfile::tempdir().unwrap();
    // A request that was never answered, too long ago to be under way.
    leave_ack(dir.path(), &old_id(), BUSY_MAX_AGE_MS + 1000);
    let started = Instant::now();
    let error = ask(dir.path(), json!({ "func": "Ping" }), Duration::from_secs(30)).await.unwrap_err();
    assert_eq!(error.code, NOT_RUNNING);
    // Parts of this text are what the frontend has always looked for.
    assert!(error.message.contains("DaVinci Resolve is not running"));
    assert!(started.elapsed() < Duration::from_secs(4));
    assert!(!dir.path().join(REQUEST_FILE).exists(), "a script started later must not run it");
}

#[tokio::test]
async fn a_script_that_resolve_keeps_waiting_is_not_gone() {
    let dir = tempfile::tempdir().unwrap();
    // It is there and takes nothing, as while a timeline plays.
    let held = Mailbox { script_is_open: || true, ..mailbox(dir.path()) };
    for (func, waited, cancelled) in [("GetTimelineInfo", ACK_TIMEOUT, 0), ("AddSubtitles", BUSY_HOLD, 1)] {
        let started = Instant::now();
        let error = exchange(&held, &json!({ "func": func }), Duration::from_secs(60), |_, _| {}).await.unwrap_err();
        assert_eq!(error.code, TIMED_OUT, "{func}");
        assert!(started.elapsed() >= waited && started.elapsed() < waited + Duration::from_secs(2), "{func}");
        assert_eq!(files_named(dir.path(), CANCEL_PREFIX).len(), cancelled, "{func}");
    }
}

#[tokio::test]
async fn resolve_closing_ends_the_wait() {
    static CHECKS: AtomicU64 = AtomicU64::new(0);
    let dir = tempfile::tempdir().unwrap();
    let playing = script(dir.path(), 1, |dir, id, _| {
        fs::write(dir.join(ACK_FILE), ack(id, 1)).unwrap();
    });
    // Open at the first look, gone at the second.
    let closing =
        Mailbox { script_is_open: || CHECKS.fetch_add(1, Ordering::Relaxed) == 0, ..mailbox(dir.path()) };
    let started = Instant::now();
    let error =
        exchange(&closing, &json!({ "func": "ExportAudio" }), Duration::from_secs(60), |_, _| {}).await.unwrap_err();
    assert_eq!(error.code, NOT_RUNNING);
    assert!(started.elapsed() < Duration::from_secs(10));
    playing.join().unwrap();
}

#[tokio::test]
async fn progress_is_reported_and_keeps_the_request_alive() {
    let dir = tempfile::tempdir().unwrap();
    // Works for longer than the timeout, but never silent for that long.
    let playing = script(dir.path(), 1, |dir, id, _| {
        fs::write(dir.join(ACK_FILE), ack(id, 1)).unwrap();
        for seq in 2..=5 {
            std::thread::sleep(Duration::from_millis(400));
            let ack = json!({ "protocol": PROTOCOL, "id": id, "seq": seq, "stage": "text", "done": seq * 10, "total": 50 });
            fs::write(dir.join(ACK_FILE), format!("{ack}\n")).unwrap();
        }
        std::thread::sleep(Duration::from_millis(400));
        fs::write(dir.join(RESPONSE_FILE), response(id, true, "{}")).unwrap();
    });
    let (tx, rx) = mpsc::channel();
    let mailbox = mailbox(dir.path());
    let answer = exchange(&mailbox, &json!({ "func": "AddSubtitles" }), Duration::from_secs(1), |request, progress| {
        tx.send((request.func.clone(), progress.stage, progress.done, progress.total)).unwrap();
    })
    .await;
    assert!(answer.is_ok(), "{answer:?}");
    playing.join().unwrap();
    let seen: Vec<_> = rx.try_iter().collect();
    let want: Vec<_> = (2..=5).map(|n| ("AddSubtitles".to_owned(), "text".to_owned(), n * 10, 50)).collect();
    assert_eq!(seen, want);
}

#[tokio::test]
async fn a_script_that_goes_silent_is_given_up_and_told_to_stop() {
    let dir = tempfile::tempdir().unwrap();
    let playing = script(dir.path(), 1, |dir, id, _| {
        fs::write(dir.join(ACK_FILE), ack(id, 1)).unwrap();
    });
    let error = ask(dir.path(), json!({ "func": "AddSubtitles" }), Duration::from_secs(1)).await.unwrap_err();
    assert_eq!(error.code, TIMED_OUT);
    playing.join().unwrap();
    assert_eq!(files_named(dir.path(), CANCEL_PREFIX).len(), 1);
}

#[tokio::test]
async fn a_busy_script_is_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    // Still at work on a request we gave up on.
    let earlier = next_request_id();
    fs::write(dir.path().join(ACK_FILE), ack(&earlier, 3)).unwrap();
    let at = dir.path().to_owned();
    let playing = std::thread::spawn(move || {
        std::thread::sleep(ACK_TIMEOUT + Duration::from_millis(1500));
        fs::write(at.join(RESPONSE_FILE), response(&earlier, true, "{}")).unwrap();
        script(&at, 1, |dir, id, _| {
            fs::write(dir.join(ACK_FILE), ack(id, 1)).unwrap();
            fs::write(dir.join(RESPONSE_FILE), response(id, true, "{\"at\":\"last\"}")).unwrap();
        })
        .join()
        .unwrap();
    });
    let busy = Mailbox { script_is_open: || true, ..mailbox(dir.path()) };
    let answer = exchange(&busy, &json!({ "func": "Ping" }), Duration::from_secs(20), |_, _| {}).await;
    assert_eq!(answer.unwrap()["at"], "last");
    playing.join().unwrap();
}

#[tokio::test]
async fn answers_through_the_preferences_file_count_too() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("Fusion.prefs");
    let at = prefs.clone();
    let playing = script(dir.path(), 1, move |_, id, _| {
        let text = |ack: &str, response: &str| {
            format!("SubtitulosDaVinciBridge = {{\n Ack = \"{}\",\n Response = \"{}\",\n}}", base64(ack), base64(response))
        };
        fs::write(&at, text(&ack(id, 1), "")).unwrap();
        std::thread::sleep(ACK_TIMEOUT + Duration::from_millis(500));
        fs::write(&at, text(&ack(id, 1), &response(id, true, "{\"via\":\"prefs\"}"))).unwrap();
    });
    let mailbox = Mailbox { prefs: Some(&prefs), ..mailbox(dir.path()) };
    let answer = exchange(&mailbox, &json!({ "func": "Ping" }), Duration::from_secs(10), |_, _| {}).await;
    assert_eq!(answer.unwrap()["via"], "prefs");
    playing.join().unwrap();
}

#[test]
fn old_leftovers_are_removed_and_fresh_ones_stay() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str, minutes: u64| {
        let path = dir.path().join(name);
        fs::write(&path, "\n").unwrap();
        let written = SystemTime::now() - Duration::from_secs(minutes * 60);
        fs::File::options().write(true).open(&path).unwrap().set_modified(written).unwrap();
        path
    };
    let (old, fresh) = (make("cancel-1", 30), make("cancel-2", 1));
    let presets = [make("SubtitulosDaVinci-Backup-123.xml", 30), make("Entrega de José.xml", 30)];
    let state = make("export-state.json", 9000);
    clean_mailbox(dir.path());
    assert!(!old.exists() && !presets.iter().any(|preset| preset.exists()));
    assert!(fresh.exists(), "the script may not have seen it yet");
    assert!(state.exists(), "an export the script still has to undo");
}

#[test]
fn only_our_own_audio_can_be_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let path = dir.path().join(name);
        fs::write(&path, "RIFF").unwrap();
        path
    };
    let ours = make("subtitulos-davinci-exported-audio-1.wav");
    let kept = make("subtitulos-davinci-exported-audio-2.wav");
    let theirs = make("interview.wav");
    let odd = make("subtitulos-davinci-exported-audio-notes.txt");

    let ask = |payload: Value| handle_here(&payload).unwrap();
    assert_eq!(ask(json!({ "func": "DeleteExportedAudio", "path": ours })).unwrap()["deleted"], true);
    assert_eq!(ask(json!({ "func": "DeleteExportedAudio", "path": ours })).unwrap()["deleted"], false);
    assert_eq!(ask(json!({ "func": "DeleteExportedAudio", "path": theirs })).unwrap_err().code, FAILED);
    assert_eq!(ask(json!({ "func": "DeleteExportedAudio", "path": odd })).unwrap_err().code, FAILED);

    let third = make("subtitulos-davinci-exported-audio-3.wav");
    let clean = |hours: u64| ask(json!({ "func": "CleanExportedAudio", "dir": dir.path(), "olderThanHours": hours, "keep": kept }));
    assert_eq!(clean(1).unwrap()["deleted"], 0, "too young");
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(clean(0).unwrap()["deleted"], 1);
    assert!(!third.exists());
    assert!(kept.exists() && theirs.exists() && odd.exists());
}

#[test]
fn only_the_named_request_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    cancel(dir.path(), "42").unwrap();
    assert!(dir.path().join("cancel-42").exists());
    // Nothing runs, so there is nothing to cancel.
    let answer = handle_here(&json!({ "func": "CancelRequest", "target": "AddSubtitles" })).unwrap();
    assert_eq!(answer.unwrap()["cancelled"], false);
}

#[test]
fn other_functions_go_to_the_script() {
    assert!(handle_here(&json!({ "func": "GetTimelineInfo" })).is_none());
    assert!(handle_here(&json!({})).is_none());
}

#[test]
fn answers_name_the_paths_the_app_knows() {
    let known = [("C:\\Users\\NICOL~1\\Audio".to_owned(), "C:\\Users\\Nicolás\\Audio".to_owned())];
    let mut answer = json!({
        "audioInfo": { "path": "C:\\Users\\NICOL~1\\Audio\\a.wav", "tracks": ["1"] },
        "list": ["C:\\Users\\NICOL~1\\Audio"],
        "message": "Exported to C:",
    });
    original_paths(&mut answer, &known);
    assert_eq!(answer["audioInfo"]["path"], "C:\\Users\\Nicolás\\Audio\\a.wav");
    assert_eq!(answer["list"][0], "C:\\Users\\Nicolás\\Audio");
    assert_eq!(answer["message"], "Exported to C:");
}

/// The real thing. Open DaVinci Resolve with a timeline, run the Subtítulos DaVinci script
/// and then `cargo test ... live_resolve -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "needs DaVinci Resolve with the Subtítulos DaVinci script running"]
async fn live_resolve() {
    assert!(crate::script_process::is_open());
    let version = resolve_server_version().await.unwrap();
    assert_eq!(version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    let started = Instant::now();
    let info = send_resolve_payload(json!({ "func": "GetTimelineInfo" }), Duration::from_secs(10)).await.unwrap();
    println!("{info:#} in {:?}", started.elapsed());
    assert!(info["frameRate"]["num"].as_u64().is_some());
    let error = send_resolve_payload(json!({ "func": "Nothing" }), Duration::from_secs(10)).await.unwrap_err();
    assert_eq!(error.code, "unknown_function");
}

#[test]
fn a_missing_transcript_is_reported_with_its_path() {
    let mut payload = json!({ "func": "AddSubtitles", "filePath": "/nowhere/transcript.json" });
    let error = attach_subtitle_data(&mut payload).unwrap_err();
    assert_eq!(error.code, FAILED);
    assert!(error.detail.unwrap().contains("/nowhere/transcript.json"));
}
