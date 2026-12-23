//! Where speech starts and ends, before and after sharpening, as JSON.
//!
//! edges <vad model> <16 kHz mono wav>...
use transcription_engine::auto::{boundaries::{sharpen, Envelope}, level, Span};
use transcription_engine::vad::{detect_speech, VadSettings};

fn main() -> eyre::Result<()> {
    transcription_engine::install_logging_hooks();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut all = serde_json::Map::new();
    for file in &args[1..] {
        let audio = level(&transcription_engine::audio::read_wav(file)?);
        let raw: Vec<Span> =
            detect_speech(&args[0], &audio, &VadSettings::default())?.into_iter().map(|v| Span::new(v.start, v.end)).collect();
        let sharp = sharpen(&raw, &Envelope::new(&audio));
        let list: Vec<_> = raw.iter().zip(&sharp).map(|(r, s)| [r.start, s.start, r.end, s.end]).collect();
        all.insert(file.clone(), serde_json::json!(list));
    }
    println!("{}", serde_json::to_string(&all)?);
    Ok(())
}
