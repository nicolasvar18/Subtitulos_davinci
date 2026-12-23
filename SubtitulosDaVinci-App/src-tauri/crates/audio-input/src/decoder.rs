//! Decoding compressed sound, whatever its codec and container.

use std::sync::LazyLock;

use symphonia::core::audio::Channels;
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::codecs::audio::{AudioCodecId, AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error;
use symphonia::core::packet::PacketRef;
use symphonia_opus::OpusDecoder;

use crate::AudioError;
use crate::mix::{mix_into, shares};

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut registry = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut registry);
    // Symphonia has no Opus decoder of its own yet. Once it does, that one comes first.
    registry.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);
    registry
});

/// A decoder that gives one channel.
pub(crate) struct Decoder {
    decoder: Box<dyn AudioDecoder>,
    /// Sample rate and number of channels, known after the first packet.
    format: Option<(u32, usize)>,
    shares: Vec<f32>,
    samples: Vec<f32>,
    /// Samples in the last packet.
    length: usize,
    decoded: u64,
    damaged: u64,
}

impl Decoder {
    pub fn new(params: &AudioCodecParameters) -> Result<Self, AudioError> {
        let mut params = params.clone();
        let settings = params.extra_data.as_deref().unwrap_or_default();
        if params.codec == CODEC_ID_AAC
            && let Some(plain) = plain_aac(settings)
        {
            params.with_extra_data(plain);
        } else if params.codec == CODEC_ID_OPUS && !settings.starts_with(b"OpusHead") {
            // Apple describes Opus in its own way. The decoder manages without.
            params.extra_data = None;
        }
        // Trimming is done by whoever places the sound in time.
        let options = AudioDecoderOptions::default().gapless(false);
        let decoder = CODECS.make_audio_decoder(&params, &options).map_err(|error| {
            tracing::info!("no decoder for this sound: {error}");
            AudioError::not_supported(codec_name(params.codec))
        })?;
        let (shares, samples) = (Vec::new(), Vec::new());
        Ok(Self { decoder, format: None, shares, samples, length: 0, decoded: 0, damaged: 0 })
    }

    /// Sample rate and number of channels, once a packet has been decoded.
    pub fn format(&self) -> Option<(u32, usize)> {
        self.format
    }

    pub fn name(&self) -> String {
        codec_name(self.decoder.codec_params().codec)
    }

    /// Forgets what was decoded, to start again from the first packet.
    pub fn restart(&mut self) {
        self.decoder.reset();
        (self.length, self.decoded, self.damaged) = (0, 0, 0);
    }

    /// Appends the sound of a packet, mixed to one channel. A packet that can't be
    /// decoded becomes a silence as long as the packet before.
    pub fn decode(&mut self, packet: &PacketRef<'_>, out: &mut Vec<f32>) -> Result<(), AudioError> {
        let sound = match self.decoder.decode_ref(packet) {
            Ok(sound) => sound,
            Err(Error::Unsupported(what)) => return Err(AudioError::not_supported(what)),
            Err(Error::ResetRequired) => return Err(AudioError::not_supported("sound that changes its format")),
            Err(error) => {
                if self.damaged == 0 {
                    tracing::warn!("skipping sound that can't be decoded: {error}");
                }
                self.damaged += 1;
                out.resize(out.len() + self.length, 0.0);
                return Ok(());
            }
        };
        self.decoded += 1;
        let format = (sound.spec().rate(), sound.num_planes());
        if self.format.is_none() {
            self.format = Some(format);
            self.shares = channel_shares(sound.spec().channels());
        }
        if self.format != Some(format) {
            return Err(AudioError::not_supported("sound that changes its format"));
        }
        self.length = sound.frames();
        sound.copy_to_vec_interleaved(&mut self.samples);
        mix_into(&self.samples, &self.shares, out);
        Ok(())
    }

    /// Whether what was decoded is worth using. A few damaged packets leave short
    /// silences; when most are damaged, the file or this decoder is at fault.
    pub fn check(&self) -> Result<(), AudioError> {
        if self.damaged > 0 {
            tracing::warn!(
                "{} of {} packets of sound couldn't be decoded",
                self.damaged,
                self.damaged + self.decoded
            );
        }
        if self.damaged > self.decoded {
            return Err(AudioError::damaged("most of its sound can't be decoded"));
        }
        Ok(())
    }
}

