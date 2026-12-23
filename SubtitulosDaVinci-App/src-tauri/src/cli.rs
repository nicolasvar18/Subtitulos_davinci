//! Headless command-line interface.
//!
//! Subtítulos DaVinci is a Tauri desktop app, but when it is launched with a subcommand
//! (currently just `transcribe`) we run without showing the window, do the work,
//! print the result, and exit. This lets AI agents and terminal users drive the
//! transcription engine directly.
//!
//! The heavy lifting is reused verbatim from the GUI path:
//! [`crate::transcription_api::transcribe_audio`] already converts the audio,
//! transcribes, optionally diarizes, formats, and returns a `Transcript`. We only
//! turn CLI args into its `FrontendTranscribeOptions` and write the result.
//!
//! Nothing is downloaded unless `--download` is given.

use std::io::{IsTerminal, Write};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Listener, Runtime};
use tauri_plugin_cli::{CliExt, Matches};

#[allow(unused_imports)]
use std::process::Command;

use crate::transcript_types::Transcript;
use crate::transcription_api::{FrontendTranscribeOptions, to_engine_segment, transcribe_audio};
use transcription_engine::auto::LanguageMode;
use transcription_engine::export::{FileCue, to_srt, to_vtt};
use transcription_engine::manifest::{DEFAULT_MODEL_ID, MANIFEST};
use transcription_engine::{FormatStyle, FrameRate, ModelManager, TextDensity};

/// True when the app was launched with CLI arguments, meaning "run headless,
/// don't open a window". Checked against raw `argv` *before* the Tauri app is
/// built so we can skip window creation and GUI-only plugins (single-instance,
/// updater, Adobe bridge).
///
/// Any argument triggers headless mode; a lone macOS `-psn_…` argument (which
/// Finder passes on some launches) is ignored so a normal GUI launch isn't
/// hijacked into the CLI.
pub fn is_headless_invocation() -> bool {
    std::env::args().skip(1).any(|a| !a.starts_with("-psn_"))
}

/// On Windows release builds the process has no attached console (the binary is
/// built with `windows_subsystem = "windows"`), so stdout/stderr go nowhere when
/// launched from a shell. Re-attach to the parent console so CLI output is visible.
#[cfg(windows)]
pub fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
pub fn attach_console() {}

/// Entry point for the headless path, called from `setup()` once the app handle
/// is available. Reads the parsed CLI matches, runs the requested subcommand, and
/// exits the process with an appropriate status code. Never returns.
pub async fn run<R: Runtime>(app: AppHandle<R>) -> ! {
    let matches = match app.cli().matches() {
        Ok(m) => m,
        // A parse error (missing/unknown argument) — clap already produced a
        // formatted usage message. Print it plainly and exit 2 (the usual code
        // for CLI usage errors), not as a JSON runtime error.
        Err(e) => {
            eprintln!("{e}");
            flush_and_exit(2);
        }
    };

    // `--version`: the plugin signals it via the presence of a "version" arg but
    // does not provide the string, so print the app version ourselves.
    if matches.args.contains_key("version") {
        println!("subtitulos-davinci {}", app.package_info().version);
        flush_and_exit(0);
    }

    // `--help`: the plugin puts the rendered help text in the "help" arg's value.
    if let Some(text) = help_text(&matches) {
        println!("{text}");
        flush_and_exit(0);
    }

    // `--list-models`: print the known model identifiers (one per line) and exit.
    if arg_flag(&matches, "list-models") {
        for model in &MANIFEST.models {
            println!("{}", model.id);
        }
        flush_and_exit(0);
    }

    // `--install-resolve-scripts`: platform installers run this at install time
    // so the Resolve bridge scripts exist before the app first launches. The
    // app also refreshes them on every startup, which keeps them current
    // across updates.
    if arg_flag(&matches, "install-resolve-scripts") {
        // Also start Open from Resolve now (unless the user turned it off), so
        // clicking the script opens the app before it has ever been launched.
        crate::resolve_launcher::ensure_enabled();
        match crate::resolve_scripts::install_resolve_scripts_now(&app) {
            Ok(()) => flush_and_exit(0),
            Err(e) => fail(&e),
        }
    }

    // `--import-models <folder>`: for computers without an internet connection.
    if let Some(folder) = arg_str(&matches, "import-models") {
        let cache_dir = crate::models::models_dir(&app).unwrap_or_else(|e| fail(&e));
        match ModelManager::new(cache_dir).import_folder(std::path::Path::new(&folder), None, None) {
            Ok(report) => println!("{}", json!(report)),
            Err(e) => fail(&e.ipc_message()),
        }
        flush_and_exit(0);
    }

    run_transcribe(app, matches).await
}

