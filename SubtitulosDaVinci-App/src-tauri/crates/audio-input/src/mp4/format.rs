//! What the sound of an MP4 or MOV file is coded with.

use symphonia::core::audio::{Channels, layouts};
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS,
};

use super::atoms::{atoms, child, incomplete, u16_at, u32_at, u64_at};
use crate::AudioError;
use crate::decoder::Decoder;
use crate::mix::Pcm;

pub enum Format {
    /// `rate` is 0 when the description has no room for it.
    Pcm {
        pcm: Pcm,
        channels: usize,
        rate: u32,
    },
    Coded(Decoder),
}

impl Format {
    /// Reads the sample description (`stsd`).
    pub fn read(body: &[u8]) -> Result<Self, AudioError> {
        let (code, entry) = body.get(8..).and_then(|entries| atoms(entries).next()).ok_or_else(incomplete)?;
        let description = Description::read(code, entry)?;
        match description.pcm()? {
            Some(pcm) if (1..=1024).contains(&description.channels) => {
                Ok(Self::Pcm { pcm, channels: description.channels as usize, rate: description.rate })
            }
            Some(_) => Err(AudioError::not_supported(format!("{} channels", description.channels))),
            None => Decoder::new(&description.codec()?).map(Self::Coded),
        }
    }

    /// Bytes of an uncompressed frame.
    pub fn frame(&self) -> Option<u32> {
        match self {
            Self::Pcm { pcm, channels, .. } => Some((pcm.bytes() * channels) as u32),
            Self::Coded(_) => None,
        }
    }
}

struct Description<'a> {
    code: [u8; 4],
    channels: u32,
    bits: u32,
    rate: u32,
    /// How samples are stored, in the newest version of the description only.
    flags: u32,
    /// Atoms with what a codec needs.
    details: &'a [u8],
}

impl<'a> Description<'a> {
    fn read(code: [u8; 4], entry: &'a [u8]) -> Result<Self, AudioError> {
        let half = |at| u16_at(entry, at).map(u32::from).ok_or_else(incomplete);
        let word = |at| u32_at(entry, at).ok_or_else(incomplete);
        let details = |at| entry.get(at..).unwrap_or_default();
        Ok(match half(8)? {
            version @ (0 | 1) => Self {
                code,
                channels: half(16)?,
                bits: half(18)?,
                rate: word(24)? >> 16,
                flags: 0,
                details: details(if version == 0 { 28 } else { 44 }),
            },
            2 => {
                let (channels, bits, frame) = (word(40)?, word(48)?, word(56)?);
                if &code == b"lpcm" && u64::from(frame) * 8 != u64::from(channels) * u64::from(bits) {
                    return Err(AudioError::not_supported(format!("{bits}-bit samples with gaps between them")));
                }
                Self {
                    code,
                    channels,
                    bits,
                    rate: f64::from_bits(u64_at(entry, 32).ok_or_else(incomplete)?) as u32,
                    flags: word(52)?,
                    details: details(64),
                }
            }
            _ => return Err(AudioError::not_supported("an unknown version of MP4")),
        })
    }

