use crate::audio_preprocess as audio;
use crate::models::get_cache_dir;
use crate::session_audio;
use crate::transcript_types::{
    ColorModifier, Sample, SectionTranscript, Segment, Speaker, Transcript, WordTimestamp,
};
use eyre::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tauri::{AppHandle, Emitter, Runtime, command};
use transcription_engine::auto::{Forced, LanguageMode, Span};
use transcription_engine::manifest::DEFAULT_MODEL_ID;
use transcription_engine::model_manager::ModelError;
use transcription_engine::vad::VadSettings;
use transcription_engine::{
    Callbacks, CaptionOptions, CensorStyle, CueTiming, DiarizeBackend, Engine, EngineConfig, FormatStyle,
    LabeledProgressFn, ModelManager, PostProcessConfig, ProgressType, Segment as WDSegment, SegmentStage, StyleScript,
    TextCase, TextDensity, TranscribeOptions, TranscribeOutput, format_captions,
};

// Frontend-compatible progress data type
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct LabeledProgress {
    pub progress: i32,
    #[serde(rename = "type")]
    pub progress_type: Option<String>,
    pub label: Option<String>,
}

// Global cancellation state (public so main.rs can access it for exit handling)
pub static SHOULD_CANCEL: Mutex<bool> = Mutex::new(false);
static ACTIVE_TRANSCRIPTION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn begin_transcription_job<'a>(
    active: &'a tokio::sync::Mutex<()>,
    cancelled: &Mutex<bool>,
) -> Result<tokio::sync::MutexGuard<'a, ()>, String> {
    let job = active.try_lock().map_err(|_| "Transcription already in progress".to_string())?;
    if let Ok(mut cancelled) = cancelled.lock() {
        *cancelled = false;
    }
    Ok(job)
}

/// Progress updates waiting to be emitted, oldest first.
///
/// Deliberately a queue rather than a single "latest value" slot. The emitter
/// samples this on an interval, and a stage that reaches 100% then hands over to
/// the next one inside a single interval would have its completion overwritten
/// before it was ever sampled — leaving the UI showing a step stuck at 96%
/// forever. Collapsing repeated updates *within* a stage but never *across*
/// stages keeps the emit rate low while guaranteeing every stage's final value
/// reaches the frontend.
static PROGRESS_QUEUE: Mutex<Vec<(i32, ProgressType, String)>> = Mutex::new(Vec::new());
// Tracks the last progress stage we emitted an info-level log for; used to
// rate-limit logs to one line per stage transition.
static LAST_LOGGED_PROGRESS_TYPE: Mutex<Option<ProgressType>> = Mutex::new(None);

/// Record a progress update for the emitter task to pick up.
fn report_progress(percent: i32, progress_type: ProgressType, label: &str) {
    let Ok(mut queue) = PROGRESS_QUEUE.lock() else {
        return;
    };
    match queue.last_mut() {
        Some(last) if last.2 == label => {
            last.0 = percent;
            last.1 = progress_type;
        }
        _ => queue.push((percent, progress_type, label.to_string())),
    }
}

/// Drain everything queued since the last flush and emit it in order.
fn flush_progress_queue<R: Runtime>(app: &AppHandle<R>, last_emitted: &mut Option<(i32, String)>) {
    let pending = match PROGRESS_QUEUE.lock() {
        Ok(mut queue) => std::mem::take(&mut *queue),
        Err(_) => return,
    };
    for (percent, progress_type, label) in pending {
        let percent = percent.clamp(0, 100);
        if last_emitted.as_ref() == Some(&(percent, label.clone())) {
            continue;
        }
        let _ = app.emit(
            "labeled-progress",
            LabeledProgress {
                progress: percent,
                progress_type: Some(format!("{:?}", progress_type)),
                label: Some(label.clone()),
            },
        );
        *last_emitted = Some((percent, label));
    }
}

fn is_cancelled() -> bool {
    SHOULD_CANCEL.lock().is_ok_and(|cancelled| *cancelled)
}

/// How a failure reaches the interface: `code: sentence` for problems with the
/// models, which it knows how to explain, and plain text for the rest.
fn message_of(error: &eyre::Report) -> String {
    match error.downcast_ref::<ModelError>() {
        Some(error) => error.ipc_message(),
        None => format!("Transcription failed: {error:#}"),
    }
}

/// Times go to the interface in whole milliseconds.
fn round_ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

/// Display timing limits, flattened into both option structs. Each missing
/// value keeps the formatter's default.
#[derive(Debug, Deserialize, Clone, Copy, Default)]
#[serde(rename_all = "camelCase")]
pub struct FrontendCueTiming {
    /// Reading speed in characters per second; 0 turns the limit off.
    pub max_chars_per_second: Option<f64>,
    pub min_cue_duration: Option<f64>,
    pub max_cue_duration: Option<f64>,
    pub min_cue_gap: Option<f64>,
}

impl FrontendCueTiming {
    /// The engine's timing limits, or an error naming the bad value. A value
    /// given alone is checked against the style's other one when it's applied.
    pub(crate) fn to_engine(self) -> Result<CueTiming, String> {
        let timing = CueTiming {
            max_chars_per_sec: self.max_chars_per_second,
            min_duration: self.min_cue_duration,
            max_duration: self.max_cue_duration,
            min_gap: self.min_cue_gap,
        };
        // No duration limits here, so only the given values are compared.
        let mut unlimited = PostProcessConfig { min_sub_dur: 0.0, max_sub_dur: 0.0, ..PostProcessConfig::default() };
        unlimited.apply_timing(&timing)?;
        Ok(timing)
    }
}

