//! Chooses the recogniser for each phrase and gives doubtful ones a second
//! chance: Parakeet once more with the audio around it and then Whisper, or
//! Whisper once more with the phrase alone. Voice that was skipped is heard on
//! its own.

use super::asr::{AsrEngine, LanguageListener, PARAKEET_LANGUAGES};
use super::check::{judge, without_loops, without_made_up, Problem, Verdict};
use super::sections::{same_word, Chunk, Span};
use super::SAMPLE_RATE;
use crate::types::WordTimestamp;
use eyre::Result;

/// Silence between two phrases that are judged apart.
const PHRASE_GAP_SECS: f64 = 0.5;
/// Extra audio on each side for the second try, and the most it may reach.
const CONTEXT_SECS: f64 = 8.0;
const MAX_CONTEXT_SECS: f64 = 29.0;
/// Audio around a phrase that Whisper hears on its own.
const WHISPER_PAD_SECS: f64 = 0.3;
/// Voice without a word for this long was skipped.
const SKIPPED_SECS: f64 = 1.0;
/// How far outside its phrase a word may be placed when more audio is heard.
const STRAY_SECS: f64 = 0.5;
/// Speech needed to ask the listener about one phrase, and how sure it has to be.
const LISTEN_SECS: f64 = super::language::MIN_DECIDE_SECS;
const LISTEN_CONFIDENCE: f32 = 0.6;
/// Confidence a text needs when nothing else says that somebody spoke: the
/// voice is not certain, or Parakeet heard no words in it. Whisper writes
/// "Thank you for watching!" over music with 0.5, and up to 0.7. Parakeet
/// writes "Mmm." over a sound effect with 0.63: a word or two say little.
const PARAKEET_ALONE: f32 = 0.6;
const FEW_WORDS_ALONE: f32 = 0.75;
const WHISPER_ALONE: f32 = 0.75;
/// The same for voice that was skipped, which may be somebody else in the room.
const SKIPPED_CONFIDENCE: f32 = 0.75;

/// Whisper does both jobs, so it is one object.
pub trait Whisperer: AsrEngine + LanguageListener {}
impl<T: AsrEngine + LanguageListener> Whisperer for T {}

/// Why a phrase was written by the engine that wrote it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Supported,
    Unsupported,
    ParakeetFailed,
    ParakeetKept,
    ParakeetUnavailable,
    Manual,
}

impl Reason {
    /// Stable code, listed in docs/local-subtitles-design.md.
    pub fn code(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Unsupported => "unsupported",
            Self::ParakeetFailed => "parakeet_failed",
            Self::ParakeetKept => "parakeet_kept",
            Self::ParakeetUnavailable => "parakeet_unavailable",
            Self::Manual => "manual",
        }
    }
}

/// The text of one phrase and how it came about. Times are absolute.
#[derive(Clone, Debug)]
pub struct Phrase {
    pub span: Span,
    pub words: Vec<WordTimestamp>,
    pub engine: &'static str,
    pub language: String,
    /// Set when the listener decided the language of this phrase alone.
    pub language_confidence: Option<f32>,
    pub reason: Reason,
    pub verdict: Verdict,
}

/// Engine asked for by the user when transcribing a section again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Forced {
    Parakeet,
    Whisper,
}

pub struct Router<'a> {
    /// Missing when it could not be loaded or no language needs it.
    pub parakeet: Option<&'a mut dyn AsrEngine>,
    pub whisper: &'a mut dyn Whisperer,
    /// Codes in the order the listener reports them.
    pub languages: &'a [&'static str],
    pub forced: Option<Forced>,
    /// Speech that is a voice beyond doubt.
    pub sure: &'a [Span],
}

/// Audio with the padding a recogniser likes around the speech.
#[derive(Clone, Copy)]
pub struct Audio<'a> {
    pub samples: &'a [f32],
    pub start_pad: f64,
    pub end_pad: f64,
}

impl Audio<'_> {
    fn secs(&self) -> f64 {
        self.samples.len() as f64 / SAMPLE_RATE as f64
    }
    fn padded(&self, span: Span, room: Span) -> Span {
        Span::new(
            (span.start - self.start_pad).max(room.start).max(0.0),
            (span.end + self.end_pad).min(room.end).min(self.secs()),
        )
    }
}

fn run(engine: &mut dyn AsrEngine, samples: &[f32], span: Span, language: &str) -> Result<Vec<WordTimestamp>> {
    let mut words = engine.transcribe(span.of(samples), language)?;
    shift(&mut words, span.start);
    Ok(words)
}

fn shift(words: &mut [WordTimestamp], secs: f64) {
    for word in words {
        word.start += secs;
        word.end += secs;
    }
}

