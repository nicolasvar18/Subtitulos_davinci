use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};

/// A model that has to be downloaded before a run can start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingModel {
    pub id: String,
    /// Bytes that would be downloaded.
    pub size_bytes: u64,
    /// Web page with the exact revision the files come from.
    pub source: String,
    /// SPDX id of the licence, or `LicenseRef-…` for one without an id.
    pub license: String,
    pub license_url: String,
    pub attribution: String,
    /// `None` when the licence text doesn't settle it.
    pub commercial_use: Option<bool>,
}

/// Why a model couldn't be found, downloaded, imported or deleted.
///
/// `Display` is a sentence for people. [`ModelError::code`] never changes and is
/// what callers should match on.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ModelError {
    #[error("these models are not installed: {}", ids(.models))]
    ModelsMissing { models: Vec<MissingModel> },
    #[error("could not reach {host}: {detail}")]
    NoNetwork { host: String, detail: String },
    #[error("the download of {file} stalled: nothing arrived for {seconds} s")]
    Stalled { file: String, seconds: u64 },
    #[error("{host} answered {status} for {file}")]
    Http { host: String, file: String, status: u16 },
    #[error("not enough disk space in {}: {}", .path.display(), space(.needed, .available))]
    DiskFull { path: PathBuf, needed: Option<u64>, available: Option<u64> },
    #[error("{file} is not the expected file ({detail}), so it was not kept")]
    BadHash { file: String, detail: String },
    #[error("cancelled")]
    Cancelled,
    #[error("unknown model '{id}'")]
    UnknownModel { id: String },
    #[error("{} is not a folder that can be read: {detail}", .path.display())]
    NotAFolder { path: PathBuf, detail: String },
    #[error("could not {action} {}: {detail}", .path.display())]
    Io { action: &'static str, path: PathBuf, detail: String },
}

impl ModelError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::ModelsMissing { .. } => "models_missing",
            Self::NoNetwork { .. } => "no_network",
            Self::Stalled { .. } => "download_stalled",
            Self::Http { .. } => "http_error",
            Self::DiskFull { .. } => "disk_full",
            Self::BadHash { .. } => "bad_hash",
            Self::Cancelled => "cancelled",
            Self::UnknownModel { .. } => "unknown_model",
            Self::NotAFolder { .. } => "not_a_folder",
            Self::Io { .. } => "io_error",
        }
    }

    /// `code: sentence`, the form errors take when a command rejects.
    pub fn ipc_message(&self) -> String {
        format!("{}: {self}", self.code())
    }

    /// Wraps a file error, telling a full disk apart from the rest.
    pub(super) fn io(action: &'static str, path: &Path, error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                Self::DiskFull { path: path.to_path_buf(), needed: None, available: None }
            }
            _ => Self::Io { action, path: path.to_path_buf(), detail: error.to_string() },
        }
    }
}

fn ids(models: &[MissingModel]) -> String {
    models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>().join(", ")
}

fn space(needed: &Option<u64>, available: &Option<u64>) -> String {
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    match (needed, available) {
        (Some(needed), Some(available)) => {
            format!("{} MB needed, {} MB free", mb(*needed), available / 1_000_000)
        }
        _ => "the disk is full".to_string(),
    }
}