// --- Frontend Options Struct ---
#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FrontendTranscribeOptions {
    pub audio_path: String,
    pub offset: Option<f64>,
    pub model: String, // e.g., "tiny", "base", "small", "medium", "large"
    pub lang: Option<String>,
    pub translate: Option<bool>,
    pub target_language: Option<String>,
    pub enable_dtw: Option<bool>,
    pub enable_gpu: Option<bool>,
    pub enable_diarize: Option<bool>,
    pub enable_forced_alignment: Option<bool>,
    pub enable_vad: Option<bool>,
    pub max_speakers: Option<usize>,
    /// "sortformer" (default) or "pyannote"; see `transcription_engine::DiarizeBackend`.
    pub diarize_backend: Option<String>,
    pub density: Option<TextDensity>,
    pub max_lines: Option<usize>,
    pub custom_max_chars_per_line: Option<usize>,
    pub custom_max_words_per_line: Option<usize>,
    #[serde(flatten)]
    pub timing: FrontendCueTiming,
    /// A caption style, which replaces the line count, line limit and timing
    /// with its values for the text's script.
    pub caption_style: Option<FormatStyle>,
    // Content formatting (applied after structural line wrapping).
    pub text_case: Option<String>,
    pub remove_punctuation: Option<bool>,
    pub censored_words: Option<Vec<String>>,
    pub censor_style: Option<CensorStyle>,
    pub custom_prompt: Option<String>,
    /// How speech is told apart from silence. Missing values keep the default.
    pub vad: Option<VadSettings>,
    // Only the automatic model reads these two.
    pub language_mode: Option<LanguageMode>,
    /// Languages to choose from. Empty means all of them.
    #[serde(default)]
    pub allowed_languages: Vec<String>,
    /// Set by the command line only. The interface downloads models on their
    /// own, after asking.
    #[serde(skip)]
    pub allow_download: bool,
    // Optional pre-resolved model paths (filled by ensure_models command).
    pub asr_model_path: Option<String>,
    pub vad_model_path: Option<String>,
    pub diarize_segment_path: Option<String>,
    pub diarize_embedding_path: Option<String>,
    pub diarize_sortformer_path: Option<String>,
    pub aligner_model_dir: Option<String>,
}

/// Parse a frontend text_case string ("none"|"lowercase"|"uppercase"|"titlecase") into TextCase.
fn parse_text_case(s: Option<&str>) -> TextCase {
    match s.map(|v| v.to_lowercase()) {
        Some(ref v) if v == "lowercase" => TextCase::Lowercase,
        Some(ref v) if v == "uppercase" => TextCase::Uppercase,
        Some(ref v) if v == "titlecase" => TextCase::Titlecase,
        _ => TextCase::None,
    }
}

fn text_density(name: &str) -> TextDensity {
    match name.to_lowercase().as_str() {
        "less" => TextDensity::Less,
        "more" => TextDensity::More,
        "single" => TextDensity::Single,
        "custom" => TextDensity::Custom,
        _ => TextDensity::Standard,
    }
}

impl FrontendTranscribeOptions {
    /// Aligned words are the spoken ones, which a translation no longer is.
    fn forced_alignment(&self) -> bool {
        self.enable_forced_alignment.unwrap_or(false) && !self.translate.unwrap_or(false)
    }

    fn captions(&self) -> Result<CaptionOptions, String> {
        Ok(CaptionOptions {
            style: self.caption_style,
            max_lines: self.max_lines,
            density: self.density,
            max_chars_per_line: self.custom_max_chars_per_line,
            max_words_per_line: self.custom_max_words_per_line,
            timing: self.timing.to_engine()?,
            text_case: parse_text_case(self.text_case.as_deref()),
            remove_punctuation: self.remove_punctuation.unwrap_or(false),
            censored_words: self.censored_words.clone().unwrap_or_default(),
            censor_style: self.censor_style.unwrap_or_default(),
        })
    }

    fn engine_config(&self, cache_dir: PathBuf) -> EngineConfig {
        EngineConfig {
            cache_dir,
            allow_download: self.allow_download,
            enable_dtw: self.enable_dtw.or(Some(true)), // Word times from the model's own attention
            enable_flash_attn: Some(true), // Engine handles DTW/flash attention mutual exclusion
            // The processor by default. With the graphics card on, the engines go
            // back to the processor by themselves when it can't be used.
            use_gpu: Some(self.enable_gpu.unwrap_or(false)),
            gpu_device: None,
            vad_model_path: self.vad_model_path.clone(),
            diarize_segment_model_path: self.diarize_segment_path.clone(),
            diarize_embedding_model_path: self.diarize_embedding_path.clone(),
            diarize_sortformer_model_path: self.diarize_sortformer_path.clone(),
            aligner_model_dir: self.aligner_model_dir.clone(),
            asr_model_path: self.asr_model_path.clone(),
        }
    }

