//! The pieces an MP4 or MOV file is made of, and the numbers in them.

use std::fs::File;
use std::io::{BufReader, Read, Seek};

use crate::AudioError;

/// Largest piece that is read whole. The tables of a day of video are far below this.
const LARGEST: u64 = 512 << 20;

/// The file, read forwards with a small buffer.
pub struct Data {
    reader: BufReader<File>,
    at: u64,
    size: u64,
}

/// Name, start and content of an atom in the file.
pub struct Atom {
    pub name: [u8; 4],
    pub start: u64,
    content: u64,
    pub end: u64,
}

impl Data {
    pub fn new(file: File) -> Result<Self, AudioError> {
        let size = file.metadata()?.len();
        let mut reader = BufReader::with_capacity(32 * 1024, file);
        reader.rewind()?;
        Ok(Self { reader, at: 0, size })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// How much of the file is behind the last piece read, from 0 to 1.
    pub fn progress(&self) -> f32 {
        (self.at as f64 / self.size as f64) as f32
    }

    /// Reads a part of the file. `None` when it isn't all there, because the file was
    /// cut off or is wrong.
    pub fn read(&mut self, at: u64, length: u64) -> Result<Option<Vec<u8>>, AudioError> {
        if at.checked_add(length).is_none_or(|end| end > self.size) {
            return Ok(None);
        }
        self.reader.seek_relative(at as i64 - self.at as i64)?;
        self.at = at;
        let mut bytes = vec![0; length as usize];
        self.reader.read_exact(&mut bytes)?;
        self.at += length;
        Ok(Some(bytes))
    }

    /// The atom at a place in the file. `None` at the end.
    pub fn atom(&mut self, start: u64) -> Result<Option<Atom>, AudioError> {
        let Some(header) = self.read(start, 8)? else { return Ok(None) };
        let (header_size, size) = match u32_at(&header, 0) {
            Some(1) => {
                let Some(size) = self.read(start + 8, 8)? else { return Ok(None) };
                (16, u64_at(&size, 0).unwrap_or(0))
            }
            Some(0) | None => (8, self.size - start),
            Some(size) => (8, u64::from(size)),
        };
        if size < header_size {
            return Err(AudioError::damaged("a part of the file has a wrong size"));
        }
        let name = header[4..].try_into().unwrap_or_default();
        // A file that was cut off still has the full size of its last atom.
        let end = start.saturating_add(size).min(self.size);
        Ok(Some(Atom { name, start, content: start + header_size, end }))
    }

    /// The whole content of an atom.
    pub fn content(&mut self, atom: &Atom) -> Result<Vec<u8>, AudioError> {
        let size = atom.end - atom.content;
        if size > LARGEST {
            return Err(AudioError::not_supported("MP4 with a very large index"));
        }
        self.read(atom.content, size)?.ok_or_else(|| AudioError::damaged("the file ends too soon"))
    }
}

/// The atoms that a piece of the file consists of: names and contents.
pub fn atoms(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let name = bytes.get(4..8)?.try_into().ok()?;
        let (start, size) = match u32_at(bytes, 0)? {
            0 => (8, bytes.len()),
            1 => (16, usize::try_from(u64_at(bytes, 8)?).ok()?),
            size => (8, size as usize),
        };
        let content = bytes.get(start..size)?;
        bytes = &bytes[size..];
        Some((name, content))
    })
}

/// The contents of all atoms with a name.
pub fn children<'a>(bytes: &'a [u8], name: &'static [u8; 4]) -> impl Iterator<Item = &'a [u8]> {
    atoms(bytes).filter(move |(found, _)| found == name).map(|(_, content)| content)
}

pub fn child<'a>(bytes: &'a [u8], name: &'static [u8; 4]) -> Option<&'a [u8]> {
    children(bytes, name).next()
}

/// The content of an atom inside others.
pub fn descendant<'a>(bytes: &'a [u8], path: &[&'static [u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(bytes, |bytes, name| child(bytes, name))
}

/// The rows of a table: the number of rows is at `count_at`, and they follow it.
pub fn rows(body: &[u8], count_at: usize, size: usize) -> impl Iterator<Item = &[u8]> {
    let count = u32_at(body, count_at).unwrap_or(0) as usize;
    body.get(count_at + 4..).unwrap_or_default().chunks_exact(size).take(count)
}

/// Reads one number after the other.
pub struct Fields<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Fields<'a> {
    pub fn new(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at }
    }

    pub fn u32(&mut self) -> Result<u32, AudioError> {
        self.skip(4);
        u32_at(self.bytes, self.at - 4).ok_or_else(incomplete)
    }

    pub fn u64(&mut self) -> Result<u64, AudioError> {
        self.skip(8);
        u64_at(self.bytes, self.at - 8).ok_or_else(incomplete)
    }

    pub fn skip(&mut self, bytes: usize) {
        self.at += bytes;
    }
}

pub fn incomplete() -> AudioError {
    AudioError::damaged("the index of the sound is incomplete")
}

pub fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..)?.first_chunk().copied()?))
}

pub fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..)?.first_chunk().copied()?))
}
