//! Prepares the sound of a file for the speech models, which take 16 kHz mono.
//!
//! The `audio-input` crate reads the usual formats. FFmpeg isn't part of the app; it is
//! only asked for the rest (Dolby, AVI, MXF and others) when the user has it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use audio_input::AudioError;
use tauri::{AppHandle, Runtime};
use tokio::process::Command;

use crate::transcription_api::SHOULD_CANCEL;

/// Returns how loud each of `count` equal parts of a file is, from 0 to 1, to draw its
/// waveform.
#[tauri::command]
pub async fn extract_audio_peaks(input: String, count: usize) -> Result<Vec<f32>, String> {
    let count = count.clamp(10, 2000);
    let input = expand_tilde(PathBuf::from(input));
    let path = input.clone();
    let error = match in_background(move || audio_input::loudness(&path, count)).await {
        Ok(parts) => return Ok(parts),
        Err(error) => error,
    };
    if !error.is_worth_another_reader() {
        return Err(message(&error));
    }
    let copy = tempfile::Builder::new().suffix(".wav").tempfile().map_err(|e| e.to_string())?.into_temp_path();
    convert_with_ffmpeg(find_ffmpeg(), &input, &copy, &error, || false).await?;
    let path = copy.to_path_buf();
    in_background(move || audio_input::loudness(&path, count)).await.map_err(|error| message(&error))
}

/// Same as [`prepare`], without progress.
pub async fn normalize<R: Runtime>(
    _app: AppHandle<R>,
    input: PathBuf,
    output: PathBuf,
    _additional_ffmpeg_args: Option<Vec<String>>,
) -> Result<(), String> {
    prepare(input, output, |_| {}).await
}

/// Saves the sound of an audio or video file as a 16 kHz mono WAV file.
///
/// `progress` gets whole percentages. Cancelling the running job stops it. Errors read
/// `code: sentence`, like those of the model downloads.
pub async fn prepare(
    input: PathBuf,
    output: PathBuf,
    mut progress: impl FnMut(i32) + Send + 'static,
) -> Result<(), String> {
    let input = expand_tilde(input);
    if let Some(folder) = output.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("audio_not_saved: {} can't be created: {e}", folder.display()))?;
    }
    let start = Instant::now();
    let (source, target) = (input.clone(), output.clone());
    let result = in_background(move || {
        let mut last = -1;
        audio_input::convert_to_wav(&source, &target, &mut |done| {
            let percent = (done * 100.0) as i32;
            if percent > last {
                last = percent;
                progress(percent);
            }
            !is_cancelled()
        })
    });
    match result.await {
        Ok(summary) => {
            tracing::info!(
                "prepared {:.1} s of sound in {:.1} s from {}, {} at {} Hz with {} channels; peak {:.1} dB",
                summary.seconds,
                start.elapsed().as_secs_f64(),
                summary.source.container,
                summary.source.codec,
                summary.source.rate,
                summary.source.channels,
                20.0 * summary.peak.log10(),
            );
            Ok(())
        }
        Err(error) if error.is_worth_another_reader() => {
            tracing::warn!("{} can't be read without FFmpeg: {error}", input.display());
            convert_with_ffmpeg(find_ffmpeg(), &input, &output, &error, is_cancelled).await
        }
        Err(error) => Err(message(&error)),
    }
}

/// Runs a reader outside the async threads. A crash in it, which only a damaged file
/// could cause, is an error like others.
async fn in_background<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, AudioError> + Send + 'static,
) -> Result<T, AudioError> {
    tokio::task::spawn_blocking(read)
        .await
        .unwrap_or_else(|error| Err(AudioError::Damaged { detail: format!("its decoder crashed: {error}") }))
}

fn is_cancelled() -> bool {
    SHOULD_CANCEL.lock().is_ok_and(|cancelled| *cancelled)
}

fn message(error: &AudioError) -> String {
    format!("{}: {error}", error.code())
}

/// Expands a leading `~`, which neither Rust nor Windows does.
fn expand_tilde(path: PathBuf) -> PathBuf {
    match (path.strip_prefix("~"), dirs::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path,
    }
}