    fn engine_options(&self) -> TranscribeOptions {
        let mut options = TranscribeOptions {
            offset: self.offset,
            model: self.model.clone(),
            lang: self.lang.clone().or(Some("auto".into())),
            translate_target: self
                .translate
                .unwrap_or(false)
                .then(|| self.target_language.clone().unwrap_or_else(|| "en".to_string())),
            // VAD stays on by default but can be disabled for audio it handles
            // poorly (muffled, band-limited phone speech, heavy noise).
            enable_vad: self.enable_vad.or(Some(true)),
            vad: self.vad,
            enable_diarize: self.enable_diarize,
            enable_forced_alignment: Some(self.forced_alignment()),
            // Guard against invalid values from the frontend. In the engine, max_speakers == 0
            // effectively prevents creating any speakers and can lead to all segments being labeled "?".
            max_speakers: self.max_speakers.filter(|&n| n > 0),
            diarize_backend: self.diarize_backend.as_deref().and_then(DiarizeBackend::from_name),
            language_mode: self.language_mode.unwrap_or_default(),
            allowed_languages: self.allowed_languages.clone(),
            ..Default::default()
        };
        if let Some(prompt) = self.custom_prompt.as_deref().map(str::trim).filter(|prompt| !prompt.is_empty()) {
            let advanced = options.advanced.get_or_insert_with(Default::default);
            // Whisper consumes the prompt verbatim as its initial prompt; the
            // ONNX engines instead boost the comma/newline-separated phrases.
            advanced.init_prompt = Some(prompt.to_string());
            advanced.keywords = Some(transcription_engine::keyword_boost::parse_keywords(prompt));
        }
        options
    }
}

#[command]
pub async fn cancel_transcription() -> Result<(), String> {
    tracing::info!("cancel_transcription: requested");
    if let Ok(mut should_cancel) = SHOULD_CANCEL.lock() {
        *should_cancel = true;
    } else {
        tracing::error!("cancel_transcription: failed to acquire SHOULD_CANCEL lock");
        return Err("Failed to acquire cancellation lock".to_string());
    }
    Ok(())
}

/// Sanitized view of transcription options suitable for logging. Strips the
/// full absolute `audio_path` down to a basename so user paths don't leak into
/// logs that may be shared on GitHub issues.
#[derive(Serialize)]
struct TranscribeOptionsLogView<'a> {
    audio_file: String,
    offset: Option<f64>,
    model: &'a str,
    lang: Option<&'a str>,
    language_mode: Option<LanguageMode>,
    allowed_languages: &'a [String],
    translate: Option<bool>,
    target_language: Option<&'a str>,
    enable_dtw: Option<bool>,
    enable_gpu: Option<bool>,
    enable_diarize: Option<bool>,
    enable_forced_alignment: Option<bool>,
    max_speakers: Option<usize>,
    diarize_backend: Option<&'a str>,
    density: Option<String>,
    max_lines: Option<usize>,
    text_case: Option<&'a str>,
    remove_punctuation: Option<bool>,
    censored_words_count: usize,
    custom_prompt_chars: usize,
}

impl<'a> From<&'a FrontendTranscribeOptions> for TranscribeOptionsLogView<'a> {
    fn from(o: &'a FrontendTranscribeOptions) -> Self {
        let audio_file = std::path::Path::new(&o.audio_path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "<unknown>".to_string());
        Self {
            audio_file,
            offset: o.offset,
            model: &o.model,
            lang: o.lang.as_deref(),
            language_mode: o.language_mode,
            allowed_languages: &o.allowed_languages,
            translate: o.translate,
            target_language: o.target_language.as_deref(),
            enable_dtw: o.enable_dtw,
            enable_gpu: o.enable_gpu,
            enable_diarize: o.enable_diarize,
            enable_forced_alignment: o.enable_forced_alignment,
            max_speakers: o.max_speakers,
            diarize_backend: o.diarize_backend.as_deref(),
            density: o.density.as_ref().map(|d| format!("{:?}", d)),
            max_lines: o.max_lines,
            text_case: o.text_case.as_deref(),
            remove_punctuation: o.remove_punctuation,
            censored_words_count: o.censored_words.as_ref().map(|v| v.len()).unwrap_or(0),
            custom_prompt_chars: o
                .custom_prompt
                .as_deref()
                .map(|v| v.trim().chars().count())
                .unwrap_or(0),
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EnsureModelsRequest {
    pub model: String,
    pub enable_vad: Option<bool>,
    pub enable_diarize: Option<bool>,
    pub enable_forced_alignment: Option<bool>,
    pub max_speakers: Option<usize>,
    pub diarize_backend: Option<String>,
    /// Path of an imported Whisper model file, used in place of a download.
    pub asr_model_path: Option<String>,
    /// The person agreed to download what is missing. Without it, that is an error.
    #[serde(default)]
    pub allow_download: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EnsureModelsResponse {
    pub asr_model_path: String,
    pub vad_model_path: Option<String>,
    pub diarize_segment_path: Option<String>,
    pub diarize_embedding_path: Option<String>,
    pub diarize_sortformer_path: Option<String>,
    pub aligner_dir: Option<String>,
}

/// Download one model. Pressing the button is the permission to do it.
#[command]
pub async fn download_model<R: Runtime>(
    app: AppHandle<R>,
    model: String,
    progress: tauri::ipc::Channel<i32>,
) -> Result<(), String> {
    // The model cache downloader allows only one active download.
    let _job = begin_transcription_job(&ACTIVE_TRANSCRIPTION, &SHOULD_CANCEL)?;
    let manager = ModelManager::new(get_cache_dir(app)?).with_downloads(true);
    let report = move |percent, _: ProgressType, _: &str| {
        let _ = progress.send(percent);
    };
    manager.ensure_by_id(&model, Some(&report), Some(&is_cancelled)).await.map_err(|e| message_of(&e))?;
    Ok(())
}

#[command]
pub async fn ensure_models<R: Runtime>(
    app: AppHandle<R>,
    request: EnsureModelsRequest,
) -> Result<EnsureModelsResponse, String> {
    let _job = begin_transcription_job(&ACTIVE_TRANSCRIPTION, &SHOULD_CANCEL)?;
    let engine = Engine::new(EngineConfig {
        cache_dir: get_cache_dir(app.clone())?,
        allow_download: request.allow_download,
        asr_model_path: request.asr_model_path,
        ..Default::default()
    });

    let options = TranscribeOptions {
        model: request.model,
        enable_vad: request.enable_vad,
        enable_diarize: request.enable_diarize,
        enable_forced_alignment: request.enable_forced_alignment,
        max_speakers: request.max_speakers.filter(|&n| n > 0),
        diarize_backend: request.diarize_backend.as_deref().and_then(DiarizeBackend::from_name),
        ..Default::default()
    };

    let progress_app = app.clone();
    let progress = move |percent: i32, progress_type: ProgressType, label: &str| {
        let _ = progress_app.emit(
            "labeled-progress",
            LabeledProgress {
                progress: percent,
                progress_type: Some(format!("{:?}", progress_type)),
                label: Some(label.to_string()),
            },
        );
    };

    let cfg = engine
        .prepare_models(&options, Some(&progress), Some(&is_cancelled))
        .await
        .map_err(|e| message_of(&e))?;

    Ok(EnsureModelsResponse {
        asr_model_path: cfg.asr_model_path.ok_or_else(|| "ASR model path missing".to_string())?,
        vad_model_path: cfg.vad_model_path,
        diarize_segment_path: cfg.diarize_segment_model_path,
        diarize_embedding_path: cfg.diarize_embedding_model_path,
        diarize_sortformer_path: cfg.diarize_sortformer_model_path,
        aligner_dir: cfg.aligner_model_dir,
    })
}

/// Sends progress to the interface four times a second until it is finished.
struct ProgressEmitter {
    stop: tokio::sync::oneshot::Sender<()>,
    task: tokio::task::JoinHandle<()>,
}

impl ProgressEmitter {
    fn start<R: Runtime>(app: AppHandle<R>) -> Self {
        if let Ok(mut queue) = PROGRESS_QUEUE.lock() {
            queue.clear();
        }
        // Reset per-run stage log de-dup state.
        if let Ok(mut last) = LAST_LOGGED_PROGRESS_TYPE.lock() {
            *last = None;
        }
        let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let mut last_emitted: Option<(i32, String)> = None;
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(250));
            loop {
                tokio::select! {
                    _ = interval.tick() => flush_progress_queue(&app, &mut last_emitted),
                    _ = &mut stopped => {
                        // One last flush: the tail of the run (the formatting pass in
                        // particular) is fast enough to start and finish between ticks.
                        flush_progress_queue(&app, &mut last_emitted);
                        break;
                    }
                }
            }
        });
        Self { stop, task }
    }

    async fn finish(self) {
        let _ = self.stop.send(());
        let _ = self.task.await;
    }
}

