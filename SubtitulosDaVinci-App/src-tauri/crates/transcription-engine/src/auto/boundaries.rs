//! Puts word times on the voice.
//!
//! Recognisers write the first word of a phrase during the silence before it,
//! about 200 ms early, and let the last one run into the pause. The pauses come
//! from the voice detector, sharpened with the sound level, and words are moved
//! out of them. Words inside running speech keep the recogniser's times.

use super::levels::{percentile, rms_db};
use super::sections::Span;
use super::SAMPLE_RATE;
use crate::types::WordTimestamp;

const HOP: usize = SAMPLE_RATE / 100;
const HOP_SECS: f64 = 0.01;
/// How far an edge may move out from where the voice detector put it. The
/// detector is late by up to 0.4 s on a weak start, and never early.
const REACH_SECS: f64 = 0.45;
/// How far it may move in.
const REACH_IN_SECS: f64 = 0.25;
/// Quiet frames that may interrupt a sound.
const DIP_FRAMES: usize = 3;
/// Silence before a "p", "t" or "k", in frames: "a parte" is a vowel, a tenth
/// of a second of nothing, and the rest.
const CLOSURE_FRAMES: usize = 16;
/// Frames a sound needs to be more than a click.
const SOUND_FRAMES: usize = 4;
/// An initial "s" or "f" lasts less than this many frames. A breath is longer.
const HISS_FRAMES: usize = 22;
/// A vowel has this much more level than its own hiss; a breath does not.
const VOICED_DB: f32 = 6.0;
/// Speech has to stand out this much for the level to say anything.
const MIN_CONTRAST_DB: f32 = 9.0;
/// Sounds weaker than this next to the voice are the room, not speech.
const FAINT_DB: f32 = 35.0;
/// Below this there is no recording at all, as between two clips on a timeline.
const NO_SOUND_DB: f32 = -85.0;
/// A word that only touches one side of a pause this much belongs to the other.
const TOUCH_SECS: f64 = 0.12;
/// A word written entirely in a pause this close to speech was spoken there.
const NEAR_SECS: f64 = 0.35;
const MIN_WORD_SECS: f64 = 0.04;

/// Sound level every 10 ms, once for the voice and once for the hiss of an
/// "s" or an "f", which a plain level hides.
pub struct Envelope {
    voice: Vec<f32>,
    hiss: Vec<f32>,
}

impl Envelope {
    pub fn new(samples: &[f32]) -> Self {
        // One-pole high-pass at 120 Hz takes out rumble; the difference between
        // samples raises the high frequencies.
        let keep = (-std::f32::consts::TAU * 120.0 / SAMPLE_RATE as f32).exp();
        let (mut previous, mut filtered) = (0.0f32, 0.0f32);
        let mut voice = Vec::with_capacity(samples.len());
        let mut hiss = Vec::with_capacity(samples.len());
        for &s in samples {
            filtered = keep * (filtered + s - previous);
            voice.push(filtered);
            hiss.push(s - previous);
            previous = s;
        }
        let levels = |signal: &[f32]| -> Vec<f32> {
            (0..signal.len().div_ceil(HOP))
                .map(|i| {
                    let centre = i * HOP + HOP / 2;
                    rms_db(&signal[centre.saturating_sub(HOP)..(centre + HOP).min(signal.len())])
                })
                .collect()
        };
        Self { voice: levels(&voice), hiss: levels(&hiss) }
    }