// ---- FFmpeg ----

/// Keeps Windows from opening a console for it.
#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The FFmpeg that the user installed, if any.
fn find_ffmpeg() -> Option<PathBuf> {
    which::which("ffmpeg").ok().or_else(|| {
        // Apps opened from the Finder don't get the PATH of the terminal.
        let folders = ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"];
        let mut paths = folders.iter().map(|folder| Path::new(folder).join("ffmpeg"));
        if cfg!(target_os = "macos") { paths.find(|path| path.is_file()) } else { None }
    })
}

/// Converts a file with FFmpeg. `problem` is why it couldn't be read without.
async fn convert_with_ffmpeg(
    ffmpeg: Option<PathBuf>,
    input: &Path,
    output: &Path,
    problem: &AudioError,
    is_cancelled: impl Fn() -> bool,
) -> Result<(), String> {
    let Some(ffmpeg) = ffmpeg else {
        return Err(format!(
            "{}. Install FFmpeg, or convert the file to WAV, MP3, M4A or FLAC",
            message(problem)
        ));
    };
    tracing::info!("converting {} with {}", input.display(), ffmpeg.display());
    let mut result = run_ffmpeg(&ffmpeg, input, output, None, &is_cancelled).await?;
    // FFmpeg doesn't know how to mix many channels without a layout (a timeline of 60
    // tracks exported as one file, for example), but it says how many there are.
    if let Err(errors) = &result
        && let Some(channels) = parse_rematrix_channel_count(errors)
    {
        tracing::warn!("mixing {channels} channels of an unknown layout equally");
        let mix = build_equal_mix_pan_filter(channels);
        result = run_ffmpeg(&ffmpeg, input, output, Some(&mix), &is_cancelled).await?;
    }
    if let Err(errors) = result {
        let reason = errors.lines().last().unwrap_or("no reason given");
        tracing::error!("FFmpeg failed: {errors}");
        return Err(format!("{}. FFmpeg can't read it either: {reason}", message(problem)));
    }
    // A WAV header without sound.
    if std::fs::metadata(output).map_or(0, |file| file.len()) <= 44 {
        return Err(message(&AudioError::NoSound));
    }
    Ok(())
}

