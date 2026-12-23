use crate::auto::{self, AutoModels, AutoOptions, DetectedLanguage, Hooks, ReviewSpan, Stage, Turn};
use crate::captions::{format_captions, CaptionOptions};
use crate::ggml_header::WhisperHeader;
use crate::manifest::{self, Engine as ModelEngine};
use crate::post_process::vad_snap::{extract_vad_intervals, snap_timestamps_to_vad, VadSnapConfig};
use crate::types::{Callbacks, DiarizeBackend, LabeledProgressFn, ProgressType, Segment, SegmentStage, SpeechSegment};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub cache_dir: PathBuf,              // Cache directory for downloaded models
    /// Download the models that are missing. Off unless the person agreed to it;
    /// then a missing model is an error.
    pub allow_download: bool,
    pub enable_dtw: Option<bool>, // Enable DTW for better word timestamps - this will disable flash attention
    pub enable_flash_attn: Option<bool>, // Enable flash attention for faster inference (works best for larger models)
    pub use_gpu: Option<bool>,           // Enable GPU acceleration
    pub gpu_device: Option<i32>,         // GPU device id, default 0
    pub vad_model_path: Option<String>,  // Path to Voice Activity Detection (VAD) model
    pub diarize_segment_model_path: Option<String>, // Optional path to diarization segmentation model; if None, it will be downloaded
    pub diarize_embedding_model_path: Option<String>, // Optional path to diarization embedding model; if None, it will be downloaded
    pub diarize_sortformer_model_path: Option<String>, // Optional path to the Sortformer diarization model; if None, it will be downloaded
    pub aligner_model_dir: Option<String>,
    pub asr_model_path: Option<String>, // Optional pre-resolved ASR model path
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            cache_dir: "./cache".into(),
            allow_download: false,
            enable_dtw: Some(true),
            enable_flash_attn: Some(false),
            use_gpu: Some(true),
            gpu_device: None,
            vad_model_path: None,
            diarize_segment_model_path: None,
            diarize_embedding_model_path: None,
            diarize_sortformer_model_path: None,
            aligner_model_dir: None,
            asr_model_path: None,
        }
    }
}

type Cancel<'a> = Option<&'a (dyn Fn() -> bool + Send + Sync)>;