/// What the interface hears during a run.
fn run_callbacks<R: Runtime>(app: &AppHandle<R>) -> Callbacks {
    let segments = app.clone();
    let segment_callback = move |index: usize, segment: &WDSegment, stage: SegmentStage| {
        tracing::trace!("segment [{index}] ({stage:?}): {}", segment.text);

        // One event for every per-segment change, tagged with the stage that
        // produced it. The frontend needs to distinguish new text from refined
        // word timings: they are presented very differently even though the
        // payload shape is identical.
        //
        // Converted to the app's `Segment` first: the engine's `WordTimestamp`
        // names its text field `text`, while everything the frontend consumes
        // (including the final transcript) uses `word`. Emitting the raw engine
        // type would hand the live preview a different word shape from the
        // finished one.
        let payload = serde_json::json!({
            "index": index,
            "segment": wd_to_app_segment(segment),
            "stage": stage,
        });
        let _ = segments.emit("segment-updated", payload);
    };

    // Log one info! per distinct ProgressType transition; tick-by-tick
    // progress stays at trace level to avoid filling the log with %s.
    let progress_callback: Arc<LabeledProgressFn> =
        Arc::new(|percent: i32, progress_type: ProgressType, label: &str| {
            if let Ok(mut last) = LAST_LOGGED_PROGRESS_TYPE.lock() {
                if last.as_ref() != Some(&progress_type) {
                    tracing::info!("{}: stage={:?}", label, progress_type);
                    *last = Some(progress_type.clone());
                }
            }
            tracing::trace!("{}: {}% - {:?}", label, percent, progress_type);
            report_progress(percent, progress_type, label);
        });

    let speakers = app.clone();
    let speakers_identified = move |count: usize| {
        tracing::info!("diarization identified {count} speaker(s)");
        let _ = speakers.emit("speakers-identified", serde_json::json!({ "count": count }));
    };

    Callbacks {
        progress: Some(progress_callback),
        new_segment_callback: Some(Arc::new(segment_callback)),
        speakers_identified: Some(Arc::new(speakers_identified)),
        is_cancelled: Some(Arc::new(is_cancelled)),
    }
}

/// Run the engine on 16 kHz mono samples. A panic inside it becomes an error,
/// otherwise the interface would wait forever.
async fn run_engine(
    config: EngineConfig,
    samples: Vec<i16>,
    options: TranscribeOptions,
    captions: &CaptionOptions,
    callbacks: Callbacks,
) -> Result<TranscribeOutput, String> {
    if is_cancelled() {
        return Err("Transcription cancelled".to_string());
    }
    let mut engine = Engine::new(config);
    let run = std::panic::AssertUnwindSafe(engine.transcribe_samples(samples, options, captions, Some(callbacks)));
    let result = futures_util::FutureExt::catch_unwind(run).await.unwrap_or_else(|payload| {
        let msg = payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_string());
        tracing::error!("transcription panicked: {}", msg);
        Err(eyre::eyre!("internal error (panic): {}", msg))
    });
    if is_cancelled() {
        tracing::info!("transcription cancelled by user");
        return Err("Transcription cancelled".to_string());
    }
    result.map_err(|e| {
        tracing::error!("transcription failed: {e:#}");
        message_of(&e)
    })
}

