//! Turning the channels of a recording into one.

/// Speaker positions, numbered as in a WAV file's channel mask.
const FRONT_LEFT: u64 = 1 << 0;
const FRONT_RIGHT: u64 = 1 << 1;
const FRONT_CENTER: u64 = 1 << 2;
const LOW_FREQUENCY: u64 = 1 << 3;
const BACK_PAIR: u64 = 0b11 << 4;
const SIDE_PAIR: u64 = 0b11 << 9;

/// How much each channel counts in the mono mix. The shares add up to 1, so the
/// mix can't clip.
///
/// `mask` holds the speaker position of each channel, or 0 when the file doesn't
/// say. Only a complete surround layout is mixed by position: dialogue sits in the
/// centre there, and an equal mix would bury it. Everything else counts equally,
/// because the channels of a field recorder or of an exported timeline are separate
/// microphones and tracks, whatever their mask says, and any of them can hold the
/// speech.
pub(crate) fn shares(mask: u64, channels: usize) -> Vec<f32> {
    let is_surround = mask.count_ones() as usize == channels
        && [FRONT_LEFT, FRONT_RIGHT, FRONT_CENTER].iter().all(|p| mask & p != 0)
        && [BACK_PAIR, SIDE_PAIR].iter().any(|p| mask & p == *p);
    if !is_surround {
        return vec![1.0 / channels as f32; channels];
    }
    // The usual downmix (ITU-R BS.775): centre full, front sides -3 dB, the rest
    // -6 dB, without the bass effects.
    let levels: Vec<f32> = (0..64)
        .map(|bit| 1u64 << bit)
        .filter(|position| mask & position != 0)
        .map(|position| match position {
            FRONT_CENTER => 1.0,
            FRONT_LEFT | FRONT_RIGHT => std::f32::consts::FRAC_1_SQRT_2,
            LOW_FREQUENCY => 0.0,
            _ => 0.5,
        })
        .collect();
    let total: f32 = levels.iter().sum();
    levels.iter().map(|level| level / total).collect()
}

/// Appends the mono mix of interleaved samples.
pub(crate) fn mix_into(interleaved: &[f32], shares: &[f32], out: &mut Vec<f32>) {
    match shares {
        [_] => out.extend(interleaved.iter().copied().map(finite)),
        [left, right] => out.extend(interleaved.chunks_exact(2).map(|f| finite(f[0] * left + f[1] * right))),
        _ => out.extend(
            interleaved
                .chunks_exact(shares.len())
                .map(|frame| finite(frame.iter().zip(shares).map(|(sample, share)| sample * share).sum())),
        ),
    }
}

/// Float files can hold values that aren't numbers; one would silence the whole
/// surroundings after filtering.
fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// How plain, uncompressed samples are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pcm {
    U8,
    I8,
    I16 { big_endian: bool },
    I24 { big_endian: bool },
    I32 { big_endian: bool },
    F32 { big_endian: bool },
    F64 { big_endian: bool },
}

impl Pcm {
    /// The signed-integer or float type with this many bits.
    pub fn new(bits: u32, float: bool, big_endian: bool) -> Option<Self> {
        Some(match (bits, float) {
            (8, false) => Self::I8,
            (16, false) => Self::I16 { big_endian },
            (24, false) => Self::I24 { big_endian },
            (32, false) => Self::I32 { big_endian },
            (32, true) => Self::F32 { big_endian },
            (64, true) => Self::F64 { big_endian },
            _ => return None,
        })
    }