    /// What each frame of `around` holds, judged against the pause next to it,
    /// or `None` when speech and pause are about as loud. The number is the
    /// first frame of `around`.
    fn frames(&self, around: Span, pause: Span, speech: Span) -> Option<(usize, Vec<Frame>)> {
        let range = |s: Span| {
            let at = |t: f64| ((t.max(0.0) / HOP_SECS).round() as usize).min(self.voice.len());
            at(s.start)..at(s.end).max(at(s.start))
        };
        let threshold = |band: &[f32]| -> Option<f32> {
            // Silence without any recording says nothing about the room.
            let mut quiet: Vec<f32> = band[range(pause)].iter().copied().filter(|&l| l > NO_SOUND_DB).collect();
            if quiet.len() < SOUND_FRAMES {
                quiet = band[range(pause)].to_vec();
            }
            let mut loud = band[range(speech)].to_vec();
            if quiet.is_empty() || loud.is_empty() {
                return None;
            }
            let floor = percentile(&mut quiet, 0.35);
            let loud = percentile(&mut loud, 0.85);
            let contrast = loud - floor;
            (contrast >= MIN_CONTRAST_DB).then(|| (floor + (contrast * 0.35).clamp(6.0, 18.0)).max(loud - FAINT_DB))
        };
        let (voice, hiss) = (threshold(&self.voice), threshold(&self.hiss));
        if voice.is_none() && hiss.is_none() {
            return None;
        }
        let above = |level: f32, threshold: Option<f32>| threshold.is_some_and(|t| level >= t);
        let list = range(around)
            .map(|i| {
                let (v, h) = (self.voice[i], self.hiss[i]);
                if above(v, voice) && v - h >= VOICED_DB {
                    Frame::Voiced
                } else if above(v, voice) || above(h, hiss) {
                    Frame::Hiss
                } else {
                    Frame::Quiet
                }
            })
            .collect();
        Some((range(around).start, list))
    }

    /// Where the voice starts, near `at`, after a `pause`.
    fn onset(&self, at: f64, pause: Span, speech_end: f64) -> f64 {
        let around = Span::new((at - REACH_SECS).max(pause.start), (at + REACH_IN_SECS).min(speech_end));
        let quiet = Span::new(pause.start.max(at - 1.0), at - 0.05);
        let Some((offset, frames)) = self.frames(around, quiet, Span::new(at, (at + 0.5).min(speech_end))) else {
            return at;
        };
        let edge = ((at / HOP_SECS).round() as usize).saturating_sub(offset).min(frames.len().saturating_sub(1));
        let Some(inside) = (edge..frames.len()).find(|&i| sustained(&frames, i)) else { return at };
        (offset + walk_back(&frames, inside)) as f64 * HOP_SECS
    }