/// Runs FFmpeg once. The inner error is what it printed.
async fn run_ffmpeg(
    ffmpeg: &Path,
    input: &Path,
    output: &Path,
    mix: Option<&str>,
    is_cancelled: &impl Fn() -> bool,
) -> Result<Result<(), String>, String> {
    let mut command = Command::new(ffmpeg);
    command.args(ffmpeg_args(input, output, mix));
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    #[cfg(target_os = "windows")]
    command.creation_flags(CREATE_NO_WINDOW);
    let child = command.spawn().map_err(|error| format!("ffmpeg_failed: FFmpeg can't be started: {error}"))?;
    let cancelled = async {
        while !is_cancelled() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    tokio::select! {
        result = child.wait_with_output() => {
            let result = result.map_err(|error| format!("ffmpeg_failed: FFmpeg stopped: {error}"))?;
            let errors = String::from_utf8_lossy(&result.stderr).trim().to_string();
            Ok(if result.status.success() { Ok(()) } else { Err(errors) })
        }
        () = cancelled => Err(message(&AudioError::Cancelled)),
    }
}

fn ffmpeg_args(input: &Path, output: &Path, mix: Option<&str>) -> Vec<OsString> {
    let file = |path: &Path| {
        let mut name = OsString::from("file:");
        name.push(path);
        name
    };
    // Sound that starts after the picture stays there, and gaps stay gaps.
    let timing = "aresample=16000:async=1:first_pts=0";
    let filters = mix.map_or(timing.to_string(), |mix| format!("{mix},{timing}"));
    let mut args: Vec<OsString> = Vec::new();
    // Only local files: a playlist could name addresses on the internet.
    args.extend(["-nostdin", "-hide_banner", "-loglevel", "error", "-protocol_whitelist", "file", "-i"].map(Into::into));
    args.push(file(input));
    args.extend(["-vn", "-sn", "-dn", "-af"].map(Into::into));
    args.push(filters.into());
    args.extend(["-ac", "1", "-c:a", "pcm_s16le", "-map_metadata", "-1", "-f", "wav", "-y"].map(Into::into));
    args.push(file(output));
    args
}

/// Parse the source channel count out of FFmpeg's
/// "Rematrix is needed between N channels and mono ..." error.
///
/// The auto-aresample filter prints this when asked to downmix audio whose
/// `channel_layout` is unknown and whose channel count is > 2 — a typical
/// shape for multi-track DAW exports (e.g. a 60-track DaVinci Resolve
/// timeline rendered as one WAV — see issue #500). The phrasing has been
/// stable across FFmpeg 6.x / 7.x / 8.x.
fn parse_rematrix_channel_count(stderr: &str) -> Option<u32> {
    const PREFIX: &str = "Rematrix is needed between ";
    const SUFFIX: &str = " channels and mono";

    let after_prefix = stderr.find(PREFIX)?;
    let tail = &stderr[after_prefix + PREFIX.len()..];
    let digit_end = tail.find(|c: char| !c.is_ascii_digit())?;
    if digit_end == 0 {
        return None;
    }
    if !tail[digit_end..].starts_with(SUFFIX) {
        return None;
    }
    let n: u32 = tail[..digit_end].parse().ok()?;
    if n > 0 { Some(n) } else { None }
}

/// Build a pan filter that mixes all `channels` source channels equally
/// into a single mono channel. e.g. for 3 channels:
/// `pan=mono|c0=0.333333*c0+0.333333*c1+0.333333*c2`.
fn build_equal_mix_pan_filter(channels: u32) -> String {
    let weight = 1.0_f64 / channels as f64;
    let mut expr = String::with_capacity(channels as usize * 16);
    expr.push_str("pan=mono|c0=");
    for i in 0..channels {
        if i > 0 {
            expr.push('+');
        }
        expr.push_str(&format!("{:.6}*c{}", weight, i));
    }
    expr
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/audio-input/tests/data").join(name)
    }

    #[tokio::test]
    async fn prepares_a_file_and_reports_progress() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("new folder/prepared.wav");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let steps = seen.clone();
        prepare(sample("late-aac.mp4"), output.clone(), move |percent| steps.lock().unwrap().push(percent)).await.unwrap();
        // A second and a half, and what fills up the last packet.
        let samples = (std::fs::metadata(&output).unwrap().len() - 44) / 2;
        assert!((24_000..24_400).contains(&samples), "{samples}");
        let steps = seen.lock().unwrap();
        assert!(steps.len() > 1 && steps.is_sorted() && steps.iter().all(|percent| (0..=100).contains(percent)));
    }

    #[tokio::test]
    async fn says_what_to_do_without_ffmpeg() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("prepared.wav");
        let problem = audio_input::Reader::open(&sample("dolby.mkv")).err().unwrap();
        let error = convert_with_ffmpeg(None, &sample("dolby.mkv"), &output, &problem, || false).await.unwrap_err();
        assert_eq!(
            error,
            "audio_not_supported: this kind of sound isn't supported (Dolby Digital). \
             Install FFmpeg, or convert the file to WAV, MP3, M4A or FLAC"
        );
        // Problems that FFmpeg can't solve don't send anybody to install it.
        let missing = prepare(folder.path().join("missing.mp3"), output, |_| {}).await.unwrap_err();
        assert!(missing.starts_with("audio_not_found: ") && !missing.contains("FFmpeg"), "{missing}");
    }

    #[tokio::test]
    async fn draws_a_waveform() {
        let parts = extract_audio_peaks(sample("flac.flac").to_string_lossy().into(), 20).await.unwrap();
        assert_eq!(parts.len(), 20);
        assert!(parts[2] > 0.2 && parts[8] < 0.01);
    }

    // cargo test ffmpeg_ -- --ignored
    #[tokio::test]
    #[ignore = "needs FFmpeg"]
    async fn ffmpeg_reads_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("prepared.wav");
        prepare(sample("dolby.mkv"), output.clone(), |_| {}).await.unwrap();
        let mut reader = audio_input::Reader::open(&output).unwrap();
        assert_eq!((reader.info().rate, reader.info().channels), (16_000, 1));
        assert!((reader.info().seconds.unwrap() - 1.0).abs() < 0.05);
        assert!(reader.read(&mut Vec::new()).unwrap());

        // Late sound stays late, as without FFmpeg.
        let problem = AudioError::NoSound;
        let ffmpeg = find_ffmpeg();
        convert_with_ffmpeg(ffmpeg.clone(), &sample("late-aac.mp4"), &output, &problem, || false).await.unwrap();
        let (mut reader, mut samples) = (audio_input::Reader::open(&output).unwrap(), Vec::new());
        while reader.read(&mut samples).unwrap() {}
        let first = samples.iter().position(|sample| sample.abs() > 0.05).unwrap() as f64 / 16_000.0;
        assert!((0.6..0.62).contains(&first), "{first}");

        let cancelled = convert_with_ffmpeg(ffmpeg.clone(), &sample("dolby.mkv"), &output, &problem, || true).await;
        assert_eq!(cancelled.unwrap_err(), "cancelled: cancelled");
        let notes = folder.path().join("notes.txt");
        std::fs::write(&notes, "Not a recording at all.").unwrap();
        let error = prepare(notes, output, |_| {}).await.unwrap_err();
        assert!(error.starts_with("audio_not_supported: ") && error.contains("FFmpeg can't read it either: "), "{error}");
    }

    #[test]
    fn mixes_before_it_resamples() {
        let args = ffmpeg_args(Path::new("/in put.mxf"), Path::new("/out.wav"), Some("pan=mono|c0=c0"));
        let after = |name: &str| args[args.iter().position(|arg| arg == name).unwrap() + 1].to_str().unwrap();
        assert_eq!(after("-i"), "file:/in put.mxf");
        assert_eq!(after("-af"), "pan=mono|c0=c0,aresample=16000:async=1:first_pts=0");
        assert_eq!(after("-protocol_whitelist"), "file");
        assert_eq!(args.last().unwrap(), "file:/out.wav");
    }

    #[test]
    fn parse_rematrix_60_channels_from_real_log() {
        // Verbatim shape from issue #500.
        let stderr = "[auto_aresample_0 @ 000002455e2a1000] [SWR @ 000002455e2a1140] \
            Rematrix is needed between 60 channels and mono but there is not \
            enough information to do it\n\
            [auto_aresample_0 @ 000002455e2a1000] Failed to configure output pad";
        assert_eq!(parse_rematrix_channel_count(stderr), Some(60));
    }

    #[test]
    fn parse_rematrix_various_channel_counts() {
        let mk = |n: u32| format!("Rematrix is needed between {} channels and mono ...", n);
        assert_eq!(parse_rematrix_channel_count(&mk(3)), Some(3));
        assert_eq!(parse_rematrix_channel_count(&mk(8)), Some(8));
        assert_eq!(parse_rematrix_channel_count(&mk(128)), Some(128));
    }

    #[test]
    fn parse_rematrix_no_match() {
        assert_eq!(parse_rematrix_channel_count(""), None);
        assert_eq!(parse_rematrix_channel_count("some other ffmpeg error"), None);
        // Wrong direction — output to surround, not mono.
        assert_eq!(
            parse_rematrix_channel_count("Rematrix is needed between 2 channels and 5.1"),
            None
        );
    }

    #[test]
    fn build_pan_filter_three_channels() {
        assert_eq!(
            build_equal_mix_pan_filter(3),
            "pan=mono|c0=0.333333*c0+0.333333*c1+0.333333*c2"
        );
    }

    #[test]
    fn build_pan_filter_60_channels_shape() {
        let f = build_equal_mix_pan_filter(60);
        assert!(f.starts_with("pan=mono|c0=0.016667*c0+0.016667*c1+"));
        assert!(f.ends_with("+0.016667*c59"));
        assert_eq!(f.matches('+').count(), 59);
        assert_eq!(f.matches('*').count(), 60);
    }
}
