//! Turns detected speech into pieces to recognise.
//!
//! Cuts fall in pauses. Speech that runs on without one is cut with an overlap
//! and the repeated words are removed afterwards.

use super::{levels::{percentile, rms_db}, SAMPLE_RATE};
use crate::types::WordTimestamp;

/// A stretch of time, in seconds from the start of the audio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

impl Span {
    pub fn new(start: f64, end: f64) -> Self {
        Self { start, end }
    }
    pub fn secs(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }
    pub fn overlap(&self, other: &Span) -> f64 {
        (self.end.min(other.end) - self.start.max(other.start)).max(0.0)
    }
    /// The samples it covers, clamped to the audio.
    pub fn of<'a>(&self, samples: &'a [f32]) -> &'a [f32] {
        let at = |t: f64| ((t.max(0.0) * SAMPLE_RATE as f64).round() as usize).min(samples.len());
        let (start, end) = (at(self.start), at(self.end));
        &samples[start..end.max(start)]
    }
}

/// Longest audio handed to a recogniser at once. Whisper reads 30 s at most.
pub const MAX_CHUNK_SECS: f64 = 28.0;
/// The same for the languages whose text takes Whisper the most room.
const MAX_SPELLED_OUT_SECS: f64 = 10.0;

pub fn max_chunk_secs(language: &str) -> f64 {
    if super::check::is_spelled_out(language) {
        MAX_SPELLED_OUT_SECS
    } else {
        MAX_CHUNK_SECS
    }
}
/// A silence longer than this always separates two chunks.
const MAX_GAP_SECS: f64 = 2.0;
/// How far back from the length limit a cut may move to find a quiet spot.
const CUT_SEARCH_SECS: f64 = 8.0;
/// Audio shared by two chunks when there was no quiet spot between them.
const OVERLAP_SECS: f64 = 2.0;
/// A cut needs this much less level than the speech around it.
const QUIET_BELOW_SPEECH_DB: f32 = 15.0;

/// Audio to recognise in one go.
#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    /// The stretch whose words belong to this chunk.
    pub span: Span,
    /// The detected speech inside it.
    pub speech: Vec<Span>,
    /// Set when the chunk starts inside running speech, so its first words
    /// repeat the end of the chunk before.
    pub overlaps_previous: bool,
}

impl Chunk {
    pub fn speech_secs(&self) -> f64 {
        self.speech.iter().map(Span::secs).sum()
    }
}

/// The quietest 40 ms in `within`, when they are clearly quieter than speech.
fn quiet_spot(samples: &[f32], within: Span) -> Option<f64> {
    const STEP: usize = SAMPLE_RATE / 100;
    let audio = within.of(samples);
    let mut levels: Vec<f32> = audio.windows(4 * STEP).step_by(STEP).map(rms_db).collect();
    let (at, &lowest) = levels.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1))?;
    let speech = percentile(&mut levels, 0.7);
    (lowest <= speech - QUIET_BELOW_SPEECH_DB)
        .then(|| within.start.max(0.0) + (at * STEP + 2 * STEP) as f64 / SAMPLE_RATE as f64)
}

/// Cut one stretch of speech that is longer than `max` seconds.
/// The flag says whether a piece overlaps the one before it.
fn split_long(samples: &[f32], speech: Span, max: f64) -> Vec<(Span, bool)> {
    let mut out = Vec::new();
    let (mut start, mut overlaps) = (speech.start, false);
    while speech.end - start > max {
        let limit = start + max;
        match quiet_spot(samples, Span::new(limit - CUT_SEARCH_SECS.min(max / 2.0), limit)) {
            Some(cut) => {
                out.push((Span::new(start, cut), overlaps));
                (start, overlaps) = (cut, false);
            }
            None => {
                out.push((Span::new(start, limit), overlaps));
                (start, overlaps) = (limit - OVERLAP_SECS, true);
            }
        }
    }
    out.push((Span::new(start, speech.end), overlaps));
    out
}

