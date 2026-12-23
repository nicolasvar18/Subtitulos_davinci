//! Language probabilities for windows of speech, to measure and tune the
//! language decision. Writes one JSON line per window.
//!
//! listen <models dir> <window secs> <output.jsonl> <16 kHz mono wav>...

use eyre::{eyre, Result};
use std::io::Write;
use std::path::PathBuf;
use transcription_engine::auto::{asr, asr::LanguageListener, language::Window, level, Span};
use transcription_engine::vad::{detect_speech, VadSettings};

fn main() -> Result<()> {
    transcription_engine::install_logging_hooks();
    let mut args = std::env::args().skip(1);
    let models = PathBuf::from(args.next().ok_or_else(|| eyre!("missing models dir"))?);
    let secs: f64 = args.next().ok_or_else(|| eyre!("missing window length"))?.parse()?;
    let mut out = std::fs::File::create(args.next().ok_or_else(|| eyre!("missing output"))?)?;
    let find = |name: &str| -> Result<PathBuf> {
        let mut open = vec![models.clone()];
        while let Some(dir) = open.pop() {
            for entry in std::fs::read_dir(&dir)?.flatten() {
                if entry.file_name() == name {
                    return Ok(entry.path());
                }
                if entry.path().is_dir() {
                    open.push(entry.path());
                }
            }
        }
        Err(eyre!("{name} not found"))
    };
    let vad = find("ggml-silero-v5.1.2.bin")?;
    let mut whisper = asr::WhisperAsr::load(&find("ggml-base.bin")?, false, None, None, None)?;
    let codes = asr::languages();
    for file in args {
        let audio = level(&transcription_engine::audio::read_wav(&file)?);
        let mut pieces: Vec<Span> = Vec::new();
        for voice in detect_speech(&vad.to_string_lossy(), &audio, &VadSettings::default())? {
            let (mut start, end) = (voice.start, voice.end);
            loop {
                let have: f64 = pieces.iter().map(Span::secs).sum();
                let stop = end.min(start + secs - have);
                pieces.push(Span::new(start, stop));
                if have + (stop - start) < secs - 1e-6 {
                    break;
                }
                let window = Window { pieces: std::mem::take(&mut pieces) };
                let probabilities = whisper.probabilities(&window.audio(&audio))?;
                let named: std::collections::BTreeMap<_, _> =
                    codes.iter().zip(&probabilities).filter(|(_, p)| **p > 1e-5).collect();
                writeln!(out, "{}", serde_json::json!({ "file": file, "start": window.start(), "end": window.end(), "secs": secs, "p": named }))?;
                start = stop;
                if end - start < 0.05 {
                    break;
                }
            }
        }
    }
    Ok(())
}
