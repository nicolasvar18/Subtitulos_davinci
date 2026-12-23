//! The sound of MP4, M4A and MOV files.
//!
//! Follows the tables of the sound track, so the picture is never read: an hour of
//! camera footage is gigabytes, its sound a few megabytes. It also follows the edit
//! list. That list says how much of the start is only there for the encoder (up to
//! 50 ms with AAC) and when the sound starts later than the picture. Without it, every
//! subtitle would be off by that much.

mod atoms;
mod format;
mod tables;

use std::fs::File;

use symphonia::core::packet::PacketRef;
use symphonia::core::units::{Duration, Timestamp};

use crate::clock::Clock;
use crate::decoder::Decoder;
use crate::mix::{mix_into, shares};
use crate::{AudioError, Info, Source};
use atoms::{Data, atoms, child, children, descendant, incomplete, rows, u16_at, u32_at, u64_at};
use format::Format;
use tables::{Tables, timescale};

/// Whether a file with this start is an MP4 or MOV file.
pub(crate) fn is_mp4(start: &[u8]) -> bool {
    matches!(start.get(4..8), Some(b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"))
}

pub(crate) struct Mp4 {
    data: Data,
    info: Info,
    format: Format,
    tables: Tables,
    edits: Vec<Edit>,
    clock: Clock,
    shares: Vec<f32>,
    samples: Vec<f32>,
    mono: Vec<f32>,
}

/// Opens an MP4 or MOV file.
pub(crate) fn open(file: File) -> Result<Mp4, AudioError> {
    let mut data = Data::new(file)?;
    let mut at = 0;
    let movie = loop {
        let Some(atom) = data.atom(at)? else {
            return Err(AudioError::damaged("it has no index, so the recording may not have been finished"));
        };
        if &atom.name == b"moov" {
            break data.content(&atom)?;
        }
        at = atom.end;
    };
    let (track, mut format, mut tables) = choose(&movie, data.size())?;
    let (rate, channels, codec) = match &mut format {
        Format::Pcm { pcm, channels, rate } => {
            (if *rate == 0 { tables.timescale() } else { *rate }, *channels, pcm.name().to_string())
        }
        Format::Coded(decoder) => {
            let (rate, channels) = try_out(decoder, &mut tables, &mut data)?;
            (rate, channels, decoder.name())
        }
    };
    let is_pcm = matches!(format, Format::Pcm { .. });
    let edits = edits(&movie, track, tables.timescale(), rate, is_pcm)?;
    let seconds = tables.duration().zip(edits.last()).map(|(ticks, last)| {
        let end = scale(ticks, rate, tables.timescale()).min(last.end);
        last.at.saturating_add(end.saturating_sub(last.start)) as f64 / f64::from(rate)
    });
    Ok(Mp4 {
        data,
        info: Info { container: "MP4".into(), codec, rate, channels, seconds },
        format,
        tables,
        edits,
        clock: Clock::new(rate),
        shares: shares(0, channels),
        samples: Vec::new(),
        mono: Vec::new(),
    })
}

/// Picks the track a player would: the first one that is switched on, as long as it
/// can be decoded.
fn choose(movie: &[u8], size: u64) -> Result<(&[u8], Format, Tables), AudioError> {
    let mut chosen = None;
    let mut problem = None;
    for track in children(movie, b"trak") {
        if descendant(track, &[b"mdia", b"hdlr"]).and_then(|handler| handler.get(8..12)) != Some(b"soun") {
            continue;
        }
        let is_on = child(track, b"tkhd").and_then(|header| header.get(3)).is_some_and(|flags| flags & 1 == 1);
        if chosen.is_some() && !is_on {
            continue;
        }
        let description = descendant(track, &[b"mdia", b"minf", b"stbl", b"stsd"]);
        let format = description.ok_or_else(incomplete).and_then(Format::read);
        match format.and_then(|format| Ok((Tables::read(movie, track, format.frame(), size)?, format))) {
            Ok((tables, format)) => {
                chosen = Some((track, format, tables));
                if is_on {
                    break;
                }
            }
            Err(error) => problem = problem.or(Some(error)),
        }
    }
    chosen.ok_or_else(|| problem.unwrap_or(AudioError::NoSound))
}

/// Decodes packets until one isn't damaged, which tells the true sample rate and number
/// of channels, and goes back to the start.
fn try_out(decoder: &mut Decoder, tables: &mut Tables, data: &mut Data) -> Result<(u32, usize), AudioError> {
    let mut ignored = Vec::new();
    while let Some(piece) = tables.next(data)? {
        let Some(bytes) = data.read(piece.offset, piece.bytes)? else { break };
        decoder.decode(&packet(&bytes), &mut ignored)?;
        if let Some(format) = decoder.format() {
            decoder.restart();
            tables.restart();
            return Ok(format);
        }
    }
    Err(decoder.check().err().unwrap_or(AudioError::NoSound))
}

/// The times of a packet don't matter to decoders.
fn packet(bytes: &[u8]) -> PacketRef<'_> {
    PacketRef::new(0, Timestamp::ZERO, Duration::ZERO, bytes)
}

impl Source for Mp4 {
    fn info(&self) -> &Info {
        &self.info
    }

    fn progress(&self) -> f32 {
        self.data.progress()
    }

    fn read(&mut self, out: &mut Vec<f32>) -> Result<bool, AudioError> {
        while !self.clock.take(out) {
            let piece = self.tables.next(&mut self.data)?;
            let bytes = match &piece {
                Some(piece) => self.data.read(piece.offset, piece.bytes)?,
                None => None,
            };
            let (Some(piece), Some(bytes)) = (&piece, bytes) else {
                if piece.is_some() {
                    tracing::warn!("the file ends before its sound does");
                }
                if let Format::Coded(decoder) = &self.format {
                    decoder.check()?;
                }
                return Ok(false);
            };
            self.mono.clear();
            match &mut self.format {
                Format::Pcm { pcm, .. } => {
                    self.samples.clear();
                    pcm.read_into(&bytes, &mut self.samples);
                    mix_into(&self.samples, &self.shares, &mut self.mono);
                }
                Format::Coded(decoder) => decoder.decode(&packet(&bytes), &mut self.mono)?,
            }
            self.place(scale(piece.time, self.info.rate, self.tables.timescale()))?;
        }
        Ok(true)
    }
}

impl Mp4 {
    /// Puts the decoded sound, which starts at sample `at` of the track, where the edit
    /// list wants it.
    fn place(&mut self, at: u64) -> Result<(), AudioError> {
        for edit in &self.edits {
            let start = at.max(edit.start);
            let end = at.saturating_add(self.mono.len() as u64).min(edit.end);
            if start < end {
                let sound = &self.mono[(start - at) as usize..(end - at) as usize];
                let at = edit.at.saturating_add(start - edit.start);
                self.clock.place(i64::try_from(at).unwrap_or(i64::MAX), sound)?;
            }
        }
        Ok(())
    }
}

/// A stretch of the track that is played: samples `start..end` are heard from `at` on.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edit {
    start: u64,
    end: u64,
    at: u64,
}

