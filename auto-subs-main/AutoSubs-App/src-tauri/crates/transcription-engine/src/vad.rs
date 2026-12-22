use whisper_rs::{WhisperVadContext, WhisperVadContextParams, WhisperVadParams};
use crate::types::SpeechSegment;
use eyre::Result;

/// What the models picked by name use. A silence has to last 500 ms, as in
/// Silero and pyannote: with 200 ms, natural pauses inside a phrase cut it into
/// pieces, particularly in languages with more of them (e.g. Russian).
pub const WHOLE_PHRASES: VadSettings =
    VadSettings { start_pad_ms: 200, end_pad_ms: 200, min_silence_ms: 500, threshold: 0.5 };

/// Detect speech segments with Silero VAD via whisper-rs. Input `int_samples` must be mono i16 at 16_000 Hz.
///
/// Silero reports tight boundaries and can clip a word's onset/offset, so the
/// ASR sees a partial word at a chunk edge (half words, or stray symbols with
/// normalizing models). Boundaries are grown by the padding in `settings`,
/// taking audio only from the surrounding silence.
pub fn get_segments(
    vad_model: &str,
    int_samples: &[i16],
    settings: &VadSettings,
) -> Result<Vec<SpeechSegment>> {
    // Convert entire integer buffer to f32 for VAD processing
    let mut samples = vec![0.0f32; int_samples.len()];
    whisper_rs::convert_integer_to_float_audio(int_samples, &mut samples)?;

    // The VAD graph is tiny (a single-window Silero LSTM). Running it with
    // multiple threads hits a known ggml threadpool race/deadlock on tiny
    // graphs, especially on Windows, which can cause VAD to hang
    // indefinitely on longer audio. Use a single thread to avoid the threadpool.
    let mut ctx_params = WhisperVadContextParams::new();
    ctx_params.set_n_threads(1);
    let mut vad = WhisperVadContext::new(vad_model, ctx_params)?;

    let mut vadp = WhisperVadParams::new();
    vadp.set_min_silence_duration(settings.min_silence_ms as i32);
    vadp.set_threshold(settings.threshold);

    let segs = vad.segments_from_samples(vadp, &samples)?;

    // Convert VAD centiseconds to seconds and slice samples from the original buffer
    let raw: Vec<(f64, f64)> = segs
        .map(|s| ((s.start as f64) / 100.0, (s.end as f64) / 100.0))
        .filter(|(st, en)| en > st)
        .map(|(start, end)| Voice { start, end, sure: is_sure(vad.probabilities(), start, end, settings.sure()) })
        .filter(Voice::may_be_a_person)
        .map(|v| (v.start, v.end))
        .collect();

    Ok(build_segments(&raw, int_samples, settings))
}

/// How speech is told apart from silence.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VadSettings {
    /// Audio given to the recogniser before and after each stretch of speech.
    pub start_pad_ms: u32,
    pub end_pad_ms: u32,
    /// Shorter silences do not separate two stretches of speech.
    pub min_silence_ms: u32,
    /// Speech probability, 0 to 1, above which a frame counts as speech.
    pub threshold: f32,
}

impl Default for VadSettings {
    fn default() -> Self {
        Self { start_pad_ms: 200, end_pad_ms: 200, min_silence_ms: 200, threshold: 0.5 }
    }
}

impl VadSettings {
    /// The same settings with every value in a range that makes sense.
    pub fn limited(self) -> Self {
        Self {
            start_pad_ms: self.start_pad_ms.min(2_000),
            end_pad_ms: self.end_pad_ms.min(2_000),
            min_silence_ms: self.min_silence_ms.min(5_000),
            threshold: if self.threshold.is_finite() { self.threshold.clamp(0.05, 0.95) } else { 0.5 },
        }
    }

    /// Probability that leaves no doubt about a voice: 0.95 unless the threshold
    /// was moved. Instruments and noises that pass for speech reach 0.94, people
    /// 0.97 even when the music is as loud as they are.
    fn sure(&self) -> f32 {
        (self.threshold + 0.45).min(0.97)
    }
}

/// A stretch where somebody may be speaking, in seconds and without padding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Voice {
    pub start: f64,
    pub end: f64,
    /// Whether some moment of it is a voice beyond doubt.
    pub sure: bool,
}

impl Voice {
    /// Whoever speaks for this long sounds like a person at some point. Only
    /// short words may never do.
    pub fn may_be_a_person(&self) -> bool {
        const LONG_SECS: f64 = 1.5;
        self.sure || self.end - self.start < LONG_SECS
    }
}

