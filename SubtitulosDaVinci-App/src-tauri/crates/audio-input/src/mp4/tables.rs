//! Where the packets of a track are in the file, and when they are played.

use super::atoms::{Data, Fields, child, children, descendant, incomplete, rows, u32_at, u64_at};
use super::scale;
use crate::AudioError;

/// Uncompressed frames read at a time.
const FRAMES: u64 = 1 << 15;
/// Packets of the same size and duration in one fragment, which take no room in the
/// file, so a wrong number would only fill the memory. This is a day of AAC.
const MOST_EQUAL_PACKETS: u32 = 1 << 22;

/// A packet, or some uncompressed frames.
pub struct Piece {
    pub offset: u64,
    pub bytes: u64,
    /// When it starts, in ticks of the track.
    pub time: u64,
}

/// The tables of a track, read from start to end.
pub struct Tables {
    track: u32,
    timescale: u32,
    /// Bytes of an uncompressed frame. `None` for compressed sound.
    frame: Option<u32>,
    /// Packets with the same duration: how many, how long.
    durations: Vec<(u32, u32)>,
    sizes: Sizes,
    packets: u64,
    /// Where each chunk of packets is.
    chunks: Vec<u64>,
    /// From which chunk on they have how many packets.
    lengths: Vec<(u32, u32)>,
    /// For files whose tables are spread over the file.
    fragments: Option<Fragments>,
    at: Position,
}

enum Sizes {
    Same(u32),
    Each(Vec<u32>),
}

struct Fragments {
    /// Duration and size of packets, unless a fragment says otherwise.
    defaults: (u32, u32),
    /// Ticks per second of every track.
    timescales: Vec<(u32, u32)>,
    /// The time that counts as zero.
    origin: Option<u64>,
}

/// How far the tables are read.
#[derive(Default)]
struct Position {
    chunk: usize,
    length: usize,
    packet: u64,
    /// In `durations`, and how many packets of that entry are done.
    duration: (usize, u32),
    time: u64,
    /// The next atom of a file with fragments.
    atom: u64,
    run: Option<Run>,
    /// What follows it in the same fragment, last one first.
    runs: Vec<Run>,
}

/// Packets that follow each other in the file.
struct Run {
    offset: u64,
    time: u64,
    packets: Packets,
}

enum Packets {
    /// Uncompressed frames: how many, how many are done, and how long all of them last.
    Frames { count: u64, done: u64, ticks: u64 },
    /// Size and duration of each packet.
    Each(std::vec::IntoIter<(u32, u32)>),
}

impl Run {
    fn next(&mut self, frame: u64) -> Option<Piece> {
        match &mut self.packets {
            Packets::Frames { count, done, ticks } => {
                let frames = (*count - *done).min(FRAMES);
                if frames == 0 {
                    return None;
                }
                let past = u128::from(*ticks) * u128::from(*done) / u128::from(*count);
                let piece = Piece {
                    offset: self.offset.saturating_add(*done * frame),
                    bytes: frames * frame,
                    time: self.time.saturating_add(past as u64),
                };
                *done += frames;
                Some(piece)
            }
            Packets::Each(packets) => {
                let (bytes, ticks) = packets.next()?;
                let piece = Piece { offset: self.offset, bytes: bytes.into(), time: self.time };
                self.offset = self.offset.saturating_add(bytes.into());
                self.time = self.time.saturating_add(ticks.into());
                Some(piece)
            }
        }
    }
}

impl Tables {
    /// Reads the tables of a track (`trak`). `file` is the size of the file.
    pub fn read(movie: &[u8], track: &[u8], frame: Option<u32>, file: u64) -> Result<Self, AudioError> {
        let id = track_id(track).ok_or_else(incomplete)?;
        let timescale = track_timescale(track).ok_or_else(incomplete)?;
        let table = descendant(track, &[b"mdia", b"minf", b"stbl"]).ok_or_else(incomplete)?;
        let numbers = |row: &[u8]| Some((u32_at(row, 0)?, u32_at(row, 4)?));

        let durations = child(table, b"stts").ok_or_else(incomplete)?;
        let lengths = child(table, b"stsc").ok_or_else(incomplete)?;
        if rows(lengths, 4, 12).any(|row| u32_at(row, 8) != Some(1)) {
            return Err(AudioError::not_supported("MP4 whose sound changes its format"));
        }
        let sizes = child(table, b"stsz").ok_or_else(|| AudioError::not_supported("MP4 with compact sizes"))?;
        let (sizes, packets) = match (u32_at(sizes, 4), u32_at(sizes, 8)) {
            (Some(0), Some(_)) => {
                let sizes: Vec<u32> = rows(sizes, 8, 4).filter_map(|row| u32_at(row, 0)).collect();
                let count = sizes.len() as u64;
                (Sizes::Each(sizes), count)
            }
            (Some(size), Some(count)) => (Sizes::Same(size), u64::from(count).min(file / u64::from(size))),
            _ => return Err(incomplete()),
        };
        let chunks = match (child(table, b"co64"), child(table, b"stco")) {
            (Some(body), _) => rows(body, 4, 8).filter_map(|row| u64_at(row, 0)).collect(),
            (None, Some(body)) => rows(body, 4, 4).filter_map(|row| u32_at(row, 0)).map(u64::from).collect(),
            (None, None) => return Err(incomplete()),
        };
        let fragments = child(movie, b"mvex").map(|extends| {
            let defaults = children(extends, b"trex").find(|body| u32_at(body, 4) == Some(id));
            let default = |at| defaults.and_then(|body| u32_at(body, at)).unwrap_or(0);
            let timescales = children(movie, b"trak").filter_map(|t| Some((track_id(t)?, track_timescale(t)?)));
            Fragments { defaults: (default(12), default(16)), timescales: timescales.collect(), origin: None }
        });
        Ok(Self {
            track: id,
            timescale,
            frame,
            durations: rows(durations, 4, 8).filter_map(numbers).collect(),
            sizes,
            packets,
            chunks,
            lengths: rows(lengths, 4, 12).filter_map(numbers).collect(),
            fragments,
            at: Position::default(),
        })
    }

