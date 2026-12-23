//! The automatic model: Parakeet and Whisper base, chosen by the language that
//! is heard.
//!
//! 1. Raise quiet speech and find where somebody speaks.
//! 2. Decide the language from the audio, never from the text.
//! 3. Recognise each stretch with the right engine and check the result.
//! 4. Put the word times on the voice.
//!
//! Nothing is written where nobody speaks, and speech nobody could write is
//! reported instead of filled in.

pub mod asr;
pub mod boundaries;
mod check;
mod chinese;
pub mod language;
mod levels;
mod router;
mod sections;
mod speakers;

use crate::formatting::is_doubtful;
use crate::types::{Segment, SegmentAsr, WordTimestamp};
use crate::vad::{VadSettings, Voice};
use asr::{languages, AsrEngine, Cancelled, LanguageListener, ParakeetAsr, WhisperAsr, PARAKEET_LANGUAGES};
use check::Problem;
use eyre::{bail, eyre, Result};
use language::{Decision, Evidence, Window};
use router::{Audio, Phrase, Router};
use sections::{chunks, max_chunk_secs, seam, Chunk};
use std::path::PathBuf;

pub use levels::level;
pub use router::Forced;
pub use sections::Span;
pub use speakers::Turn;

pub const SAMPLE_RATE: usize = 16_000;

/// Language decisions below this are shown as uncertain.
const SURE_LANGUAGE: f32 = 0.6;
/// Speech without a word for this long is worth a look.
const HOLE_SECS: f64 = 2.0;
/// Silence between two segments.
const SEGMENT_GAP_SECS: f64 = 0.5;
/// A shorter piece of speech, left at the edge of a section, is not a word.
const MIN_SPEECH_SECS: f64 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguageMode {
    /// One language for the whole audio.
    #[default]
    Single,
    /// Decided for each stretch of speech.
    Multi,
}

#[derive(Clone, Debug, Default)]
pub struct AutoOptions {
    /// A fixed language. Detection is skipped.
    pub language: Option<String>,
    pub mode: LanguageMode,
    /// Languages to choose from. Empty means all of them.
    pub allowed: Vec<String>,
    pub vad: VadSettings,
    pub use_gpu: bool,
    pub gpu_device: Option<i32>,
    /// Names and terms to favour (Parakeet), and the same as a prompt (Whisper).
    pub keywords: Vec<String>,
    pub prompt: Option<String>,
    pub forced: Option<Forced>,
    /// The only part to transcribe. What is said around it is still heard.
    pub range: Option<Span>,
    /// Who speaks when, if the speakers were told apart. Segments are cut where
    /// the speaker changes.
    pub turns: Vec<Turn>,
}

pub struct AutoModels {
    pub parakeet: PathBuf,
    pub whisper: PathBuf,
    pub vad: PathBuf,
}

/// Stages reported while working, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Speech,
    Language,
    Loading,
    Text,
}

#[derive(Default)]
pub struct Hooks<'a> {
    pub progress: Option<&'a dyn Fn(Stage, f64)>,
    pub segment: Option<&'a dyn Fn(usize, &Segment)>,
    pub cancelled: Option<Cancelled>,
}

impl Hooks<'_> {
    fn progress(&self, stage: Stage, done: f64) {
        if let Some(report) = self.progress {
            report(stage, done.clamp(0.0, 1.0));
        }
    }
    fn check(&self) -> Result<()> {
        if self.cancelled.as_ref().is_some_and(|c| c()) {
            bail!("Transcription cancelled");
        }
        Ok(())
    }
}

/// How much of the speech is in a language, and how sure that is.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DetectedLanguage {
    pub language: String,
    pub confidence: f32,
    pub seconds: f64,
}

