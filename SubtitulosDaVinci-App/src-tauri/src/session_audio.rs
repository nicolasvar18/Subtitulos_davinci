//! The audio of the transcripts made since the app was opened.
//!
//! Each one is a 16 kHz mono WAV file, kept so the editor can play a caption and
//! transcribe a section again. They are removed when the app closes and, in case
//! it was killed, when it starts. After that, a transcript of a file is played from
//! the file.

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

const PREFIX: &str = "session-";
/// How the Resolve script names the timeline audio it renders for the app.
const EXPORT_PREFIX: &str = "subtitulos-davinci-exported-audio-";

/// Inside the folder the interface may play audio from.
fn folder<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_local_data_dir().map(|dir| dir.join("Audio")).map_err(|e| format!("io_error: {e}"))
}

fn is_named(path: &Path, prefix: &str) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix) && n.ends_with(".wav"))
}

/// A file for the audio of a new transcript. It is removed again unless the
/// caller keeps it.
pub fn reserve<R: Runtime>(app: &AppHandle<R>) -> Result<tempfile::TempPath, String> {
    let folder = folder(app)?;
    std::fs::create_dir_all(&folder)
        .and_then(|()| tempfile::Builder::new().prefix(PREFIX).suffix(".wav").tempfile_in(&folder))
        .map(tempfile::NamedTempFile::into_temp_path)
        .map_err(|e| format!("io_error: Could not write to {}: {e}", folder.display()))
}

/// The audio of a transcript, by the path the interface was given. No other
/// file can be read this way.
pub fn find<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<PathBuf, String> {
    find_in(&folder(app)?, path)
        .ok_or_else(|| "audio_missing: The audio of this transcript is no longer on this computer.".to_string())
}

fn find_in(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path).canonicalize().ok()?;
    (path.parent()? == folder.canonicalize().ok()? && is_named(&path, PREFIX)).then_some(path)
}

/// The timeline audio a run was made from is only useful for that run, and an
/// hour of it takes a gigabyte. Files the user chose are never touched.
pub fn remove_export(source: &Path) {
    if is_named(source, EXPORT_PREFIX) {
        match std::fs::remove_file(source) {
            Ok(()) => tracing::info!("removed the exported timeline audio"),
            Err(e) => tracing::warn!("could not remove the exported timeline audio: {e}"),
        }
    }
}

/// Remove the audio of every transcript.
pub fn clear<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    clear_in(&folder(app)?)
}

fn clear_in(folder: &Path) -> Result<(), String> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("io_error: Could not read {}: {e}", folder.display())),
    };
    let mut failed = None;
    for path in entries.flatten().map(|entry| entry.path()).filter(|path| is_named(path, PREFIX)) {
        if let Err(e) = std::fs::remove_file(&path) {
            failed = Some(format!("io_error: Could not remove {}: {e}", path.display()));
        }
    }
    failed.map_or(Ok(()), Err)
}

#[tauri::command]
pub async fn delete_session_audio<R: Runtime>(app: AppHandle<R>) -> Result<(), String> {
    clear(&app)
}

/// What the user can pick in the app: `SUPPORTED_MEDIA_EXTENSIONS` in transcription.ts.
const MEDIA_EXTENSIONS: [&str; 19] = [
    "wav", "mp3", "m4a", "flac", "ogg", "aac", "mp4", "mov", "mkv", "webm", "avi", "wmv", "mpeg", "mpg", "m4v", "3gp",
    "aiff", "opus", "alac",
];

/// Whether the audio of a saved transcript is still there. If so the interface may
/// play it, also when it is in a folder it can't open by itself, like an external disk.
#[tauri::command]
pub fn find_saved_audio<R: Runtime>(app: AppHandle<R>, path: PathBuf) -> bool {
    is_media(&path) && app.asset_protocol_scope().allow_file(&path).is_ok()
}

fn is_media(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
    MEDIA_EXTENSIONS.contains(&extension.as_str()) && path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_audio_and_video_can_be_played() {
        let dir = tempfile::tempdir().unwrap();
        for (name, plays) in [("Vídeo final.MOV", true), ("notes.txt", false), ("mov", false)] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").unwrap();
            assert_eq!(is_media(&path), plays, "{name}");
        }
        assert!(!is_media(&dir.path().join("gone.wav")));

        let interface = include_str!("../../src/lib/transcription.ts");
        let list = interface.split_once("SUPPORTED_MEDIA_EXTENSIONS = [").unwrap().1.split_once(']').unwrap().0;
        let list: Vec<_> = list.split(',').map(|e| e.trim().trim_matches('"')).filter(|e| !e.is_empty()).collect();
        assert_eq!(list, MEDIA_EXTENSIONS);
    }

    #[test]
    fn only_session_audio_can_be_read_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Audio");
        std::fs::create_dir(&folder).unwrap();
        let write = |path: PathBuf| {
            std::fs::write(&path, b"x").unwrap();
            path
        };
        let session = write(folder.join("session-a1.wav"));
        let other = write(folder.join("interview.wav"));
        let outside = write(dir.path().join("session-a1.wav"));

        assert!(find_in(&folder, session.to_str().unwrap()).is_some());
        assert_eq!(find_in(&folder, other.to_str().unwrap()), None);
        assert_eq!(find_in(&folder, outside.to_str().unwrap()), None);
        assert_eq!(find_in(&folder, folder.join("../session-a1.wav").to_str().unwrap()), None);
        assert_eq!(find_in(&folder, "missing.wav"), None);

        clear_in(&folder).unwrap();
        assert!(!session.exists());
        assert!(other.exists() && outside.exists());
        clear_in(&dir.path().join("nothing here")).unwrap();
    }

    #[test]
    fn exported_audio_is_removed_and_the_users_files_are_not() {
        let dir = tempfile::tempdir().unwrap();
        for (name, stays) in [("subtitulos-davinci-exported-audio-12.wav", false), ("my video.wav", true)] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").unwrap();
            remove_export(&path);
            assert_eq!(path.exists(), stays, "{name}");
        }
    }
}
