//! The two recognisers behind one interface.

use super::check::is_unspaced;
use super::chinese;
use super::SAMPLE_RATE;
use crate::engines::onnx::{load_on_device, OnnxEngine};
use crate::engines::parakeet::ParakeetEngine;
use crate::engines::whisper::{create_context, get_token_timestamps};
use crate::types::WordTimestamp;
use eyre::{eyre, Result};
use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
use whisper_rs::{FullParams, SamplingStrategy, WhisperState};

pub type Cancelled = Arc<dyn Fn() -> bool + Send + Sync>;

/// How whisper.cpp asks, while it works, whether to stop.
///
/// `FullParams::set_abort_callback_safe` of whisper-rs 0.16 is meant for this. It puts
/// the closure in a box and then calls the box as if it were the closure, which ends the
/// program in release builds.
///
/// # Safety
/// `cancelled` has to point to a [`Cancelled`].
unsafe extern "C" fn is_cancelled(cancelled: *mut c_void) -> bool {
    unsafe { (*cancelled.cast::<Cancelled>())() }
}

/// A recogniser that returns words with start, end and confidence.
pub trait AsrEngine {
    /// Name used in the `asr` metadata of a segment.
    fn name(&self) -> &'static str;

    /// Recognise 16 kHz mono audio. Times count from its first sample. A word
    /// that starts after a space keeps the space in front, as the rest of the
    /// app expects. Engines that cannot be told the language ignore it.
    fn transcribe(&mut self, samples: &[f32], language: &str) -> Result<Vec<WordTimestamp>>;

    /// Another reading of audio whose text came out wrong. `chance`, from 0 to 1, is how
    /// far it may go from what sounds most likely.
    fn transcribe_again(&mut self, samples: &[f32], language: &str, _chance: f32) -> Result<Vec<WordTimestamp>> {
        self.transcribe(samples, language)
    }
}

/// Something that can tell languages apart by ear.
pub trait LanguageListener {
    /// Probability of every language, in the order of [`languages`].
    fn probabilities(&mut self, samples: &[f32]) -> Result<Vec<f32>>;
}

/// Codes of the languages Whisper knows, in the order it reports them.
pub fn languages() -> Vec<&'static str> {
    (0..=whisper_rs::get_lang_max_id()).map(|id| whisper_rs::get_lang_str(id).unwrap_or("")).collect()
}

/// Languages of Parakeet TDT 0.6B v3.
pub const PARAKEET_LANGUAGES: [&str; 25] = [
    "bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt", "pl", "pt", "ro",
    "sk", "sl", "es", "sv", "ru", "uk",
];

pub struct ParakeetAsr(ParakeetEngine);

impl ParakeetAsr {
    pub fn load(model: &Path, keywords: &[String], use_gpu: bool, cancelled: Option<Cancelled>) -> Result<Self> {
        load_on_device(Some(use_gpu), || {
            ParakeetEngine::load_with_keywords(model, keywords, cancelled.clone())
        })
        .map(Self)
    }
}

impl AsrEngine for ParakeetAsr {
    fn name(&self) -> &'static str {
        "parakeet"
    }

    fn transcribe(&mut self, samples: &[f32], _language: &str) -> Result<Vec<WordTimestamp>> {
        let result = self.0.transcribe_chunk(samples)?;
        Ok(crate::engines::parakeet::parakeet_segments_to_words(result.segments.as_deref().unwrap_or(&[]), 0.0))
    }
}

pub struct WhisperAsr {
    state: WhisperState,
    threads: usize,
    prompt: Option<String>,
    cancelled: Option<Cancelled>,
}

impl WhisperAsr {
    /// Load the multilingual base model. A graphics card that fails to start
    /// is not an error: the processor takes over.
    pub fn load(model: &Path, use_gpu: bool, gpu_device: Option<i32>, prompt: Option<String>, cancelled: Option<Cancelled>) -> Result<Self> {
        let open = |gpu: bool| -> Result<WhisperState> {
            let context = create_context(model, "base", gpu_device.filter(|_| gpu), Some(gpu), Some(true), Some(false))?;
            context.create_state().map_err(|e| eyre!("Whisper could not start: {e}"))
        };
        let state = match open(use_gpu) {
            Err(error) if use_gpu => {
                tracing::warn!("Whisper could not use the graphics card ({error}); using the processor");
                open(false)?
            }
            other => other?,
        };
        // Whisper's threads wait for each other without resting. More than four
        // gain nothing, and on a busy computer the slowest one stops the rest.
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        Ok(Self { state, threads: (cores * 3 / 4).clamp(1, 4), prompt, cancelled })
    }