/// Something a person has to look at because there is no text for it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ReviewSpan {
    pub start: f64,
    pub end: f64,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct AutoOutput {
    pub segments: Vec<Segment>,
    /// Most speech first. Empty when nobody speaks.
    pub languages: Vec<DetectedLanguage>,
    pub review: Vec<ReviewSpan>,
    /// Codes, listed in docs/local-subtitles-design.md.
    pub warnings: Vec<String>,
}

/// Transcribe 16 kHz mono audio. Times count from its first sample.
pub fn transcribe(samples: &[i16], models: &AutoModels, options: &AutoOptions, hooks: &Hooks) -> Result<AutoOutput> {
    let known = languages();
    let index = |code: &str| {
        known.iter().position(|k| *k == code).ok_or_else(|| eyre!("Unknown language: {code}"))
    };
    let allowed: Vec<usize> = options.allowed.iter().map(|c| index(c)).collect::<Result<_>>()?;
    let fixed = options.language.as_deref().map(index).transpose()?;

    hooks.progress(Stage::Speech, 0.0);
    let audio = level(samples);
    let mut voices = crate::vad::detect_speech(&models.vad.to_string_lossy(), &audio, &options.vad)?;
    if options.range.is_some() {
        // Whoever asks about a section has heard somebody in it.
        voices.iter_mut().for_each(|v| v.sure = true);
    }
    voices.retain(Voice::may_be_a_person);
    hooks.progress(Stage::Speech, 1.0);
    hooks.check()?;
    if voices.is_empty() {
        tracing::info!("nobody speaks in {:.1} s of audio", samples.len() as f64 / SAMPLE_RATE as f64);
        return Ok(AutoOutput::default());
    }
    let speech: Vec<Span> = voices.iter().map(|v| Span::new(v.start, v.end)).collect();
    let all = boundaries::sharpen(&speech, &boundaries::Envelope::new(&audio));
    let sure: Vec<Span> = all.iter().zip(&voices).filter(|(_, v)| v.sure).map(|(s, _)| *s).collect();
    let end = audio.len() as f64 / SAMPLE_RATE as f64;
    let range = options.range.unwrap_or(Span::new(0.0, end));
    let speech: Vec<Span> = all
        .iter()
        .map(|s| Span::new(s.start.max(range.start), s.end.min(range.end)))
        .filter(|s| s.secs() >= MIN_SPEECH_SECS)
        .collect();
    if speech.is_empty() {
        return Ok(AutoOutput::default());
    }

    let mut whisper = WhisperAsr::load(
        &models.whisper,
        options.use_gpu,
        options.gpu_device,
        options.prompt.clone(),
        hooks.cancelled.clone(),
    )?;

    let allowed = if allowed.is_empty() { (0..known.len()).collect() } else { allowed };
    let spoken = match fixed {
        Some(language) => vec![(speech.clone(), Decision { language, confidence: 1.0 })],
        // A section too short to tell its language takes that of what is around it.
        None if speech.iter().map(Span::secs).sum::<f64>() < language::MIN_DECIDE_SECS => {
            decide_languages(&mut whisper, &audio, &all, LanguageMode::Single, &allowed, hooks)?
                .into_iter()
                .map(|(_, decision)| (speech.clone(), decision))
                .collect()
        }
        None => decide_languages(&mut whisper, &audio, &speech, options.mode, &allowed, hooks)?,
    };

    // Parakeet only when some speech is in a language it knows.
    let mut warnings = Vec::new();
    let wanted = match options.forced {
        Some(Forced::Whisper) => false,
        Some(Forced::Parakeet) => true,
        None => spoken.iter().any(|(_, d)| PARAKEET_LANGUAGES.contains(&known[d.language])),
    };
    let mut parakeet = None;
    if wanted {
        hooks.progress(Stage::Loading, 0.0);
        match ParakeetAsr::load(&models.parakeet, &options.keywords, options.use_gpu, hooks.cancelled.clone()) {
            Ok(engine) => parakeet = Some(engine),
            Err(error) => {
                tracing::error!("Parakeet could not be loaded, Whisper takes over: {error:#}");
                warnings.push("parakeet_unavailable".to_string());
            }
        }
        hooks.progress(Stage::Loading, 1.0);
    }
    hooks.check()?;

    let mut router = Router {
        parakeet: parakeet.as_mut().map(|p| p as &mut dyn AsrEngine),
        whisper: &mut whisper,
        languages: &known,
        forced: options.forced,
        sure: &sure,
    };
    let mut phrases = recognise(&mut router, &audio, &speech, &spoken, &known, range, options, hooks)?;
    if fixed.is_some() {
        // Chosen by a person, so there is nothing to be unsure about.
        phrases.iter_mut().for_each(|p| p.language_confidence = None);
    } else {
        follow_the_text(&mut phrases);
    }
    Ok(assemble(phrases, &speech, end, warnings, &options.turns))
}