async fn run_transcribe<R: Runtime>(app: AppHandle<R>, m: Matches) -> ! {
    // `input` is optional in the CLI schema so flags like `--list-models` can run
    // without a file; enforce it here as a usage error (exit 2) when transcribing.
    let input = match arg_str(&m, "input") {
        Some(p) => p,
        None => {
            eprintln!("subtitulos-davinci: missing required <input> file path");
            flush_and_exit(2);
        }
    };

    // The processor unless asked otherwise; --no-gpu wins.
    let enable_gpu = if arg_flag(&m, "no-gpu") {
        Some(false)
    } else if arg_flag(&m, "gpu") {
        Some(true)
    } else {
        None
    };

    let max_chars = arg_num(&m, "max-chars-per-line");
    let max_words = arg_num(&m, "max-words-per-line");

    // Validate --density up front: an unknown value is a usage error rather than
    // a silent fall back to the default density (which would produce wrapping the
    // user didn't ask for). The accepted values match `TextDensity`'s serde repr.
    let density = match arg_str(&m, "density") {
        Some(s) => match parse_density(&s) {
            Some(d) => Some(d),
            None => {
                eprintln!(
                    "subtitulos-davinci: unknown density '{s}' (expected less, standard, more, single, or custom)"
                );
                flush_and_exit(2);
            }
        },
        None => None,
    };

    let style = match arg_str(&m, "style").as_deref().map(parse_style) {
        Some(Some(style)) => Some(style),
        Some(None) => {
            eprintln!("subtitulos-davinci: unknown style (expected standard, youtube, vertical, broadcast, or film)");
            flush_and_exit(2);
        }
        // The same subtitles as the app makes, unless their size is asked for.
        None if density.is_some() || max_chars.is_some() || max_words.is_some() => None,
        None => Some(FormatStyle::Standard),
    };

    let frame_rate = match arg_str(&m, "frame-rate") {
        Some(rate) => match rate.trim().parse().ok().and_then(FrameRate::from_decimal) {
            Some(rate) => Some(rate),
            None => {
                eprintln!("subtitulos-davinci: unknown frame rate '{rate}' (expected one such as 23.976, 25 or 29.97)");
                flush_and_exit(2);
            }
        },
        None => None,
    };

    let diarize_backend = arg_str(&m, "diarize-model");
    if let Some(name) = diarize_backend.as_deref() {
        if transcription_engine::DiarizeBackend::from_name(name).is_none() {
            eprintln!("subtitulos-davinci: unknown diarize model '{name}' (expected sortformer or pyannote)");
            flush_and_exit(2);
        }
    }

    let translate = arg_flag(&m, "translate");
    let forced_alignment = arg_flag(&m, "forced-alignment");
    if translate && forced_alignment {
        eprintln!("subtitulos-davinci: --forced-alignment cannot be used with --translate");
        flush_and_exit(2);
    }
    if forced_alignment {
        eprintln!("subtitulos-davinci: the MMS forced-alignment model is CC BY-NC 4.0, for noncommercial use only");
    }
    let languages = |list: String| {
        list.split(',').map(|l| l.trim().to_ascii_lowercase()).filter(|l| !l.is_empty()).collect::<Vec<_>>()
    };

    let options = FrontendTranscribeOptions {
        audio_path: input,
        offset: None,
        model: arg_str(&m, "model").unwrap_or_else(|| DEFAULT_MODEL_ID.to_string()),
        lang: arg_str(&m, "lang"),
        language_mode: arg_flag(&m, "multi-language").then_some(LanguageMode::Multi),
        allowed_languages: arg_str(&m, "languages").map(languages).unwrap_or_default(),
        allow_download: arg_flag(&m, "download"),
        vad: None,
        translate: Some(translate),
        target_language: arg_str(&m, "target-language"),
        enable_dtw: arg_flag(&m, "no-dtw").then_some(false),
        enable_gpu,
        enable_diarize: Some(arg_flag(&m, "diarize")),
        enable_forced_alignment: Some(forced_alignment),
        enable_vad: arg_flag(&m, "no-vad").then_some(false),
        max_speakers: arg_num(&m, "max-speakers"),
        diarize_backend,
        density,
        max_lines: arg_num(&m, "max-lines"),
        custom_max_chars_per_line: max_chars,
        custom_max_words_per_line: max_words,
        timing: Default::default(),
        caption_style: style,
        frame_rate,
        text_case: arg_str(&m, "text-case"),
        remove_punctuation: Some(arg_flag(&m, "remove-punctuation")),
        censored_words: None,
        censor_style: None,
        custom_prompt: arg_str(&m, "prompt"),
        asr_model_path: None,
        vad_model_path: None,
        diarize_segment_path: None,
        diarize_embedding_path: None,
        diarize_sortformer_path: None,
        aligner_model_dir: None,
    };

    let output = arg_str(&m, "output");

    // Resolve the output format up front so a bad value fails before doing work.
    let format = match resolve_format(arg_str(&m, "format").as_deref(), output.as_deref()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("subtitulos-davinci: {e}");
            flush_and_exit(2);
        }
    };

    // Progress reporting on stderr. `transcribe_audio` already emits
    // `labeled-progress` events ({progress, type, label}); we render them as a live
    // bar on a TTY, or as one line per high-level stage when stderr is piped (so an
    // agent capturing stderr gets clean, non-spammy output). stdout stays JSON-only.
    let is_tty = std::io::stderr().is_terminal();
    eprintln!("subtitulos-davinci: starting (model={})", options.model);

    let events = app.clone();
    let last_stage: Arc<std::sync::Mutex<Option<String>>> = Arc::new(std::sync::Mutex::new(None));
    let last_stage_cb = last_stage.clone();
    let listener_id = events.listen("labeled-progress", move |event| {
        let Ok(ev) = serde_json::from_str::<ProgressEvent>(event.payload()) else {
            return;
        };
        let stage = ev.stage.as_deref().unwrap_or("");
        // Ignore the initial null-stage tick (before the engine sets a real stage).
        if stage.is_empty() {
            return;
        }
        if is_tty {
            let mut err = std::io::stderr();
            let _ = write!(err, "{}", render_bar(stage, ev.progress));
            let _ = err.flush();
        } else if let Ok(mut last) = last_stage_cb.lock() {
            if last.as_deref() != Some(stage) {
                eprintln!("subtitulos-davinci: {}...", stage_label(stage).to_lowercase());
                *last = Some(stage.to_string());
            }
        }
    });

    let result = transcribe_audio(app, options).await;

    events.unlisten(listener_id);
    if is_tty {
        // Terminate the in-place bar line so later output isn't overwritten.
        eprintln!();
    }

    match result {
        Ok(mut transcript) => {
            // Nobody is going to play it.
            if let Some(audio) = transcript.audio_path.take() {
                let _ = std::fs::remove_file(audio);
            }
            report(&transcript);
            let mut rendered = match format {
                OutputFormat::Json => serde_json::to_string_pretty(&transcript)
                    .unwrap_or_else(|e| fail(&format!("failed to serialize transcript: {e}"))),
                OutputFormat::Text => render_text(&transcript),
                OutputFormat::Srt => to_srt(&file_cues(&transcript)),
                OutputFormat::Vtt => to_vtt(&file_cues(&transcript)),
            };
            if !rendered.ends_with('\n') {
                rendered.push('\n');
            }
            match output {
                Some(path) => {
                    if let Err(e) = std::fs::write(&path, &rendered) {
                        fail(&format!("failed to write '{path}': {e}"));
                    }
                    eprintln!("subtitulos-davinci: wrote {} to {path}", format.name());
                }
                None => print!("{rendered}"),
            }
            flush_and_exit(0);
        }
        Err(e) => fail(&e),
    }
}

