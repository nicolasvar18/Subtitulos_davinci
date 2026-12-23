//! Breaking a subtitle's words into lines.
//!
//! A subtitle takes as few lines as it can. Among the ways to do that, the
//! cheapest wins: each line costs the square of how full it is, which favours
//! even lines, plus the cost of ending where it does. The first line costs a
//! little more than the rest, so the longer line goes at the bottom, away from
//! the picture.

use super::sense_units::{NEVER, PLAIN};
use super::{PostProcessConfig, Tok, grapheme_count};
use std::ops::Range;

const FIRST_LINE_COST: f64 = 12.0;
const LINE_COST: f64 = 11.0;
/// A word alone on a line of a longer subtitle, or only two on the first.
const FEW_WORDS_COST: f64 = 1.0;

/// The words of one stretch of speech, ready to measure any part of them.
pub(super) struct Measure<'a> {
    pub toks: &'a [Tok],
    pub max_lines: usize,
    line_chars: usize,
    line_words: usize,
    /// Characters and words before each token.
    chars: Vec<usize>,
    words: Vec<usize>,
    /// The sentence each token is in.
    sentences: Vec<Range<usize>>,
}

impl<'a> Measure<'a> {
    pub fn new(toks: &'a [Tok], cfg: &PostProcessConfig) -> Self {
        let mut chars = Vec::with_capacity(toks.len() + 1);
        let mut words = Vec::with_capacity(toks.len() + 1);
        let mut sentences = Vec::with_capacity(toks.len());
        chars.push(0);
        words.push(0);
        for (index, tok) in toks.iter().enumerate() {
            chars.push(chars[index] + usize::from(tok.leading_space) + width(tok));
            words.push(words[index] + usize::from(tok.starts_unit));
            if tok.ends_sentence || index + 1 == toks.len() {
                sentences.resize(index + 1, sentences.len()..index + 1);
            }
        }
        Self {
            toks,
            max_lines: cfg.max_lines.max(1),
            line_chars: cfg.max_chars_per_line.max(1),
            line_words: cfg.max_words_per_line.unwrap_or(usize::MAX).max(1),
            chars,
            words,
            sentences,
        }
    }

    /// The sentence a token is in, from its first token to its last.
    pub fn sentence(&self, index: usize) -> Range<usize> {
        self.sentences[index].clone()
    }

    /// Characters in a range set on one line. The space before its first word doesn't show.
    pub fn width(&self, range: Range<usize>) -> usize {
        self.chars[range.end] - self.chars[range.start] - usize::from(self.toks[range.start].leading_space)
    }

    fn word_count(&self, range: Range<usize>) -> usize {
        self.words[range.end] - self.words[range.start] + usize::from(!self.toks[range.start].starts_unit)
    }

    /// One word always fits, however long it is: there is nowhere else to put it.
    fn fits(&self, range: Range<usize>) -> bool {
        range.len() == 1 || (self.word_count(range.clone()) <= self.line_words && self.width(range) <= self.line_chars)
    }

    /// How full a line holding the whole range would be, from 0 to above 1.
    pub fn fill(&self, range: Range<usize>) -> f64 {
        let chars = self.width(range.clone()) as f64 / self.line_chars as f64;
        let words = self.word_count(range) as f64 / self.line_words as f64;
        chars.max(words)
    }
}

/// What a token shows, without the space before it.
pub(super) fn width(tok: &Tok) -> usize {
    grapheme_count(&tok.word) + grapheme_count(&tok.punc)
}

/// The best layout of the words from the start of a subtitle up to one of them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Best {
    pub lines: usize,
    /// How much worse its line breaks are than one between any two words.
    pub strain: f64,
    cost: f64,
    /// Where its last line starts, counted from the start of the subtitle.
    from: usize,
}

const NO_LAYOUT: Best = Best { lines: usize::MAX, strain: 0.0, cost: f64::INFINITY, from: 0 };

/// Lays out a subtitle that grows one word at a time.
pub(super) struct Layout<'a> {
    measure: &'a Measure<'a>,
    /// Whether a line may end inside a word, when nothing else is left.
    anywhere: bool,
    first: usize,
    best: Vec<Best>,
}

impl<'a> Layout<'a> {
    pub fn new(measure: &'a Measure<'a>, anywhere: bool) -> Self {
        Self { measure, anywhere, first: 0, best: Vec::new() }
    }

    pub fn start_at(&mut self, first: usize) {
        self.first = first;
        self.best.clear();
        self.best.push(Best { lines: 0, strain: 0.0, cost: 0.0, from: 0 });
    }

    /// Add the next word and lay out everything up to it.
    pub fn extend(&mut self) -> Best {
        let count = self.best.len();
        let best = if self.measure.fits(self.first..self.first + count) {
            Best { lines: 1, strain: 0.0, cost: self.line_cost(0, count), from: 0 }
        } else {
            self.break_before_last_line(count)
        };
        self.best.push(best);
        best
    }

    fn break_before_last_line(&self, count: usize) -> Best {
        let mut best = NO_LAYOUT;
        for from in (1..count).rev() {
            if !self.measure.fits(self.first + from..self.first + count) {
                break;
            }
            let above = self.best[from];
            let break_cost = self.measure.toks[self.first + from].break_before;
            if above.lines == usize::MAX || (break_cost >= NEVER && !self.anywhere) {
                continue;
            }
            let lines = above.lines + 1;
            let cost = above.cost + break_cost + self.line_cost(from, count);
            if lines < best.lines || (lines == best.lines && cost < best.cost) {
                best = Best { lines, strain: above.strain + (break_cost - PLAIN).max(0.0), cost, from };
            }
        }
        best
    }

    fn line_cost(&self, from: usize, to: usize) -> f64 {
        let range = self.first + from..self.first + to;
        let fill = self.measure.fill(range.clone());
        let (weight, few) = if from == 0 { (FIRST_LINE_COST, 2) } else { (LINE_COST, 1) };
        weight * fill * fill + if self.measure.word_count(range) <= few { FEW_WORDS_COST } else { 0.0 }
    }

    /// How many words each line of the last layout holds.
    fn line_lengths(&self) -> Vec<usize> {
        let mut lengths = Vec::new();
        let mut end = self.best.len() - 1;
        while end > 0 {
            let from = self.best[end].from;
            lengths.push(end - from);
            end = from;
        }
        lengths.reverse();
        lengths
    }
}

/// Break one subtitle into lines, and say how many words each line holds.
pub(super) fn wrap(measure: &Measure, range: Range<usize>) -> Vec<usize> {
    for anywhere in [false, true] {
        let mut layout = Layout::new(measure, anywhere);
        layout.start_at(range.start);
        let mut best = NO_LAYOUT;
        for _ in range.clone() {
            best = layout.extend();
        }
        if best.lines <= measure.max_lines || anywhere {
            return layout.line_lengths();
        }
    }
    unreachable!("breaking anywhere always gives a layout")
}
