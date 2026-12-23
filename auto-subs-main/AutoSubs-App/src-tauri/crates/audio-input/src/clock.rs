//! Putting decoded sound where the file says it belongs.

use std::collections::VecDeque;

use crate::AudioError;

/// Longest stretch of silence given out in one go.
const SILENCE: u64 = 1 << 16;
/// A gap longer than this is a wrong number, not a pause.
const LONGEST_GAP_HOURS: u64 = 24;

/// Lays blocks of sound on the file's own clock: fills gaps with silence, and drops
/// what comes before zero or twice. Without this, a gap in a recording would move
/// everything after it.
pub(crate) struct Clock {
    rate: u32,
    /// Where the next sample belongs, in samples from zero.
    now: u64,
    /// Sound and the silence before it that wait to be given out.
    waiting: VecDeque<(u64, Vec<f32>)>,
}

impl Clock {
    pub fn new(rate: u32) -> Self {
        Self { rate, now: 0, waiting: VecDeque::new() }
    }

    /// Adds a block whose first sample belongs at `at`, which may be before zero.
    /// Collect it with [`take`](Self::take).
    pub fn place(&mut self, at: i64, samples: &[f32]) -> Result<(), AudioError> {
        // Phones and recorders write times that are some milliseconds off, while the
        // sound goes on without a break. A lost packet is 20 ms or more.
        let tolerance = i128::from(self.rate / 64);
        let mut gap = i128::from(at) - i128::from(self.now);
        if self.now > 0 && gap.abs() <= tolerance {
            gap = 0;
        }
        if gap > i128::from(LONGEST_GAP_HOURS * 3_600 * u64::from(self.rate)) {
            return Err(AudioError::damaged("the times in the file are wrong"));
        }
        let twice = usize::try_from(-gap.min(0)).unwrap_or(usize::MAX).min(samples.len());
        let samples = &samples[twice..];
        if !samples.is_empty() {
            let silence = gap.max(0) as u64;
            self.now += silence + samples.len() as u64;
            self.waiting.push_back((silence, samples.to_vec()));
        }
        Ok(())
    }

    /// Appends the next piece of what was placed. `false` when nothing is waiting.
    pub fn take(&mut self, out: &mut Vec<f32>) -> bool {
        let Some((silence, samples)) = self.waiting.front_mut() else { return false };
        let piece = (*silence).min(SILENCE);
        out.resize(out.len() + piece as usize, 0.0);
        *silence -= piece;
        if *silence == 0 {
            out.append(samples);
            self.waiting.pop_front();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place_all(rate: u32, blocks: &[(i64, &[f32])]) -> Vec<f32> {
        let mut clock = Clock::new(rate);
        let mut out = Vec::new();
        for (at, samples) in blocks {
            clock.place(*at, samples).unwrap();
        }
        while clock.take(&mut out) {}
        out
    }

    #[test]
    fn drops_what_comes_before_zero() {
        assert_eq!(place_all(100, &[(-3, &[1.0, 2.0]), (-1, &[3.0, 4.0, 5.0])]), [4.0, 5.0]);
    }

    #[test]
    fn a_late_start_is_exact() {
        // Less than the tolerance, but the start isn't rounded away.
        assert_eq!(place_all(100, &[(2, &[1.0])]), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn fills_gaps_and_ignores_rounding() {
        let block = [1.0; 200];
        let out = place_all(1_000, &[(0, &block), (211, &block), (389, &block), (620, &block)]);
        // 211 and 389 are rough times of 200 and 400; at 620 there is a gap of 20 ms.
        assert_eq!(out.len(), 820);
        assert!((0..820).all(|at| (out[at] == 0.0) == (600..620).contains(&at)));
    }

    #[test]
    fn drops_what_comes_twice() {
        let out = place_all(100, &[(0, &[1.0; 20]), (10, &[2.0; 20])]);
        assert_eq!(out.len(), 30);
        assert!(out[20..].iter().all(|s| *s == 2.0));
    }

    #[test]
    fn a_long_gap_comes_in_pieces() {
        let mut clock = Clock::new(48_000);
        let mut out = Vec::new();
        clock.place(1_000_000, &[1.0]).unwrap();
        assert!(clock.take(&mut out));
        assert_eq!(out.len(), SILENCE as usize);
        while clock.take(&mut out) {}
        assert_eq!(out.len(), 1_000_001);
        assert_eq!(out[1_000_000], 1.0);
    }

    #[test]
    fn a_gap_of_days_is_an_error() {
        let error = Clock::new(48_000).place(48_000 * 3_600 * 48, &[1.0]).unwrap_err();
        assert_eq!(error.code(), "audio_damaged");
    }
}