/// What a person should know about the result, next to the text itself.
fn report(t: &Transcript) {
    for found in &t.detected_languages {
        eprintln!(
            "subtitulos-davinci: language {} ({:.0}% sure, {:.0} s of speech)",
            found.language,
            found.confidence * 100.0,
            found.seconds
        );
    }
    for span in &t.review_spans {
        eprintln!("subtitulos-davinci: warning: speech without text from {} to {}", ts_clock(span.start), ts_clock(span.end));
    }
    let doubtful = t.segments.iter().filter(|s| s.asr.as_ref().is_some_and(|a| !a.review.is_empty())).count();
    if doubtful > 0 {
        eprintln!("subtitulos-davinci: {doubtful} of {} subtitles are worth reviewing", t.segments.len());
    }
    if t.warnings.iter().any(|w| w == "parakeet_unavailable") {
        eprintln!("subtitulos-davinci: warning: Parakeet could not be loaded, Whisper wrote everything");
    }
    if t.translation_error.is_some() {
        eprintln!("subtitulos-davinci: warning: this model can't make that translation, the text is in the language spoken");
    }
}

// --- output formats ---

#[derive(Clone, Copy)]
enum OutputFormat {
    /// Readable transcript: one line per segment, speaker-labelled, no word timings.
    Text,
    /// Full structured transcript including word-level timestamps.
    Json,
    Srt,
    Vtt,
}

