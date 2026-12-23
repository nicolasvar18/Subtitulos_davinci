//! Every kind of file that isn't MP4 or plain WAV: MP3, AAC, FLAC, Ogg, Matroska and
//! WebM, CAF, AIFF, and WAV with compressed sound.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, Track, TrackFlags};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Duration, TimeBase, Timestamp};

use crate::clock::Clock;
use crate::decoder::{Decoder, read_error};
use crate::{AudioError, Info, Source};

/// Whether a file with this start and extension is one of these kinds.
///
/// Looking for sound anywhere in a file would also find some in videos of unknown
/// kinds, as noise, or without its times.
pub(crate) fn is_known(start: &[u8], extension: &str) -> bool {
    match start {
        [b'F', b'O', b'R', b'M', _, _, _, _, b'A', b'I', b'F', b'F' | b'C', ..] => true,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => true,
        [b'f', b'L', b'a', b'C', ..] | [b'O', b'g', b'g', b'S', ..] | [b'c', b'a', b'f', b'f', ..] => true,
        [0x1A, 0x45, 0xDF, 0xA3, ..] | [b'I', b'D', b'3', ..] => true,
        // MP3 and AAC have no header of their own, only a mark before each packet. Some
        // files have other bytes before the first one.
        [0xFF, second, ..] if second & 0xE0 == 0xE0 => true,
        _ => ["mp3", "mp2", "mpga", "aac"].iter().any(|known| extension.eq_ignore_ascii_case(known)),
    }
}

pub(crate) struct Packets {
    format: Box<dyn FormatReader>,
    track: u32,
    time_base: TimeBase,
    decoder: Decoder,
    clock: Clock,
    /// The time that counts as zero, in nanoseconds.
    origin: i128,
    /// The time of the last packet, and where its sound ends, in samples from zero.
    last: Option<(Timestamp, i64)>,
    info: Info,
    size: u64,
    at: Arc<AtomicU64>,
    mono: Vec<f32>,
}

/// A file that tells how far it has been read.
struct Watched {
    file: File,
    size: u64,
    at: Arc<AtomicU64>,
}

impl Read for Watched {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.file.read(buffer)?;
        self.at.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

impl Seek for Watched {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = self.file.seek(to)?;
        self.at.store(at, Ordering::Relaxed);
        Ok(at)
    }
}

impl MediaSource for Watched {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.size)
    }
}

/// Opens a file of one of these kinds.
pub(crate) fn open(file: File) -> Result<Packets, AudioError> {
    let size = file.metadata()?.len();
    let at = Arc::new(AtomicU64::new(0));
    let stream = MediaSourceStream::new(Box::new(Watched { file, size, at: at.clone() }), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(&Hint::new(), stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(|error| match error {
            Error::IoError(error) if error.kind() == io::ErrorKind::UnexpectedEof => AudioError::NoSound,
            error => read_error(error),
        })?;
    let (track, mut decoder) = choose(format.tracks())?;
    let time_base = track.time_base.ok_or_else(|| AudioError::not_supported("sound without times"))?;
    let duration = track.duration.and_then(|duration| time_base.calc_duration(duration));
    let (track, seconds) = (track.id, duration.map(|time| time.as_secs_f64()));

    // The first packet that can be decoded tells the true sample rate.
    let mut mono = Vec::new();
    let mut origin = i128::MAX;
    let (first, (rate, channels)) = loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => return Err(end_without_sound(&decoder)),
            Err(Error::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(end_without_sound(&decoder));
            }
            Err(error) => return Err(read_error(error)),
        };
        // Sound may start later than the picture. Zero is where the first of them starts,
        // after the samples that only get the decoder going.
        let source = format.tracks().iter().find(|track| track.id == packet.track_id);
        let delay = source.and_then(|track| track.delay).unwrap_or(0);
        let times = source.and_then(|track| track.time_base).unwrap_or(time_base);
        origin = origin.min(nanoseconds(times, packet.pts.saturating_add(Duration::from(delay)))?);
        if packet.track_id == track {
            decoder.decode(&packet.as_packet_ref(), &mut mono)?;
            if let Some(format) = decoder.format() {
                break (packet.pts, format);
            }
        }
    };
    let mut packets = Packets {
        info: Info {
            container: format.format_info().long_name.into(),
            codec: decoder.name(),
            rate,
            channels,
            seconds,
        },
        clock: Clock::new(rate),
        origin: origin.max(0),
        last: None,
        format,
        track,
        time_base,
        decoder,
        size,
        at,
        mono,
    };
    packets.place(first)?;
    Ok(packets)
}

/// Picks the track a player would: the one marked as default, or the first, as long as
/// it can be decoded.
fn choose(tracks: &[Track]) -> Result<(&Track, Decoder), AudioError> {
    let mut problem = None;
    let mut tracks: Vec<&Track> = tracks.iter().collect();
    tracks.sort_by_key(|track| !track.flags.contains(TrackFlags::DEFAULT));
    for track in tracks {
        let decoder = match &track.codec_params {
            Some(CodecParameters::Audio(params)) => Decoder::new(params),
            Some(_) => continue,
            None => Err(AudioError::not_supported("unknown codec")),
        };
        match decoder {
            Ok(decoder) => return Ok((track, decoder)),
            Err(error) => problem = problem.or(Some(error)),
        }
    }
    Err(problem.unwrap_or(AudioError::NoSound))
}

fn end_without_sound(decoder: &Decoder) -> AudioError {
    decoder.check().err().unwrap_or(AudioError::NoSound)
}

fn nanoseconds(time_base: TimeBase, at: Timestamp) -> Result<i128, AudioError> {
    let time = time_base.calc_time(at).ok_or_else(|| AudioError::damaged("the times in the file are wrong"))?;
    Ok(time.as_nanos())
}

impl Packets {
    /// Puts the decoded sound where it belongs. What a packet has too much at its end is
    /// kept: it's a few milliseconds, and in files that were joined or that say
    /// their length wrongly it is real sound.
    fn place(&mut self, time: Timestamp) -> Result<(), AudioError> {
        let at = match self.last {
            // Matroska can put several packets in a block and give the time of the
            // first one to all.
            Some((last, end)) if last == time => end,
            _ => self.position(time)?,
        };
        self.clock.place(at, &self.mono)?;
        self.last = Some((time, at.saturating_add(self.mono.len() as i64)));
        self.mono.clear();
        Ok(())
    }

    /// Where a time of the file is, in samples from zero.
    fn position(&self, time: Timestamp) -> Result<i64, AudioError> {
        const SECOND: i128 = 1_000_000_000;
        let samples = (nanoseconds(self.time_base, time)? - self.origin) * i128::from(self.info.rate);
        i64::try_from((samples + SECOND / 2).div_euclid(SECOND))
            .map_err(|_| AudioError::damaged("the times in the file are wrong"))
    }
}

impl Source for Packets {
    fn info(&self) -> &Info {
        &self.info
    }

    fn progress(&self) -> f32 {
        (self.at.load(Ordering::Relaxed) as f64 / self.size as f64) as f32
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        while !self.clock.take(out) {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return self.decoder.check().map(|()| false),
                // A recording that was cut off.
                Err(Error::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return self.decoder.check().map(|()| false);
                }
                Err(error) => return Err(read_error(error)),
            };
            if packet.track_id != self.track {
                continue;
            }
            self.decoder.decode(&packet.as_packet_ref(), &mut self.mono)?;
            self.place(packet.pts)?;
        }
        Ok(true)
    }
}