/// Group speech into chunks of at most `max` seconds. When a group is full it
/// is cut at its longest pause, so sentences stay together.
pub fn chunks(samples: &[f32], speech: &[Span], max: f64) -> Vec<Chunk> {
    let pieces: Vec<(Span, bool)> = speech.iter().flat_map(|&s| split_long(samples, s, max)).collect();
    let mut out: Vec<Chunk> = Vec::new();
    let mut open: Vec<Span> = Vec::new();
    let mut overlaps = false;

    let close = |spans: Vec<Span>, overlaps: bool, out: &mut Vec<Chunk>| {
        if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
            out.push(Chunk { span: Span::new(first.start, last.end), speech: spans, overlaps_previous: overlaps });
        }
    };

    for (piece, repeats) in pieces {
        let gap = open.last().map_or(0.0, |l| piece.start - l.end);
        if repeats || gap > MAX_GAP_SECS {
            close(std::mem::take(&mut open), std::mem::take(&mut overlaps), &mut out);
            overlaps = repeats;
        }
        while open.first().is_some_and(|f| piece.end - f.start > max) {
            // Longest pause among the open pieces and the one arriving. A later
            // pause wins a tie, which keeps the chunks long.
            let cut = (1..=open.len())
                .max_by(|&a, &b| {
                    let pause = |i: usize| open.get(i).map_or(piece.start, |s| s.start) - open[i - 1].end;
                    pause(a).total_cmp(&pause(b))
                })
                .unwrap_or(open.len());
            let rest = open.split_off(cut);
            close(std::mem::replace(&mut open, rest), std::mem::take(&mut overlaps), &mut out);
        }
        open.push(piece);
    }
    close(open, overlaps, &mut out);
    out
}

/// Two words that sound the same: case, punctuation and accents apart.
pub fn same_word(a: &str, b: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    let plain = |s: &str| -> String {
        s.nfd().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    };
    let (a, b) = (plain(a), plain(b));
    !a.is_empty() && a == b
}

