# Transcription Engine

Local speech recognition, speaker detection and subtitle formatting for AutoSubs. It does not depend on DaVinci Resolve or Tauri.

## Quickstart

```rust
use std::sync::Arc;
use transcription_engine::{
    Callbacks, CaptionOptions, Engine, EngineConfig, TranscribeOptions, TranscribeOutput,
};

#[tokio::main]
async fn main() -> eyre::Result<()> {
    transcription_engine::install_logging_hooks();

    let mut engine = Engine::new(EngineConfig {
        cache_dir: "models".into(),
        allow_download: true, // Off by default: then a missing model is an error.
        ..Default::default()
    });
    let options = TranscribeOptions { model: "auto".into(), ..Default::default() };
    let callbacks = Callbacks {
        progress: Some(Arc::new(|percent, stage, label| println!("{label}: {percent}% ({stage:?})"))),
        new_segment_callback: Some(Arc::new(|_, segment, _| println!("{}", segment.text))),
        ..Default::default()
    };

    // 16 kHz mono 16-bit WAV.
    let TranscribeOutput { segments, formatted_segments, language, review_spans, .. } =
        engine.transcribe_audio("audio.wav", options, &CaptionOptions::default(), Some(callbacks)).await?;
    println!("{} segments, {} captions, language {language}", segments.len(), formatted_segments.len());
    println!("{} stretches of speech without text", review_spans.len());
    Ok(())
}
```

`examples/transcribe.rs` is the same with command line options.

## Models

- `auto` detects the language with Whisper base and writes with Parakeet, or with Whisper base when Parakeet doesn't know the language or its text doesn't hold up. See `src/auto/` and `docs/local-subtitles-design.md`.
- Every other model of `models.json` runs on its own through `src/engines/`.
- The path of an imported whisper.cpp model goes in `EngineConfig::asr_model_path`.

## Output

- `segments` are as recognised. `format_captions` turns them into `formatted_segments` and can do it again with another `CaptionOptions`, without transcribing.
- `language` is the language the text is in.
- An empty transcript means that nobody speaks.
- `translate_target` asks the model itself to translate: Whisper into English, Canary between its languages. If it can't, the text stays in the language spoken and `translation_error` is `unsupported_pair`.
- `detected_languages`, `review_spans`, `warnings` and `Segment::asr` are filled in by `auto`.