impl OutputFormat {
    fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "text" | "txt" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            "srt" => Ok(Self::Srt),
            "vtt" | "webvtt" => Ok(Self::Vtt),
            other => Err(format!(
                "unknown format '{other}' (expected text, json, srt, or vtt)"
            )),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Text => "transcript",
            Self::Json => "JSON",
            Self::Srt => "SRT",
            Self::Vtt => "VTT",
        }
    }
}

/// Explicit `--format` wins; otherwise infer from the `-o` file extension; else text.
fn resolve_format(explicit: Option<&str>, output: Option<&str>) -> Result<OutputFormat, String> {
    if let Some(f) = explicit {
        return OutputFormat::parse(f);
    }
    if let Some(ext) = output
        .and_then(|p| std::path::Path::new(p).extension())
        .and_then(|e| e.to_str())
    {
        if let Ok(f) = OutputFormat::parse(ext) {
            return Ok(f);
        }
    }
    Ok(OutputFormat::Text)
}

fn hms(seconds: f64) -> (u64, u64, u64, u64) {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    (
        total_ms / 3_600_000,
        (total_ms / 60_000) % 60,
        (total_ms / 1000) % 60,
        total_ms % 1000,
    )
}

fn ts_clock(s: f64) -> String {
    let (h, m, s, _) = hms(s);
    format!("{h:02}:{m:02}:{s:02}")
}

/// `[HH:MM:SS] Speaker N: text` per *speaker turn* — the default, human-readable
/// transcript. The engine's segments are short subtitle cues (wrapped for on-screen
/// display), which read poorly as prose, so consecutive cues are merged into one
/// paragraph while the speaker stays the same. When there is no diarization (no
/// speaker labels), a silence gap longer than `GAP_BREAK_SECS` starts a new
/// paragraph instead, so the transcript still breaks at natural pauses.
fn render_text(t: &Transcript) -> String {
    const GAP_BREAK_SECS: f64 = 2.0;

    let mut out = String::new();
    let mut start = 0.0;
    let mut end = 0.0;
    let mut speaker: Option<String> = None;
    let mut text = String::new();
    let mut open = false;

    for seg in &t.segments {
        let line = seg.text.trim();
        if line.is_empty() {
            continue;
        }
        // Continue the current paragraph if the speaker matches and either we have
        // a speaker label (turns are the unit) or the gap since the last cue is small.
        let continues = open
            && speaker.as_deref() == seg.speaker_id.as_deref()
            && (seg.speaker_id.is_some() || seg.start - end <= GAP_BREAK_SECS);

        if continues {
            if !text.ends_with(' ') {
                text.push(' ');
            }
            text.push_str(line);
            end = seg.end.max(end);
        } else {
            if open {
                out.push_str(&text_line(start, &speaker, &text));
            }
            start = seg.start;
            end = seg.end;
            speaker = seg.speaker_id.clone();
            text = line.to_string();
            open = true;
        }
    }
    if open {
        out.push_str(&text_line(start, &speaker, &text));
    }
    out
}

fn text_line(start: f64, speaker: &Option<String>, text: &str) -> String {
    let prefix = speaker
        .as_deref()
        .map(|id| format!("Speaker {id}: "))
        .unwrap_or_default();
    format!("[{}] {prefix}{text}\n", ts_clock(start))
}

/// The cues of an SRT or VTT file, with "Speaker N: " when there are speakers.
fn file_cues(t: &Transcript) -> Vec<FileCue> {
    t.segments.iter().map(|seg| FileCue::with_speaker(&to_engine_segment(seg))).collect()
}