/// Speech grouped by language, in order.
type Spoken = Vec<(Vec<Span>, Decision)>;

fn decide_languages(
    listener: &mut dyn LanguageListener,
    audio: &[f32],
    speech: &[Span],
    mode: LanguageMode,
    allowed: &[usize],
    hooks: &Hooks,
) -> Result<Spoken> {
    let windows = match mode {
        LanguageMode::Single => language::vote_windows(speech),
        LanguageMode::Multi => language::change_windows(speech),
    };
    let total = windows.len();
    let any_long = windows.iter().any(|w| w.speech_secs() >= language::MIN_DECIDE_SECS);
    let mut evidence = Vec::with_capacity(total);
    for (i, window) in windows.iter().enumerate() {
        hooks.check()?;
        hooks.progress(Stage::Language, i as f64 / total as f64);
        let secs = window.speech_secs();
        let listen = secs >= language::MIN_DECIDE_SECS || !any_long;
        let probabilities = if listen { Some(listener.probabilities(&window.audio(audio))?) } else { None };
        evidence.push(Evidence { secs, probabilities });
    }
    hooks.progress(Stage::Language, 1.0);

    let vote = || {
        language::vote(&evidence, allowed).ok_or_else(|| eyre!("The language could not be detected"))
    };
    if mode == LanguageMode::Single {
        return Ok(vec![(speech.to_vec(), vote()?)]);
    }
    let decisions = if any_long {
        language::path(&evidence, allowed)
    } else {
        vec![vote()?; windows.len()]
    };
    Ok(group_by_language(windows, decisions))
}

/// Join neighbouring windows in the same language, keeping their phrases.
fn group_by_language(windows: Vec<Window>, decisions: Vec<Decision>) -> Spoken {
    let mut out: Vec<(Vec<Span>, Decision, f64)> = Vec::new();
    for (window, decision) in windows.into_iter().zip(decisions) {
        let secs = window.speech_secs();
        match out.last_mut() {
            Some((spans, last, total)) if last.language == decision.language => {
                last.confidence =
                    ((last.confidence as f64 * *total + decision.confidence as f64 * secs) / (*total + secs)) as f32;
                *total += secs;
                for piece in window.pieces {
                    // Long speech was only cut to listen to it. Put it back.
                    match spans.last_mut() {
                        Some(previous) if piece.start - previous.end < 1e-6 => previous.end = piece.end,
                        _ => spans.push(piece),
                    }
                }
            }
            _ => out.push((window.pieces, decision, secs)),
        }
    }
    out.into_iter().map(|(spans, decision, _)| (spans, decision)).collect()
}

