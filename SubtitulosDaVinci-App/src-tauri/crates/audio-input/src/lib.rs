//! Reads the sound of an audio or video file as 16 kHz mono, which is what the speech
//! models take. Everything is decoded here, so nothing has to be installed.
//!
//! The sound keeps the file's clock: a word that a player shows at 01:00:00 is at
//! 01:00:00 in the result, whatever the encoder put in front and however long the file.
//! Files are read in small pieces, so the length doesn't matter for memory either.

mod clock;
mod decoder;
mod error;
mod mix;
mod mp4;
mod packets;
mod resample;
mod wav;

use std::fs::File;
use std::io::{BufWriter, Read, Seek, Write};
use std::path::Path;

pub use error::AudioError;
use resample::Resampler;

/// Samples per second of the result.
pub const OUTPUT_RATE: u32 = 16_000;

/// What a file's sound looks like before the conversion.
#[derive(Clone, Debug)]
pub struct Info {
    pub container: String,
    pub codec: String,
    pub rate: u32,
    pub channels: usize,
    /// How long the sound is, if the file says so. Some only estimate it.
    pub seconds: Option<f64>,
}

/// A file's sound as one channel at its own sample rate, on the file's clock from zero.
trait Source: Send {
    fn info(&self) -> &Info;
    /// How much of the file is read, from 0 to 1.
    fn progress(&self) -> f32;
    /// Appends the next piece. `false` at the end.
    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError>;
}

/// The sound of a file as 16 kHz mono.
pub struct Reader {
    source: Box<dyn Source>,
    resampler: Resampler,
    mono: Vec<f32>,
    is_finished: bool,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let source = open(path)?;
        let resampler = Resampler::new(source.info().rate)?;
        Ok(Self { source, resampler, mono: Vec::new(), is_finished: false })
    }

    pub fn info(&self) -> &Info {
        self.source.info()
    }

    /// How much of the file is read, from 0 to 1.
    pub fn progress(&self) -> f32 {
        self.source.progress().clamp(0.0, 1.0)
    }

    /// Appends the next samples, with full scale at 1. `false` when there are no more.
    pub fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        if self.is_finished {
            return Ok(false);
        }
        self.mono.clear();
        if self.source.read(&mut self.mono)? {
            self.resampler.push(&self.mono, out);
        } else {
            self.resampler.finish(out);
            self.is_finished = true;
        }
        Ok(true)
    }
}

fn open(path: &Path) -> Result<Box<dyn Source>, AudioError> {
    let mut file = File::open(path).map_err(|error| AudioError::opening(path, &error))?;
    let mut start = Vec::new();
    let result = Read::by_ref(&mut file).take(12).read_to_end(&mut start).and_then(|_| file.rewind());
    result.map_err(|error| AudioError::opening(path, &error))?;
    if mp4::is_mp4(&start) {
        return Ok(Box::new(mp4::open(file)?));
    }
    if wav::is_wav(&start) {
        let copy = file.try_clone()?;
        if let Some(wav) = wav::open(copy)? {
            return Ok(Box::new(wav));
        }
        file.rewind()?;
    }
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    if packets::is_known(&start, &extension) {
        return Ok(Box::new(packets::open(file)?));
    }
    Err(AudioError::not_supported(if start.is_empty() {
        "an empty file".to_string()
    } else {
        format!("unknown file type \"{extension}\"")
    }))
}

/// What a conversion did.
#[derive(Clone, Debug)]
pub struct Summary {
    pub source: Info,
    pub seconds: f64,
    /// The loudest sample, with full scale at 1.
    pub peak: f32,
}

/// Saves the sound of `input` as a 16-bit, 16 kHz mono WAV file.
///
/// `proceed` is called often, with how much is done from 0 to 1. Returning `false`
/// cancels. Nothing is left at `output` after an error or a cancellation.
pub fn convert_to_wav(
    input: &Path,
    output: &Path,
    proceed: &mut dyn FnMut(f32) -> bool,
) -> Result<Summary, AudioError> {
    let mut reader = Reader::open(input)?;
    let result = write_wav(&mut reader, output, proceed);
    if result.is_err()
        && let Err(error) = std::fs::remove_file(output)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("couldn't remove the unfinished {}: {error}", output.display());
    }
    result
}