/// Print an error as a JSON object on stderr and exit non-zero. Never returns.
fn fail(message: &str) -> ! {
    eprintln!("{}", json!({ "error": message }));
    flush_and_exit(1);
}

fn flush_and_exit(code: i32) -> ! {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // Bypass Tauri's exit handling: it can override our exit code during its
    // shutdown cleanup, and there is no GUI/Resolve state to tear down here.
    std::process::exit(code);
}

// --- progress rendering ---

/// Subset of the `labeled-progress` event payload emitted by `transcribe_audio`.
/// The `label` field is intentionally ignored; the stage is derived from `type`.
#[derive(Deserialize)]
struct ProgressEvent {
    progress: i32,
    #[serde(rename = "type")]
    stage: Option<String>,
}

/// Map an engine `ProgressType` (Debug string) to a human stage name.
fn stage_label(stage: &str) -> &'static str {
    match stage {
        "Prepare" => "Preparing",
        "Analyze" => "Analysing",
        "Transcribe" => "Transcribing",
        "Refine" => "Refining",
        "Finish" => "Finishing",
        _ => "Processing",
    }
}

/// A carriage-return-prefixed progress bar line for in-place TTY updates, e.g.
/// `Transcribing       [████████░░░░░░░░] 50%`.
fn render_bar(stage: &str, percent: i32) -> String {
    const WIDTH: usize = 24;
    let pct = percent.clamp(0, 100) as usize;
    let filled = pct * WIDTH / 100;
    let bar = "█".repeat(filled) + &"░".repeat(WIDTH - filled);
    // Pad the label and trail a few spaces so the line stays aligned and fully
    // overwrites the previous (possibly longer) render.
    format!("\r{:<18} [{}] {:>3}%   ", stage_label(stage), bar, pct)
}

// --- arg accessors over tauri-plugin-cli's Matches ---

fn arg_str(m: &Matches, name: &str) -> Option<String> {
    m.args
        .get(name)
        .and_then(|a| a.value.as_str().map(|s| s.to_string()))
}

fn arg_flag(m: &Matches, name: &str) -> bool {
    m.args
        .get(name)
        .map(|a| a.value.as_bool().unwrap_or(false) || a.occurrences > 0)
        .unwrap_or(false)
}

fn arg_num<T: std::str::FromStr>(m: &Matches, name: &str) -> Option<T> {
    let text = arg_str(m, name)?;
    match text.trim().parse() {
        Ok(number) => Some(number),
        Err(_) => {
            eprintln!("subtitulos-davinci: --{name} takes a whole number, not '{text}'");
            flush_and_exit(2);
        }
    }
}

/// Parse a `--density` value into `TextDensity`, case-insensitively. Returns
/// `None` for unrecognized values so the caller can report a usage error.
fn parse_density(s: &str) -> Option<TextDensity> {
    let lower = s.trim().to_ascii_lowercase();
    serde_json::from_value(serde_json::Value::String(lower)).ok()
}

fn parse_style(s: &str) -> Option<FormatStyle> {
    serde_json::from_value(serde_json::Value::String(s.trim().to_ascii_lowercase())).ok()
}

/// If clap captured `--help`, return the rendered help text it wants printed.
fn help_text(m: &Matches) -> Option<String> {
    m.args
        .get("help")
        .and_then(|arg| arg.value.as_str().map(|s| s.to_string()))
}

// ---------------------------------------------------------------------------
// In-app "Install command-line tool" support (VS Code style).
//
// Puts an `autosubs` command on the user's PATH so the headless CLI can be run
// as a bare command from any terminal. Linux packages already install
// `/usr/bin/subtitulos-davinci`, so there it is reported as available and managed by the
// package manager (the in-app action is a no-op).
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct CliStatus {
    /// `autosubs` currently resolves on PATH (or the managed symlink exists).
    installed: bool,
    /// Whether the in-app Install/Remove action applies on this OS.
    manageable: bool,
    /// Where the command is (or would be) installed.
    location: Option<String>,
}

#[cfg(target_os = "macos")]
const MACOS_CLI_LINK: &str = "/usr/local/bin/subtitulos-davinci";