    pub fn timescale(&self) -> u32 {
        self.timescale
    }

    /// How many ticks the track lasts, if one table has it all.
    pub fn duration(&self) -> Option<u64> {
        let ticks = self.durations.iter().map(|(count, ticks)| u64::from(*count) * u64::from(*ticks));
        self.fragments.is_none().then(|| ticks.fold(0, u64::saturating_add))
    }

    /// Goes back to the first packet.
    pub fn restart(&mut self) {
        self.at = Position::default();
    }

    /// Finds the next packet, or the next uncompressed frames.
    pub fn next(&mut self, data: &mut Data) -> Result<Option<Piece>, AudioError> {
        loop {
            if let Some(mut piece) = self.at.run.as_mut().and_then(|run| run.next(self.frame.unwrap_or(0).into()))
            {
                let origin = self.fragments.as_ref().and_then(|fragments| fragments.origin);
                piece.time = piece.time.saturating_sub(origin.unwrap_or(0));
                return Ok(Some(piece));
            }
            self.at.run = self.next_chunk().or_else(|| self.at.runs.pop());
            if self.at.run.is_some() {
                continue;
            }
            if self.fragments.is_none() {
                return Ok(None);
            }
            let Some(atom) = data.atom(self.at.atom)? else { return Ok(None) };
            if &atom.name == b"moof" {
                let fragment = data.content(&atom)?;
                self.read_fragment(&fragment, atom.start)?;
            }
            self.at.atom = atom.end;
        }
    }

    fn next_chunk(&mut self) -> Option<Run> {
        loop {
            let offset = *self.chunks.get(self.at.chunk)?;
            while let Some((first, _)) = self.lengths.get(self.at.length + 1)
                && *first as usize <= self.at.chunk + 1
            {
                self.at.length += 1;
            }
            let (_, length) = *self.lengths.get(self.at.length)?;
            self.at.chunk += 1;
            let count = u64::from(length).min(self.packets - self.at.packet);
            if count == 0 {
                continue;
            }
            let (first, time) = (self.at.packet as usize, self.at.time);
            self.at.packet += count;
            let packets = match self.frame {
                Some(frame) => {
                    let bytes = match &self.sizes {
                        Sizes::Same(size) if size % frame == 0 => count * u64::from(*size),
                        // QuickTime calls every frame 1 byte long.
                        Sizes::Same(_) => count * u64::from(frame),
                        Sizes::Each(sizes) => sizes[first..][..count as usize].iter().map(|s| u64::from(*s)).sum(),
                    };
                    Packets::Frames { count: bytes / u64::from(frame), done: 0, ticks: self.pass(count) }
                }
                None => {
                    let packets = (first..first + count as usize).map(|packet| {
                        let size = match &self.sizes {
                            Sizes::Same(size) => *size,
                            Sizes::Each(sizes) => sizes[packet],
                        };
                        (size, self.pass(1) as u32)
                    });
                    Packets::Each(packets.collect::<Vec<_>>().into_iter())
                }
            };
            return Some(Run { offset, time, packets });
        }
    }

    /// Moves the time on by some packets and says how long they last.
    fn pass(&mut self, mut packets: u64) -> u64 {
        let mut ticks = 0_u64;
        while packets > 0
            && let Some((count, duration)) = self.durations.get(self.at.duration.0)
        {
            let left = count - self.at.duration.1;
            let step = u64::from(left).min(packets) as u32;
            ticks = ticks.saturating_add(u64::from(step) * u64::from(*duration));
            packets -= u64::from(step);
            self.at.duration = if step == left {
                (self.at.duration.0 + 1, 0)
            } else {
                (self.at.duration.0, self.at.duration.1 + step)
            };
        }
        self.at.time = self.at.time.saturating_add(ticks);
        ticks
    }