/// Whether 128 ms in a row between `start` and `end` reach `needed` on average.
fn is_sure(probabilities: &[f32], start: f64, end: f64, needed: f32) -> bool {
    const WINDOW_SECS: f64 = 512.0 / 16_000.0;
    const IN_A_ROW: usize = 4;
    let from = ((start / WINDOW_SECS) as usize).min(probabilities.len());
    let to = ((end / WINDOW_SECS).ceil() as usize).clamp(from, probabilities.len());
    let count = (to - from).clamp(1, IN_A_ROW);
    probabilities[from..to].windows(count).any(|w| w.iter().sum::<f32>() / count as f32 >= needed)
}

/// Every stretch that sounds like speech. `samples` are 16 kHz mono.
pub fn detect_speech(vad_model: &str, samples: &[f32], settings: &VadSettings) -> Result<Vec<Voice>> {
    /// Long enough for a "sí" or a "no", too long for a click.
    const MIN_SPEECH_MS: i32 = 100;
    if samples.is_empty() {
        return Ok(Vec::new());
    }
    let mut ctx_params = WhisperVadContextParams::new();
    ctx_params.set_n_threads(1); // See `get_segments`.
    let mut vad = WhisperVadContext::new(vad_model, ctx_params)?;
    let mut params = WhisperVadParams::new();
    params.set_threshold(settings.threshold);
    params.set_min_silence_duration(settings.min_silence_ms as i32);
    params.set_min_speech_duration(MIN_SPEECH_MS);
    params.set_speech_pad(0);
    let total = samples.len() as f64 / 16_000.0;
    let mut out: Vec<Voice> = Vec::new();
    for segment in vad.segments_from_samples(params, samples)? {
        let start = (segment.start as f64 / 100.0).clamp(out.last().map_or(0.0, |v| v.end), total);
        let end = (segment.end as f64 / 100.0).min(total);
        if end > start {
            out.push(Voice { start, end, sure: is_sure(vad.probabilities(), start, end, settings.sure()) });
        }
    }
    Ok(out)
}

/// Pad the raw VAD boundaries and cut the matching samples out of `int_samples`.
/// Indices are computed in f64 and clamped as `usize`: an f32 clamp bound cannot
/// represent sample counts above 2^24 exactly and can round past the buffer end.
fn build_segments(raw: &[(f64, f64)], int_samples: &[i16], settings: &VadSettings) -> Vec<SpeechSegment> {
    const SR: f64 = 16_000.0;
    let n = int_samples.len();
    let total_sec = n as f64 / SR;

    pad_boundaries(raw, total_sec, settings)
        .into_iter()
        .filter_map(|(start_sec, end_sec)| {
            let start_sec = start_sec.clamp(0.0, total_sec);
            let end_sec = end_sec.clamp(0.0, total_sec);
            let start_idx = ((start_sec * SR).round() as usize).min(n);
            let end_idx = ((end_sec * SR).round() as usize).min(n);

            if end_idx <= start_idx || end_sec <= start_sec {
                return None;
            }
            Some(SpeechSegment {
                start: start_sec,
                end: end_sec,
                samples: int_samples[start_idx..end_idx].to_vec(),
                speaker_id: None,
            })
        })
        .collect()
}

