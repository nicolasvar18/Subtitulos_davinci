use std::io;
use std::path::{Path, PathBuf};

/// Why a file's sound can't be used. The texts may be shown to the user.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("{} doesn't exist", .path.display())]
    NotFound { path: PathBuf },
    #[error("{} can't be opened: {detail}", .path.display())]
    Unreadable { path: PathBuf, detail: String },
    #[error("the file has no sound")]
    NoSound,
    /// A format this crate doesn't read. Other software may.
    #[error("this kind of sound isn't supported ({what})")]
    NotSupported { what: String },
    #[error("the file seems damaged ({detail})")]
    Damaged { detail: String },
    #[error("there isn't enough disk space to prepare the sound")]
    DiskFull,
    #[error("the prepared sound can't be saved in {}: {detail}", .path.display())]
    NotSaved { path: PathBuf, detail: String },
    #[error("cancelled")]
    Cancelled,
}

impl AudioError {
    /// A stable name for the interface to translate.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "audio_not_found",
            Self::Unreadable { .. } => "audio_unreadable",
            Self::NoSound => "audio_no_sound",
            Self::NotSupported { .. } => "audio_not_supported",
            Self::Damaged { .. } => "audio_damaged",
            Self::DiskFull => "disk_full",
            Self::NotSaved { .. } => "audio_not_saved",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether a program that reads more formats could still succeed.
    pub fn is_worth_another_reader(&self) -> bool {
        matches!(self, Self::NotSupported { .. } | Self::Damaged { .. })
    }

    pub(crate) fn not_supported(what: impl Into<String>) -> Self {
        Self::NotSupported { what: what.into() }
    }

    pub(crate) fn damaged(detail: impl Into<String>) -> Self {
        Self::Damaged { detail: detail.into() }
    }

    pub(crate) fn opening(path: &Path, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::NotFound { path: path.to_path_buf() },
            _ => Self::Unreadable { path: path.to_path_buf(), detail: error.to_string() },
        }
    }

    pub(crate) fn saving(path: &Path, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::NotSaved { path: path.to_path_buf(), detail: error.to_string() },
        }
    }
}

/// A read that fails halfway: the disk went away, or the file is shorter than it says.
impl From<io::Error> for AudioError {
    fn from(error: io::Error) -> Self {
        Self::damaged(error.to_string())
    }
}