    /// Reads the tables of a fragment (`moof`) that starts at `start`.
    fn read_fragment(&mut self, fragment: &[u8], start: u64) -> Result<(), AudioError> {
        let Some(fragments) = &mut self.fragments else { return Ok(()) };
        let tracks = || children(fragment, b"traf");
        // A file cut from a live stream starts at a large time. Zero is where the first
        // of its tracks starts.
        if fragments.origin.is_none() && self.packets == 0 {
            let start = |track| {
                let id = u32_at(child(track, b"tfhd")?, 4)?;
                let (_, timescale) = fragments.timescales.iter().find(|(track, _)| *track == id)?;
                Some(scale(fragment_time(track)?, self.timescale, *timescale))
            };
            fragments.origin = tracks().filter_map(start).min();
        }
        for track in tracks() {
            let header = child(track, b"tfhd").ok_or_else(incomplete)?;
            if u32_at(header, 4) != Some(self.track) {
                continue;
            }
            let flags = u32_at(header, 0).unwrap_or(0);
            let mut fields = Fields::new(header, 8);
            let base = if flags & 0x1 != 0 { fields.u64()? } else { start };
            fields.skip(if flags & 0x2 != 0 { 4 } else { 0 });
            let (ticks, bytes) = fragments.defaults;
            let ticks = if flags & 0x8 != 0 { fields.u32()? } else { ticks };
            let bytes = if flags & 0x10 != 0 { fields.u32()? } else { bytes };
            if let Some(time) = fragment_time(track) {
                self.at.time = time;
            }
            let mut offset = base;
            for run in children(track, b"trun") {
                let (packets, distance) = run_packets(run, bytes, ticks)?;
                if let Some(distance) = distance {
                    offset = base.checked_add_signed(distance.into()).ok_or_else(incomplete)?;
                }
                let sum = |values: &mut dyn Iterator<Item = u32>| values.map(u64::from).sum::<u64>();
                let bytes = sum(&mut packets.iter().map(|(bytes, _)| *bytes));
                let ticks = sum(&mut packets.iter().map(|(_, ticks)| *ticks));
                let packets = match self.frame {
                    Some(frame) => Packets::Frames { count: bytes / u64::from(frame), done: 0, ticks },
                    None => Packets::Each(packets.into_iter()),
                };
                self.at.runs.push(Run { offset, time: self.at.time, packets });
                self.at.time = self.at.time.saturating_add(ticks);
                offset = offset.saturating_add(bytes);
            }
        }
        self.at.runs.reverse();
        Ok(())
    }
}

/// Size and duration of the packets in a run (`trun`), and how far they are from the
/// start of the fragment.
fn run_packets(run: &[u8], bytes: u32, ticks: u32) -> Result<(Vec<(u32, u32)>, Option<i32>), AudioError> {
    let mut fields = Fields::new(run, 0);
    let (flags, count) = (fields.u32()?, fields.u32()?);
    let distance = if flags & 0x1 != 0 { Some(fields.u32()? as i32) } else { None };
    fields.skip(if flags & 0x4 != 0 { 4 } else { 0 });
    if flags & 0xF00 == 0 {
        if count > MOST_EQUAL_PACKETS {
            return Err(incomplete());
        }
        return Ok((vec![(bytes, ticks); count as usize], distance));
    }
    let mut packets = Vec::new();
    for _ in 0..count {
        let ticks = if flags & 0x100 != 0 { fields.u32()? } else { ticks };
        let bytes = if flags & 0x200 != 0 { fields.u32()? } else { bytes };
        for other in [0x400, 0x800] {
            if flags & other != 0 {
                fields.u32()?;
            }
        }
        packets.push((bytes, ticks));
    }
    Ok((packets, distance))
}

pub fn track_id(track: &[u8]) -> Option<u32> {
    let header = child(track, b"tkhd")?;
    u32_at(header, if header.first() == Some(&1) { 20 } else { 12 })
}

fn track_timescale(track: &[u8]) -> Option<u32> {
    timescale(descendant(track, &[b"mdia", b"mdhd"])?)
}

/// Ticks per second, from the header of a movie or of a track.
pub fn timescale(header: &[u8]) -> Option<u32> {
    u32_at(header, if header.first() == Some(&1) { 20 } else { 12 }).filter(|scale| *scale > 0)
}

fn fragment_time(track: &[u8]) -> Option<u64> {
    let body = child(track, b"tfdt")?;
    if body.first() == Some(&1) { u64_at(body, 4) } else { u32_at(body, 4).map(u64::from) }
}
