use eyre::{Result, bail, WrapErr};
use hound::{WavReader, SampleFormat, WavSpec, WavWriter};

pub fn read_wav(path: &str) -> Result<Vec<i16>> {
    open_wav(path)?.into_samples::<i16>().map(|x| x.context("sample")).collect()
}

/// The samples from `start` to `end` seconds, as far as the file has them.
pub fn read_wav_section(path: &str, start: f64, end: f64) -> Result<Vec<i16>> {
    let mut reader = open_wav(path)?;
    let at = |secs: f64| (secs.max(0.0) * 16_000.0).round() as u32;
    let first = at(start).min(reader.duration());
    reader.seek(first).context("failed to seek")?;
    let count = at(end).saturating_sub(first) as usize;
    reader.into_samples::<i16>().take(count).map(|x| x.context("sample")).collect()
}

fn open_wav(path: &str) -> Result<WavReader<std::io::BufReader<std::fs::File>>> {
    tracing::debug!("wav reader read from {:?}", path);
    let reader = WavReader::open(path).context("failed to read file")?;

    let channels = reader.spec().channels;
    if reader.spec().channels != 1 {
        bail!("expected mono audio file and found {} channels!", channels);
    }
    if reader.spec().sample_format != SampleFormat::Int {
        bail!("expected integer sample format");
    }
    if reader.spec().sample_rate != 16000 {
        bail!("expected 16KHz sample rate");
    }
    if reader.spec().bits_per_sample != 16 {
        bail!("expected 16 bits per sample");
    }
    Ok(reader)
}

pub fn write_wav(path: &str, samples: &[i16]) -> Result<()> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).context("failed to create file")?;
    for &sample in samples {
        writer.write_sample(sample).context("failed to write sample")?;
    }
    Ok(())
}
/// Number of samples per millisecond at 16 kHz.
pub const SAMPLES_PER_MS: usize = 16;

/// Prepend silence to audio samples.
///
/// Returns a new buffer with `silence_ms` milliseconds of zeros
/// followed by the original samples. Assumes 16 kHz sample rate.
pub fn prepend_silence(samples: &[f32], silence_ms: u32) -> Vec<f32> {
    let silence_len = silence_ms as usize * SAMPLES_PER_MS;
    let mut padded = vec![0.0f32; silence_len];
    padded.extend_from_slice(samples);
    padded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_has_the_samples_of_its_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let path = path.to_str().unwrap();
        let samples: Vec<i16> = (0..32_000).map(|i| i as i16).collect();
        write_wav(path, &samples).unwrap();
        assert_eq!(read_wav(path).unwrap(), samples);
        assert_eq!(read_wav_section(path, 0.5, 1.0).unwrap(), samples[8_000..16_000]);
        assert_eq!(read_wav_section(path, -3.0, 0.25).unwrap(), samples[..4_000]);
        assert_eq!(read_wav_section(path, 1.5, 99.0).unwrap(), samples[24_000..]);
        assert!(read_wav_section(path, 5.0, 6.0).unwrap().is_empty());
    }
}