    /// One of the details. QuickTime wraps them once more.
    fn detail(&self, name: &'static [u8; 4]) -> Option<&'a [u8]> {
        child(self.details, name).or_else(|| child(child(self.details, b"wave")?, name))
    }

    /// How the samples are stored, if they aren't compressed.
    fn pcm(&self) -> Result<Option<Pcm>, AudioError> {
        const FLOAT: u32 = 1;
        const BIG_ENDIAN: u32 = 2;
        const SIGNED: u32 = 4;
        const PLANAR: u32 = 32;
        let is_big = self.detail(b"enda").and_then(|little| u16_at(little, 0)) != Some(1);
        let pcm = match &self.code {
            b"raw " | b"NONE" if self.bits == 8 => Some(Pcm::U8),
            b"twos" | b"NONE" => Pcm::new(self.bits, false, true),
            b"sowt" => Pcm::new(self.bits, false, false),
            b"in24" => Pcm::new(24, false, is_big),
            b"in32" => Pcm::new(32, false, is_big),
            b"fl32" => Pcm::new(32, true, is_big),
            b"fl64" => Pcm::new(64, true, is_big),
            b"lpcm" if self.flags & PLANAR != 0 => None,
            b"lpcm" if self.flags & (FLOAT | SIGNED) == 0 => (self.bits == 8).then_some(Pcm::U8),
            b"lpcm" => Pcm::new(self.bits, self.flags & FLOAT != 0, self.flags & BIG_ENDIAN != 0),
            b"ipcm" | b"fpcm" => {
                let config = self.detail(b"pcmC").and_then(|config| config.get(4..6)).ok_or_else(incomplete)?;
                Pcm::new(u32::from(config[1]), &self.code == b"fpcm", config[0] & 1 == 0)
            }
            _ => return Ok(None),
        };
        pcm.map(Some).ok_or_else(|| AudioError::not_supported(format!("{} with {} bits", self.name(), self.bits)))
    }

    /// The settings of the codec.
    fn codec(&self) -> Result<AudioCodecParameters, AudioError> {
        let (codec, settings) = match &self.code {
            b"mp4a" => match self.detail(b"esds").and_then(stream_description).ok_or_else(incomplete)? {
                (0x40 | 0x66..=0x68, settings) => (CODEC_ID_AAC, settings.to_vec()),
                (0x69 | 0x6B, _) => (CODEC_ID_MP3, Vec::new()),
                (kind, _) => return Err(AudioError::not_supported(format!("MPEG-4 sound of type {kind:#x}"))),
            },
            b".mp3" | b"mp3 " | b"ms\0\x55" => (CODEC_ID_MP3, Vec::new()),
            b"alac" => {
                (CODEC_ID_ALAC, self.detail(b"alac").and_then(|b| b.get(4..)).ok_or_else(incomplete)?.to_vec())
            }
            // FLAC's own header blocks; the first one describes the stream.
            b"fLaC" => {
                (CODEC_ID_FLAC, self.detail(b"dfLa").and_then(|b| b.get(8..42)).ok_or_else(incomplete)?.to_vec())
            }
            b"Opus" => (CODEC_ID_OPUS, self.detail(b"dOps").and_then(opus_header).ok_or_else(incomplete)?),
            _ => return Err(AudioError::not_supported(self.name())),
        };
        let mut params = AudioCodecParameters::new();
        params.for_codec(codec);
        if !settings.is_empty() {
            params.with_extra_data(settings.into());
        } else if codec == CODEC_ID_AAC {
            params.with_sample_rate(self.rate).with_channels(match self.channels {
                1 => layouts::CHANNEL_LAYOUT_MONO,
                2 => layouts::CHANNEL_LAYOUT_STEREO,
                more => Channels::Discrete(u16::try_from(more).unwrap_or(u16::MAX)),
            });
        }
        Ok(params)
    }

    fn name(&self) -> String {
        match &self.code {
            b"ac-3" | b"ec-3" => "Dolby Digital".into(),
            b"apac" => "Apple Positional Audio".into(),
            b"enca" => "copy-protected sound".into(),
            b"samr" | b"sawb" => "AMR".into(),
            code => String::from_utf8_lossy(code).trim().to_string(),
        }
    }
}

/// The kind of MPEG-4 stream and the settings of its decoder (`esds`).
fn stream_description(body: &[u8]) -> Option<(u8, &[u8])> {
    let (3, stream) = descriptor(body.get(4..)?)? else { return None };
    let flags = *stream.get(2)?;
    let mut at = 3;
    at += if flags & 0x80 != 0 { 2 } else { 0 };
    at += if flags & 0x40 != 0 { 1 + usize::from(*stream.get(at)?) } else { 0 };
    at += if flags & 0x20 != 0 { 2 } else { 0 };
    let (4, config) = descriptor(stream.get(at..)?)? else { return None };
    let settings = match config.get(13..).and_then(descriptor) {
        Some((5, settings)) => settings,
        _ => &[],
    };
    Some((*config.first()?, settings))
}

/// An MPEG-4 descriptor: its tag and content.
fn descriptor(bytes: &[u8]) -> Option<(u8, &[u8])> {
    let mut length = 0;
    for at in 1..=4 {
        let byte = *bytes.get(at)?;
        length = length << 7 | usize::from(byte & 0x7F);
        if byte & 0x80 == 0 {
            let content = &bytes[at + 1..];
            return Some((bytes[0], &content[..length.min(content.len())]));
        }
    }
    None
}

/// The header that Opus decoders expect, which is that of an Ogg file. MP4 stores the
/// same fields with the bytes of each number reversed.
fn opus_header(body: &[u8]) -> Option<Vec<u8>> {
    let mut header = b"OpusHead\x01".to_vec();
    header.push(*body.get(1)?);
    header.extend(u16_at(body, 2)?.to_le_bytes());
    header.extend(u32_at(body, 4)?.to_le_bytes());
    header.extend(u16_at(body, 8)?.to_le_bytes());
    header.extend(body.get(10..)?);
    Some(header)
}