/// A phrase with a little of the silence around it, for Whisper to hear alone.
fn alone(audio: Audio<'_>, phrase: Span, own: Span) -> Span {
    Span::new(
        (phrase.start - WHISPER_PAD_SECS).max(own.start).max(0.0),
        (phrase.end + WHISPER_PAD_SECS).min(own.end).min(audio.secs()),
    )
}

fn within(span: Span, room: Span) -> Span {
    Span::new(span.start.max(room.start), span.end.min(room.end))
}

/// Whether a text can be believed when nothing else says that somebody spoke.
fn stands_alone(verdict: &Verdict, needed: f32) -> bool {
    verdict.problems.iter().all(|p| *p == Problem::LowConfidence) && verdict.confidence.is_some_and(|c| c >= needed)
}

/// What Parakeet wrote, without what it made up. When that is all there is, it
/// stays, so that the phrase gets its second chance.
fn believable(words: Vec<WordTimestamp>) -> Vec<WordTimestamp> {
    let sure = without_made_up(&words);
    if sure.is_empty() { words } else { sure }
}

/// The voice in `phrase` during which nothing was written, one entry for each pause
/// or word that interrupts it.
fn skipped(words: &[WordTimestamp], speech: &[Span], phrase: Span) -> Vec<Span> {
    let mut out = Vec::new();
    for voice in speech.iter().filter(|s| s.overlap(&phrase) > 0.0) {
        let mut at = voice.start;
        for word in words.iter().filter(|w| w.end > voice.start && w.start < voice.end) {
            if word.start - at >= SKIPPED_SECS {
                out.push(Span::new(at, word.start));
            }
            at = at.max(word.end);
        }
        if voice.end - at >= SKIPPED_SECS {
            out.push(Span::new(at, voice.end));
        }
    }
    out
}

/// Whether most of `found` is already written, in the same order, in `words`.
fn repeats(found: &[WordTimestamp], words: &[WordTimestamp]) -> bool {
    let mut row = vec![0; words.len() + 1];
    for a in found {
        let mut diagonal = 0;
        for (j, b) in words.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = if same_word(&a.text, &b.text) { diagonal + 1 } else { above.max(row[j]) };
            diagonal = above;
        }
    }
    row[words.len()] * 2 > found.len()
}

/// The words spoken inside `span`, by their middle.
fn inside(words: &[WordTimestamp], span: Span) -> Vec<WordTimestamp> {
    words
        .iter()
        .filter(|w| {
            let middle = (w.start + w.end) / 2.0;
            middle >= span.start && middle < span.end
        })
        .cloned()
        .collect()
}

/// Stretches of speech that are judged together, with the room each one may
/// take: up to the middle of the pause on both sides, so no word is lost.
fn phrases(chunk: &Chunk, room: Span) -> Vec<(Span, Span, f64)> {
    let mut spans: Vec<(Span, f64)> = Vec::new();
    for s in &chunk.speech {
        match spans.last_mut() {
            Some((span, secs)) if s.start - span.end < PHRASE_GAP_SECS => {
                span.end = s.end;
                *secs += s.secs();
            }
            _ => spans.push((*s, s.secs())),
        }
    }
    (0..spans.len())
        .map(|i| {
            let (span, secs) = spans[i];
            let start = i.checked_sub(1).map_or(room.start, |p| (spans[p].0.end + span.start) / 2.0);
            let end = spans.get(i + 1).map_or(room.end, |n| (span.end + n.0.start) / 2.0);
            (span, Span::new(start, end), secs)
        })
        .collect()
}