/// Which parts of the track are heard, and when.
fn edits(movie: &[u8], track: &[u8], ticks: u32, rate: u32, is_pcm: bool) -> Result<Vec<Edit>, AudioError> {
    let movie_ticks = child(movie, b"mvhd").and_then(timescale).unwrap_or(ticks);
    let mut edits: Vec<Edit> = Vec::new();
    let mut played = 0_u64;
    for (duration, start, speed) in descendant(track, &[b"edts", b"elst"]).map(edit_list).unwrap_or_default() {
        // Silence has no start in the track.
        if let Ok(start) = u64::try_from(start) {
            let start = scale(start, rate, ticks);
            // No duration means to the end.
            let length = if duration == 0 { u64::MAX } else { scale(duration, rate, movie_ticks) };
            if speed != 1 || edits.last().is_some_and(|last| last.end > start) {
                return Err(AudioError::not_supported("MOV with its sound in another order or at another speed"));
            }
            edits.push(Edit { start, end: start.saturating_add(length), at: scale(played, rate, movie_ticks) });
        }
        played = played.saturating_add(duration);
    }
    if edits.is_empty() {
        edits.push(Edit { start: 0, end: u64::MAX, at: 0 });
    }
    // Older files from iTunes keep the samples to skip in a comment.
    if let [edit] = &mut edits[..]
        && edit.start == 0
        && !is_pcm
        && let Some((start, length)) = child(movie, b"udta").and_then(itunes_gapless)
    {
        (edit.start, edit.end) = (start, start.saturating_add(length));
    }
    Ok(edits)
}

/// Duration, start in the track (negative for silence) and speed of each edit.
fn edit_list(body: &[u8]) -> Vec<(u64, i64, u16)> {
    let is_long = body.first() == Some(&1);
    let edit = |row: &[u8]| {
        Some(if is_long {
            (u64_at(row, 0)?, u64_at(row, 8)? as i64, u16_at(row, 16)?)
        } else {
            (u64::from(u32_at(row, 0)?), i64::from(u32_at(row, 4)? as i32), u16_at(row, 8)?)
        })
    };
    rows(body, 4, if is_long { 20 } else { 12 }).filter_map(edit).collect()
}

