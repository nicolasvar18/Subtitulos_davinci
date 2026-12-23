//! Runs the automatic model on 16 kHz mono WAV files and writes one JSON file
//! with everything it decided. For measuring the engine; the app uses `cli`.
//!
//! auto <models dir> <output.json> [--multi] [--lang xx] [--allow a,b] [--terms "a, b"]
//!      [--engine parakeet|whisper] <wav>...

use eyre::{eyre, Result};
use std::path::PathBuf;
use std::time::Instant;
use transcription_engine::auto::{transcribe, AutoModels, AutoOptions, Forced, Hooks, LanguageMode, Stage};

fn find(root: &std::path::Path, name: &str) -> Result<PathBuf> {
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            if entry.file_name() == name {
                return Ok(path);
            }
            if path.is_dir() {
                open.push(path);
            }
        }
    }
    Err(eyre!("{name} not found under {}", root.display()))
}

fn main() -> Result<()> {
    transcription_engine::install_logging_hooks();
    let mut args = std::env::args().skip(1);
    let models = PathBuf::from(args.next().ok_or_else(|| eyre!("missing models dir"))?);
    let output = args.next().ok_or_else(|| eyre!("missing output"))?;
    let mut options = AutoOptions::default();
    let mut files = Vec::new();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| eyre!("missing value for {arg}"));
        match arg.as_str() {
            "--multi" => options.mode = LanguageMode::Multi,
            "--lang" => options.language = Some(value()?),
            "--allow" => options.allowed = value()?.split(',').map(String::from).collect(),
            "--gpu" => options.use_gpu = true,
            "--terms" => {
                let terms = value()?;
                options.keywords = transcription_engine::keyword_boost::parse_keywords(&terms);
                options.prompt = Some(terms);
            }
            "--engine" => {
                options.forced = Some(match value()?.as_str() {
                    "parakeet" => Forced::Parakeet,
                    "whisper" => Forced::Whisper,
                    other => return Err(eyre!("unknown engine {other}")),
                })
            }
            _ => files.push(arg),
        }
    }
    let models = AutoModels {
        parakeet: find(&models, "encoder-model.int8.onnx")?.parent().unwrap_or(&models).to_path_buf(),
        whisper: find(&models, "ggml-base.bin")?,
        vad: find(&models, "ggml-silero-v5.1.2.bin")?,
    };
    let mut all = Vec::new();
    for file in &files {
        let samples = transcription_engine::audio::read_wav(file)?;
        let started = Instant::now();
        let stages = std::cell::RefCell::new(Vec::<(String, f64)>::new());
        let progress = |stage: Stage, done: f64| {
            if done >= 1.0 {
                stages.borrow_mut().push((format!("{stage:?}"), started.elapsed().as_secs_f64()));
            }
        };
        let hooks = Hooks { progress: Some(&progress), ..Default::default() };
        let result = transcribe(&samples, &models, &options, &hooks)?;
        let took = started.elapsed().as_secs_f64();
        let secs = samples.len() as f64 / 16_000.0;
        eprintln!("{file}: {secs:.1} s in {took:.1} s, {:?}, {} segments", result.languages, result.segments.len());
        all.push(serde_json::json!({
            "file": file, "seconds": secs, "took": took, "stages": stages.into_inner(), "segments": result.segments,
            "languages": result.languages, "review": result.review, "warnings": result.warnings,
        }));
    }
    std::fs::write(output, serde_json::to_vec(&all)?)?;
    Ok(())
}
