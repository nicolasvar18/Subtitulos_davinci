//! Puts the extension for Premiere Pro and After Effects where those apps look for
//! it. The Windows installer does it too (windows/hooks.nsi). On a Mac the app is
//! dragged out of a disk image, so nothing else can.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use crate::installation;

const ID: &str = "com.subtitulosdavinci.adobe";
/// The versions of Adobe's extension runtime. Each one has its own switch for
/// extensions that Adobe hasn't signed; 13 and 14 are for Premiere Pro 2026.
#[cfg(any(target_os = "macos", target_os = "windows"))]
const RUNTIMES: std::ops::RangeInclusive<u8> = 6..=14;

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Extension {
    /// It was in place already.
    Ready,
    /// It was added or updated. An editor that is open has to be restarted.
    Installed,
    /// Adobe has no editors for this system.
    Unavailable,
}

/// Where the extension goes, for this user.
pub fn folder() -> Option<PathBuf> {
    if cfg!(any(target_os = "macos", target_os = "windows")) {
        Some(dirs::data_dir()?.join("Adobe/CEP/extensions").join(ID))
    } else {
        None
    }
}

/// Called when the user picks one of these editors in the app.
#[tauri::command]
pub async fn ensure_adobe_extension<R: Runtime>(app: AppHandle<R>) -> Result<Extension, String> {
    let Some(target) = folder() else {
        return Ok(Extension::Unavailable);
    };
    let resources = app.path().resource_dir().map_err(|e| format!("resource_dir: {e}"))?;
    let source = resources.join("resources").join(ID);
    tauri::async_runtime::spawn_blocking(move || {
        allow_unsigned()?;
        install(&source, &target)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn install(source: &Path, target: &Path) -> Result<Extension, String> {
    // `npm run symlink` leaves a link to the code of whoever works on it.
    if target.is_symlink() || !installation::mirror(source, target)? {
        return Ok(Extension::Ready);
    }
    tracing::info!("installed the Adobe extension in {}", target.display());
    Ok(Extension::Installed)
}

/// Adobe's own setting for extensions without its signature.
#[cfg(target_os = "macos")]
fn allow_unsigned() -> Result<(), String> {
    for version in RUNTIMES {
        let domain = format!("com.adobe.CSXS.{version}");
        let status = std::process::Command::new("/usr/bin/defaults")
            .args(["write", &domain, "PlayerDebugMode", "1"])
            .status()
            .map_err(|e| format!("defaults: {e}"))?;
        if !status.success() {
            return Err(format!("defaults could not change {domain}"));
        }
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn allow_unsigned() -> Result<(), String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    for version in RUNTIMES {
        let name = format!(r"Software\Adobe\CSXS.{version}");
        RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(&name)
            .and_then(|(key, _)| key.set_value("PlayerDebugMode", &"1"))
            .map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn allow_unsigned() -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_once() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("app").join(ID);
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join(".debug"), "ports").unwrap();
        let target = dir.path().join("Adobe/CEP/extensions").join(ID);

        assert_eq!(install(&source, &target), Ok(Extension::Installed));
        assert_eq!(install(&source, &target), Ok(Extension::Ready));
        assert!(target.join(".debug").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_code_stays() {
        let dir = tempfile::tempdir().unwrap();
        let [source, code] = ["app", "code"].map(|name| dir.path().join(name));
        std::fs::create_dir_all(&source).unwrap();
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(source.join(".debug"), "ports").unwrap();
        let target = dir.path().join(ID);
        std::os::unix::fs::symlink(&code, &target).unwrap();

        assert_eq!(install(&source, &target), Ok(Extension::Ready));
        assert!(target.is_symlink());
        assert_eq!(std::fs::read_dir(&code).unwrap().count(), 0);
    }
}
