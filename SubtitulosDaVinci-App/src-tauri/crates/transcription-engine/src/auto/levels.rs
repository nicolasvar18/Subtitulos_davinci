//! Loudness levelling ahead of speech detection.
//!
//! Silero VAD and the recognisers miss speech recorded very quietly: clips at
//! -60 dBFS came back empty while the same clips at a normal level had a 4.5 %
//! word error rate. Only quiet stretches that vary like speech does are raised;
//! steady room noise and silence keep their level.

use super::SAMPLE_RATE;

const FRAME: usize = SAMPLE_RATE * 30 / 1000;
/// Audio that decides the gain at one point, and how often it is decided.
const WINDOW_SECS: f64 = 4.0;
const HOP_SECS: f64 = 0.5;
/// Level loud frames of speech are raised to.
const TARGET_DB: f32 = -20.0;
const MAX_GAIN_DB: f32 = 50.0;
/// Speech goes well above its own pauses. Below this range it is steady noise.
const MIN_RANGE_DB: f32 = 12.0;
/// Nothing usable is left under this level in 16-bit audio.
const SILENCE_DB: f32 = -76.0;

/// RMS level of `samples` in dBFS.
pub(crate) fn rms_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -120.0;
    }
    let mean = samples.iter().map(|&s| (s as f64) * (s as f64)).sum::<f64>() / samples.len() as f64;
    (10.0 * (mean + 1e-12).log10()) as f32
}

/// The value below which a `fraction` of `values` lies. `values` is reordered.
pub(crate) fn percentile(values: &mut [f32], fraction: f64) -> f32 {
    if values.is_empty() {
        return f32::NAN;
    }
    let index = ((values.len() - 1) as f64 * fraction).round() as usize;
    *values.select_nth_unstable_by(index, f32::total_cmp).1
}

/// `samples` as floats, with quiet speech raised to a normal level.
pub fn level(samples: &[i16]) -> Vec<f32> {
    let mut out: Vec<f32> = samples.iter().map(|&s| s as f32 / 32768.0).collect();
    let frames: Vec<f32> = out.chunks(FRAME).map(rms_db).collect();
    if frames.is_empty() {
        return out;
    }

    let per_sec = SAMPLE_RATE as f64 / FRAME as f64;
    let half = (WINDOW_SECS / 2.0 * per_sec) as usize;
    let hop = (HOP_SECS * per_sec) as usize;
    let mut scratch = Vec::with_capacity(2 * half + 1);
    let gains: Vec<f32> = (0..frames.len().div_ceil(hop) + 1)
        .map(|i| {
            let centre = (i * hop).min(frames.len() - 1);
            scratch.clear();
            scratch.extend_from_slice(&frames[centre.saturating_sub(half)..(centre + half + 1).min(frames.len())]);
            let loud = percentile(&mut scratch, 0.95);
            let floor = percentile(&mut scratch, 0.10);
            if loud < SILENCE_DB || loud - floor < MIN_RANGE_DB {
                0.0
            } else {
                (TARGET_DB - loud).clamp(0.0, MAX_GAIN_DB)
            }
        })
        .collect();
    if gains.iter().all(|&g| g == 0.0) {
        return out;
    }

    // Straight lines between the decided gains, in decibels, so the level
    // never jumps.
    let step = hop * FRAME;
    for (i, sample) in out.iter_mut().enumerate() {
        let (at, rest) = (i / step, (i % step) as f32 / step as f32);
        let db = gains[at] + (gains[at + 1] - gains[at]) * rest;
        if db > 0.0 {
            *sample = (*sample * 10f32.powf(db / 20.0)).clamp(-1.0, 1.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bursts of a 220 Hz tone, 0.4 s on and 0.2 s off, over quiet noise.
    fn bursts(seconds: f64, amplitude: f32) -> Vec<i16> {
        (0..(seconds * SAMPLE_RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / SAMPLE_RATE as f64;
                let on = t % 0.6 < 0.4;
                let tone = (t * 220.0 * std::f64::consts::TAU).sin() as f32 * amplitude;
                let noise = ((i * 7919) % 5) as f32 - 2.0;
                ((if on { tone * 32767.0 } else { 0.0 }) + noise) as i16
            })
            .collect()
    }

    fn level_of(samples: &[f32], from: f64, to: f64) -> f32 {
        let at = |t: f64| (t * SAMPLE_RATE as f64) as usize;
        rms_db(&samples[at(from)..at(to)])
    }

    #[test]
    fn quiet_speech_is_raised() {
        let out = level(&bursts(12.0, 0.002));
        assert!((level_of(&out, 6.05, 6.35) - TARGET_DB).abs() < 3.0, "{}", level_of(&out, 6.05, 6.35));
    }

    #[test]
    fn normal_speech_is_left_alone() {
        let input = bursts(8.0, 0.5);
        let out = level(&input);
        assert!(out.iter().zip(&input).all(|(a, &b)| *a == b as f32 / 32768.0));
    }

    #[test]
    fn steady_noise_and_silence_are_not_raised() {
        let noise: Vec<i16> = (0..SAMPLE_RATE * 8).map(|i| ((i * 7919) % 61) as i16 - 30).collect();
        let out = level(&noise);
        assert!(out.iter().zip(&noise).all(|(a, &b)| *a == b as f32 / 32768.0));
        assert!(level(&vec![0; SAMPLE_RATE * 8]).iter().all(|&s| s == 0.0));
        assert!(level(&[]).is_empty());
    }

    #[test]
    fn a_quiet_speaker_after_a_loud_one_is_raised() {
        let mut input = bursts(12.0, 0.5);
        input.extend(bursts(12.0, 0.003));
        let out = level(&input);
        assert!(level_of(&out, 18.05, 18.35) > -26.0);
        assert!(level_of(&out, 6.05, 6.35) > -12.0, "the loud speaker keeps the level");
    }
}