#[command]
pub async fn transcribe_audio<R: Runtime>(
    app: AppHandle<R>,
    options: FrontendTranscribeOptions,
) -> Result<Transcript, String> {
    let _job = begin_transcription_job(&ACTIVE_TRANSCRIPTION, &SHOULD_CANCEL)?;
    // Reject bad timing before spending minutes transcribing.
    let captions = options.captions()?;
    let start_time = Instant::now();
    match serde_json::to_string(&TranscribeOptionsLogView::from(&options)) {
        Ok(j) => {
            tracing::info!(target: "autosubs::transcribe", "transcribe_audio: starting options={}", j)
        }
        Err(_) => {
            tracing::info!(target: "autosubs::transcribe", "transcribe_audio: starting (options failed to serialize)")
        }
    }

    let emitter = ProgressEmitter::start(app.clone());
    let result = transcribe_to_transcript(&app, &options, &captions).await;
    emitter.finish().await;

    let mut transcript = result.inspect_err(|e| {
        // Detailed errors were logged where they happened.
        tracing::debug!("transcribe_audio returning Err to frontend: {}", e);
    })?;
    transcript.processing_time_sec = start_time.elapsed().as_secs();
    tracing::info!(
        target: "autosubs::transcribe",
        "transcribe_audio: success ({}s, segments={}, speakers={}, language={}, to review={})",
        transcript.processing_time_sec,
        transcript.segments.len(),
        transcript.speakers.len(),
        transcript.language,
        transcript.review_spans.len()
    );

    // Optional deep-debug dump controlled by env var.
    if std::env::var("AUTOSUBS_DEBUG_TRANSCRIPT").ok().as_deref() == Some("1") {
        match serde_json::to_string_pretty(&transcript) {
            Ok(json) => tracing::debug!("final transcript JSON:\n{}", json),
            Err(e) => tracing::warn!("failed to serialize transcript for debug: {}", e),
        }
    }
    Ok(transcript)
}

async fn transcribe_to_transcript<R: Runtime>(
    app: &AppHandle<R>,
    options: &FrontendTranscribeOptions,
    captions: &CaptionOptions,
) -> Result<Transcript, String> {
    report_progress(0, ProgressType::Prepare, "progressSteps.prepare.normalize");
    let source = expand_tilde(PathBuf::from(&options.audio_path));
    let session = create_session_audio(app, &source).await?;
    let samples = read_samples(&session).await?;
    report_progress(100, ProgressType::Prepare, "progressSteps.prepare.normalize");

    let output = run_engine(
        options.engine_config(get_cache_dir(app.clone())?),
        samples,
        options.engine_options(),
        captions,
        run_callbacks(app),
    )
    .await?;

    let segments = to_app_segments(&output.formatted_segments);
    let diarized = options.enable_diarize.unwrap_or(false);
    if diarized && !segments.is_empty() && segments.iter().all(|s| s.speaker_id.as_deref() == Some("?")) {
        tracing::warn!(
            "Diarization enabled but all segments have unknown speaker_id ('?'). Check model availability and options.max_speakers."
        );
    }
    let session = session.keep().map_err(|e| format!("io_error: Could not keep the audio: {e}"))?;
    Ok(Transcript {
        processing_time_sec: 0, // The caller knows
        language: output.language,
        media_end: Some(round_ms(output.media_end)),
        // From the display segments, which are the ones actually shown; the raw
        // ones share the same speaker_id values.
        speakers: if diarized { aggregate_speakers_from_segments(&segments) } else { Vec::new() },
        segments,
        original_segments: to_app_segments(&output.segments),
        translation_error: output.translation_error,
        detected_languages: output.detected_languages,
        review_spans: output.review_spans,
        warnings: output.warnings,
        audio_path: Some(session.to_string_lossy().into_owned()),
    })
}

/// Audio around a section that is heard with it, so its first and last words
/// make sense.
const SECTION_CONTEXT_SECS: f64 = 10.0;

/// Transcribe one section of a transcript again, for example in a corrected
/// language. `start` and `end` are the transcript's times and `offset` what they
/// are ahead of the audio's.
///
/// The models `parakeet` and `base` mean that engine of the automatic model, so
/// a person can overrule its choice.
#[command]
pub async fn retranscribe_range<R: Runtime>(
    app: AppHandle<R>,
    audio_path: String,
    start: f64,
    end: f64,
    offset: f64,
    options: FrontendTranscribeOptions,
) -> Result<SectionTranscript, String> {
    let _job = begin_transcription_job(&ACTIVE_TRANSCRIPTION, &SHOULD_CANCEL)?;
    let captions = options.captions()?;
    let path = session_audio::find(&app, &audio_path)?;
    let section = Section::new(start - offset, end - offset, &options.model)?;

    let from = section.from;
    let samples = {
        let path = path.to_string_lossy().into_owned();
        let to = section.to;
        on_disk(move || transcription_engine::audio::read_wav_section(&path, from, to)).await?
    };
    if samples.is_empty() {
        return Err("bad_range: That section is outside the audio.".to_string());
    }
    let mut config = options.engine_config(get_cache_dir(app.clone())?);
    let mut engine_options = options.engine_options();
    engine_options.offset = Some(offset + section.from);
    if section.automatic {
        engine_options.model = DEFAULT_MODEL_ID.to_string();
        engine_options.range = Some(section.range);
        engine_options.forced_engine = section.forced;
        config.asr_model_path = None;
    }
    // The speakers were found with the whole audio. The interface keeps them.
    engine_options.enable_diarize = Some(false);
    engine_options.translate_target = None;

    let callbacks = Callbacks { is_cancelled: Some(Arc::new(is_cancelled)), ..Default::default() };
    let output = run_engine(config, samples, engine_options, &captions, callbacks).await?;
    Ok(SectionTranscript {
        segments: to_app_segments(&output.formatted_segments),
        original_segments: to_app_segments(&output.segments),
        detected_languages: output.detected_languages,
        review_spans: output.review_spans,
        warnings: output.warnings,
    })
}

