//! Uncompressed WAV files, which is what Resolve exports: any rate, any number of
//! channels, 8 to 64 bits, and the 64-bit variants (RF64, BW64) for more than 4 GB.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};

use crate::mix::{Pcm, mix_into, shares};
use crate::{AudioError, Info, Source};

/// Bytes read at a time, before rounding down to whole samples.
const BLOCK: usize = 256 * 1024;

pub(crate) struct Wav {
    file: File,
    info: Info,
    pcm: Pcm,
    shares: Vec<f32>,
    /// Bytes of sound, and how many are read.
    size: u64,
    read: u64,
    bytes: Vec<u8>,
    samples: Vec<f32>,
}

/// Whether a file with this start is a WAV file.
pub(crate) fn is_wav(start: &[u8]) -> bool {
    matches!(start.get(..4), Some(b"RIFF" | b"RF64" | b"BW64")) && start.get(8..12) == Some(b"WAVE")
}

/// Opens a WAV file. `None` when its sound is compressed.
pub(crate) fn open(file: File) -> Result<Option<Wav>, AudioError> {
    let end = file.metadata()?.len();
    let mut reader = BufReader::new(file);
    let mut id = [0; 4];
    reader.read_exact(&mut id)?;
    let has_large_sizes = &id != b"RIFF";
    reader.seek_relative(8)?;

    let mut format = None;
    let mut large_size = None;
    loop {
        let (mut id, mut size) = ([0; 4], [0; 4]);
        if reader.read_exact(&mut id).and_then(|()| reader.read_exact(&mut size)).is_err() {
            return Err(AudioError::NoSound);
        }
        let size = u32::from_le_bytes(size);
        match &id {
            b"ds64" if size >= 16 => {
                let mut sizes = [0; 16];
                reader.read_exact(&mut sizes)?;
                large_size = Some(u64::from_le_bytes(sizes[8..].try_into().unwrap()));
                skip(&mut reader, u64::from(size) - 16, size)?;
            }
            b"fmt " => {
                let mut chunk = vec![0; size.min(1 << 16) as usize];
                reader.read_exact(&mut chunk)?;
                skip(&mut reader, u64::from(size) - chunk.len() as u64, size)?;
                format = Some(chunk);
            }
            b"data" => {
                let start = reader.stream_position()?;
                let left = end.saturating_sub(start);
                let size = match large_size {
                    Some(large) if has_large_sizes && size == u32::MAX => large,
                    _ => u64::from(size),
                };
                // Recorders that crashed or that write as they go leave 0 or the
                // largest number, and a plain WAV file over 4 GB has a size that
                // started again from zero. In all of these the sound goes on to the end.
                let is_unknown = size == 0 || (size >= u64::from(u32::MAX) && large_size.is_none());
                let is_wrapped = !has_large_sizes && left > u64::from(u32::MAX);
                let size = if is_unknown || is_wrapped { left } else { size.min(left) };
                let format = format.ok_or_else(|| AudioError::damaged("the WAV header is incomplete"))?;
                let Some(format) = Format::parse(&format)? else { return Ok(None) };
                return format.into_wav(reader.into_inner(), start, size).map(Some);
            }
            _ => skip(&mut reader, u64::from(size), size)?,
        }
    }
}

/// Skips the rest of a chunk and the byte that rounds odd sizes up.
fn skip(reader: &mut BufReader<File>, bytes: u64, size: u32) -> Result<(), AudioError> {
    reader.seek_relative((bytes + u64::from(size % 2)) as i64)?;
    Ok(())
}

struct Format {
    pcm: Pcm,
    channels: u16,
    rate: u32,
    mask: u32,
}