/// The settings of the plain AAC inside high-efficiency AAC, if that is what `config`
/// describes. Such a stream is plain AAC at half the sample rate, with a recipe to
/// guess the upper half of the spectrum. The plain half reaches 5 to 12 kHz, which is
/// what speech recognition uses, and the only one that Symphonia decodes. The start
/// that encoders ask to skip is that of the plain half too.
fn plain_aac(config: &[u8]) -> Option<Box<[u8]>> {
    const PLAIN: u32 = 2;
    const SPECTRAL_REPLICATION: u32 = 5;
    const PARAMETRIC_STEREO: u32 = 29;
    // The recipe announced after the plain settings.
    if let [first, second, 0x56, 0xE5, present, ..] = config
        && u32::from(first >> 3) == PLAIN
        && present & 0x80 != 0
    {
        return Some([*first, *second].into());
    }
    // Or before them: kind, rate, channels, full rate, plain kind, three flags.
    let [a, b, c, d, ..] = *[config, &[0; 2]].concat() else { return None };
    let bits = u32::from_be_bytes([a, b, c, d]);
    let field = |at: u32, length: u32| bits << at >> (32 - length);
    let (kind, rate, channels, plain, flags) = (field(0, 5), field(5, 4), field(9, 4), field(17, 5), field(22, 3));
    let is_full = matches!(kind, SPECTRAL_REPLICATION | PARAMETRIC_STEREO) && plain == PLAIN && rate != 15;
    let settings = (PLAIN << 11 | rate << 7 | channels << 3 | flags) as u16;
    is_full.then(|| settings.to_be_bytes().into())
}

fn channel_shares(channels: &Channels) -> Vec<f32> {
    match channels {
        Channels::Positioned(positions) => shares(positions.bits(), channels.count()),
        // The first component of a sound field is what comes from everywhere.
        Channels::Ambisonic(_) => {
            let mut shares = vec![0.0; channels.count()];
            shares[0] = 1.0;
            shares
        }
        _ => shares(0, channels.count()),
    }
}

/// The name of a codec, for messages.
fn codec_name(codec: AudioCodecId) -> String {
    let name = match codec {
        CODEC_ID_AAC => "AAC",
        CODEC_ID_AC3 | CODEC_ID_EAC3 => "Dolby Digital",
        CODEC_ID_AC4 | CODEC_ID_TRUEHD => "Dolby",
        CODEC_ID_ALAC => "ALAC",
        CODEC_ID_DCA => "DTS",
        CODEC_ID_FLAC => "FLAC",
        CODEC_ID_MP2 => "MP2",
        CODEC_ID_MP3 => "MP3",
        CODEC_ID_OPUS => "Opus",
        CODEC_ID_VORBIS => "Vorbis",
        CODEC_ID_WMA => "WMA",
        _ => CODECS.get_audio_decoder(codec).map_or("unknown codec", |decoder| decoder.codec.info.long_name),
    };
    name.to_string()
}

/// An error that ends reading.
pub(crate) fn read_error(error: Error) -> AudioError {
    match error {
        Error::IoError(error) => error.into(),
        Error::Unsupported(what) => AudioError::not_supported(what),
        error => AudioError::damaged(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_plain_half_of_high_efficiency_aac() {
        // 24 kHz stereo, played at 48 kHz.
        assert_eq!(plain_aac(&[0x2B, 0x11, 0x88, 0x00]).as_deref(), Some(&[0x13, 0x10][..]));
        // The same with the mono sound that parametric stereo starts from.
        assert_eq!(plain_aac(&[0xEB, 0x09, 0x88, 0x00]).as_deref(), Some(&[0x13, 0x08][..]));
        assert_eq!(plain_aac(&[0x13, 0x10, 0x56, 0xE5, 0x98]).as_deref(), Some(&[0x13, 0x10][..]));
        // Plain from the start, a kind this can't handle, and nothing.
        assert_eq!(plain_aac(&[0x11, 0x90]), None);
        assert_eq!(plain_aac(&[0x11, 0x90, 0x56, 0xE5, 0x00]), None);
        assert_eq!(plain_aac(&[0xF9, 0x48, 0x00]), None);
        assert_eq!(plain_aac(&[]), None);
    }
}