/// Which audio to read for a section, and what to do with it.
#[derive(Debug, PartialEq)]
struct Section {
    /// Seconds of the session audio to read.
    from: f64,
    to: f64,
    /// The section itself, counted from `from`.
    range: Span,
    automatic: bool,
    forced: Option<Forced>,
}

impl Section {
    fn new(start: f64, end: f64, model: &str) -> Result<Self, String> {
        if !(start.is_finite() && end.is_finite() && end > start && end > 0.0) {
            return Err("bad_range: That section has no audio.".to_string());
        }
        let start = start.max(0.0);
        let (automatic, forced) = match model {
            "parakeet" => (true, Some(Forced::Parakeet)),
            "base" => (true, Some(Forced::Whisper)),
            DEFAULT_MODEL_ID => (true, None),
            _ => (false, None),
        };
        // Other models can't be told to write only a part of what they hear.
        let context = if automatic { SECTION_CONTEXT_SECS } else { 0.0 };
        let from = (start - context).max(0.0);
        Ok(Self { from, to: end + context, range: Span::new(start - from, end - from), automatic, forced })
    }
}

/// Reading and converting files away from the threads that answer the interface.
async fn on_disk<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("io_error: {e:#}"))
}

async fn read_samples(path: &Path) -> Result<Vec<i16>, String> {
    let path = path.to_string_lossy().into_owned();
    on_disk(move || transcription_engine::audio::read_wav(&path)).await
}

/// Expand a leading `~` in a file path to the user's home directory.
/// Windows CMD and PowerShell expand `~` as a path alias only in specific contexts;
/// Rust's `PathBuf` does not expand it at all, so we must do it explicitly.
fn expand_tilde(path: PathBuf) -> PathBuf {
    let s = path.to_string_lossy();
    if !s.starts_with('~') {
        return path;
    }
    match dirs::home_dir() {
        Some(home) => {
            let rest = s[1..].trim_start_matches('/').trim_start_matches('\\');
            home.join(rest)
        }
        None => path,
    }
}

/// Convert the audio of `source` to what the engines read. The file is removed
/// again unless the transcription ends well and keeps it.
async fn create_session_audio<R: Runtime>(app: &AppHandle<R>, source: &Path) -> Result<tempfile::TempPath, String> {
    tracing::info!("audio normalization: start input={}", source.display());
    // TempPath keeps the file reserved while letting FFmpeg open it on Windows.
    let session = session_audio::reserve(app)?;
    audio::normalize(app.clone(), source.to_path_buf(), session.to_path_buf(), None).await.map_err(|e| {
        tracing::error!("audio normalization failed: {e}");
        format!("Failed to normalize audio: {e}")
    })?;
    session_audio::remove_export(source);
    Ok(session)
}

fn to_app_segments(segments: &[WDSegment]) -> Vec<Segment> {
    segments.iter().map(wd_to_app_segment).collect()
}

/// Convert a `transcription_engine` segment to the app's `Segment` type.
fn wd_to_app_segment(seg: &WDSegment) -> Segment {
    let words = seg.words.as_ref().map(|words| {
        words
            .iter()
            .map(|w| WordTimestamp {
                word: w.text.clone(),
                start: round_ms(w.start),
                end: round_ms(w.end),
                probability: w.probability,
            })
            .collect()
    });
    Segment {
        speaker_id: seg.speaker_id.clone(),
        start: round_ms(seg.start),
        end: round_ms(seg.end),
        text: seg.text.clone(),
        words,
        asr: seg.asr.clone(),
    }
}

fn to_engine_segment(seg: &Segment) -> WDSegment {
    let words = seg.words.as_ref().map(|words| {
        words
            .iter()
            .map(|w| transcription_engine::WordTimestamp {
                text: w.word.clone(),
                start: w.start,
                end: w.end,
                probability: w.probability,
            })
            .collect()
    });
    WDSegment {
        start: seg.start,
        end: seg.end,
        text: seg.text.clone(),
        words,
        speaker_id: seg.speaker_id.clone(),
        asr: seg.asr.clone(),
    }
}

/// Aggregates speakers from transcript segments, similar to the frontend logic
fn aggregate_speakers_from_segments(segments: &[Segment]) -> Vec<Speaker> {
    use std::collections::HashMap;

    // Build speaker map: raw_speaker_id -> (index, start_time, end_time)
    let mut speaker_info: HashMap<String, (usize, f64, f64)> = HashMap::new();
    let mut next_index: usize = 0;

    // First pass: collect unique speakers and assign indices
    for segment in segments.iter() {
        if let Some(ref speaker_id) = segment.speaker_id {
            let trimmed = speaker_id.trim();
            if trimmed.is_empty() || trimmed == "?" {
                continue;
            }

            let raw_id = if let Some(rest) = trimmed.strip_prefix("Speaker ") {
                rest.trim().to_string()
            } else {
                trimmed.to_string()
            };

            if !speaker_info.contains_key(&raw_id) {
                speaker_info.insert(raw_id, (next_index, segment.start, segment.end));
                next_index += 1;
            }
        }
    }

    // Convert speaker info to speakers array, sorted by index
    let mut speakers = Vec::new();
    let mut speaker_list: Vec<(String, (usize, f64, f64))> = speaker_info.into_iter().collect();
    speaker_list.sort_by_key(|(_, (index, _, _))| *index);

    for (raw_id, (_, start, end)) in speaker_list {
        speakers.push(Speaker {
            name: format!("Speaker {}", raw_id),
            sample: Sample { start, end },
            fill: ColorModifier::default(),
            outline: ColorModifier::default(),
            border: ColorModifier::default(),
        });
    }

    speakers
}