impl Format {
    fn parse(chunk: &[u8]) -> Result<Option<Self>, AudioError> {
        const INTEGER: u16 = 1;
        const FLOAT: u16 = 3;
        const EXTENSIBLE: u16 = 0xFFFE;
        if chunk.len() < 16 {
            return Err(AudioError::damaged("the WAV header is incomplete"));
        }
        let half = |at: usize| u16::from_le_bytes([chunk[at], chunk[at + 1]]);
        let word = |at: usize| u32::from_le_bytes([chunk[at], chunk[at + 1], chunk[at + 2], chunk[at + 3]]);
        let (mut kind, channels, rate, frame) = (half(0), half(2), word(4), half(12));
        let mut mask = 0;
        if kind == EXTENSIBLE && chunk.len() >= 26 {
            mask = word(20);
            kind = half(24);
        }
        if kind != INTEGER && kind != FLOAT {
            return Ok(None);
        }
        if channels == 0 || rate == 0 {
            return Err(AudioError::damaged("the WAV header has no channels or no sample rate"));
        }
        // The size of a stored sample; 24-bit sound may be kept in 32 bits.
        let bits = if frame == 0 { half(14).next_multiple_of(8) } else { frame / channels * 8 };
        let pcm = match (bits, kind) {
            (8, INTEGER) => Some(Pcm::U8),
            _ => Pcm::new(u32::from(bits), kind == FLOAT, false),
        };
        match pcm {
            Some(pcm) if frame == 0 || usize::from(frame) == pcm.bytes() * usize::from(channels) => {
                Ok(Some(Self { pcm, channels, rate, mask }))
            }
            _ => Err(AudioError::not_supported(format!("WAV with {bits}-bit samples"))),
        }
    }

    fn into_wav(self, mut file: File, start: u64, size: u64) -> Result<Wav, AudioError> {
        let channels = usize::from(self.channels);
        let frame = (self.pcm.bytes() * channels) as u64;
        let size = size - size % frame;
        if size == 0 {
            return Err(AudioError::NoSound);
        }
        file.seek(SeekFrom::Start(start))?;
        Ok(Wav {
            file,
            info: Info {
                container: "WAV".into(),
                codec: self.pcm.name().into(),
                rate: self.rate,
                channels,
                seconds: Some((size / frame) as f64 / f64::from(self.rate)),
            },
            pcm: self.pcm,
            shares: shares(u64::from(self.mask), channels),
            size,
            read: 0,
            bytes: Vec::new(),
            samples: Vec::new(),
        })
    }
}

impl Source for Wav {
    fn info(&self) -> &Info {
        &self.info
    }

    fn progress(&self) -> f32 {
        (self.read as f64 / self.size as f64) as f32
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        let frame = self.pcm.bytes() * self.shares.len();
        let block = (BLOCK / frame).max(1) * frame;
        let block = (self.size - self.read).min(block as u64) as usize;
        if block == 0 {
            return Ok(false);
        }
        self.bytes.resize(block, 0);
        self.file.read_exact(&mut self.bytes)?;
        self.read += block as u64;
        self.samples.clear();
        self.pcm.read_into(&self.bytes, &mut self.samples);
        mix_into(&self.samples, &self.shares, out);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = id.to_vec();
        bytes.extend((body.len() as u32).to_le_bytes());
        bytes.extend(body);
        if body.len() % 2 == 1 {
            bytes.push(0);
        }
        bytes
    }

    fn fmt(kind: u16, channels: u16, rate: u32, bits: u16) -> Vec<u8> {
        let frame = channels * bits / 8;
        let mut body = Vec::new();
        body.extend(kind.to_le_bytes());
        body.extend(channels.to_le_bytes());
        body.extend(rate.to_le_bytes());
        body.extend((rate * u32::from(frame)).to_le_bytes());
        body.extend(frame.to_le_bytes());
        body.extend(bits.to_le_bytes());
        chunk(b"fmt ", &body)
    }

    fn riff(id: &[u8; 4], chunks: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = id.to_vec();
        bytes.extend((chunks.concat().len() as u32 + 4).to_le_bytes());
        bytes.extend(b"WAVE");
        bytes.extend(chunks.concat());
        bytes
    }

