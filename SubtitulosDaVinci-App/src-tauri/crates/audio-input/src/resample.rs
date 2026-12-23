//! Conversion to 16 kHz.
//!
//! A windowed-sinc filter with one set of weights for every position an output
//! sample can have between two input samples. The ratio of the two rates is kept as
//! a fraction, so positions are exact: the output can't drift, however long the
//! recording. The weights are centred on the output sample, so sounds stay where
//! they are, with no delay to compensate.

use std::f64::consts::PI;
use std::ops::RangeInclusive;

use crate::{AudioError, OUTPUT_RATE};

/// Sample rates of real recordings. Others come from damaged files, and could turn a
/// small file into days of sound.
const RATES: RangeInclusive<u32> = 4_000..=768_000;
/// Limit for rates that have little in common with 16 kHz, which take the most memory.
const MOST_WEIGHTS: usize = 1 << 23;

/// Where the filter lets go, as parts of the highest frequency both rates can hold:
/// full level up to 7.5 kHz and nothing above 8.3 kHz for a 48 kHz recording. What is
/// left between 8 and 8.3 kHz folds to just below 8 kHz, where speech has little.
const PASS: f64 = 0.9375;
const STOP: f64 = 1.0375;
/// How far down the rest is, in dB.
const REJECTION: f64 = 90.0;
/// Weights are added up in groups of this size, which compilers turn into vector code.
const LANES: usize = 16;

pub(crate) struct Resampler {
    /// Output samples per `down` input samples.
    up: usize,
    down: usize,
    /// Weights per output sample.
    taps: usize,
    /// `up` sets of `taps` weights. Empty when the rates are the same.
    weights: Vec<f32>,
    /// Input that is still needed. It starts with silence, for the samples before the first.
    input: Vec<f32>,
    /// Where in `input` the weights of the next output sample start.
    at: usize,
    /// How far that sample is past an input sample, in parts of `up`.
    phase: usize,
    read: u64,
    written: u64,
}

impl Resampler {
    pub fn new(rate: u32) -> Result<Self, AudioError> {
        let unusual = || AudioError::not_supported(format!("a sample rate of {rate} Hz"));
        if !RATES.contains(&rate) {
            return Err(unusual());
        }
        let divisor = gcd(rate, OUTPUT_RATE);
        let up = (OUTPUT_RATE / divisor) as usize;
        let down = (rate / divisor) as usize;
        let (at, phase, read, written) = (0, 0, 0, 0);
        if up == down {
            return Ok(Self {
                up,
                down,
                taps: 0,
                weights: Vec::new(),
                input: Vec::new(),
                at,
                phase,
                read,
                written,
            });
        }
        let top = f64::from(rate.min(OUTPUT_RATE)) / 2.0;
        let slope = (STOP - PASS) * top / f64::from(rate);
        let cutoff = (STOP + PASS) / 2.0 * top / f64::from(rate);
        let taps = ((REJECTION - 7.95) / (2.285 * 2.0 * PI * slope)).ceil() as usize + 1;
        let taps = taps.next_multiple_of(LANES);
        if up * taps > MOST_WEIGHTS {
            return Err(unusual());
        }
        // The middle weights belong to the input samples around the output sample.
        let input = vec![0.0; taps / 2 - 1];
        Ok(Self { up, down, taps, weights: weights(up, taps, cutoff), input, at, phase, read, written })
    }

    /// Takes the next input samples and appends the output that is ready.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        self.read += input.len() as u64;
        if self.weights.is_empty() {
            self.written += input.len() as u64;
            out.extend_from_slice(input);
            return;
        }
        self.input.extend_from_slice(input);
        self.run(u64::MAX, out);
    }

    /// Appends what is left. The output covers the whole input: it ends at the first
    /// sample at or after its end.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.weights.is_empty() {
            return;
        }
        let total = (u128::from(self.read) * self.up as u128).div_ceil(self.down as u128) as u64;
        self.input.resize(self.input.len() + self.taps, 0.0);
        self.run(total, out);
    }

    fn run(&mut self, total: u64, out: &mut Vec<f32>) {
        while self.written < total && self.at + self.taps <= self.input.len() {
            let weights = &self.weights[self.phase * self.taps..][..self.taps];
            out.push(weighted_sum(&self.input[self.at..][..self.taps], weights));
            self.written += 1;
            self.phase += self.down;
            self.at += self.phase / self.up;
            self.phase %= self.up;
        }
        let used = self.at.min(self.input.len());
        self.input.drain(..used);
        self.at -= used;
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The filter's weights for output samples at 0, 1/up, 2/up ... past an input sample.
/// `cutoff` is in periods per input sample.
fn weights(up: usize, taps: usize, cutoff: f64) -> Vec<f32> {
    let beta = 0.1102 * (REJECTION - 8.7);
    let half = taps as f64 / 2.0;
    let mut all = Vec::with_capacity(up * taps);
    let mut set = vec![0.0; taps];
    for phase in 0..up {
        let past = phase as f64 / up as f64;
        for (tap, weight) in set.iter_mut().enumerate() {
            let distance = tap as f64 - (half - 1.0) - past;
            let angle = 2.0 * PI * cutoff * distance;
            let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
            let edge = (1.0 - (distance / half).powi(2)).max(0.0).sqrt();
            *weight = sinc * bessel_i0(beta * edge);
        }
        // Every set adds up to 1, so a constant level stays constant.
        let sum: f64 = set.iter().sum();
        all.extend(set.iter().map(|weight| (weight / sum) as f32));
    }
    all
}

/// The function that shapes a Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let quarter = x * x / 4.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    let mut n = 1.0;
    while term > sum * 1e-16 {
        term *= quarter / (n * n);
        sum += term;
        n += 1.0;
    }
    sum
}