/// Report whether the `subtitulos-davinci` command is on the user's PATH and whether the
/// in-app button can manage it on this platform.
#[tauri::command]
pub fn cli_command_status() -> CliStatus {
    #[cfg(target_os = "macos")]
    {
        CliStatus {
            installed: std::fs::symlink_metadata(MACOS_CLI_LINK).is_ok(),
            // A link to an app that is still in its disk image breaks right away.
            manageable: crate::installation::is_permanent(),
            location: Some(MACOS_CLI_LINK.to_string()),
        }
    }
    #[cfg(target_os = "windows")]
    {
        let dir = exe_dir();
        let installed = dir
            .as_ref()
            .map(|d| windows_path_contains(d))
            .unwrap_or(false);
        CliStatus {
            installed,
            manageable: true,
            location: dir.map(|d| d.to_string_lossy().to_string()),
        }
    }
    #[cfg(target_os = "linux")]
    {
        // The package (deb, rpm) puts it in place and takes it away.
        let found = which::which("subtitulos-davinci").ok();
        CliStatus {
            installed: found.is_some(),
            manageable: false,
            location: found.map(|p| p.to_string_lossy().to_string()),
        }
    }
}

/// Add `autosubs` to the user's PATH. Returns the refreshed status.
#[tauri::command]
pub fn install_cli_command() -> Result<CliStatus, String> {
    #[cfg(target_os = "macos")]
    {
        if !crate::installation::is_permanent() {
            return Err("Move Subtítulos DaVinci to the Applications folder first.".to_string());
        }
        let exe = current_exe_string()?;
        if let Err(_) = macos_create_link_unprivileged(&exe, MACOS_CLI_LINK) {
            let script = format!(
                "mkdir -p {} && ln -sf {} {}",
                sh_quote("/usr/local/bin"),
                sh_quote(&exe),
                sh_quote(MACOS_CLI_LINK)
            );
            run_admin_macos(
                &script,
                "Subtítulos DaVinci needs your administrator password to install the `subtitulos-davinci` command.",
            )?;
        }
    }
    #[cfg(target_os = "windows")]
    {
        let dir = exe_dir().ok_or("could not determine the install directory")?;
        let dir = dir.to_string_lossy().to_string();
        if !windows_path_contains(std::path::Path::new(&dir)) {
            windows_set_user_path_append(&dir)?;
        }
    }
    #[cfg(target_os = "linux")]
    {
        return Err(
            "On Linux the `subtitulos-davinci` command is managed by your package manager.".to_string(),
        );
    }
    Ok(cli_command_status())
}

/// Remove the `subtitulos-davinci` command from the user's PATH. Returns refreshed status.
#[tauri::command]
pub fn uninstall_cli_command() -> Result<CliStatus, String> {
    #[cfg(target_os = "macos")]
    {
        if let Err(_) = macos_remove_link_unprivileged(MACOS_CLI_LINK) {
            let script = format!("rm -f {}", sh_quote(MACOS_CLI_LINK));
            run_admin_macos(
                &script,
                "Subtítulos DaVinci needs your administrator password to remove the `subtitulos-davinci` command.",
            )?;
        }
    }
    #[cfg(target_os = "windows")]
    {
        let dir = exe_dir().ok_or("could not determine the install directory")?;
        windows_remove_user_path(&dir.to_string_lossy())?;
    }
    #[cfg(target_os = "linux")]
    {
        return Err(
            "On Linux the `subtitulos-davinci` command is managed by your package manager.".to_string(),
        );
    }
    Ok(cli_command_status())
}

/// Removes the `subtitulos-davinci` command if it is the link that this app makes. Another
/// program may have the same name.
pub fn remove_own_command() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    if std::fs::read_link(MACOS_CLI_LINK).is_ok_and(|target| target.ends_with("Contents/MacOS/subtitulos-davinci")) {
        uninstall_cli_command()?;
    }
    Ok(())
}

/// Quote a string for safe use inside `/bin/sh` single-quoted arguments.
#[cfg(target_os = "macos")]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Try to create the `autosubs` symlink without elevation. Returns `Ok` on
/// success or if the link already points to `exe`. Any error causes a fallback
/// to the privileged AppleScript path.
#[cfg(target_os = "macos")]
fn macos_create_link_unprivileged(exe: &str, link: &str) -> Result<(), std::io::Error> {
    let link_path = std::path::Path::new(link);

    // Already installed and points to this executable.
    if let Ok(target) = std::fs::read_link(link_path) {
        if target.to_string_lossy() == exe {
            return Ok(());
        }
    }

    // Create a temporary symlink alongside the destination and atomically
    // rename it into place. This ensures the old link is never removed
    // before the new link is created, even if the operation is interrupted.
    let temp_name = format!(".sdv.{}.tmp", std::process::id());
    let temp_link = link_path.with_file_name(&temp_name);

    let cleanup = || {
        let _ = std::fs::remove_file(&temp_link);
    };

    cleanup();
    std::os::unix::fs::symlink(exe, &temp_link)?;
    if let Err(e) = std::fs::rename(&temp_link, link_path) {
        cleanup();
        return Err(e);
    }
    Ok(())
}