/// Grow each boundary by up to its padding, but never past the audio ends
/// and never more than halfway into the gap to the neighbouring segment, so
/// segments stay disjoint and no speech is transcribed twice. Segments that the
/// VAD already reported as overlapping are trimmed back to the gap midpoint.
fn pad_boundaries(raw: &[(f64, f64)], total_sec: f64, settings: &VadSettings) -> Vec<(f64, f64)> {
    let start_pad = settings.start_pad_ms as f64 / 1000.0;
    let end_pad = settings.end_pad_ms as f64 / 1000.0;
    raw.iter()
        .enumerate()
        .map(|(i, &(start_sec, end_sec))| {
            // Leading/trailing silence has no neighbour to share with, so the
            // first and last boundaries may use the full pad.
            let start_floor = i
                .checked_sub(1)
                .map_or(0.0, |prev| start_sec - (start_sec - raw[prev].1) / 2.0);
            let end_ceil = raw
                .get(i + 1)
                .map_or(total_sec, |next| end_sec + (next.0 - end_sec) / 2.0);
            let start = (start_sec - start_pad).max(start_floor).max(0.0);
            let end = (end_sec + end_pad).min(end_ceil).min(total_sec);
            (start, end.max(start))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_can_be_partial_and_stay_in_range() {
        let given: VadSettings = serde_json::from_str(r#"{"startPadMs": 9999999, "threshold": 7}"#).unwrap();
        assert_eq!(given.min_silence_ms, 200);
        assert_eq!(
            given.limited(),
            VadSettings { start_pad_ms: 2_000, end_pad_ms: 200, min_silence_ms: 200, threshold: 0.95 }
        );
        assert_eq!(VadSettings::default().limited(), VadSettings::default());
    }

    #[test]
    fn a_voice_has_to_be_certain_for_a_moment() {
        let mut probabilities = vec![0.8f32; 100]; // 3.2 s that never convince
        assert!(!is_sure(&probabilities, 0.0, 3.2, 0.95));
        probabilities[50..53].fill(1.0); // too short to count
        assert!(!is_sure(&probabilities, 0.0, 3.2, 0.96));
        probabilities[50..54].fill(1.0);
        assert!(is_sure(&probabilities, 0.0, 3.2, 0.96));
        assert!(!is_sure(&probabilities, 0.0, 1.5, 0.96), "the moment is outside");
        // Shorter than the moment itself, and past the end of the audio.
        assert!(is_sure(&[0.98, 0.97], 0.0, 0.05, 0.95));
        assert!(!is_sure(&probabilities, 9.0, 9.5, 0.5));
    }

    #[test]
    fn only_a_short_word_may_leave_doubts() {
        let voice = |end, sure| Voice { start: 1.0, end, sure };
        assert!(voice(1.4, false).may_be_a_person());
        assert!(!voice(3.0, false).may_be_a_person());
        assert!(voice(3.0, true).may_be_a_person());
        assert!((VadSettings::default().sure() - 0.95).abs() < 1e-6);
        assert!(VadSettings { threshold: 0.95, ..Default::default() }.sure() < 1.0);
    }

    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
    }

    #[test]
    fn last_segment_is_clipped_when_end_overshoots_buffer() {
        // Length above 2^24 so an f32 bound would be inexact.
        let len = 53_980_534usize;
        let buf = vec![0i16; len];
        let dur = len as f64 / 16_000.0;
        for over in [1.0 / 16_000.0, 2.0 / 16_000.0, 5.0] {
            let raw = vec![(dur - 1.0, dur + over)];
            let segs = build_segments(&raw, &buf, &WHOLE_PHRASES);
            assert_eq!(segs.len(), 1);
            let last = segs.last().unwrap();
            assert!(last.end <= dur + 1e-9);
            assert!(last.samples.len() <= len);
            // Clipped to the buffer end: slice runs exactly from the (padded) start to len.
            assert_eq!(last.samples.len(), len - (last.start * 16_000.0).round() as usize);
        }
    }

    #[test]
    fn segment_entirely_past_the_buffer_is_dropped() {
        let buf = vec![0i16; 16_000];
        let segs = build_segments(&[(5.0, 6.0)], &buf, &WHOLE_PHRASES);
        assert!(segs.is_empty());
    }

    #[test]
    fn pads_into_surrounding_silence_without_overlapping() {
        let raw = vec![(1.0, 2.0), (5.0, 6.0)];
        let padded = pad_boundaries(&raw, 10.0, &WHOLE_PHRASES);
        assert_close(padded[0].0, 0.8);
        assert_close(padded[0].1, 2.2);
        assert_close(padded[1].0, 4.8);
        assert_close(padded[1].1, 6.2);
    }

    #[test]
    fn pad_is_limited_to_half_the_gap_and_audio_bounds() {
        // 0.1 s gap between the segments, 0.05 s of audio either side.
        let raw = vec![(0.05, 1.0), (1.1, 2.0)];
        let padded = pad_boundaries(&raw, 2.05, &WHOLE_PHRASES);
        assert_close(padded[0].0, 0.0);
        assert_close(padded[0].1, 1.05);
        assert_close(padded[1].0, 1.05);
        assert_close(padded[1].1, 2.05);
    }

    #[test]
    fn overlapping_input_segments_are_trimmed_to_the_midpoint() {
        let raw = vec![(0.0, 1.2), (1.0, 2.0)];
        let padded = pad_boundaries(&raw, 3.0, &WHOLE_PHRASES);
        assert!(padded[0].1 <= padded[1].0, "segments must stay disjoint: {padded:?}");
    }
}