/// Split the audio by who speaks. Empty when nobody was told apart.
async fn find_speakers(
    models: &crate::model_manager::ModelManager,
    cfg: &EngineConfig,
    audio_samples: &[i16],
    options: &crate::TranscribeOptions,
    progress: Option<&LabeledProgressFn>,
    speakers_identified: Option<&crate::types::SpeakersIdentifiedFn>,
    is_cancelled: Cancel<'_>,
) -> eyre::Result<Vec<SpeechSegment>> {
    let resolved = DiarizeBackend::resolve(options.diarize_backend, options.max_speakers);
    tracing::info!("diarization backend: {resolved:?}");
    let backend = match resolved {
        DiarizeBackend::Sortformer => diarize::DiarizeBackend::Sortformer {
            model_path: match &cfg.diarize_sortformer_model_path {
                Some(path) => PathBuf::from(path),
                None => models.ensure_diarize_sortformer_model(progress, is_cancelled).await?,
            },
        },
        DiarizeBackend::Pyannote => {
            let (segment_model_path, embedding_model_path) = match (
                &cfg.diarize_segment_model_path,
                &cfg.diarize_embedding_model_path,
            ) {
                (Some(seg), Some(emb)) => (PathBuf::from(seg), PathBuf::from(emb)),
                _ => models.ensure_diarize_models(progress, is_cancelled).await?,
            };
            diarize::DiarizeBackend::Pyannote {
                segment_model_path,
                embedding_model_path,
            }
        }
    };

    let threshold = options
        .advanced
        .as_ref()
        .and_then(|a| a.diarize_threshold)
        .unwrap_or(0.5);
    let diarize_options = diarize::DiarizeOptions {
        backend,
        threshold,
        max_speakers: match options.max_speakers {
            Some(0) | None => usize::MAX,
            Some(n) => n,
        },
    };

    let diarize_progress = |pct| {
        if let Some(callback) = progress {
            callback(pct, ProgressType::Analyze, "progressSteps.analyze.diarize");
        }
    };
    let diarize_progress_callback =
        progress.map(|_| &diarize_progress as &diarize::ProgressFn<'_>);

    let diarized = diarize::diarize(
        audio_samples,
        16000,
        &diarize_options,
        diarize_progress_callback,
        is_cancelled,
    )?;

    // Report how many distinct speakers were actually found so the UI can say
    // "3 speakers" instead of just "Identifying speakers". Unassigned segments
    // ("?") are not a speaker and must not inflate the count.
    if let Some(cb) = speakers_identified {
        let distinct: std::collections::BTreeSet<&str> = diarized
            .iter()
            .filter_map(|segment| segment.speaker_id.as_deref())
            .filter(|id| *id != "?")
            .collect();
        cb(distinct.len());
    }

    Ok(diarized)
}

/// The stretches of speech to recognise. Empty when nobody speaks: then there
/// is nothing to write, and inventing text for noise or music helps no one.
async fn prepare_speech_segments(
    models: &crate::model_manager::ModelManager,
    cfg: &EngineConfig,
    audio_samples: &[i16],
    options: &crate::TranscribeOptions,
    cb: &Callbacks,
) -> eyre::Result<Vec<SpeechSegment>> {
    let progress = cb.progress.as_deref();
    let is_cancelled = cb.is_cancelled.as_deref();
    if options.enable_diarize.unwrap_or(false) {
        let found = find_speakers(
            models,
            cfg,
            audio_samples,
            options,
            progress,
            cb.speakers_identified.as_deref(),
            is_cancelled,
        )
        .await?;
        if !found.is_empty() {
            return Ok(found);
        }
        tracing::warn!("no speaker was found; looking for speech without telling speakers apart");
    }
    if !options.enable_vad.unwrap_or(false) {
        return Ok(vec![SpeechSegment {
            start: 0.0,
            end: audio_samples.len() as f64 / 16000.0,
            samples: audio_samples.to_vec(),
            speaker_id: None,
        }]);
    }

    let vad_model_path = match &cfg.vad_model_path {
        Some(path) => PathBuf::from(path),
        None => models.ensure_vad_model(progress, is_cancelled).await?,
    };
    if let Some(callback) = progress {
        callback(0, ProgressType::Analyze, "progressSteps.analyze.vad");
    }
    let vad_start = std::time::Instant::now();
    let settings = options.vad.unwrap_or(crate::vad::WHOLE_PHRASES).limited();
    let speech_segments =
        crate::vad::get_segments(&vad_model_path.to_string_lossy(), audio_samples, &settings)?;
    tracing::info!(
        "VAD: detected {} speech segment(s) in {:.2}s",
        speech_segments.len(),
        vad_start.elapsed().as_secs_f64()
    );
    if let Some(callback) = progress {
        callback(100, ProgressType::Analyze, "progressSteps.analyze.vad");
    }
    Ok(speech_segments)
}

/// Whether a model can turn speech in `from` into text in `target` by itself.
fn translates(engine: ModelEngine, model: &str, from: &str, target: &str) -> bool {
    if from == target {
        return false;
    }
    match engine {
        // large-v3-turbo was trained without translating: asked to, it
        // transcribes. The `.en` models know a single language.
        ModelEngine::Whisper => {
            target == "en" && !model.starts_with("large-v3-turbo") && !model.ends_with(".en")
        }
        ModelEngine::Canary => crate::engines::canary::canary_supports_translation(from, target),
        _ => false,
    }
}

/// Set on the output when a translation was asked for that no local model does.
pub const UNSUPPORTED_PAIR: &str = "unsupported_pair";

fn align_segments(
    aligner_dir: &std::path::Path,
    audio_samples: &[i16],
    segments: &mut [Segment],
    language: Option<&str>,
    user_offset: f64,
    progress: Option<&LabeledProgressFn>,
    new_segment: Option<&crate::types::NewSegmentFn>,
    is_cancelled: Option<&(dyn Fn() -> bool + Send + Sync)>,
) -> eyre::Result<()> {
    let mut aligner = crate::align::Aligner::load(aligner_dir)?;
    let audio_duration = audio_samples.len() as f64 / 16_000.0;
    let eligible = segments
        .iter()
        .filter(|segment| !segment.text.trim().is_empty())
        .count();
    let mut completed = 0usize;
    if let Some(callback) = progress {
        callback(
            if eligible == 0 { 100 } else { 0 },
            crate::ProgressType::Refine,
            "progressSteps.refine",
        );
    }

    // Enumerate before filtering so the original segment index survives — the UI
    // needs it to address the right card when the refined timings arrive.
    for (index, segment) in segments
        .iter_mut()
        .enumerate()
        .filter(|(_, segment)| !segment.text.trim().is_empty())
    {
        if is_cancelled.is_some_and(|cancelled| cancelled()) {
            eyre::bail!("Transcription cancelled");
        }
        let audio_start = (segment.start - user_offset - 0.25).clamp(0.0, audio_duration);
        let audio_end = (segment.end - user_offset + 0.25).clamp(audio_start, audio_duration);
        let sample_start = (audio_start * 16_000.0).floor() as usize;
        let sample_end = ((audio_end * 16_000.0).ceil() as usize).min(audio_samples.len());
        let result = aligner.align_words(
            &audio_samples[sample_start..sample_end],
            &segment.text,
            language,
            is_cancelled,
        );
        match result {
            Ok(mut words) if !words.is_empty() => {
                let shift = audio_start + user_offset;
                let mut previous_end = segment.start;
                for word in &mut words {
                    word.start = (word.start + shift).clamp(segment.start, segment.end);
                    word.end = (word.end + shift).clamp(word.start, segment.end);
                    word.start = word.start.max(previous_end).min(word.end);
                    previous_end = word.end;
                }
                segment.words = Some(words);
                // Only emit when timings were genuinely refined. The fallback
                // branches below keep the existing estimates, so emitting there
                // would make the UI animate a change that did not happen.
                if let Some(cb) = new_segment {
                    cb(index, segment, crate::types::SegmentStage::Align);
                }
            }
            Ok(_) => tracing::warn!(
                segment_start = segment.start,
                segment_end = segment.end,
                "forced alignment produced no words; retaining existing timestamps"
            ),
            Err(error) => {
                if is_cancelled.is_some_and(|cancelled| cancelled()) {
                    eyre::bail!("Transcription cancelled");
                }
                tracing::warn!(
                    segment_start = segment.start,
                    segment_end = segment.end,
                    error = %error,
                    "forced alignment failed for segment; retaining existing timestamps"
                );
            }
        }
        completed += 1;
        if let Some(callback) = progress {
            let percent = if eligible == 0 {
                100
            } else {
                (completed * 100 / eligible) as i32
            };
            callback(percent, crate::ProgressType::Refine, "progressSteps.refine");
        }
    }
    Ok(())
}

pub struct TranscribeOutput {
    /// Engine output before formatting, with untouched word data.
    pub segments: Vec<Segment>,
    /// Display-ready segments (line wrapping and content formatting applied).
    pub formatted_segments: Vec<Segment>,
    /// Language the segments are in.
    pub language: String,
    /// End of the decoded media on the same timeline as the segments.
    pub media_end: f64,
    /// [`UNSUPPORTED_PAIR`] when a translation was asked for that this model
    /// can't do. The segments are then in the language that was spoken.
    pub translation_error: Option<String>,
    /// The languages heard, most speech first (automatic model only).
    pub detected_languages: Vec<DetectedLanguage>,
    /// Speech without text that a person has to look at (automatic model only).
    pub review_spans: Vec<ReviewSpan>,
    /// Codes of what went differently than asked for.
    pub warnings: Vec<String>,
}

/// What recognising gives, before the captions are laid out.
#[derive(Default)]
struct Recognised {
    segments: Vec<Segment>,
    language: String,
    translation_error: Option<String>,
    languages: Vec<DetectedLanguage>,
    review: Vec<ReviewSpan>,
    warnings: Vec<String>,
}

pub struct Engine {
    cfg: EngineConfig,
    models: crate::model_manager::ModelManager,
}

impl Engine {
    pub fn new(cfg: EngineConfig) -> Self {
        Self {
            models: crate::model_manager::ModelManager::new(cfg.cache_dir.clone())
                .with_downloads(cfg.allow_download),
            cfg,
        }
    }

    /// Ensure all models required for the given options are downloaded and
    /// return an `EngineConfig` with the resolved model paths filled in.
    /// This is the backend entry point for the "Prepare" phase so the UI can
    /// pre-download models while audio is being exported/normalised.
    pub async fn prepare_models(
        &self,
        options: &crate::TranscribeOptions,
        progress: Option<&LabeledProgressFn>,
        is_cancelled: Option<&(dyn Fn() -> bool + Send + Sync)>,
    ) -> eyre::Result<EngineConfig> {
        let mut cfg = self.cfg.clone();

        // ASR model
        let model_entry = manifest::get(&options.model);
        let asr_path = match model_entry {
            Some(entry) => {
                if let Some(p) = &cfg.asr_model_path {
                    PathBuf::from(p)
                } else {
                    self.models.ensure_model(entry, progress, is_cancelled).await?
                }
            }
            None => {
                if let Some(p) = &cfg.asr_model_path {
                    // An imported model file, used in place.
                    let path = PathBuf::from(p);
                    if !path.is_file() {
                        eyre::bail!("Whisper model path does not exist: {}", p);
                    }
                    path
                } else {
                    self.models.ensure_whisper_model(&options.model, progress, is_cancelled).await?
                }
            }
        };
        cfg.asr_model_path = Some(asr_path.to_string_lossy().to_string());

        // VAD model (always used unless explicitly disabled)
        if options.enable_vad.unwrap_or(true) && cfg.vad_model_path.is_none() {
            let vad_path = self.models.ensure_vad_model(progress, is_cancelled).await?;
            cfg.vad_model_path = Some(vad_path.to_string_lossy().to_string());
        }

        // Diarization models
        if options.enable_diarize.unwrap_or(false) {
            match DiarizeBackend::resolve(options.diarize_backend, options.max_speakers) {
                DiarizeBackend::Sortformer => {
                    if cfg.diarize_sortformer_model_path.is_none() {
                        let path = self.models.ensure_diarize_sortformer_model(progress, is_cancelled).await?;
                        cfg.diarize_sortformer_model_path = Some(path.to_string_lossy().to_string());
                    }
                }
                DiarizeBackend::Pyannote => {
                    if cfg.diarize_segment_model_path.is_none() || cfg.diarize_embedding_model_path.is_none() {
                        let (seg_path, emb_path) = self.models.ensure_diarize_models(progress, is_cancelled).await?;
                        cfg.diarize_segment_model_path = Some(seg_path.to_string_lossy().to_string());
                        cfg.diarize_embedding_model_path = Some(emb_path.to_string_lossy().to_string());
                    }
                }
            }
        }

        // Aligner model
        if options.enable_forced_alignment.unwrap_or(false) && cfg.aligner_model_dir.is_none() {
            let aligner_dir = self.models.ensure_aligner_model(progress, is_cancelled).await?;
            cfg.aligner_model_dir = Some(aligner_dir.to_string_lossy().to_string());
        }

        Ok(cfg)
    }

    pub async fn transcribe_audio(
        &mut self,
        audio_path: &str,
        options: crate::TranscribeOptions,
        captions: &CaptionOptions,
        cb: Option<Callbacks>,
    ) -> eyre::Result<TranscribeOutput> {
        if !std::path::Path::new(audio_path).exists() {
            eyre::bail!("audio file doesn't exist");
        }
        self.transcribe_samples(crate::audio::read_wav(audio_path)?, options, captions, cb).await
    }

    /// `samples` are 16 kHz mono.
    pub async fn transcribe_samples(
        &mut self,
        samples: Vec<i16>,
        options: crate::TranscribeOptions,
        captions: &CaptionOptions,
        cb: Option<Callbacks>,
    ) -> eyre::Result<TranscribeOutput> {
        let cb = cb.unwrap_or_default();
        if samples.is_empty() {
            eyre::bail!("audio file contains no samples");
        }
        let started = std::time::Instant::now();
        let seconds = samples.len() as f64 / 16_000.0;
        let media_end = options.offset.unwrap_or(0.0) + seconds;
        tracing::info!("transcribing {seconds:.2}s of audio with model {}", options.model);

        // Models that aren't in the manifest are Whisper files the user imported.
        let entry = manifest::get(&options.model);
        let mut found = if entry.is_some_and(|e| e.is_composite()) {
            self.recognise_automatically(&samples, &options, &cb).await?
        } else {
            let kind = entry.map_or(ModelEngine::Whisper, |e| e.engine);
            self.recognise_with_model(kind, samples, options, &cb).await?
        };
        number_speakers(&mut found.segments);

        // `segments` stay as recognised so the captions can be laid out again
        // later without transcribing.
        if let Some(callback) = cb.progress.as_deref() {
            callback(0, ProgressType::Finish, "progressSteps.finish");
        }
        let formatted_segments =
            format_captions(&found.segments, &found.language, media_end, captions).map_err(|e| eyre::eyre!(e))?;
        if let Some(callback) = cb.progress.as_deref() {
            callback(100, ProgressType::Finish, "progressSteps.finish");
        }

        let elapsed = started.elapsed().as_secs_f64();
        tracing::info!(
            "transcription complete: {seconds:.2}s of audio in {elapsed:.2}s ({:.2}x speed)",
            seconds / elapsed.max(1e-9)
        );
        Ok(TranscribeOutput {
            segments: found.segments,
            formatted_segments,
            language: found.language,
            media_end,
            translation_error: found.translation_error,
            detected_languages: found.languages,
            review_spans: found.review,
            warnings: found.warnings,
        })
    }

    /// The automatic model: the language decides which engine writes.
    async fn recognise_automatically(
        &mut self,
        samples: &[i16],
        options: &crate::TranscribeOptions,
        cb: &Callbacks,
    ) -> eyre::Result<Recognised> {
        let paths = self.models.ensure_auto_model(cb.progress.as_deref(), cb.is_cancelled.as_deref()).await?;
        let models = AutoModels { parakeet: paths.parakeet_dir, whisper: paths.whisper_model, vad: paths.vad_model };

        let mut turns = Vec::new();
        if options.enable_diarize.unwrap_or(false) {
            let speech = find_speakers(
                &self.models,
                &self.cfg,
                &levelled(samples),
                options,
                cb.progress.as_deref(),
                cb.speakers_identified.as_deref(),
                cb.is_cancelled.as_deref(),
            )
            .await?;
            turns = speech
                .into_iter()
                .filter_map(|s| {
                    let speaker = s.speaker_id.filter(|id| id != "?")?;
                    Some(Turn { span: auto::Span::new(s.start, s.end), speaker })
                })
                .collect();
        }

        let advanced = options.advanced.clone().unwrap_or_default();
        let auto_options = AutoOptions {
            language: options.lang.clone().filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("auto")),
            mode: options.language_mode,
            allowed: options.allowed_languages.clone(),
            vad: options.vad.unwrap_or_default().limited(),
            use_gpu: self.cfg.use_gpu.unwrap_or(false),
            gpu_device: self.cfg.gpu_device,
            keywords: advanced.keywords.unwrap_or_default(),
            prompt: advanced.init_prompt,
            forced: options.forced_engine,
            range: options.range,
            turns,
        };
        let offset = options.offset.unwrap_or(0.0);
        let progress = |stage: Stage, done: f64| {
            let (kind, label) = match stage {
                Stage::Speech => (ProgressType::Analyze, "progressSteps.analyze.vad"),
                Stage::Language => (ProgressType::Analyze, "progressSteps.analyze.language"),
                Stage::Loading => (ProgressType::Analyze, "progressSteps.analyze.loading"),
                Stage::Text => (ProgressType::Transcribe, "progressSteps.transcribe"),
            };
            if let Some(callback) = cb.progress.as_deref() {
                callback((done * 100.0).round() as i32, kind, label);
            }
        };
        let segment = |index: usize, segment: &Segment| {
            if let Some(callback) = cb.new_segment_callback.as_deref() {
                let mut segment = segment.clone();
                shift(&mut segment, offset);
                callback(index, &segment, SegmentStage::Transcribe);
            }
        };
        let hooks =
            Hooks { progress: Some(&progress), segment: Some(&segment), cancelled: cb.is_cancelled.clone() };
        let mut out = auto::transcribe(samples, &models, &auto_options, &hooks)?;

        out.segments.iter_mut().for_each(|s| shift(s, offset));
        for span in &mut out.review {
            span.start += offset;
            span.end += offset;
        }
        let language = out
            .languages
            .first()
            .map(|d| d.language.clone())
            .or(auto_options.language)
            .unwrap_or_else(|| "auto".to_string());
        // The parts of this model only write what is said.
        let translation_error = options
            .translate_target
            .as_ref()
            .filter(|target| **target != language)
            .map(|_| UNSUPPORTED_PAIR.to_string());
        Ok(Recognised {
            segments: out.segments,
            language,
            translation_error,
            languages: out.languages,
            review: out.review,
            warnings: out.warnings,
        })
    }

    /// Any model the user picked by name.
    async fn recognise_with_model(
        &mut self,
        engine_kind: ModelEngine,
        samples: Vec<i16>,
        mut options: crate::TranscribeOptions,
        cb: &Callbacks,
    ) -> eyre::Result<Recognised> {
        let progress = cb.progress.as_deref();
        let is_cancelled = cb.is_cancelled.as_deref();

        // A path resolved by `prepare_models`, or a file the user imported, is
        // used as it is.
        let model_path = match (&self.cfg.asr_model_path, manifest::get(&options.model)) {
            (Some(path), _) => {
                let path = PathBuf::from(path);
                if !path.exists() {
                    eyre::bail!("ASR model path does not exist: {}", path.display());
                }
                path
            }
            (None, Some(entry)) => self.models.ensure_model(entry, progress, is_cancelled).await?,
            (None, None) => self.models.ensure_whisper_model(&options.model, progress, is_cancelled).await?,
        };

        let samples = levelled(&samples);
        let speech_segments =
            prepare_speech_segments(&self.models, &self.cfg, &samples, &options, cb).await?;
        let from_lang = options.lang.clone().unwrap_or_else(|| "auto".to_string());
        if speech_segments.is_empty() {
            tracing::info!("nobody speaks in this audio");
            return Ok(Recognised { language: from_lang, ..Default::default() });
        }

        // Extract VAD intervals for post-processing timestamp correction.
        // Shifted by the same user offset the engines bake into emitted
        // timestamps so both share one timeline.
        let user_offset = options.offset.unwrap_or(0.0);
        let vad_intervals = extract_vad_intervals(&speech_segments, user_offset);

        // The name of an imported file says nothing, and what is in it does.
        let base = match manifest::get(&options.model) {
            Some(_) => None,
            None => WhisperHeader::read(&model_path).ok().and_then(|header| header.base_model()),
        };
        let wanted = options.translate_target.take();
        options.translate_target = wanted
            .clone()
            .filter(|target| translates(engine_kind, base.unwrap_or(&options.model), &from_lang, target));
        let native_target = options.translate_target.clone();
        let enable_forced_alignment = options.enable_forced_alignment.unwrap_or(false);

        let mut engine_cfg = self.cfg.clone();
        // DTW costs a chunk of memory and forces flash attention off. Forced
        // alignment recomputes the word times from the audio, so it isn't needed then.
        if enable_forced_alignment && native_target.is_none() {
            engine_cfg.enable_dtw = Some(false);
        }
        let engine_cancellation = cb
            .is_cancelled
            .clone()
            .map(|cancelled| Box::new(move || cancelled()) as Box<dyn Fn() -> bool + Send + Sync>);
        let (mut segments, detected_lang) = crate::engines::run_engine(
            engine_kind,
            model_path.as_path(),
            speech_segments,
            &options,
            native_target.as_deref(),
            &engine_cfg,
            progress,
            cb.new_segment_callback.as_deref(),
            engine_cancellation,
        )
        .await?;
        let effective_lang = detected_lang.unwrap_or(from_lang);

        let has_native_word_timestamps = matches!(
            engine_kind,
            ModelEngine::Parakeet | ModelEngine::SenseVoice
        );
        let align = enable_forced_alignment && native_target.is_none() && !has_native_word_timestamps;
        if align {
            if is_cancelled.is_some_and(|cancelled| cancelled()) {
                eyre::bail!("Transcription cancelled");
            }
            let aligner_dir = match &self.cfg.aligner_model_dir {
                Some(path) => {
                    let path = PathBuf::from(path);
                    for required in [
                        "onnx/model_int8.onnx",
                        "vocab.json",
                        "config.json",
                        "preprocessor_config.json",
                    ] {
                        if !path.join(required).is_file() {
                            eyre::bail!("Aligner model directory is missing {required}");
                        }
                    }
                    path
                }
                None => self.models.ensure_aligner_model(progress, is_cancelled).await?,
            };
            align_segments(
                &aligner_dir,
                &samples,
                &mut segments,
                Some(&effective_lang),
                user_offset,
                progress,
                cb.new_segment_callback.as_deref(),
                is_cancelled,
            )?;
        } else if enable_forced_alignment {
            if has_native_word_timestamps {
                tracing::info!(
                    "forced alignment skipped: {} provides native word-level timestamps",
                    options.model
                );
            } else {
                tracing::info!("forced alignment skipped because the text is a translation");
            }
        }

        // VAD-guided timestamp snapping: correct leading-edge drift, trailing
        // overhang, and word overlaps against the detected speech regions.
        // Only worthwhile for Whisper-derived word timings — forced alignment
        // recomputes word timings acoustically, and Parakeet/SenseVoice emit native
        // word timings; snapping those to coarse VAD bounds would only degrade them.
        if !has_native_word_timestamps && !align {
            snap_timestamps_to_vad(&mut segments, &vad_intervals, &VadSnapConfig::default());
        }

        let translation_error = wanted
            .filter(|target| native_target.is_none() && *target != effective_lang)
            .map(|_| UNSUPPORTED_PAIR.to_string());
        Ok(Recognised {
            segments,
            // The captions are laid out by the language of the text, not of the
            // speech: a Japanese video translated into English needs spaces.
            language: native_target.unwrap_or(effective_lang),
            translation_error,
            ..Default::default()
        })
    }

    pub async fn delete_whisper_model(&self, model_name: &str) -> eyre::Result<()> {
        self.models.delete_whisper_model(model_name)
    }

    /// List all cached models (Whisper, Moonshine, Parakeet) in the cache directory.
    /// Returns a vector of model names (e.g., "tiny", "base", "moonshine-tiny", "parakeet").
    pub fn list_cached_models(&self) -> eyre::Result<Vec<String>> {
        self.models.list_cached_models()
    }

    /// Delete a cached model by name. Handles Whisper, Moonshine, and Parakeet models.
    /// Returns true if successfully deleted, false if model doesn't exist or deletion failed.
    pub fn delete_cached_model(&self, model_name: &str) -> bool {
        self.models.delete_cached_model(model_name)
    }
}