    fn read(&mut self, samples: &[f32], language: &str, sampling: SamplingStrategy, temperature: f32) -> Result<Vec<WordTimestamp>> {
        const MIN_SECS: f64 = 1.2;
        let mut params = FullParams::new(sampling);
        params.set_temperature(temperature);
        // The router decides what is worth a second reading. Left alone,
        // whisper.cpp reads doubtful speech up to six times and keeps the last.
        params.set_temperature_inc(0.0);
        params.set_language(Some(language));
        params.set_translate(false);
        // Text from the previous section would leak into this one.
        params.set_no_context(true);
        params.set_token_timestamps(true);
        params.set_suppress_blank(true);
        // Keeps "[Music]", "♪" and the like out of the text.
        params.set_suppress_nst(true);
        params.set_n_threads(self.threads as i32);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(prompt) = self.prompt.as_deref().or(default_prompt(language)) {
            params.set_initial_prompt(prompt);
        }
        let cancelled = self.cancelled.clone();
        if let Some(cancelled) = &cancelled {
            // SAFETY: only `full`, below, calls it, and `cancelled` is still there then.
            unsafe {
                params.set_abort_callback(Some(is_cancelled));
                params.set_abort_callback_user_data(std::ptr::from_ref(cancelled).cast_mut().cast());
            }
        }

        let secs = samples.len() as f64 / SAMPLE_RATE as f64;
        let mut padded = samples.to_vec();
        padded.resize(padded.len().max((MIN_SECS * SAMPLE_RATE as f64) as usize), 0.0);
        let outcome = self.state.full(params, &padded);
        if cancelled.is_some_and(|c| c()) {
            eyre::bail!("Transcription cancelled");
        }
        outcome.map_err(|e| eyre!("Whisper failed: {e}"))?;

        let mut words = Vec::new();
        for segment in self.state.as_iter() {
            let tokens = get_token_timestamps(&segment);
            words.extend(clean(group_words(tokens, language)));
        }
        words.retain(|w: &WordTimestamp| w.start < secs);
        let simplify = language == "zh" && !self.prompt.as_deref().is_some_and(chinese::has_traditional);
        for word in &mut words {
            word.end = word.end.min(secs).max(word.start);
            if simplify {
                word.text = chinese::simplified(&word.text);
            }
        }
        Ok(words)
    }
}

impl LanguageListener for WhisperAsr {
    fn probabilities(&mut self, samples: &[f32]) -> Result<Vec<f32>> {
        self.state.pcm_to_mel(samples, self.threads).map_err(|e| eyre!("Language detection failed: {e}"))?;
        let (_, probabilities) =
            self.state.lang_detect(0, self.threads).map_err(|e| eyre!("Language detection failed: {e}"))?;
        Ok(probabilities)
    }
}

impl AsrEngine for WhisperAsr {
    fn name(&self) -> &'static str {
        "whisper-base"
    }

    fn transcribe(&mut self, samples: &[f32], language: &str) -> Result<Vec<WordTimestamp>> {
        self.read(samples, language, SamplingStrategy::BeamSearch { beam_size: 5, patience: -1.0 }, 0.0)
    }

    /// Chance gets Whisper out of a loop.
    fn transcribe_again(&mut self, samples: &[f32], language: &str, chance: f32) -> Result<Vec<WordTimestamp>> {
        self.read(samples, language, SamplingStrategy::Greedy { best_of: 5 }, chance)
    }
}

/// Some words that settle the alphabet, since Whisper also writes Hindi in Latin or
/// Arabic letters, and Chinese in traditional characters. A prompt from the user takes
/// their place, so one in traditional characters asks for those.
fn default_prompt(language: &str) -> Option<&'static str> {
    match language {
        "zh" => Some("以下是普通话的句子。"),
        "hi" => Some("और, लेकिन, क्योंकि।"),
        _ => None,
    }
}