fn weighted_sum(samples: &[f32], weights: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; LANES];
    for (samples, weights) in samples.as_chunks::<LANES>().0.iter().zip(weights.as_chunks::<LANES>().0) {
        for lane in 0..LANES {
            lanes[lane] += samples[lane] * weights[lane];
        }
    }
    lanes.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: [u32; 14] = [
        8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 44_056, 47_952, 48_000, 88_200, 96_000,
        192_000,
    ];

    fn resample(rate: u32, input: &[f32], block: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(rate).unwrap();
        let mut out = Vec::new();
        for block in input.chunks(block) {
            resampler.push(block, &mut out);
        }
        resampler.finish(&mut out);
        out
    }

    fn tone(rate: u32, frequency: f64, seconds: f64) -> Vec<f32> {
        let step = 2.0 * PI * frequency / f64::from(rate);
        (0..(f64::from(rate) * seconds) as usize).map(|n| (step * n as f64).sin() as f32).collect()
    }

    fn db(ratio: f64) -> f64 {
        20.0 * ratio.max(1e-12).log10()
    }

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn a_tone_comes_out_as_the_same_tone() {
        for rate in USUAL {
            for frequency in [100.0, 1_000.0, 3_500.0, 7_400.0] {
                if frequency > 0.92 * f64::from(rate) / 2.0 {
                    continue;
                }
                let out = resample(rate, &tone(rate, frequency, 0.5), 1_000);
                let ideal = tone(16_000, frequency, 0.5);
                assert_eq!(out.len(), ideal.len(), "{rate} Hz");
                // Leaves out the edges, where the filter reaches into the silence outside.
                let middle = 400..out.len() - 400;
                let error: Vec<f32> = middle.clone().map(|n| out[n] - ideal[n]).collect();
                let level = db(rms(&error) / rms(&ideal[middle]));
                // A shift of 10 microseconds would already be -24 dB at 1 kHz.
                assert!(level < -75.0, "{frequency} Hz at {rate} Hz: error {level:.1} dB");
            }
        }
    }

    #[test]
    fn what_16_khz_cannot_hold_is_removed() {
        for rate in [44_100, 48_000, 96_000] {
            for frequency in [8_400.0, 10_000.0, 15_000.0, 20_000.0] {
                let out = resample(rate, &tone(rate, frequency, 0.5), 4_096);
                let level = db(rms(&out[400..out.len() - 400]) / rms(&tone(rate, frequency, 0.5)));
                assert!(level < -85.0, "{frequency} Hz at {rate} Hz: left at {level:.1} dB");
            }
        }
    }

    #[test]
    fn the_size_of_the_blocks_does_not_matter() {
        let input = tone(44_100, 440.0, 0.3);
        let whole = resample(44_100, &input, input.len());
        for block in [1, 7, 441, 5_000] {
            assert_eq!(resample(44_100, &input, block), whole);
        }
    }

    #[test]
    fn the_same_rate_is_left_alone() {
        let input = tone(16_000, 440.0, 0.1);
        assert_eq!(resample(16_000, &input, 100), input);
    }

    #[test]
    fn covers_the_whole_input() {
        for rate in USUAL {
            for samples in [1_usize, 2, 100, 44_101] {
                let expected = (samples as u64 * 16_000).div_ceil(u64::from(rate)) as usize;
                assert_eq!(resample(rate, &vec![0.1; samples], 64).len(), expected, "{samples} at {rate} Hz");
            }
        }
        assert!(resample(48_000, &[], 64).is_empty());
    }

    #[test]
    fn refuses_rates_that_no_recording_has() {
        for rate in [0, 1, 3_999, 383_999, 1_449_792, u32::MAX] {
            assert_eq!(
                Resampler::new(rate).err().map(|error| error.code()),
                Some("audio_not_supported"),
                "{rate} Hz"
            );
        }
        // Nothing in common with 16 kHz, but still possible.
        assert_eq!(resample(44_099, &tone(44_099, 440.0, 0.1), 500).len(), 1_600);
    }

    /// Two hours at an awkward rate, with one click near the end.
    #[test]
    fn a_click_after_two_hours_is_on_time() {
        const RATE: u64 = 47_952;
        const BLOCK: usize = 1 << 16;
        let total = 7_200 * RATE;
        let click = total - RATE / 2;
        let mut resampler = Resampler::new(RATE as u32).unwrap();
        let mut out = Vec::new();
        let (mut start, mut written, mut loudest) = (0_u64, 0_u64, (0_u64, 0.0_f32));
        while start < total {
            let mut block = vec![0.0; (total - start).min(BLOCK as u64) as usize];
            if let Some(sample) = click.checked_sub(start).and_then(|at| block.get_mut(at as usize)) {
                *sample = 1.0;
            }
            start += block.len() as u64;
            resampler.push(&block, &mut out);
            if start == total {
                resampler.finish(&mut out);
            }
            for sample in out.drain(..) {
                if sample > loudest.1 {
                    loudest = (written, sample);
                }
                written += 1;
            }
        }
        assert_eq!(written, 7_200 * 16_000);
        // The nearest output sample is at most half a sample (0.03 ms) away.
        let late = loudest.0 as f64 / 16_000.0 - click as f64 / RATE as f64;
        assert!(late.abs() <= 0.5 / 16_000.0 + 1e-9, "{:.4} ms late", late * 1_000.0);
    }
}
