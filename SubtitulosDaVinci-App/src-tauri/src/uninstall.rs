//! "Remove from this computer": takes out what the app put outside of itself.
//!
//! Nothing else can when the app came in a disk image or an AppImage. The user
//! deletes the app, and its script in Resolve, its login item and a gigabyte of
//! models would stay. The Windows installer and the Linux packages have their own
//! uninstaller (windows/hooks.nsi, linux/postrm.sh).

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager, Runtime};

use crate::{adobe_extension, cli, installation, resolve_launcher, resolve_scripts};

/// What the user may want to keep, inside the app's data folder. The rest of it is
/// remade when needed. The clips of the subtitles in Resolve's media pool point to
/// files in `Subtitles`.
const KEPT: [&str; 4] = ["Transcripts", "Subtitles", "subtitulos-davinci-store.json", "subtitulos-davinci-presets.json"];

/// Whether removing it is up to the app on this computer.
#[tauri::command]
pub fn can_remove_from_computer() -> bool {
    cfg!(target_os = "macos") || installation::app_image().is_some()
}

/// Removes everything but the app itself; with `documents`, the settings and the
/// transcripts too. Answers with what could not be removed, one line for each.
#[tauri::command]
pub async fn remove_from_computer<R: Runtime>(app: AppHandle<R>, documents: bool) -> Result<Vec<String>, String> {
    if !can_remove_from_computer() {
        return Err("Subtítulos DaVinci has its own uninstaller on this computer.".into());
    }
    let folders = Folders::of(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut left = Vec::new();
        let mut step = |what: &str, result: Result<(), String>| {
            if let Err(e) = result {
                tracing::warn!("remove from this computer: {what}: {e}");
                left.push(format!("{what}: {e}"));
            }
        };
        step("Open from Resolve", resolve_launcher::remove());
        step("DaVinci Resolve", resolve_scripts::remove());
        if let Some(extension) = adobe_extension::folder() {
            step("Adobe", remove(&extension));
        }
        step("subtitulos-davinci", cli::remove_own_command());
        for path in folders.to_remove(documents) {
            step(&path.display().to_string(), remove(&path));
        }
        left
    })
    .await
    .map_err(|e| e.to_string())
}

/// Ends the app after [`remove_from_computer`], at once: closing it the usual way
/// writes the settings again.
#[tauri::command]
pub fn finish_removal<R: Runtime>(app: AppHandle<R>, documents: bool) {
    if let Ok(folders) = Folders::of(&app) {
        for path in folders.to_remove(documents) {
            let _ = remove(&path);
        }
    }
    std::process::exit(0);
}

struct Folders {
    /// Settings and transcripts are in these; the same folder on a Mac.
    data: Vec<PathBuf>,
    /// Models, logs and what the web view keeps.
    other: Vec<PathBuf>,
}

impl Folders {
    fn of<R: Runtime>(app: &AppHandle<R>) -> Result<Self, String> {
        let path = app.path();
        let known = |folder: tauri::Result<PathBuf>| folder.map_err(|e| e.to_string());
        let mut data =
            vec![known(path.app_data_dir())?, known(path.app_local_data_dir())?, known(path.app_config_dir())?];
        data.sort();
        data.dedup();
        let mut other = vec![known(path.app_cache_dir())?, known(path.app_log_dir())?];
        #[cfg(target_os = "macos")]
        {
            let library = known(path.home_dir())?.join("Library");
            let id = &app.config().identifier;
            other.extend([
                library.join("WebKit").join(id),
                library.join("HTTPStorages").join(id),
                library.join("Preferences").join(format!("{id}.plist")),
                library.join("Saved Application State").join(format!("{id}.savedState")),
            ]);
        }
        Ok(Self { data, other })
    }

    fn to_remove(&self, documents: bool) -> Vec<PathBuf> {
        let mut paths = self.other.clone();
        for folder in &self.data {
            if documents {
                paths.push(folder.clone());
            } else if let Ok(entries) = std::fs::read_dir(folder) {
                paths.extend(entries.flatten().filter(|e| !KEPT.iter().any(|kept| e.file_name() == *kept)).map(|e| e.path()));
            }
        }
        // The logs of an AppImage are inside its data folder.
        paths.retain(|path| path.symlink_metadata().is_ok());
        paths
    }
}

/// Removes a file or a folder. One that isn't there is fine.
pub fn remove(path: &Path) -> Result<(), String> {
    let result = match path.symlink_metadata() {
        Ok(kind) if kind.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match result {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf) -> PathBuf {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        path
    }

    #[test]
    fn the_users_own_work_stays_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let transcript = write(data.join("Transcripts/one.json"));
        let settings = write(data.join("subtitulos-davinci-store.json"));
        let subtitles = write(data.join("Subtitles/interview.srt"));
        let audio = write(data.join("Audio/session-1.wav"));
        let model = write(dir.path().join("cache/models/ggml-base.bin"));
        let folders = Folders { data: vec![data.clone()], other: vec![dir.path().join("cache"), dir.path().join("logs")] };

        for path in folders.to_remove(false) {
            remove(&path).unwrap();
        }
        assert!(transcript.exists() && settings.exists() && subtitles.exists());
        assert!(!audio.exists() && !model.exists());

        for path in folders.to_remove(true) {
            remove(&path).unwrap();
        }
        assert!(!data.exists());
        assert!(folders.to_remove(true).is_empty());
    }

    #[test]
    fn a_link_is_removed_and_not_what_it_points_to() {
        let dir = tempfile::tempdir().unwrap();
        let target = write(dir.path().join("folder/keep.txt"));
        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(target.parent().unwrap(), &link).unwrap();
            remove(&link).unwrap();
            assert!(link.symlink_metadata().is_err());
        }
        assert!(target.exists());
        remove(&dir.path().join("nothing")).unwrap();
    }
}