/// Join word pieces. Languages without spaces keep one entry per piece, which
/// is where a caption may be cut; only punctuation joins the piece before it.
fn group_words(tokens: Vec<WordTimestamp>, language: &str) -> Vec<WordTimestamp> {
    let unspaced = is_unspaced(language);
    let mut words: Vec<(WordTimestamp, f32, f32)> = Vec::new();
    for token in tokens {
        let p = token.probability.unwrap_or(0.0);
        let spoken = token.text.chars().any(char::is_alphanumeric);
        let opens = token.text.trim_start().starts_with(['「', '『', '（', '《', '“', '‘']);
        let joins = if unspaced { !spoken && !opens } else { !token.text.starts_with(' ') };
        match words.last_mut() {
            Some((word, sum, count)) if joins => {
                word.text.push_str(&token.text);
                // Punctuation says nothing about the end or the certainty of a word.
                if spoken {
                    word.end = token.end.max(word.end);
                    *sum += p;
                    *count += 1.0;
                }
            }
            _ => words.push((token, p, 1.0)),
        }
    }
    words
        .into_iter()
        .map(|(mut word, sum, count)| {
            word.probability = Some(sum / count);
            word
        })
        .collect()
}

/// Drop sound descriptions such as "[BLANK_AUDIO]", "(música)" or "*risas*".
/// A bracket that never closes is not a description, so its words stay.
fn clean(words: Vec<WordTimestamp>) -> Vec<WordTimestamp> {
    let closing = |text: &str| match text.chars().next()? {
        '[' => Some(']'),
        '(' => Some(')'),
        '（' => Some('）'),
        '【' => Some('】'),
        '*' => Some('*'),
        _ => None,
    };
    let mut out = Vec::with_capacity(words.len());
    let mut at = 0;
    while at < words.len() {
        let text = words[at].text.trim();
        let last = closing(text).and_then(|end| {
            if text.chars().skip(1).any(|c| c == end) {
                Some(at)
            } else {
                (at + 1..words.len()).find(|&i| words[i].text.contains(end))
            }
        });
        match last {
            Some(last) => at = last + 1,
            None => {
                if !text.chars().all(|c| matches!(c, '♪' | '♫' | '♬')) {
                    out.push(words[at].clone());
                }
                at += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn whisper_is_told_when_to_stop() {
        let stop = Arc::new(AtomicBool::new(false));
        let asked = stop.clone();
        let cancelled: Cancelled = Arc::new(move || asked.load(Ordering::Relaxed));
        let data = std::ptr::from_ref(&cancelled).cast_mut().cast();

        assert!(!unsafe { is_cancelled(data) });
        stop.store(true, Ordering::Relaxed);
        assert!(unsafe { is_cancelled(data) });
    }

    fn tokens(pieces: &[(&str, f64, f64, f32)]) -> Vec<WordTimestamp> {
        pieces
            .iter()
            .map(|&(t, start, end, p)| WordTimestamp { text: t.into(), start, end, probability: Some(p) })
            .collect()
    }
    fn joined(words: &[WordTimestamp]) -> String {
        words.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn pieces_become_words() {
        let words = group_words(tokens(&[(" Ho", 0.1, 0.2, 0.8), ("la", 0.2, 0.4, 0.6), (",", 0.4, 0.9, 0.1), (" mundo", 0.9, 1.3, 1.0)]), "es");
        assert_eq!(words.len(), 2);
        assert_eq!((words[0].text.as_str(), words[0].end), (" Hola,", 0.4));
        assert!((words[0].probability.unwrap() - 0.7).abs() < 1e-6);
    }

    #[test]
    fn languages_without_spaces_keep_the_pieces() {
        let words = group_words(tokens(&[("今日", 0.0, 0.3, 0.9), ("は", 0.3, 0.4, 0.8), ("、", 0.4, 0.9, 0.1), ("「", 0.9, 1.0, 0.5)]), "ja");
        assert_eq!(words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>(), ["今日", "は、", "「"]);
        assert_eq!((words[1].end, words[1].probability), (0.4, Some(0.8)));
    }

    #[test]
    fn sound_descriptions_are_removed() {
        let clean_text = |pieces: &[&str]| {
            let list: Vec<_> = pieces.iter().map(|p| (*p, 0.0, 0.1, 0.9)).collect();
            joined(&clean(tokens(&list)))
        };
        assert_eq!(clean_text(&[" [BLANK_AUDIO]"]), "");
        assert_eq!(clean_text(&[" Hola", " (música", " suave)", " amigos"]), " Hola amigos");
        assert_eq!(clean_text(&["♪", " *risas*", " Bien"]), " Bien");
        assert_eq!(clean_text(&[" Uno", " (dos", " tres"]), " Uno (dos tres");
    }

    #[test]
    fn every_parakeet_language_is_known_to_whisper() {
        let known = languages();
        assert!(PARAKEET_LANGUAGES.iter().all(|l| known.contains(l)));
        assert_eq!(known[0], "en");
    }
}