    /// Where the voice ends, near `at`, before a `pause`.
    fn offset(&self, at: f64, pause: Span, speech_start: f64) -> f64 {
        let around = Span::new((at - REACH_IN_SECS).max(speech_start), (at + REACH_IN_SECS).min(pause.end));
        let quiet = Span::new(at + 0.05, pause.end.min(at + 1.0));
        let Some((offset, frames)) = self.frames(around, quiet, Span::new((at - 0.5).max(speech_start), at)) else {
            return at;
        };
        let edge = ((at / HOP_SECS).round() as usize).saturating_sub(offset).min(frames.len());
        let Some(inside) = (0..edge).rev().find(|&i| frames[i] != Frame::Quiet) else { return at };
        let mut last = inside;
        for (i, frame) in frames.iter().enumerate().skip(inside + 1) {
            if *frame != Frame::Quiet {
                last = i;
            } else if i - last > DIP_FRAMES {
                break;
            }
        }
        (offset + last + 1) as f64 * HOP_SECS
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frame {
    Quiet,
    /// Noise: an "s", a "t", a breath.
    Hiss,
    Voiced,
}

/// First frame of the speech that `from` belongs to.
fn walk_back(frames: &[Frame], from: usize) -> usize {
    let mut first = from;
    loop {
        // Back over sound that is not interrupted for long.
        let (mut start, mut voiced) = (first, first + 1);
        let mut i = first;
        while i > 0 && start - i <= DIP_FRAMES {
            i -= 1;
            match frames[i] {
                Frame::Quiet => continue,
                Frame::Voiced => voiced = i,
                Frame::Hiss => {}
            }
            start = i;
        }
        // A hiss that long is somebody breathing in.
        if voiced <= first && voiced - start > HISS_FRAMES {
            return voiced;
        }
        first = start;

        // Speech may go on before a closed "p" or "t". Only a voice counts
        // there: a hiss on its own is a breath or a rustle.
        let limit = first.saturating_sub(CLOSURE_FRAMES);
        let earlier = (limit..first).rev().find(|&i| {
            let island = i + 1 - (0..=i).rev().take_while(|&k| frames[k] == Frame::Voiced).count();
            i + 1 - island >= SOUND_FRAMES
        });
        match earlier {
            Some(i) => first = i,
            None => return first,
        }
    }
}

/// Three of the four frames from `i` on sound, so it is not a click.
fn sustained(frames: &[Frame], i: usize) -> bool {
    let sounds = |f: &&Frame| **f != Frame::Quiet;
    sounds(&&frames[i]) && frames[i..(i + 4).min(frames.len())].iter().filter(sounds).count() >= 3.min(frames.len() - i)
}

/// Sharpen the edges of the detected speech. `speech` is in order and does not
/// overlap; neither does the result.
pub fn sharpen(speech: &[Span], envelope: &Envelope) -> Vec<Span> {
    let end = envelope.voice.len() as f64 * HOP_SECS;
    let mut out: Vec<Span> = Vec::with_capacity(speech.len());
    for (i, s) in speech.iter().enumerate() {
        let before = Span::new(i.checked_sub(1).map_or(0.0, |p| speech[p].end), s.start);
        let after = Span::new(s.end, speech.get(i + 1).map_or(end, |n| n.start));
        let from = out.last().map_or(0.0, |p| p.end);
        let start = envelope.onset(s.start, before, s.end).max(from);
        let stop = envelope.offset(s.end, after, s.start).min(after.end);
        out.push(if stop - start >= MIN_WORD_SECS { Span::new(start, stop) } else { Span::new(s.start.max(from), s.end.max(from)) });
    }
    out
}

/// Move words out of the pauses between `speech` and keep them in order.
/// `end` is the end of the audio. No text is touched.
pub fn fit_to_voice(words: &mut [WordTimestamp], speech: &[Span], end: f64) {
    let pauses: Vec<Span> = (0..=speech.len())
        .map(|i| {
            Span::new(
                i.checked_sub(1).map_or(0.0, |p| speech[p].end),
                speech.get(i).map_or(end, |s| s.start),
            )
        })
        .filter(|p| p.secs() > 0.0)
        .collect();

    let mut first = 0;
    for word in words.iter_mut() {
        while first < pauses.len() && pauses[first].end <= word.start {
            first += 1;
        }
        for pause in pauses[first..].iter().take_while(|p| p.start < word.end) {
            let before = pause.start - word.start;
            let after = word.end - pause.end;
            if before <= 0.0 && after <= 0.0 {
                // Entirely in the pause. A short first word is often written
                // there ("The", "Es"); far from any speech, the detector missed
                // it, so it stays.
                let shortest = shortest_secs(&word.text);
                if -after <= NEAR_SECS && -after <= -before {
                    (word.start, word.end) = (pause.end, pause.end + shortest);
                } else if -before <= NEAR_SECS {
                    (word.start, word.end) = (pause.start - shortest, pause.start);
                }
                break;
            }
            // Which side of the pause was the word spoken on?
            if before <= TOUCH_SECS && after > before {
                word.start = pause.end;
            } else if after <= TOUCH_SECS {
                word.end = pause.start;
                break;
            }
        }
    }
    for i in 0..words.len() {
        let floor = i.checked_sub(1).map_or(0.0, |p| words[p].end);
        let next = words.get(i + 1).map_or(f64::INFINITY, |n| n.start);
        let word = &mut words[i];
        if word.start < floor {
            word.start = floor;
            word.end = word.end.max(floor + shortest_secs(&word.text));
        } else if word.end > next && next >= word.start + shortest_secs(&word.text) {
            word.end = next;
        }
        word.end = word.end.max(word.start + MIN_WORD_SECS);
    }
}

/// A quick "nous" takes 80 ms.
fn shortest_secs(text: &str) -> f64 {
    (text.chars().filter(|c| c.is_alphanumeric()).count() as f64 * 0.03).clamp(MIN_WORD_SECS, 0.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noise bursts where somebody "speaks", over a quiet background.
    fn audio(seconds: f64, sounds: &[(f64, f64)], background: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                let noise = ((i * 7919) % 2001) as f32 / 1000.0 - 1.0;
                noise * if sounds.iter().any(|&(a, b)| t >= a && t < b) { 0.3 } else { background }
            })
            .collect()
    }
    fn word(text: &str, start: f64, end: f64) -> WordTimestamp {
        WordTimestamp { text: text.into(), start, end, probability: Some(0.9) }
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 0.015
    }

    #[test]
    fn edges_move_to_the_sound() {
        let envelope = Envelope::new(&audio(6.0, &[(1.0, 2.0), (3.0, 4.5)], 0.001));
        // The detector is a little off on every edge.
        let out = sharpen(&[Span::new(1.08, 1.9), Span::new(2.86, 4.62)], &envelope);
        assert!(close(out[0].start, 1.0) && close(out[0].end, 2.0), "{out:?}");
        assert!(close(out[1].start, 3.0) && close(out[1].end, 4.5), "{out:?}");
    }

    #[test]
    fn a_closure_inside_a_word_is_not_an_edge() {
        let envelope = Envelope::new(&audio(4.0, &[(1.0, 1.1), (1.13, 2.0)], 0.001));
        let out = sharpen(&[Span::new(1.15, 2.0)], &envelope);
        assert!(close(out[0].start, 1.0), "{out:?}");
    }

    #[test]
    fn without_contrast_the_detector_decides() {
        let envelope = Envelope::new(&audio(4.0, &[(1.0, 2.0)], 0.2));
        assert_eq!(sharpen(&[Span::new(1.1, 1.9)], &envelope), vec![Span::new(1.1, 1.9)]);
    }

    #[test]
    fn the_first_word_starts_with_the_voice() {
        let speech = [Span::new(1.0, 2.0), Span::new(3.0, 4.0)];
        let mut words = vec![word("Se", 0.78, 1.1), word("recomienda", 1.1, 2.3), word("hoy", 2.75, 3.4), word("mismo", 3.4, 4.2)];
        fit_to_voice(&mut words, &speech, 5.0);
        let times: Vec<_> = words.iter().map(|w| (w.start, w.end)).collect();
        assert_eq!(times, vec![(1.0, 1.1), (1.1, 2.0), (3.0, 3.4), (3.4, 4.0)]);
    }

    #[test]
    fn a_word_written_just_before_the_pause_belongs_after_it() {
        let speech = [Span::new(1.0, 2.0), Span::new(3.0, 4.0)];
        let mut words = vec![word("uno", 1.0, 1.95), word("dos", 1.95, 3.6)];
        fit_to_voice(&mut words, &speech, 5.0);
        assert_eq!((words[1].start, words[1].end), (3.0, 3.6));
    }

    #[test]
    fn a_pause_inside_a_long_word_changes_nothing() {
        let speech = [Span::new(1.0, 2.0), Span::new(2.15, 3.0)];
        let mut words = vec![word("extraordinariamente", 1.2, 2.8)];
        fit_to_voice(&mut words, &speech, 5.0);
        assert_eq!((words[0].start, words[0].end), (1.2, 2.8));
    }

    #[test]
    fn words_stay_in_order_and_keep_a_length() {
        let speech = [Span::new(1.0, 1.5)];
        let mut words = vec![word("a", 0.7, 0.9), word("b", 0.9, 1.0), word("c", 0.95, 1.2), word("d", 1.2, 1.2)];
        fit_to_voice(&mut words, &speech, 2.0);
        assert!(words.windows(2).all(|w| w[1].start >= w[0].start), "{words:?}");
        assert!(words.iter().all(|w| w.end - w.start >= MIN_WORD_SECS - 1e-9), "{words:?}");
    }
}