#[allow(clippy::too_many_arguments)]
fn recognise(
    router: &mut Router,
    audio: &[f32],
    speech: &[Span],
    spoken: &Spoken,
    known: &[&'static str],
    range: Span,
    options: &AutoOptions,
    hooks: &Hooks,
) -> Result<Vec<Phrase>> {
    let end = audio.len() as f64 / SAMPLE_RATE as f64;
    let work: Vec<(Chunk, Decision)> = spoken
        .iter()
        .flat_map(|(spans, decision)| {
            let longest = max_chunk_secs(known[decision.language]);
            chunks(audio, spans, longest).into_iter().map(|c| (c, *decision))
        })
        .collect();
    let total: f64 = work.iter().map(|(c, _)| c.speech_secs()).sum();
    let source = Audio {
        samples: audio,
        start_pad: options.vad.start_pad_ms as f64 / 1000.0,
        end_pad: options.vad.end_pad_ms as f64 / 1000.0,
    };

    let mut done = 0.0;
    let mut reported = 0;
    let mut phrases: Vec<Phrase> = Vec::new();
    for (i, (chunk, decision)) in work.iter().enumerate() {
        hooks.check()?;
        // Neighbours share the pause between them, so no word is heard twice.
        let middle = |a: f64, b: f64| (a + b) / 2.0;
        let room = Span::new(
            i.checked_sub(1).map_or(0.0, |p| middle(work[p].0.span.end.min(chunk.span.start), chunk.span.start)),
            work.get(i + 1).map_or(end, |(n, _)| middle(chunk.span.end, n.span.start.max(chunk.span.end))),
        );
        let mut found = router.recognise(source, chunk, room, known[decision.language])?;
        for phrase in &mut found {
            phrase.language_confidence.get_or_insert(decision.confidence);
            if options.range.is_some() {
                phrase.words.retain(|w| (range.start..range.end).contains(&((w.start + w.end) / 2.0)));
            }
        }

        if chunk.overlaps_previous {
            if let (Some(before), Some(after)) = (phrases.last_mut(), found.first_mut()) {
                let overlap = Span::new(chunk.span.start, before.span.end);
                let (keep, skip) = seam(&before.words, &after.words, overlap);
                before.words.truncate(keep);
                after.words.drain(..skip);
            }
        }
        done += chunk.speech_secs();
        for phrase in &found {
            if let (Some(report), false) = (hooks.segment, phrase.words.is_empty()) {
                // A preview: the times are settled at the end.
                let mut words = phrase.words.clone();
                boundaries::fit_to_voice(&mut words, speech, end);
                let confidence = phrase.verdict.confidence;
                report(reported, &segment(words, &phrase.language, Some(describe(phrase, confidence))));
                reported += 1;
            }
        }
        phrases.extend(found);
        hooks.progress(Stage::Text, done / total.max(1e-9));
    }
    Ok(phrases)
}

/// Parakeet writes the language it hears, whatever it was told, so its text can
/// correct the ear: a stretch taken for another language that reads like the
/// one spoken before or after it is in that one.
fn follow_the_text(phrases: &mut [Phrase]) {
    let mut from = 0;
    while from < phrases.len() {
        let language = phrases[from].language.clone();
        let to = from + phrases[from..].iter().take_while(|p| p.language == language).count();
        let run = &phrases[from..to];
        if run.iter().all(|p| p.engine == "parakeet") {
            let text: String = run.iter().flat_map(|p| &p.words).map(|w| w.text.as_str()).collect();
            let written = check::written_language(&text).filter(|w| *w != language);
            let neighbour = [from.checked_sub(1), Some(to)]
                .into_iter()
                .flatten()
                .filter_map(|i| phrases.get(i))
                .find(|p| written == Some(p.language.as_str()))
                .map(|p| (p.language.clone(), p.language_confidence));
            if let Some((language, confidence)) = neighbour {
                for phrase in &mut phrases[from..to] {
                    phrase.language = language.clone();
                    phrase.language_confidence = confidence;
                }
            }
        }
        from = to;
    }
}

/// Words of one phrase as a segment. In languages with spaces every word keeps
/// one in front, so the caption builder never joins two of them.
fn segment(mut words: Vec<WordTimestamp>, language: &str, asr: Option<SegmentAsr>) -> Segment {
    if let Some(first) = words.first_mut() {
        if !check::is_unspaced(language) && !first.text.starts_with(' ') {
            first.text.insert(0, ' ');
        }
    }
    Segment {
        start: words.first().map_or(0.0, |w| w.start),
        end: words.last().map_or(0.0, |w| w.end),
        text: words.iter().map(|w| w.text.as_str()).collect::<String>().trim().to_string(),
        words: Some(words),
        speaker_id: None,
        asr,
    }
}

/// Settle the times, and turn the phrases into segments and things to review.
fn assemble(phrases: Vec<Phrase>, speech: &[Span], end: f64, warnings: Vec<String>, turns: &[Turn]) -> AutoOutput {
    // Every word at once, so none is moved over a neighbour.
    let mut words: Vec<WordTimestamp> = Vec::new();
    let mut owner: Vec<usize> = Vec::new();
    for (i, phrase) in phrases.iter().enumerate() {
        // Lone punctuation is not something anybody said.
        if phrase.words.iter().any(|w| w.text.chars().any(char::is_alphanumeric)) {
            words.extend_from_slice(&phrase.words);
            owner.resize(words.len(), i);
        }
    }
    boundaries::fit_to_voice(&mut words, speech, end);
    let speaker = speakers::speakers(&words, turns);

    let mut segments = Vec::new();
    let mut from = 0;
    for i in 1..=words.len() {
        let ends = i == words.len()
            || owner[i] != owner[from]
            || speaker[i] != speaker[from]
            || words[i].start - words[i - 1].end >= SEGMENT_GAP_SECS;
        if ends {
            let phrase = &phrases[owner[from]];
            let piece = words[from..i].to_vec();
            let asr = describe(phrase, check::mean_confidence(&piece));
            segments.push(Segment {
                speaker_id: speaker[from].map(str::to_string),
                ..segment(piece, &phrase.language, Some(asr))
            });
            from = i;
        }
    }

    AutoOutput {
        segments,
        languages: summarise(&phrases),
        review: unwritten(&phrases, &words, speech),
        warnings,
    }
}

fn describe(phrase: &Phrase, confidence: Option<f32>) -> SegmentAsr {
    let mut review: Vec<String> = phrase
        .verdict
        .problems
        .iter()
        // The confidence is judged for this segment alone, just below.
        .filter(|p| !matches!(p, Problem::NoText | Problem::LowConfidence))
        .map(|p| p.code().to_string())
        .collect();
    if is_doubtful(phrase.engine, &phrase.language, confidence) {
        review.push(Problem::LowConfidence.code().to_string());
    }
    if phrase.language_confidence.is_some_and(|c| c < SURE_LANGUAGE) {
        review.push("language_uncertain".to_string());
    }
    SegmentAsr {
        engine: phrase.engine.to_string(),
        language: phrase.language.clone(),
        language_confidence: phrase.language_confidence,
        confidence,
        reason: phrase.reason.code().to_string(),
        review,
    }
}

/// Seconds and confidence of each language, most speech first.
fn summarise(phrases: &[Phrase]) -> Vec<DetectedLanguage> {
    let mut out: Vec<DetectedLanguage> = Vec::new();
    for phrase in phrases {
        let secs = phrase.span.secs();
        let sure = phrase.language_confidence.unwrap_or(1.0);
        match out.iter_mut().find(|d| d.language == phrase.language) {
            Some(d) => {
                d.confidence =
                    ((d.confidence as f64 * d.seconds + sure as f64 * secs) / (d.seconds + secs).max(1e-9)) as f32;
                d.seconds += secs;
            }
            None => out.push(DetectedLanguage { language: phrase.language.clone(), confidence: sure, seconds: secs }),
        }
    }
    out.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    out
}

/// Speech without text: whole phrases nobody could write, and long holes
/// between the words of the others.
fn unwritten(phrases: &[Phrase], words: &[WordTimestamp], speech: &[Span]) -> Vec<ReviewSpan> {
    let mut spans: Vec<Span> =
        phrases.iter().filter(|p| p.verdict.problems.contains(&Problem::NoText)).map(|p| p.span).collect();

    let mut next = 0;
    for stretch in speech {
        let mut at = stretch.start;
        while next < words.len() && words[next].start < stretch.end {
            if words[next].start - at >= HOLE_SECS {
                spans.push(Span::new(at, words[next].start));
            }
            at = at.max(words[next].end);
            next += 1;
        }
        // The last word may run into the next stretch.
        next = next.saturating_sub(1);
        if stretch.end - at >= HOLE_SECS {
            spans.push(Span::new(at, stretch.end));
        }
    }

    spans.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut out: Vec<ReviewSpan> = Vec::new();
    for span in spans {
        match out.last_mut() {
            Some(last) if span.start <= last.end + SEGMENT_GAP_SECS => last.end = last.end.max(span.end),
            _ => out.push(ReviewSpan { start: span.start, end: span.end, reason: Problem::NoText.code().to_string() }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use check::Verdict;
    use router::Reason;

    fn phrase(text: &str, start: f64, secs: f64, language: &str, sure: Option<f32>) -> Phrase {
        let list: Vec<&str> = text.split_whitespace().collect();
        let step = secs / list.len().max(1) as f64;
        Phrase {
            span: Span::new(start, start + secs),
            words: list
                .iter()
                .enumerate()
                .map(|(i, w)| WordTimestamp {
                    text: format!(" {w}"),
                    start: start + i as f64 * step,
                    end: start + (i + 1) as f64 * step,
                    probability: Some(0.9),
                })
                .collect(),
            engine: "parakeet",
            language: language.into(),
            language_confidence: sure,
            reason: Reason::Supported,
            verdict: Verdict { problems: if text.is_empty() { vec![Problem::NoText] } else { vec![] }, confidence: Some(0.9) },
        }
    }
    fn spans(phrases: &[Phrase]) -> Vec<Span> {
        phrases.iter().map(|p| p.span).collect()
    }

    #[test]
    fn phrases_become_segments_with_their_story() {
        let phrases = vec![
            phrase("hola a todos", 1.0, 1.5, "es", Some(0.98)),
            phrase("hello there", 4.0, 1.0, "en", Some(0.4)),
        ];
        let speech = spans(&phrases);
        let out = assemble(phrases, &speech, 6.0, vec![], &[]);
        assert_eq!(out.segments.len(), 2);
        let first = out.segments[0].asr.as_ref().unwrap();
        assert_eq!((out.segments[0].text.as_str(), first.engine.as_str(), first.review.len()), ("hola a todos", "parakeet", 0));
        assert_eq!(out.segments[1].asr.as_ref().unwrap().review, ["language_uncertain"]);
        assert_eq!(out.languages[0].language, "es");
        assert_eq!(out.languages.len(), 2);
        assert!(out.review.is_empty());
    }

    #[test]
    fn a_pause_inside_a_phrase_starts_a_new_segment() {
        let mut one = phrase("uno dos tres cuatro", 0.0, 2.0, "es", None);
        for word in &mut one.words[2..] {
            word.start += 1.0;
            word.end += 1.0;
        }
        let speech = [Span::new(0.0, 1.0), Span::new(2.0, 3.0)];
        let out = assemble(vec![one], &speech, 3.0, vec![], &[]);
        assert_eq!(out.segments.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["uno dos", "tres cuatro"]);
        assert_eq!(out.segments[0].asr.as_ref().unwrap().language_confidence, None);
    }

    #[test]
    fn a_new_speaker_starts_a_new_segment() {
        let one = phrase("vienes mañana claro que sí", 0.0, 2.5, "es", None);
        let turns = [
            Turn { span: Span::new(0.0, 1.0), speaker: "1".into() },
            Turn { span: Span::new(1.0, 2.5), speaker: "2".into() },
        ];
        let out = assemble(vec![one], &[Span::new(0.0, 2.5)], 3.0, vec![], &turns);
        let said: Vec<_> = out.segments.iter().map(|s| (s.speaker_id.as_deref().unwrap(), s.text.as_str())).collect();
        assert_eq!(said, [("1", "vienes mañana"), ("2", "claro que sí")]);
    }

    #[test]
    fn the_text_corrects_the_ear_only_towards_a_neighbour() {
        let german = "Initiierte Großbritannien eine Seeblockade gegen Deutschland.";
        let ukrainian = "Тільки мутації в клітинах зародкової лінії передаються дітям, в той час, як мутації в інших місцях";
        let languages = |list: &[(&str, &str)]| {
            let mut phrases: Vec<Phrase> = list
                .iter()
                .enumerate()
                .map(|(i, (text, language))| phrase(text, i as f64 * 10.0, 5.0, language, Some(0.6)))
                .collect();
            follow_the_text(&mut phrases);
            phrases.iter().map(|p| p.language.clone()).collect::<Vec<_>>()
        };
        assert_eq!(languages(&[("Bald nach dem Ausbruch.", "de"), (german, "sl"), ("Und dann?", "de")]), ["de", "de", "de"]);
        assert_eq!(languages(&[("Так.", "uk"), (ukrainian, "ru")]), ["uk", "uk"]);
        // Nobody around speaks German, so the ear keeps the last word.
        assert_eq!(languages(&[("Hola a todos.", "es"), (german, "sl")]), ["es", "sl"]);
        // A quote stays a quote.
        assert_eq!(
            languages(&[("Hola a todos.", "es"), ("This is what everybody was talking about last week.", "en")]),
            ["es", "en"]
        );
    }

    #[test]
    fn unwritten_speech_is_reported_and_not_filled_in() {
        let phrases = vec![phrase("hola", 0.0, 0.5, "es", None), phrase("", 3.0, 2.0, "es", None)];
        let speech = spans(&phrases);
        let out = assemble(phrases, &speech, 6.0, vec![], &[]);
        assert_eq!(out.segments.len(), 1);
        assert_eq!(out.review, [ReviewSpan { start: 3.0, end: 5.0, reason: "no_text".into() }]);
    }

    #[test]
    fn a_long_hole_between_words_is_reported() {
        let mut one = phrase("uno dos", 0.0, 1.0, "es", None);
        one.span.end = 6.0;
        one.words[1].start = 5.5;
        one.words[1].end = 6.0;
        let out = assemble(vec![one], &[Span::new(0.0, 6.0)], 6.0, vec![], &[]);
        assert_eq!(out.review, [ReviewSpan { start: 0.5, end: 5.5, reason: "no_text".into() }]);
    }

    #[test]
    fn lone_punctuation_is_not_a_caption() {
        let one = phrase(". ...", 0.0, 0.5, "es", None);
        assert!(assemble(vec![one], &[Span::new(0.0, 0.5)], 1.0, vec![], &[]).segments.is_empty());
    }

    #[test]
    fn windows_in_the_same_language_are_joined() {
        let window = |start: f64, end: f64| Window { pieces: vec![Span::new(start, end)] };
        let decide = |language, confidence| Decision { language, confidence };
        let spoken = group_by_language(
            vec![window(0.0, 10.0), window(10.0, 20.0), window(21.0, 25.0)],
            vec![decide(2, 1.0), decide(2, 0.5), decide(0, 0.9)],
        );
        assert_eq!(spoken.len(), 2);
        // The first two were one stretch of speech, cut only to listen to it.
        assert_eq!(spoken[0].0, [Span::new(0.0, 20.0)]);
        assert_eq!(spoken[0].1, decide(2, 0.75));
    }
}