    pub fn bytes(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::I16 { .. } => 2,
            Self::I24 { .. } => 3,
            Self::I32 { .. } | Self::F32 { .. } => 4,
            Self::F64 { .. } => 8,
        }
    }

    /// A name for logs and messages.
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 | Self::I8 => "PCM 8-bit",
            Self::I16 { .. } => "PCM 16-bit",
            Self::I24 { .. } => "PCM 24-bit",
            Self::I32 { .. } => "PCM 32-bit",
            Self::F32 { .. } => "PCM 32-bit float",
            Self::F64 { .. } => "PCM 64-bit float",
        }
    }

    /// Appends the samples with full scale at 1.
    pub fn read_into(self, bytes: &[u8], out: &mut Vec<f32>) {
        const I32_SCALE: f32 = 1.0 / 2_147_483_648.0;
        /// Reads `N`-byte samples with one function per format, so the loop has no branches.
        fn each<const N: usize>(bytes: &[u8], out: &mut Vec<f32>, sample: impl Fn([u8; N]) -> f32) {
            out.extend(bytes.as_chunks::<N>().0.iter().map(|b| sample(*b)));
        }
        match self {
            Self::U8 => each(bytes, out, |[b]| (f32::from(b) - 128.0) / 128.0),
            Self::I8 => each(bytes, out, |[b]| f32::from(b as i8) / 128.0),
            Self::I16 { big_endian: false } => each(bytes, out, |b| f32::from(i16::from_le_bytes(b)) / 32_768.0),
            Self::I16 { big_endian: true } => each(bytes, out, |b| f32::from(i16::from_be_bytes(b)) / 32_768.0),
            Self::I24 { big_endian: false } => {
                each(bytes, out, |[a, b, c]| i32::from_le_bytes([0, a, b, c]) as f32 * I32_SCALE)
            }
            Self::I24 { big_endian: true } => {
                each(bytes, out, |[a, b, c]| i32::from_be_bytes([a, b, c, 0]) as f32 * I32_SCALE)
            }
            Self::I32 { big_endian: false } => each(bytes, out, |b| i32::from_le_bytes(b) as f32 * I32_SCALE),
            Self::I32 { big_endian: true } => each(bytes, out, |b| i32::from_be_bytes(b) as f32 * I32_SCALE),
            Self::F32 { big_endian: false } => each(bytes, out, f32::from_le_bytes),
            Self::F32 { big_endian: true } => each(bytes, out, f32::from_be_bytes),
            Self::F64 { big_endian: false } => each(bytes, out, |b| f64::from_le_bytes(b) as f32),
            Self::F64 { big_endian: true } => each(bytes, out, |b| f64::from_be_bytes(b) as f32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_of_an_unknown_layout_count_equally() {
        assert_eq!(shares(0, 1), [1.0]);
        assert_eq!(shares(0b11, 2), [0.5, 0.5]);
        // A timeline exported as one file with 60 tracks.
        let many = shares(0, 60);
        assert!(many.iter().all(|s| (*s - 1.0 / 60.0).abs() < 1e-7));
        // Four microphones that a recorder labelled as the first four speakers: the
        // fourth is no bass effect channel.
        assert_eq!(shares(0b1111, 4), [0.25; 4]);
    }

    #[test]
    fn the_centre_leads_in_surround() {
        for mask in [0x3F_u64, 0x60F] {
            let shares = shares(mask, 6);
            assert!((shares.iter().sum::<f32>() - 1.0).abs() < 1e-6);
            assert!(shares[2] > shares[0] && shares[0] > shares[4]);
            assert_eq!(shares[3], 0.0);
        }
    }

    #[test]
    fn mixes_and_drops_what_is_not_a_number() {
        let mut out = Vec::new();
        mix_into(&[1.0, 0.0, f32::NAN, 1.0], &[0.5, 0.5], &mut out);
        assert_eq!(out, [0.5, 0.0]);
        out.clear();
        mix_into(&[0.3, 0.6, 0.9, f32::INFINITY, 0.0, 0.0], &shares(0, 3), &mut out);
        assert!((out[0] - 0.6).abs() < 1e-6);
        assert_eq!(out[1], 0.0);
    }

    #[test]
    fn reads_every_sample_format() {
        let half_down = |pcm: Pcm, bytes: &[u8]| {
            let mut out = Vec::new();
            pcm.read_into(bytes, &mut out);
            assert_eq!(out, [-0.5], "{pcm:?}");
            assert_eq!(pcm.bytes(), bytes.len());
        };
        half_down(Pcm::U8, &[64]);
        half_down(Pcm::I8, &[0xC0]);
        for big_endian in [false, true] {
            let ordered = |le: &[u8]| {
                let mut bytes = le.to_vec();
                if big_endian {
                    bytes.reverse();
                }
                bytes
            };
            half_down(Pcm::I16 { big_endian }, &ordered(&(-16_384_i16).to_le_bytes()));
            half_down(Pcm::I24 { big_endian }, &ordered(&[0, 0, 0xC0]));
            half_down(Pcm::I32 { big_endian }, &ordered(&(-1_073_741_824_i32).to_le_bytes()));
            half_down(Pcm::F32 { big_endian }, &ordered(&(-0.5_f32).to_le_bytes()));
            half_down(Pcm::F64 { big_endian }, &ordered(&(-0.5_f64).to_le_bytes()));
        }
    }
}