// --- Frontend Formatting Options Struct ---
#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct FrontendFormattingOptions {
    pub language: Option<String>,
    pub media_end: Option<f64>,
    pub max_lines: Option<usize>,
    pub text_density: Option<String>,
    pub custom_max_chars_per_line: Option<usize>,
    pub custom_max_words_per_line: Option<usize>,
    #[serde(flatten)]
    pub timing: FrontendCueTiming,
    /// A caption style, which sets the line count, line limit and timing for
    /// the text's script; the options above that are given replace its values.
    pub caption_style: Option<FormatStyle>,
    // Content formatting (applied after structural line wrapping).
    pub text_case: Option<String>,
    pub remove_punctuation: Option<bool>,
    pub censored_words: Option<Vec<String>>,
    pub censor_style: Option<CensorStyle>,
}

/// Reformat subtitles with new formatting options without re-transcribing.
/// Takes the raw word-level data and applies formatting rules to produce new segments.
#[command]
pub async fn reformat_subtitles(
    segments: Vec<Segment>,
    options: FrontendFormattingOptions,
) -> Result<Vec<Segment>, String> {
    let captions = CaptionOptions {
        style: options.caption_style,
        max_lines: options.max_lines,
        density: options.text_density.as_deref().map(text_density),
        max_chars_per_line: options.custom_max_chars_per_line,
        max_words_per_line: options.custom_max_words_per_line,
        timing: options.timing.to_engine()?,
        text_case: parse_text_case(options.text_case.as_deref()),
        remove_punctuation: options.remove_punctuation.unwrap_or(false),
        censored_words: options.censored_words.unwrap_or_default(),
        censor_style: options.censor_style.unwrap_or_default(),
    };
    let segments: Vec<WDSegment> = segments.iter().map(to_engine_segment).collect();
    let language = options.language.as_deref().unwrap_or("en");
    let media_end = options.media_end.filter(|end| end.is_finite()).unwrap_or(f64::INFINITY);
    Ok(to_app_segments(&format_captions(&segments, language, media_end, &captions)?))
}

/// One caption style's values for a language, as the app's settings name them.
#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CaptionStyleValues {
    pub max_lines_per_subtitle: usize,
    pub custom_density_unit: &'static str,
    /// Characters or words a line, in `custom_density_unit`.
    pub amount: usize,
    pub reading_speed: f64,
    pub min_cue_duration: f64,
    pub max_cue_duration: f64,
    pub min_cue_gap: f64,
}

#[derive(Debug, Serialize)]
pub struct CaptionStyles {
    pub youtube: CaptionStyleValues,
    pub social: CaptionStyleValues,
    pub broadcast: CaptionStyleValues,
    pub film: CaptionStyleValues,
}

/// What each caption style resolves to, so the UI shows the values the
/// formatter uses. Given a transcript's text, the script is found the way the
/// formatter finds it (from `lang`, or from the text when `lang` is "auto";
/// missing means English, as in `reformat_subtitles`), so the values are the
/// ones its subtitles are laid out with. Without text, "auto" gives the Latin
/// values.
#[command]
pub fn caption_styles(lang: Option<String>, text: Option<String>) -> CaptionStyles {
    let lang = lang.unwrap_or_else(|| "en".into());
    let text = text.unwrap_or_default();
    let script = if lang.eq_ignore_ascii_case("auto") && text.trim().is_empty() {
        StyleScript::Latin
    } else {
        transcription_engine::style_script(&lang, &text)
    };
    let resolve = |style: FormatStyle| {
        let v = transcription_engine::style_values(style, script);
        let (unit, amount) = match v.max_words_per_line {
            Some(words) => ("words", words),
            None => ("chars", v.max_chars_per_line.unwrap_or(42)),
        };
        CaptionStyleValues {
            max_lines_per_subtitle: v.lines,
            custom_density_unit: unit,
            amount,
            reading_speed: v.timing.max_chars_per_sec.unwrap_or(0.0),
            min_cue_duration: v.timing.min_duration.unwrap_or(0.0),
            max_cue_duration: v.timing.max_duration.unwrap_or(0.0),
            min_cue_gap: v.timing.min_gap.unwrap_or(0.0),
        }
    };
    CaptionStyles {
        youtube: resolve(FormatStyle::Youtube),
        social: resolve(FormatStyle::Social),
        broadcast: resolve(FormatStyle::Broadcast),
        film: resolve(FormatStyle::Film),
    }
}

#[derive(Debug, Serialize)]
pub struct DensityCharLimits {
    pub less: usize,
    pub standard: usize,
    pub more: usize,
}

