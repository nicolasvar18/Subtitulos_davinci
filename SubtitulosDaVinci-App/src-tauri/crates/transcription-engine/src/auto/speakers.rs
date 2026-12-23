//! Who says each word, when the speakers were told apart.

use super::Span;
use crate::types::WordTimestamp;

/// A stretch in which one person speaks. Turns are in order and don't overlap.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub span: Span,
    pub speaker: String,
}

/// A word this close to a turn still belongs to it.
const REACH_SECS: f64 = 0.5;
/// Somebody else for less than this, without a pause on either side, is the
/// other person humming along, not a new sentence.
const SLIP_SECS: f64 = 0.4;
const SLIP_PAUSE_SECS: f64 = 0.15;

/// The speaker of each word. `None` only when nobody is known around it.
pub(super) fn speakers<'a>(words: &[WordTimestamp], turns: &'a [Turn]) -> Vec<Option<&'a str>> {
    let mut out: Vec<Option<&str>> = words.iter().map(|w| speaker_at((w.start + w.end) / 2.0, turns)).collect();

    // A word nobody claims goes with the sentence it is in.
    for i in 1..out.len() {
        if out[i].is_none() {
            out[i] = out[i - 1];
        }
    }
    for i in (1..out.len()).rev() {
        if out[i - 1].is_none() {
            out[i - 1] = out[i];
        }
    }

    let mut from = 0;
    for i in 1..=out.len() {
        if i < out.len() && out[i] == out[from] {
            continue;
        }
        if from > 0
            && i < out.len()
            && out[from - 1] == out[i]
            && words[i - 1].end - words[from].start < SLIP_SECS
            && words[from].start - words[from - 1].end < SLIP_PAUSE_SECS
            && words[i].start - words[i - 1].end < SLIP_PAUSE_SECS
        {
            let around = out[i];
            out[from..i].fill(around);
        }
        from = i;
    }
    out
}

fn speaker_at(time: f64, turns: &[Turn]) -> Option<&str> {
    let next = turns.partition_point(|t| t.span.end <= time);
    let distance = |t: &Turn| (t.span.start - time).max(time - t.span.end).max(0.0);
    [next.checked_sub(1), Some(next)]
        .into_iter()
        .flatten()
        .filter_map(|i| turns.get(i))
        .filter(|t| distance(t) <= REACH_SECS)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .map(|t| t.speaker.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(start: f64, end: f64) -> WordTimestamp {
        WordTimestamp { text: " x".into(), start, end, probability: None }
    }
    fn turn(start: f64, end: f64, speaker: &str) -> Turn {
        Turn { span: Span::new(start, end), speaker: speaker.into() }
    }

    #[test]
    fn words_go_to_the_turn_they_are_in() {
        let turns = [turn(0.0, 2.0, "1"), turn(2.0, 4.0, "2")];
        let words = [word(0.1, 0.5), word(1.8, 2.1), word(1.9, 2.4), word(3.0, 3.5)];
        assert_eq!(speakers(&words, &turns), [Some("1"), Some("1"), Some("2"), Some("2")]);
    }

    #[test]
    fn words_between_turns_go_to_the_closest_or_to_their_sentence() {
        let turns = [turn(0.0, 1.0, "1"), turn(9.0, 10.0, "2")];
        let words = [word(0.2, 0.6), word(1.2, 1.4), word(4.0, 4.4), word(8.7, 8.9)];
        assert_eq!(speakers(&words, &turns), [Some("1"), Some("1"), Some("1"), Some("2")]);
        assert_eq!(speakers(&[word(5.0, 5.2), word(8.8, 9.2)], &turns), [Some("2"), Some("2")]);
    }

    #[test]
    fn humming_along_does_not_cut_a_sentence_but_an_answer_does() {
        let turns = [turn(0.0, 2.0, "1"), turn(2.0, 2.3, "2"), turn(2.3, 5.0, "1")];
        let along = [word(1.5, 1.95), word(2.0, 2.3), word(2.35, 2.8)];
        assert_eq!(speakers(&along, &turns), [Some("1"); 3]);
        let answer = [word(1.2, 1.6), word(2.0, 2.3), word(2.8, 3.2)];
        assert_eq!(speakers(&answer, &turns), [Some("1"), Some("2"), Some("1")]);
    }

    #[test]
    fn without_turns_nobody_speaks() {
        assert_eq!(speakers(&[word(0.0, 1.0)], &[]), [None]);
        assert!(speakers(&[], &[turn(0.0, 1.0, "1")]).is_empty());
    }
}