    fn read(bytes: &[u8]) -> Result<Option<(Info, Vec<f32>)>, AudioError> {
        assert!(is_wav(bytes));
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.rewind().unwrap();
        let Some(mut wav) = open(file)? else { return Ok(None) };
        let mut out = Vec::new();
        while wav.read(&mut out)? {}
        Ok(Some((wav.info.clone(), out)))
    }

    fn quarter(samples: usize) -> Vec<u8> {
        8_192_i16.to_le_bytes().repeat(samples)
    }

    #[test]
    fn reads_past_the_notes_that_recorders_add() {
        let chunks = [
            chunk(b"bext", &[1; 603]),
            fmt(1, 2, 48_000, 16),
            chunk(b"LIST", b"INFO"),
            chunk(b"data", &quarter(4)),
            chunk(b"iXML", b"<x/>"),
        ];
        let (info, samples) = read(&riff(b"RIFF", &chunks)).unwrap().unwrap();
        assert_eq!((info.rate, info.channels, info.codec.as_str()), (48_000, 2, "PCM 16-bit"));
        assert_eq!(samples, [0.25, 0.25]);
    }

    #[test]
    fn reads_the_extended_header_and_the_mask() {
        let mut header = fmt(0xFFFE, 6, 48_000, 24);
        header.truncate(8 + 16);
        header[4..8].copy_from_slice(&40_u32.to_le_bytes());
        header.extend([22, 0, 24, 0]);
        header.extend(0x3F_u32.to_le_bytes());
        header.extend([1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71]);
        // Only the bass effects channel has sound, and speech is never there.
        let mut frame = [0; 18];
        frame[11] = 0x40;
        let (info, samples) = read(&riff(b"RIFF", &[header, chunk(b"data", &frame)])).unwrap().unwrap();
        assert_eq!(info.codec, "PCM 24-bit");
        assert_eq!(samples, [0.0]);
    }

    #[test]
    fn takes_the_size_from_the_64_bit_header() {
        let mut sizes = vec![0; 28];
        sizes[8..16].copy_from_slice(&8_u64.to_le_bytes());
        let mut data = chunk(b"data", &quarter(4));
        data[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        let after = chunk(b"iXML", &[0xFF; 20]);
        let bytes = riff(b"RF64", &[chunk(b"ds64", &sizes), fmt(1, 1, 16_000, 16), data, after]);
        assert_eq!(read(&bytes).unwrap().unwrap().1, [0.25; 4]);
    }

    #[test]
    fn a_recording_that_was_cut_off_is_read_to_its_end() {
        for size in [0_u32, u32::MAX, 5_000] {
            let mut data = chunk(b"data", &quarter(3));
            data[4..8].copy_from_slice(&size.to_le_bytes());
            data.push(7); // Half a sample.
            assert_eq!(read(&riff(b"RIFF", &[fmt(1, 1, 16_000, 16), data])).unwrap().unwrap().1, [0.25; 3]);
        }
    }

    #[test]
    fn leaves_compressed_sound_to_others() {
        assert!(read(&riff(b"RIFF", &[fmt(0x55, 2, 44_100, 16), chunk(b"data", &[0; 8])])).unwrap().is_none());
    }

    #[test]
    fn names_what_is_wrong() {
        let code = |chunks: &[Vec<u8>]| read(&riff(b"RIFF", chunks)).unwrap_err().code();
        assert_eq!(code(&[fmt(1, 1, 16_000, 16)]), "audio_no_sound");
        assert_eq!(code(&[fmt(1, 1, 16_000, 16), chunk(b"data", &[])]), "audio_no_sound");
        assert_eq!(code(&[chunk(b"data", &quarter(1))]), "audio_damaged");
        assert_eq!(code(&[fmt(1, 0, 16_000, 16), chunk(b"data", &quarter(1))]), "audio_damaged");
        assert_eq!(code(&[fmt(1, 1, 16_000, 48), chunk(b"data", &quarter(3))]), "audio_not_supported");
    }
}