/// Try to remove the `autosubs` symlink without elevation. `Ok` is returned
/// when the link is gone (or never existed); an error causes a fallback to the
/// privileged AppleScript path.
#[cfg(target_os = "macos")]
fn macos_remove_link_unprivileged(link: &str) -> Result<(), std::io::Error> {
    let link_path = std::path::Path::new(link);
    if std::fs::symlink_metadata(link_path).is_ok() {
        std::fs::remove_file(link_path)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn current_exe_string() -> Result<String, String> {
    std::env::current_exe()
        .map_err(|e| format!("could not locate the app executable: {e}"))
        .map(|p| p.to_string_lossy().to_string())
}

/// Run a shell command with administrator privileges via the native macOS
/// password prompt (AppleScript). Used because `/usr/local/bin` is root-owned.
#[cfg(target_os = "macos")]
fn run_admin_macos(shell_script: &str, prompt: &str) -> Result<(), String> {
    let script_escaped = shell_script.replace('\\', "\\\\").replace('"', "\\\"");
    let prompt_escaped = prompt.replace('\\', "\\\\").replace('"', "\\\"");
    let apple = format!(
        "do shell script \"{script_escaped}\" with prompt \"{prompt_escaped}\" with administrator privileges"
    );
    let out = Command::new("osascript")
        .arg("-e")
        .arg(apple)
        .output()
        .map_err(|e| format!("failed to run osascript: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("User canceled") || err.contains("-128") {
        Err("Cancelled.".to_string())
    } else {
        Err(format!("Failed to update /usr/local/bin: {}", err.trim()))
    }
}

#[cfg(target_os = "windows")]
fn exe_dir() -> Option<std::path::PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

/// The persistent (registry-backed) user PATH, not the current process PATH.
#[cfg(target_os = "windows")]
fn windows_user_path() -> String {
    match Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Environment]::GetEnvironmentVariable('Path','User')",
        ])
        .output()
    {
        Ok(o) => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Err(_) => String::new(),
    }
}

#[cfg(target_os = "windows")]
fn windows_path_contains(dir: &std::path::Path) -> bool {
    let needle = dir.to_string_lossy().to_lowercase();
    let needle = needle.trim_end_matches('\\');
    windows_user_path()
        .split(';')
        .any(|p| p.trim().to_lowercase().trim_end_matches('\\') == needle)
}

#[cfg(target_os = "windows")]
fn run_powershell(script: &str) -> Result<(), String> {
    let out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .output()
        .map_err(|e| format!("failed to run PowerShell: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Append `dir` to the persistent user PATH (setting it broadcasts the change so
/// newly opened terminals pick it up). User scope needs no administrator rights.
#[cfg(target_os = "windows")]
fn windows_set_user_path_append(dir: &str) -> Result<(), String> {
    let script = format!(
        "$p=[Environment]::GetEnvironmentVariable('Path','User'); if([string]::IsNullOrEmpty($p)){{$p=''}}; if($p -notlike '*{dir}*'){{ if($p -and -not $p.EndsWith(';')){{$p+=';'}}; $p+='{dir}'; [Environment]::SetEnvironmentVariable('Path',$p,'User') }}"
    );
    run_powershell(&script)
}

#[cfg(target_os = "windows")]
fn windows_remove_user_path(dir: &str) -> Result<(), String> {
    let script = format!(
        "$d='{dir}'.TrimEnd('\\'); $p=[Environment]::GetEnvironmentVariable('Path','User'); if($p){{ $parts=$p.Split(';') | Where-Object {{ $_ -and ($_.TrimEnd('\\') -ne $d) }}; [Environment]::SetEnvironmentVariable('Path', ($parts -join ';'), 'User') }}"
    );
    run_powershell(&script)
}