/// Where to switch from the words of one chunk to those of the next, which
/// heard the last `overlap` again: how many of the first to keep and how many
/// of the second to skip. The switch falls inside the longest run of words both
/// heard at the same time; without one, in the middle of the overlap.
pub fn seam(previous: &[WordTimestamp], next: &[WordTimestamp], overlap: Span) -> (usize, usize) {
    const SAME_TIME_SECS: f64 = 0.4;
    let tail = previous.iter().position(|w| w.end > overlap.start - SAME_TIME_SECS).unwrap_or(previous.len());
    let head = next.iter().position(|w| w.start > overlap.end + SAME_TIME_SECS).unwrap_or(next.len());

    let mut best = (0, 0, 0);
    for i in tail..previous.len() {
        for j in 0..head {
            let run = previous[i..]
                .iter()
                .zip(&next[j..head])
                .take_while(|(a, b)| same_word(&a.text, &b.text) && (a.start - b.start).abs() < SAME_TIME_SECS)
                .count();
            if run > best.0 {
                best = (run, i, j);
            }
        }
    }
    let (run, i, j) = best;
    if run > 0 {
        // The middle of the run, where both had context.
        return (i + run.div_ceil(2), j + run.div_ceil(2));
    }
    let middle = (overlap.start + overlap.end) / 2.0;
    let first_after = |words: &[WordTimestamp]| {
        words.iter().position(|w| (w.start + w.end) / 2.0 >= middle).unwrap_or(words.len())
    };
    (first_after(previous), first_after(next))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, start: f64) -> WordTimestamp {
        WordTimestamp { text: text.into(), start, end: start + 0.3, probability: None }
    }
    /// Both lists joined at the seam.
    fn joined(a: &[WordTimestamp], b: &[WordTimestamp]) -> String {
        let (keep, skip) = seam(a, b, Span::new(26.0, 28.0));
        a[..keep].iter().chain(&b[skip..]).map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
    }
    /// Loud noise with silent stretches.
    fn audio(seconds: f64, silences: &[(f64, f64)]) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                let quiet = silences.iter().any(|&(a, b)| t >= a && t < b);
                let noise = ((i * 7919) % 201) as f32 / 100.0 - 1.0;
                noise * if quiet { 0.0005 } else { 0.3 }
            })
            .collect()
    }

    #[test]
    fn neighbouring_phrases_share_a_chunk() {
        let speech = [Span::new(1.0, 3.0), Span::new(3.4, 6.0), Span::new(9.5, 11.0)];
        let out = chunks(&audio(12.0, &[]), &speech, MAX_CHUNK_SECS);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].span, Span::new(1.0, 6.0));
        assert_eq!(out[1].speech, vec![Span::new(9.5, 11.0)]);
    }

    #[test]
    fn a_full_chunk_is_cut_at_its_longest_pause() {
        let speech = [Span::new(0.0, 10.0), Span::new(11.5, 20.0), Span::new(20.3, 27.0), Span::new(27.3, 32.0)];
        let out = chunks(&audio(33.0, &[]), &speech, MAX_CHUNK_SECS);
        assert_eq!(out.iter().map(|c| c.span).collect::<Vec<_>>(), vec![Span::new(0.0, 10.0), Span::new(11.5, 32.0)]);
    }

    #[test]
    fn long_speech_is_cut_in_a_short_pause() {
        let samples = audio(50.0, &[(24.0, 24.12)]);
        let out = chunks(&samples, &[Span::new(0.0, 50.0)], MAX_CHUNK_SECS);
        assert!((out[0].span.end - 24.06).abs() < 0.05, "{:?}", out[0].span);
        assert_eq!(out[1].span.start, out[0].span.end);
        assert!(!out[1].overlaps_previous);
    }

    #[test]
    fn speech_without_pauses_overlaps() {
        let out = chunks(&audio(70.0, &[]), &[Span::new(0.0, 70.0)], MAX_CHUNK_SECS);
        assert!(out.iter().all(|c| c.span.secs() <= MAX_CHUNK_SECS));
        assert!(out[1..].iter().all(|c| c.overlaps_previous));
        assert_eq!(out[1].span.start, out[0].span.end - OVERLAP_SECS);
        assert_eq!(out.last().unwrap().span.end, 70.0);
    }

    #[test]
    fn repeated_words_are_removed_once() {
        let a = [word("uno", 24.0), word("dos", 26.2), word("tres", 26.8), word("cuatro", 27.4)];
        let b = [word("Dos", 26.3), word("tres,", 26.8), word("cuatro", 27.5), word("cinco", 28.1)];
        assert_eq!(joined(&a, &b), "uno dos tres cuatro cinco");
    }

    #[test]
    fn a_word_cut_in_half_is_taken_from_the_chunk_that_heard_it() {
        // The first chunk ends inside "cuatrocientos", the second starts inside "dos".
        let a = [word("dos", 26.1), word("tres", 26.8), word("cuatro", 27.7)];
        let b = [word("os", 26.0), word("tres", 26.8), word("cuatrocientos", 27.6)];
        assert_eq!(joined(&a, &b), "dos tres cuatrocientos");
    }

    #[test]
    fn a_real_repetition_is_kept() {
        let a = [word("no", 26.2), word("no", 27.0)];
        let b = [word("no", 26.2), word("no", 27.0), word("no", 28.4)];
        assert_eq!(joined(&a, &b), "no no no");
    }

    #[test]
    fn without_common_words_the_middle_decides() {
        let a = [word("alpha", 26.1), word("beta", 27.5)];
        let b = [word("gamma", 26.2), word("delta", 27.4)];
        assert_eq!(joined(&a, &b), "alpha delta");
    }

    #[test]
    fn every_second_of_speech_ends_up_in_a_chunk() {
        let speech = [Span::new(0.2, 41.0), Span::new(41.3, 44.0), Span::new(60.0, 60.4), Span::new(61.0, 95.0)];
        let out = chunks(&audio(96.0, &[(12.0, 12.1), (80.0, 80.1)]), &speech, MAX_CHUNK_SECS);
        for s in speech {
            let mut t = s.start;
            while t < s.end {
                assert!(out.iter().any(|c| c.span.start <= t && t <= c.span.end), "{t} is missing");
                t += 0.05;
            }
        }
        assert!(out.iter().all(|c| c.span.secs() <= MAX_CHUNK_SECS + 1e-9), "{out:?}");
    }
}