impl Router<'_> {
    /// Recognise a chunk. `room` is the time it may use, up to its neighbours.
    pub fn recognise(&mut self, audio: Audio<'_>, chunk: &Chunk, room: Span, language: &str) -> Result<Vec<Phrase>> {
        let supported = PARAKEET_LANGUAGES.contains(&language);
        let use_parakeet = match self.forced {
            Some(Forced::Whisper) => false,
            Some(Forced::Parakeet) => self.parakeet.is_some(),
            None => supported && self.parakeet.is_some(),
        };
        let reason = match self.forced {
            Some(Forced::Parakeet) if !use_parakeet => Reason::ParakeetUnavailable,
            Some(_) => Reason::Manual,
            None if !supported => Reason::Unsupported,
            None if !use_parakeet => Reason::ParakeetUnavailable,
            None => Reason::Supported,
        };

        let span = audio.padded(chunk.span, room);
        let engine: &mut dyn AsrEngine = match self.parakeet.as_deref_mut() {
            Some(parakeet) if use_parakeet => parakeet,
            _ => &mut *self.whisper,
        };
        let name = engine.name();
        let words = run(engine, audio.samples, span, language)?;

        let mut out = Vec::new();
        for (span, own, secs) in phrases(chunk, Span::new(f64::NEG_INFINITY, f64::INFINITY)) {
            let words = inside(&words, own);
            let words = if use_parakeet { believable(words) } else { words };
            // The next tries hear more audio, also what the neighbours write.
            let own = within(own, room);
            let verdict = judge(&words, secs, language);
            let phrase = Phrase {
                span,
                words,
                engine: name,
                language: language.to_string(),
                language_confidence: None,
                reason,
                verdict,
            };
            if !self.sure.iter().any(|s| s.start < span.end && span.start < s.end) {
                // Most likely an instrument or a noise.
                let needed = match phrase.words.len() {
                    _ if !use_parakeet => WHISPER_ALONE,
                    ..=2 => FEW_WORDS_ALONE,
                    _ => PARAKEET_ALONE,
                };
                if stands_alone(&phrase.verdict, needed) {
                    out.push(phrase);
                }
                continue;
            }
            // Without a single word, what surrounds it is the likely reason. That is
            // tried last.
            let silent = use_parakeet && phrase.words.is_empty();
            let mut phrase = if phrase.verdict.is_fine() || silent {
                phrase
            } else if !use_parakeet {
                self.second_reading(audio, phrase, own, secs)?
            } else if self.forced.is_none() {
                self.second_opinion(audio, phrase, own, secs)?
            } else {
                phrase
            };
            if phrase.verdict.problems.contains(&Problem::Repeated) {
                // Nobody said a loop. The phrase stays marked for review.
                phrase.words = without_loops(phrase.words);
                if phrase.words.is_empty() {
                    phrase.verdict = judge(&[], secs, &phrase.language);
                }
            }
            if self.forced.is_some() {
                out.push(phrase);
                continue;
            }
            let mut parts = self.fill(audio, phrase, &chunk.speech, room)?;
            if silent && parts.iter().all(|p| p.verdict.problems.contains(&Problem::NoText)) {
                parts = vec![self.second_opinion(audio, parts.remove(0), own, secs)?];
            }
            out.extend(parts);
        }
        Ok(out)
    }

    /// When people interrupt each other, a recogniser goes on with one voice and may
    /// leave out the other. Heard alone, it writes that one too. Returns the phrase cut
    /// where something was missing.
    fn fill(&mut self, audio: Audio<'_>, phrase: Phrase, speech: &[Span], room: Span) -> Result<Vec<Phrase>> {
        let holes = skipped(&phrase.words, speech, phrase.span);
        let written = phrase.words.clone();
        let mut out = Vec::new();
        let mut rest = phrase;
        for hole in holes {
            // Up to the middle of the pause on both sides, and up to the words next to it.
            let before = speech.iter().map(|s| s.end).chain(written.iter().map(|w| w.end)).filter(|t| *t <= hole.start);
            let after = speech.iter().map(|s| s.start).chain(written.iter().map(|w| w.start)).filter(|t| *t >= hole.end);
            let own = Span::new(
                before.fold(f64::NEG_INFINITY, f64::max).midpoint(hole.start),
                after.fold(f64::INFINITY, f64::min).midpoint(hole.end),
            );
            let Some(found) = self.hear_alone(audio, hole, within(own, room), &rest)?.filter(|f| !repeats(&f.words, &written)) else {
                continue;
            };
            let later = rest.words.split_off(rest.words.partition_point(|w| w.start.midpoint(w.end) < hole.start));
            let next = Phrase { span: Span::new(hole.end, rest.span.end), words: later, ..rest.clone() };
            if !rest.words.is_empty() {
                out.push(Phrase { span: Span::new(rest.span.start, hole.start), ..rest });
            }
            out.push(found);
            rest = next;
        }
        if out.is_empty() || !rest.words.is_empty() {
            out.push(rest);
        }
        Ok(out)
    }

    fn hear_alone(&mut self, audio: Audio<'_>, hole: Span, room: Span, phrase: &Phrase) -> Result<Option<Phrase>> {
        let span = alone(audio, hole, room);
        let supported = self.parakeet.is_some() && PARAKEET_LANGUAGES.contains(&phrase.language.as_str());
        for whisper in [false, true] {
            let (engine, reason): (&mut dyn AsrEngine, _) = match self.parakeet.as_deref_mut() {
                _ if whisper => (&mut *self.whisper, if supported { Reason::ParakeetFailed } else { phrase.reason }),
                Some(parakeet) if supported => (parakeet, Reason::Supported),
                _ => continue,
            };
            let words = run(engine, audio.samples, span, &phrase.language)?;
            let words = if whisper { words } else { believable(words) };
            let verdict = judge(&words, hole.secs(), &phrase.language);
            if stands_alone(&verdict, SKIPPED_CONFIDENCE) {
                let engine = engine.name();
                return Ok(Some(Phrase { span: hole, words, engine, reason, verdict, ..phrase.clone() }));
            }
        }
        Ok(None)
    }

    /// Whisper again, with nothing but the phrase it wrote badly. Speech that is
    /// only unclear would not get any clearer.
    fn second_reading(&mut self, audio: Audio<'_>, first: Phrase, own: Span, secs: f64) -> Result<Phrase> {
        if first.verdict.problems == [Problem::LowConfidence] {
            return Ok(first);
        }
        let span = alone(audio, first.span, own);
        let mut best = first;
        // The last one, only to get out of a loop.
        for chance in [0.4, 0.8] {
            let mut words = self.whisper.transcribe_again(span.of(audio.samples), &best.language, chance)?;
            shift(&mut words, span.start);
            let verdict = judge(&words, secs, &best.language);
            if verdict.score() > best.verdict.score() {
                best = Phrase { words, verdict, ..best };
            }
            if !best.verdict.problems.contains(&Problem::Repeated) {
                break;
            }
        }
        Ok(best)
    }

    fn second_opinion(&mut self, audio: Audio<'_>, first: Phrase, own: Span, secs: f64) -> Result<Phrase> {
        let language = first.language.clone();
        let mut best = first;
        let own = within(own, Span::new(best.span.start - STRAY_SECS, best.span.end + STRAY_SECS));

        // The text may be right and the language wrong: somebody quoting English
        // in a Spanish video. The listener settles it for this phrase alone.
        let foreign = |v: &Verdict| v.problems.iter().any(|p| matches!(p, Problem::WrongLanguage | Problem::WrongScript));
        if foreign(&best.verdict) && secs >= LISTEN_SECS {
            let heard = self.whisper.probabilities(Span::new(best.span.start, best.span.end.min(best.span.start + 30.0)).of(audio.samples))?;
            let top = heard.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
            if let Some((index, &confidence)) = top {
                let code = self.languages.get(index).copied().unwrap_or(&language);
                if code != language && confidence >= LISTEN_CONFIDENCE {
                    let verdict = judge(&best.words, secs, code);
                    if verdict.is_fine() {
                        return Ok(Phrase {
                            language: code.to_string(),
                            language_confidence: Some(confidence),
                            verdict,
                            ..best
                        });
                    }
                }
            }
        }

        // Once more, hearing what is said around it.
        let around = Span::new((best.span.start - CONTEXT_SECS).max(0.0), (best.span.end + CONTEXT_SECS).min(audio.secs()));
        if around.secs() <= MAX_CONTEXT_SECS {
            if let Some(parakeet) = self.parakeet.as_deref_mut() {
                let words = believable(inside(&run(parakeet, audio.samples, around, &language)?, own));
                let verdict = judge(&words, secs, &language);
                if verdict.score() > best.verdict.score() {
                    best = Phrase { words, verdict, ..best };
                }
                if best.verdict.is_fine() {
                    return Ok(best);
                }
            }
        }

        let words = run(&mut *self.whisper, audio.samples, alone(audio, best.span, own), &language)?;
        let verdict = judge(&words, secs, &language);
        let invented = best.words.is_empty() && !stands_alone(&verdict, WHISPER_ALONE);
        Ok(if verdict.score() > best.verdict.score() && !invented {
            Phrase { words, verdict, engine: self.whisper.name(), reason: Reason::ParakeetFailed, ..best }
        } else {
            Phrase { reason: Reason::ParakeetKept, ..best }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// Answers each call with the next text, spread over the audio. "_" is a word that
    /// is left out, and "vida~0.1" one with a confidence of its own.
    struct Fake {
        name: &'static str,
        answers: VecDeque<(&'static str, f32)>,
        calls: Vec<(f64, String)>,
        heard: Vec<f32>,
    }
    impl Fake {
        fn new(name: &'static str, answers: &[(&'static str, f32)]) -> Self {
            Self { name, answers: answers.iter().copied().collect(), calls: vec![], heard: vec![0.0, 1.0, 0.0] }
        }
    }
    impl AsrEngine for Fake {
        fn name(&self) -> &'static str {
            self.name
        }
        fn transcribe(&mut self, samples: &[f32], language: &str) -> Result<Vec<WordTimestamp>> {
            let secs = samples.len() as f64 / SAMPLE_RATE as f64;
            self.calls.push((secs, language.to_string()));
            let (text, p) = self.answers.pop_front().ok_or_else(|| eyre::eyre!("unexpected call"))?;
            let words: Vec<&str> = text.split_whitespace().collect();
            let step = secs / words.len().max(1) as f64;
            Ok(words
                .iter()
                .enumerate()
                .filter(|(_, w)| **w != "_")
                .map(|(i, w)| {
                    let (word, p) = w.split_once('~').map_or((*w, p), |(word, own)| (word, own.parse().unwrap()));
                    WordTimestamp {
                        text: format!(" {word}"),
                        start: i as f64 * step,
                        end: (i as f64 + 0.9) * step,
                        probability: Some(p),
                    }
                })
                .collect())
        }
    }
    impl LanguageListener for Fake {
        fn probabilities(&mut self, _: &[f32]) -> Result<Vec<f32>> {
            Ok(self.heard.clone())
        }
    }

    const LANGUAGES: [&str; 3] = ["en", "es", "ja"];

    fn recognise(parakeet: Option<&mut Fake>, whisper: &mut Fake, forced: Option<Forced>, speech: &[Span], language: &str) -> Vec<Phrase> {
        recognise_in(Span::new(0.0, 40.0), parakeet, whisper, forced, speech, language)
    }
    /// The same with somebody else's speech outside `room`.
    fn recognise_in(
        room: Span,
        parakeet: Option<&mut Fake>,
        whisper: &mut Fake,
        forced: Option<Forced>,
        speech: &[Span],
        language: &str,
    ) -> Vec<Phrase> {
        let samples = vec![0.0; SAMPLE_RATE * 40];
        let audio = Audio { samples: &samples, start_pad: 0.2, end_pad: 0.2 };
        let chunk = Chunk {
            span: Span::new(speech[0].start, speech[speech.len() - 1].end),
            speech: speech.to_vec(),
            overlaps_previous: false,
        };
        let mut router =
            Router { parakeet: parakeet.map(|p| p as &mut dyn AsrEngine), whisper, languages: &LANGUAGES, forced, sure: speech };
        router.recognise(audio, &chunk, room, language).unwrap()
    }
    /// The same for speech that may be an instrument.
    fn recognise_unsure(parakeet: Option<&mut Fake>, whisper: &mut Fake, language: &str) -> Vec<Phrase> {
        let samples = vec![0.0; SAMPLE_RATE * 40];
        let audio = Audio { samples: &samples, start_pad: 0.2, end_pad: 0.2 };
        let chunk = Chunk { span: TWO_SECS[0], speech: TWO_SECS.to_vec(), overlaps_previous: false };
        let mut router = Router {
            parakeet: parakeet.map(|p| p as &mut dyn AsrEngine),
            whisper,
            languages: &LANGUAGES,
            forced: None,
            sure: &[Span { start: 20.0, end: 22.0 }],
        };
        router.recognise(audio, &chunk, Span::new(0.0, 40.0), language).unwrap()
    }
    fn text(phrase: &Phrase) -> String {
        phrase.words.iter().map(|w| w.text.trim()).collect::<Vec<_>>().join(" ")
    }
    const TWO_SECS: [Span; 1] = [Span { start: 10.0, end: 12.0 }];

    #[test]
    fn a_language_parakeet_knows_goes_to_parakeet() {
        let (mut p, mut w) = (Fake::new("parakeet", &[("hola a todos", 0.95)]), Fake::new("whisper-base", &[]));
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason, text(&out[0]).as_str()), ("parakeet", Reason::Supported, "hola a todos"));
        assert!((p.calls[0].0 - 2.4).abs() < 1e-6, "with padding on both sides");
        assert!(out[0].words[0].start >= 9.8);
    }

    #[test]
    fn other_languages_go_to_whisper_with_the_language_forced() {
        let (mut p, mut w) = (Fake::new("parakeet", &[]), Fake::new("whisper-base", &[("今日は天気がいい", 0.8)]));
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "ja");
        assert_eq!((out[0].engine, out[0].reason), ("whisper-base", Reason::Unsupported));
        assert_eq!(w.calls[0].1, "ja");
    }

    #[test]
    fn whisper_reads_a_bad_phrase_again_and_the_better_text_stays() {
        let mut w = Fake::new("whisper-base", &[("ありがとう ありがとう ありがとう ありがとう ありがとう ありがとう", 0.9), ("今日は天気がいい", 0.8)]);
        let out = recognise(None, &mut w, None, &TWO_SECS, "ja");
        assert_eq!((text(&out[0]).as_str(), out[0].reason), ("今日は天気がいい", Reason::Unsupported));
        assert!((w.calls[1].0 - 2.6).abs() < 1e-6, "the phrase alone: {:?}", w.calls);
        assert!(out[0].words[0].start >= 9.7);

        let mut w = Fake::new("whisper-base", &[("hala kiya hiya", 0.9), ("", 0.0)]);
        let out = recognise(None, &mut w, None, &TWO_SECS, "hi");
        assert_eq!(text(&out[0]), "hala kiya hiya", "nothing is worse than a doubtful text");
        assert_eq!(out[0].verdict.problems, vec![Problem::WrongScript]);
    }

    #[test]
    fn unclear_speech_is_not_read_twice() {
        let mut w = Fake::new("whisper-base", &[("今日は天気がいい", 0.4)]);
        let out = recognise(None, &mut w, None, &TWO_SECS, "ja");
        assert_eq!(out[0].verdict.problems, vec![Problem::LowConfidence]);
        assert_eq!(w.calls.len(), 1);
    }

    #[test]
    fn without_parakeet_whisper_takes_over_and_says_so() {
        let mut w = Fake::new("whisper-base", &[("hola a todos", 0.8)]);
        let out = recognise(None, &mut w, None, &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason), ("whisper-base", Reason::ParakeetUnavailable));
    }

    #[test]
    fn a_second_try_with_context_can_fix_it() {
        let mut p = Fake::new("parakeet", &[("Поуту Кава", 0.9), ("a a a a a a a a bueno puerto cava a a a a a a a a", 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason), ("parakeet", Reason::Supported));
        assert!(out[0].verdict.is_fine());
        assert!(p.calls[1].0 > 15.0, "the second try hears more: {:?}", p.calls);
        assert!(out[0].words.iter().all(|w| w.start > 8.0 && w.end < 14.0), "only its own words: {:?}", out[0].words);
    }

    #[test]
    fn a_second_try_leaves_the_words_of_the_neighbours_to_them() {
        // Somebody speaks up to 9.8 s and from 12.2 s on.
        let room = Span::new(9.9, 12.1);
        // One word every second from 2 s on, so "antes" is at 9.5 s and "luego" at 12.5 s.
        let around = "x x x x x x x antes puerto cava luego x x x x x x x";
        let mut p = Fake::new("parakeet", &[("Поуту Кава", 0.9), (around, 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        let out = recognise_in(room, Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["puerto cava"]);

        let mut p = Fake::new("parakeet", &[("Поуту Кава", 0.9), ("Поуту Кава", 0.9)]);
        let mut w = Fake::new("whisper-base", &[("puerto cava", 0.7)]);
        recognise_in(room, Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert!((w.calls[0].0 - 2.2).abs() < 1e-6, "Whisper hears no more than the room: {:?}", w.calls);

        let mut w = Fake::new("whisper-base", &[("ありがとう ありがとう ありがとう ありがとう ありがとう ありがとう", 0.9), ("今日は天気がいい", 0.8)]);
        recognise_in(room, None, &mut w, None, &TWO_SECS, "ja");
        assert!((w.calls[1].0 - 2.2).abs() < 1e-6, "{:?}", w.calls);

        // The same for a voice that was skipped at the end.
        let speech = [Span::new(10.0, 12.0), Span::new(12.3, 15.3)];
        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro _ _ _ _ _ _", 0.9), ("cinco seis siete ocho", 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        recognise_in(Span::new(9.9, 15.4), Some(&mut p), &mut w, None, &speech, "es");
        assert!((p.calls[1].0 - 3.23).abs() < 0.02, "{:?}", p.calls);
    }

    #[test]
    fn after_two_failures_whisper_is_asked_and_the_better_text_stays() {
        let mut p = Fake::new("parakeet", &[("Поуту Кава", 0.9), ("Поуту Кава", 0.9)]);
        let mut w = Fake::new("whisper-base", &[("puerto cava", 0.7)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason, text(&out[0]).as_str()), ("whisper-base", Reason::ParakeetFailed, "puerto cava"));
        assert_eq!(w.calls[0].1, "es");

        let mut p = Fake::new("parakeet", &[("algo raro aquí", 0.4), ("algo raro aquí", 0.4)]);
        let mut w = Fake::new("whisper-base", &[("", 0.0)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason), ("parakeet", Reason::ParakeetKept));
        assert_eq!(out[0].verdict.problems, vec![Problem::LowConfidence]);
    }

    #[test]
    fn a_doubtful_voice_needs_a_text_without_doubts() {
        let mut w = Fake::new("whisper-base", &[]);
        let out = recognise_unsure(Some(&mut Fake::new("parakeet", &[("hola a todos", 0.66)])), &mut w, "es");
        assert_eq!(text(&out[0]), "hola a todos");
        let out = recognise_unsure(Some(&mut Fake::new("parakeet", &[("¡Ja, ja!", 0.79)])), &mut w, "es");
        assert_eq!(text(&out[0]), "¡Ja, ja!");
        for guess in [("uh yeah", 0.45), ("Mmm.", 0.63), ("", 0.0), ("Поуту Кава", 0.9)] {
            assert!(recognise_unsure(Some(&mut Fake::new("parakeet", &[guess])), &mut w, "es").is_empty(), "{guess:?}");
        }
        assert!(w.calls.is_empty(), "nobody is asked again");

        let mut w = Fake::new("whisper-base", &[("ご視聴ありがとうございました", 0.7)]);
        assert!(recognise_unsure(None, &mut w, "ja").is_empty());
    }

    #[test]
    fn a_sentence_that_breaks_off_is_not_finished() {
        let (mut p, mut w) =
            (Fake::new("parakeet", &[("hola a todos los de~0.4 la~0.2 vida.~0.1", 0.95)]), Fake::new("whisper-base", &[]));
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((text(&out[0]).as_str(), out[0].reason), ("hola a todos los", Reason::Supported));
        assert!(out[0].verdict.is_fine() && w.calls.is_empty());

        // With nothing better than a guess, the phrase gets its second chance.
        let mut p = Fake::new("parakeet", &[("la vida", 0.2), ("la vida", 0.2)]);
        let mut w = Fake::new("whisper-base", &[("buenos días", 0.9)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((text(&out[0]).as_str(), out[0].reason), ("buenos días", Reason::ParakeetFailed));
    }

    #[test]
    fn a_voice_that_was_skipped_is_heard_alone() {
        // Two people, the second one 0.3 s after the first.
        let speech = [Span::new(10.0, 12.0), Span::new(12.3, 15.3)];
        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro _ _ _ _ _ _", 0.9), ("cinco seis siete ocho", 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["uno dos tres cuatro", "cinco seis siete ocho"]);
        assert!(out.iter().all(|x| x.engine == "parakeet" && x.reason == Reason::Supported && x.verdict.is_fine()));
        assert!((p.calls[1].0 - 3.45).abs() < 0.02, "from the middle of the pause: {:?}", p.calls);
        assert!(out[1].words[0].start > 12.1 && out[1].words[3].end < 15.6, "{:?}", out[1].words);
    }

    #[test]
    fn what_was_skipped_goes_between_the_words_around_it() {
        let speech = [Span::new(10.0, 12.0), Span::new(12.3, 14.3), Span::new(14.6, 16.6)];
        let mut p = Fake::new("parakeet", &[("uno dos _ _ siete ocho", 0.9), ("eh", 0.3)]);
        let mut w = Fake::new("whisper-base", &[("cinco seis", 0.8)]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["uno dos", "cinco seis", "siete ocho"]);
        assert_eq!((out[1].engine, out[1].reason), ("whisper-base", Reason::ParakeetFailed));
        assert!(out.windows(2).all(|x| x[0].span.end <= x[1].span.start && x[0].words[1].end <= x[1].words[0].start));
    }

    #[test]
    fn nothing_is_written_twice_or_made_up_where_a_voice_was_skipped() {
        let speech = [Span::new(10.0, 12.0), Span::new(12.3, 15.3)];
        // The times were wrong and the text was already there.
        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro _ _ _ _ _ _", 0.9), ("tres cuatro", 0.9)]);
        let mut w = Fake::new("whisper-base", &[("Tres, cuatro.", 0.9)]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["uno dos tres cuatro"]);

        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro _ _ _ _ _ _", 0.9), ("Поуту Кава", 0.9)]);
        let mut w = Fake::new("whisper-base", &[("Gracias por ver el video", 0.6)]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["uno dos tres cuatro"]);
    }

    #[test]
    fn whisper_hears_alone_what_it_skipped_in_its_languages() {
        let speech = [Span::new(10.0, 12.0), Span::new(12.3, 15.3)];
        let mut p = Fake::new("parakeet", &[]);
        let mut w = Fake::new("whisper-base", &[("bugün hava çok _ _ _ _ _", 0.9), ("yarın yağmur yağacak", 0.9)]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "tr");
        assert_eq!(out.iter().map(text).collect::<Vec<_>>(), ["bugün hava çok", "yarın yağmur yağacak"]);
        assert!(out.iter().all(|x| x.engine == "whisper-base" && x.reason == Reason::Unsupported));
    }

    #[test]
    fn a_loop_is_read_again_and_never_written() {
        let speech = [Span::new(10.0, 14.0)];
        let stuck: &'static str = Box::leak(format!("एक दो {} तीन", "वि".repeat(40)).into_boxed_str());
        let mut w = Fake::new("whisper-base", &[(stuck, 0.9), ("एक दो चार तीन", 0.6)]);
        let out = recognise(None, &mut w, None, &speech, "hi");
        assert_eq!((out.len(), text(&out[0]).as_str(), w.calls.len()), (1, "एक दो चार तीन", 2));
        // With more chance when it is still stuck.
        let mut w = Fake::new("whisper-base", &[(stuck, 0.9), (stuck, 0.9), ("एक दो चार तीन", 0.6)]);
        let out = recognise(None, &mut w, None, &speech, "hi");
        assert_eq!((out.len(), text(&out[0]).as_str(), w.calls.len()), (1, "एक दो चार तीन", 3));

        // Never gets out: the rest stays, marked, and the voice there is heard alone.
        let mut w = Fake::new("whisper-base", &[(stuck, 0.9), (stuck, 0.9), (stuck, 0.9), ("?", 0.1)]);
        let out = recognise(None, &mut w, None, &speech, "hi");
        assert_eq!((out.len(), text(&out[0]).as_str()), (1, "एक दो तीन"));
        assert_eq!(out[0].verdict.problems, vec![Problem::Repeated]);

        let all: &'static str = Box::leak("वान ".repeat(20).into_boxed_str());
        let mut w = Fake::new("whisper-base", &[(all, 0.9), (all, 0.9), (all, 0.9)]);
        let out = recognise(None, &mut w, Some(Forced::Whisper), &speech, "hi");
        assert!(out[0].words.is_empty());
        assert_eq!(out[0].verdict.problems, vec![Problem::NoText]);
    }

    #[test]
    fn a_pause_or_a_breath_was_not_skipped() {
        let speech = [Span::new(10.0, 12.0), Span::new(12.4, 13.3)];
        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro cinco _ _ _", 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!((out.len(), p.calls.len()), (1, 1));
    }

    #[test]
    fn whisper_does_not_fill_in_what_parakeet_did_not_hear() {
        let mut p = Fake::new("parakeet", &[("", 0.0), ("", 0.0), ("", 0.0)]);
        let mut w = Fake::new("whisper-base", &[("Gracias por ver el video", 0.6), ("Gracias por ver el video", 0.6)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert!(out[0].words.is_empty());
        assert_eq!((out[0].reason, out[0].verdict.problems.clone()), (Reason::ParakeetKept, vec![Problem::NoText]));

        // However sure it is of a loop.
        let stuck: &'static str = Box::leak("no ".repeat(30).into_boxed_str());
        let mut p = Fake::new("parakeet", &[("", 0.0), ("", 0.0), ("", 0.0)]);
        let mut w = Fake::new("whisper-base", &[(stuck, 0.95), (stuck, 0.95)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((text(&out[0]).as_str(), out[0].verdict.problems.clone()), ("", vec![Problem::NoText]));

        let mut p = Fake::new("parakeet", &[("", 0.0), ("", 0.0)]);
        let mut w = Fake::new("whisper-base", &[("ya voy para allá", 0.9)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert_eq!((text(&out[0]).as_str(), out[0].reason), ("ya voy para allá", Reason::ParakeetFailed));
    }

    #[test]
    fn nobody_can_write_it_and_nothing_is_invented() {
        let mut p = Fake::new("parakeet", &[("", 0.0), ("", 0.0), ("", 0.0)]);
        let mut w = Fake::new("whisper-base", &[("", 0.0), ("", 0.0)]);
        let out = recognise(Some(&mut p), &mut w, None, &TWO_SECS, "es");
        assert!(out[0].words.is_empty());
        assert_eq!(out[0].verdict.problems, vec![Problem::NoText]);
    }

    #[test]
    fn a_quote_in_another_language_is_kept_as_it_is() {
        let english = "this is what everybody was talking about when they mentioned the famous speech last week";
        let mut p = Fake::new("parakeet", &[(english, 0.95)]);
        let mut w = Fake::new("whisper-base", &[]);
        w.heard = vec![0.97, 0.02, 0.01];
        let out = recognise(Some(&mut p), &mut w, None, &[Span::new(10.0, 16.0)], "es");
        assert_eq!((out[0].language.as_str(), out[0].reason), ("en", Reason::Supported));
        assert_eq!(text(&out[0]), english);
    }

    #[test]
    fn only_the_bad_phrase_is_repeated() {
        let mut p = Fake::new("parakeet", &[("uno dos tres cuatro Поуту Кава", 0.9), ("x x x x x x x x x puerto cava x x x x x x x x x", 0.9)]);
        let mut w = Fake::new("whisper-base", &[]);
        let speech = [Span::new(10.0, 12.0), Span::new(13.0, 14.0)];
        let out = recognise(Some(&mut p), &mut w, None, &speech, "es");
        assert_eq!(out.len(), 2);
        assert_eq!(text(&out[0]), "uno dos tres cuatro");
        assert!(text(&out[1]).contains("puerto"), "{}", text(&out[1]));
        assert_eq!(p.calls.len(), 2);
    }

    #[test]
    fn a_forced_engine_is_not_second_guessed() {
        let mut p = Fake::new("parakeet", &[("Поуту Кава", 0.9)]);
        let mut w = Fake::new("whisper-base", &[("hola", 0.2)]);
        let out = recognise(Some(&mut p), &mut w, Some(Forced::Parakeet), &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason), ("parakeet", Reason::Manual));
        assert!(!out[0].verdict.is_fine(), "it is still marked");
        let out = recognise(Some(&mut p), &mut w, Some(Forced::Whisper), &TWO_SECS, "es");
        assert_eq!((out[0].engine, out[0].reason), ("whisper-base", Reason::Manual));
    }
}