/// Quiet speech raised to a normal level, so it is found and understood.
fn levelled(samples: &[i16]) -> Vec<i16> {
    auto::level(samples).into_iter().map(|s| (s * 32768.0).round() as i16).collect()
}

/// Numbers the speakers from 1 in the order in which they first say something.
/// The diarizer also counts voices that say no words, and the names and colours
/// go by position: with a number missing, a caption would get somebody else's.
fn number_speakers(segments: &mut [Segment]) {
    let mut known: Vec<String> = Vec::new();
    for segment in segments {
        let Some(id) = segment.speaker_id.as_deref().filter(|id| *id != "?") else { continue };
        let at = known.iter().position(|k| k == id).unwrap_or_else(|| {
            known.push(id.to_string());
            known.len() - 1
        });
        segment.speaker_id = Some((at + 1).to_string());
    }
}

fn shift(segment: &mut Segment, by: f64) {
    segment.start += by;
    segment.end += by;
    for word in segment.words.iter_mut().flatten() {
        word.start += by;
        word.end += by;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_models_that_can_are_asked_to_translate() {
        assert!(translates(ModelEngine::Whisper, "small", "auto", "en"));
        assert!(translates(ModelEngine::Whisper, "small", "es", "en"));
        assert!(!translates(ModelEngine::Whisper, "small", "en", "en"));
        assert!(!translates(ModelEngine::Whisper, "small", "en", "es"));
        assert!(!translates(ModelEngine::Whisper, "large-v3-turbo", "es", "en"));
        assert!(!translates(ModelEngine::Whisper, "base.en", "auto", "en"));
        assert!(translates(ModelEngine::Canary, "canary", "es", "de"));
        assert!(!translates(ModelEngine::Canary, "canary", "auto", "de"));
        assert!(!translates(ModelEngine::Parakeet, "parakeet", "es", "en"));
    }

    #[test]
    fn audio_at_a_normal_level_is_left_alone() {
        let loud: Vec<i16> = (0..48_000).map(|i| if i % 9_000 < 6_000 { ((i as f32 * 0.09).sin() * 12_000.0) as i16 } else { 3 }).collect();
        assert_eq!(levelled(&loud), loud);
        assert_eq!(levelled(&[i16::MIN, i16::MAX, 0, -1]), [i16::MIN, i16::MAX, 0, -1]);
    }

    #[test]
    fn speakers_are_numbered_without_gaps() {
        let mut segments: Vec<Segment> = [Some("3"), Some("?"), Some("1"), None, Some("3"), Some("5")]
            .into_iter()
            .map(|id| Segment {
                start: 0.0,
                end: 1.0,
                text: "a".into(),
                words: None,
                speaker_id: id.map(str::to_string),
                asr: None,
            })
            .collect();
        number_speakers(&mut segments);
        let ids: Vec<_> = segments.iter().map(|s| s.speaker_id.as_deref()).collect();
        assert_eq!(ids, [Some("1"), Some("?"), Some("2"), None, Some("1"), Some("3")]);
    }

    #[test]
    fn a_shift_moves_the_words_too() {
        let word = crate::types::WordTimestamp { text: " a".into(), start: 1.0, end: 1.5, probability: None };
        let mut segment =
            Segment { start: 1.0, end: 1.5, text: "a".into(), words: Some(vec![word]), speaker_id: None, asr: None };
        shift(&mut segment, 10.0);
        let word = &segment.words.as_ref().unwrap()[0];
        assert_eq!((segment.start, segment.end, word.start, word.end), (11.0, 11.5, 11.0, 11.5));
    }
}