/// Max characters per line each density preset resolves to for `lang`
/// ("auto" uses the Latin profile), so the UI can show real numbers.
#[command]
pub fn density_char_limits(lang: String) -> DensityCharLimits {
    let base = PostProcessConfig::for_language(if lang.eq_ignore_ascii_case("auto") {
        "en"
    } else {
        &lang
    });

    let resolve = |density: TextDensity| {
        let mut cfg = base.clone();
        cfg.apply_density(density);
        cfg.max_chars_per_line
    };

    DensityCharLimits {
        less: resolve(TextDensity::Less),
        standard: resolve(TextDensity::Standard),
        more: resolve(TextDensity::More),
    }
}

#[cfg(test)]
#[test]
fn concurrent_job_cannot_clear_cancellation() {
    let active = tokio::sync::Mutex::new(());
    let cancelled = Mutex::new(false);
    let job = begin_transcription_job(&active, &cancelled).unwrap();
    *cancelled.lock().unwrap() = true;

    assert!(begin_transcription_job(&active, &cancelled).is_err());
    assert!(*cancelled.lock().unwrap());

    drop(job);
    let _next = begin_transcription_job(&active, &cancelled).unwrap();
    assert!(!*cancelled.lock().unwrap());
}

#[cfg(test)]
mod section_tests {
    use super::*;

    #[test]
    fn a_section_is_heard_with_what_is_around_it() {
        let section = Section::new(25.0, 28.0, "auto").unwrap();
        assert_eq!((section.from, section.to), (15.0, 38.0));
        assert_eq!(section.range, Span::new(10.0, 13.0));
        assert_eq!((section.automatic, section.forced), (true, None));
        // Near the start there is less to hear.
        let section = Section::new(-0.5, 2.0, "parakeet").unwrap();
        assert_eq!((section.from, section.range), (0.0, Span::new(0.0, 2.0)));
        assert_eq!(section.forced, Some(Forced::Parakeet));
        assert_eq!(Section::new(1.0, 2.0, "base").unwrap().forced, Some(Forced::Whisper));
    }

    #[test]
    fn other_models_get_the_section_alone() {
        let section = Section::new(25.0, 28.0, "large-v3").unwrap();
        assert_eq!((section.from, section.to, section.automatic), (25.0, 28.0, false));
    }

    #[test]
    fn impossible_sections_are_refused() {
        for (start, end) in [(5.0, 5.0), (6.0, 5.0), (-3.0, -1.0), (f64::NAN, 5.0), (0.0, f64::INFINITY)] {
            assert!(Section::new(start, end, "auto").is_err_and(|e| e.starts_with("bad_range: ")), "{start} {end}");
        }
    }

    #[test]
    fn times_are_rounded_to_the_closest_millisecond() {
        assert_eq!(round_ms(1.0006), 1.001);
        assert_eq!(round_ms(1.2999999), 1.3);
    }

    #[test]
    fn options_reach_the_engine() {
        let options: FrontendTranscribeOptions = serde_json::from_value(serde_json::json!({
            "audioPath": "a.wav", "model": "auto", "offset": 3600.0, "lang": "auto",
            "languageMode": "multi", "allowedLanguages": ["es", "en"],
            "vad": { "startPadMs": 300 }, "maxSpeakers": 0, "customPrompt": "Neiva, Huila",
            "translate": false, "targetLanguage": "en", "allowDownload": true,
        }))
        .unwrap();
        assert!(!options.allow_download, "the interface can't switch downloads on this way");
        let engine = options.engine_options();
        assert_eq!(engine.offset, Some(3600.0));
        assert_eq!(engine.language_mode, LanguageMode::Multi);
        assert_eq!(engine.allowed_languages, ["es", "en"]);
        assert_eq!(engine.vad, Some(VadSettings { start_pad_ms: 300, ..Default::default() }));
        assert_eq!((engine.max_speakers, engine.translate_target.as_deref()), (None, None));
        assert_eq!(engine.advanced.unwrap().keywords.unwrap(), ["Neiva", "Huila"]);
        let config = options.engine_config("models".into());
        assert_eq!((config.use_gpu, config.allow_download), (Some(false), false));
    }
}

#[cfg(test)]
mod ensure_models_wire_format_tests {
    use super::{EnsureModelsRequest, EnsureModelsResponse};

    // The frontend (`EnsureModelsRequest` / `EnsureModelsResponse` in src/types.ts) uses
    // these exact camelCase names. A mismatch deserializes silently to `None`.
    #[test]
    fn request_reads_camel_case_fields() {
        let request: EnsureModelsRequest = serde_json::from_value(serde_json::json!({
            "model": "small",
            "enableVad": true,
            "enableDiarize": true,
            "enableForcedAlignment": false,
            "maxSpeakers": 9,
            "diarizeBackend": "pyannote",
        }))
        .unwrap();
        assert_eq!(request.enable_vad, Some(true));
        assert_eq!(request.enable_diarize, Some(true));
        assert_eq!(request.enable_forced_alignment, Some(false));
        assert_eq!(request.max_speakers, Some(9));
        assert_eq!(request.diarize_backend.as_deref(), Some("pyannote"));
    }

    #[test]
    fn response_writes_camel_case_fields() {
        let response = EnsureModelsResponse {
            asr_model_path: "asr".into(),
            vad_model_path: Some("vad".into()),
            diarize_segment_path: Some("seg".into()),
            diarize_embedding_path: Some("emb".into()),
            diarize_sortformer_path: Some("sortformer".into()),
            aligner_dir: Some("aligner".into()),
        };
        let json = serde_json::to_value(&response).unwrap();
        for key in [
            "asrModelPath",
            "vadModelPath",
            "diarizeSegmentPath",
            "diarizeEmbeddingPath",
            "diarizeSortformerPath",
            "alignerDir",
        ] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
    }
}