fn write_wav(
    reader: &mut Reader,
    output: &Path,
    proceed: &mut dyn FnMut(f32) -> bool,
) -> Result<Summary, AudioError> {
    let saving = |error: std::io::Error| AudioError::saving(output, &error);
    let mut file = BufWriter::with_capacity(1 << 18, File::create(output).map_err(saving)?);
    file.write_all(&wav_header(0)).map_err(saving)?;
    let mut samples = Vec::new();
    let mut bytes = Vec::new();
    let (mut size, mut peak) = (0_u64, 0.0_f32);
    while reader.read(&mut samples)? {
        if !proceed(reader.progress()) {
            return Err(AudioError::Cancelled);
        }
        for sample in samples.drain(..) {
            peak = peak.max(sample.abs());
            let sample = (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
            bytes.extend(sample.to_le_bytes());
        }
        size += bytes.len() as u64;
        file.write_all(&bytes).map_err(saving)?;
        bytes.clear();
    }
    if size == 0 {
        return Err(AudioError::NoSound);
    }
    // The sizes in a WAV header end at 4 GB, which is 37 hours.
    let header = u32::try_from(size + 36).map_err(|_| AudioError::not_supported("more than 37 hours of sound"))?;
    let mut file = file.into_inner().map_err(|error| saving(error.into_error()))?;
    file.rewind().map_err(saving)?;
    file.write_all(&wav_header(header - 36)).map_err(saving)?;
    file.sync_data().map_err(saving)?;
    let seconds = size as f64 / 2.0 / f64::from(OUTPUT_RATE);
    Ok(Summary { source: reader.info().clone(), seconds, peak })
}

fn wav_header(size: u32) -> Vec<u8> {
    const BYTES: u16 = 2;
    let mut header = b"RIFF".to_vec();
    header.extend((size + 36).to_le_bytes());
    header.extend(b"WAVEfmt ");
    header.extend(16_u32.to_le_bytes());
    header.extend(1_u16.to_le_bytes());
    header.extend(1_u16.to_le_bytes());
    header.extend(OUTPUT_RATE.to_le_bytes());
    header.extend((OUTPUT_RATE * u32::from(BYTES)).to_le_bytes());
    header.extend(BYTES.to_le_bytes());
    header.extend((BYTES * 8).to_le_bytes());
    header.extend(b"data");
    header.extend(size.to_le_bytes());
    header
}

/// The loudness of `count` equal parts of a file, for drawing its waveform. The
/// loudest part is 1.
pub fn loudness(input: &Path, count: usize) -> Result<Vec<f32>, AudioError> {
    /// Samples whose energy is added up, 10 ms, so that a long file fits in memory.
    const BLOCK: usize = OUTPUT_RATE as usize / 100;
    let mut reader = Reader::open(input)?;
    let mut samples = Vec::new();
    let mut energies = Vec::new();
    loop {
        let has_more = reader.read(&mut samples)?;
        let whole = if has_more { samples.len() - samples.len() % BLOCK } else { samples.len() };
        energies
            .extend(samples[..whole].chunks(BLOCK).map(|b| b.iter().map(|s| s * s).sum::<f32>() / b.len() as f32));
        samples.drain(..whole);
        if !has_more {
            break;
        }
    }
    if energies.is_empty() {
        return Err(AudioError::NoSound);
    }
    let mut parts: Vec<f32> = (0..count)
        .map(|part| {
            let start = part * energies.len() / count;
            let end = ((part + 1) * energies.len() / count).max(start + 1);
            let part = &energies[start..end];
            (part.iter().sum::<f32>() / part.len() as f32).sqrt()
        })
        .collect();
    let loudest = parts.iter().copied().fold(0.0, f32::max);
    if loudest > 0.0 {
        parts.iter_mut().for_each(|part| *part /= loudest);
    }
    Ok(parts)
}