/// The samples iTunes says to skip at the start, and how many to play after them.
fn itunes_gapless(user_data: &[u8]) -> Option<(u64, u64)> {
    let name = b"iTunSMPB";
    let at = user_data.windows(name.len()).position(|bytes| bytes == name)? + name.len();
    let (_, value) = atoms(&user_data[at..]).next().filter(|(name, _)| name == b"data")?;
    let text = std::str::from_utf8(value.get(8..)?).ok()?;
    let numbers: Vec<u64> = text.split_whitespace().map_while(|word| u64::from_str_radix(word, 16).ok()).collect();
    let [_, skipped, _, length, ..] = numbers[..] else { return None };
    (skipped < 16_384 && length > 0).then_some((skipped, length))
}

/// `time` at one rate, at another.
fn scale(time: u64, to: u32, from: u32) -> u64 {
    let (time, to, from) = (u128::from(time), u128::from(to), u128::from(from));
    u64::try_from((time * to + from / 2) / from).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(name: &[u8], content: &[u8]) -> Vec<u8> {
        let size = (content.len() + 8) as u32;
        [&size.to_be_bytes(), name, content].concat()
    }

    /// The numbers one after the other, each in as many bytes as its type has.
    macro_rules! bytes {
        ($($number:expr),* $(,)?) => { [$(&$number.to_be_bytes()[..]),*].concat() };
    }

    /// A movie that counts in 1/600 s, and a track with these edits.
    fn movie_and_track(edits: &[(u32, i32, u16)]) -> (Vec<u8>, Vec<u8>) {
        let mut list = bytes![0_u32, edits.len() as u32];
        for (duration, start, speed) in edits {
            list.extend(bytes![*duration, *start, *speed, 0_u16]);
        }
        (atom(b"mvhd", &bytes![0_u32, 0_u32, 0_u32, 600_u32]), atom(b"edts", &atom(b"elst", &list)))
    }

    fn edits_of(list: &[(u32, i32, u16)], rate: u32) -> Result<Vec<Edit>, AudioError> {
        let (movie, track) = movie_and_track(list);
        edits(&movie, &track, 48_000, rate, false)
    }

    #[test]
    fn follows_the_edit_list() {
        // Half a second of silence, then a second without the start that belongs to AAC.
        let list = [(300, -1, 1), (600, 1_024, 1)];
        assert_eq!(edits_of(&list, 48_000).unwrap(), [Edit { start: 1_024, end: 49_024, at: 24_000 }]);
        // High-efficiency AAC, whose plain half has half the rate.
        assert_eq!(edits_of(&list, 24_000).unwrap(), [Edit { start: 512, end: 24_512, at: 12_000 }]);
        // Two takes with a piece left out between them, and one that goes on to the end.
        assert_eq!(
            edits_of(&[(600, 0, 1), (0, 96_000, 1)], 48_000).unwrap(),
            [Edit { start: 0, end: 48_000, at: 0 }, Edit { start: 96_000, end: u64::MAX, at: 48_000 }]
        );
        assert_eq!(edits_of(&[], 48_000).unwrap(), [Edit { start: 0, end: u64::MAX, at: 0 }]);
        for unusual in [[(600, 48_000, 1), (600, 0, 1)], [(600, 0, 2), (600, 96_000, 1)]] {
            assert_eq!(edits_of(&unusual, 48_000).unwrap_err().code(), "audio_not_supported");
        }
    }

    #[test]
    fn follows_the_comment_that_itunes_wrote() {
        let comment = |text: &str| {
            let name = atom(b"name", &[&[0; 4], &b"iTunSMPB"[..]].concat());
            let data = atom(b"data", &[&bytes![1_u32, 0_u32], text.as_bytes()].concat());
            atom(b"udta", &atom(b"----", &[name, data].concat()))
        };
        let edit = |text: &str, list: &[(u32, i32, u16)], is_pcm| {
            let (movie, track) = movie_and_track(list);
            edits(&[movie, comment(text)].concat(), &track, 48_000, 48_000, is_pcm).unwrap()
        };
        let text = " 00000000 00000840 000001C0 000000000000BB80 00000000 00000000 00000000";
        let whole = Edit { start: 0, end: u64::MAX, at: 0 };
        assert_eq!(edit(text, &[], false), [Edit { start: 2_112, end: 50_112, at: 0 }]);
        // The edit list already says it, there is nothing to skip, or it makes no sense.
        assert_eq!(edit(text, &[(600, 2_112, 1)], false), [Edit { start: 2_112, end: 50_112, at: 0 }]);
        assert_eq!(edit(text, &[], true), [whole]);
        assert_eq!(edit(" 00000000 FFFFFFFF 00000000 0000000000000010", &[], false), [whole]);
        assert_eq!(edit("nothing", &[], false), [whole]);
    }

    #[test]
    fn converts_times_without_overflow() {
        assert_eq!(scale(1_001, 48_000, 30_000), 1_602);
        assert_eq!(scale(u64::MAX, 48_000, 1), u64::MAX);
    }
}
