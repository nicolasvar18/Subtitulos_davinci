//! Where this copy of Subtítulos DaVinci is, for everything that has to find it later: the
//! login item, the Open from Resolve watcher and the script inside Resolve.
//!
//! `current_exe()` isn't enough. An AppImage runs from a folder that is mounted at
//! every start under another name, and macOS runs an app opened from its disk image
//! or straight from Downloads out of a place that disappears.

use std::path::{Path, PathBuf};

/// The file that starts Subtítulos DaVinci again.
pub fn program() -> std::io::Result<PathBuf> {
    match app_image() {
        Some(file) => Ok(file),
        None => std::env::current_exe(),
    }
}

/// The AppImage this program came in, if it did.
pub fn app_image() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    app_image_of(
        &std::env::current_exe().ok()?,
        &PathBuf::from(std::env::var_os("APPDIR")?),
        PathBuf::from(std::env::var_os("APPIMAGE")?),
    )
}

/// The variables also reach the programs that an AppImage starts: a copy installed
/// as a package and opened from another app's AppImage has that app's values.
fn app_image_of(exe: &Path, mounted_at: &Path, file: PathBuf) -> Option<PathBuf> {
    let inside = exe.canonicalize().ok()?.starts_with(mounted_at.canonicalize().ok()?);
    (inside && file.is_file()).then_some(file)
}

/// Whether this copy will still be here after the next restart. Nothing may be
/// left pointing to it otherwise.
pub fn is_permanent() -> bool {
    #[cfg(target_os = "macos")]
    if let Ok(exe) = std::env::current_exe() {
        return !is_temporary(&exe);
    }
    true
}

/// A disk image is a read-only volume, and so is the one that macOS makes for an
/// app that was downloaded and not moved yet ("app translocation").
#[cfg(target_os = "macos")]
fn is_temporary(exe: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;

    if exe.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return true;
    }
    let Ok(path) = std::ffi::CString::new(exe.as_os_str().as_bytes()) else {
        return false;
    };
    let mut volume = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the path ends in NUL, and the answer is only read after a success.
    unsafe {
        libc::statfs(path.as_ptr(), volume.as_mut_ptr()) == 0
            && volume.assume_init().f_flags & libc::MNT_RDONLY as u32 != 0
    }
}

/// Makes `target` the same as `source`, both of them folders. Answers whether it
/// had to change anything.
pub fn mirror(source: &Path, target: &Path) -> Result<bool, String> {
    let fail = |what: &str, path: &Path, e: std::io::Error| format!("{what} {}: {e}", path.display());
    if is_same(source, target).map_err(|e| fail("read", source, e))? {
        return Ok(false);
    }
    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(format!("{} can't be replaced", target.display()));
    };
    std::fs::create_dir_all(parent).map_err(|e| fail("create", parent, e))?;
    // Copied next to its place first: nobody sees half of it.
    let copy = tempfile::Builder::new().prefix(".sdv-").tempdir_in(parent).map_err(|e| fail("create", parent, e))?;
    let fresh = copy.path().join(name);
    copy_folder(source, &fresh).map_err(|e| fail("copy", source, e))?;
    if target.exists() {
        std::fs::remove_dir_all(target).map_err(|e| fail("replace", target, e))?;
    }
    std::fs::rename(&fresh, target).map_err(|e| fail("write", target, e))?;
    Ok(true)
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Whether both folders hold the same files. Folders without files don't count.
fn is_same(a: &Path, b: &Path) -> std::io::Result<bool> {
    let ours = files(a, a)?;
    if !b.is_dir() || files(b, b)? != ours {
        return Ok(false);
    }
    for file in ours {
        if std::fs::read(a.join(&file))? != std::fs::read(b.join(&file))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn files(root: &Path, folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files(root, &path)?);
        } else if let Ok(name) = path.strip_prefix(root) {
            found.push(name.to_path_buf());
        }
    }
    found.sort();
    Ok(found)
}

/// What the interface has to tell the user about where the app is.
#[tauri::command]
pub fn installation_notice() -> Option<&'static str> {
    // `npm run tauri dev` runs from wherever the code is.
    (!cfg!(debug_assertions) && !is_permanent()).then_some("move_to_applications")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_image_is_only_ours_when_we_run_from_inside() {
        let dir = tempfile::tempdir().unwrap();
        let mounted = dir.path().join("mounted");
        std::fs::create_dir_all(mounted.join("bin")).unwrap();
        let file = dir.path().join("SubtitulosDaVinci.AppImage");
        for path in [&file, &mounted.join("bin/subtitulos-davinci"), &dir.path().join("installed")] {
            std::fs::write(path, b"x").unwrap();
        }
        let of = |exe: PathBuf, file: &Path| app_image_of(&exe, &mounted, file.to_path_buf());

        assert_eq!(of(mounted.join("bin/subtitulos-davinci"), &file), Some(file.clone()));
        assert_eq!(of(dir.path().join("installed"), &file), None);
        assert_eq!(of(mounted.join("bin/subtitulos-davinci"), &dir.path().join("moved.AppImage")), None);
    }

    #[test]
    fn a_mirror_changes_only_what_is_different() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("app/extension");
        std::fs::create_dir_all(source.join("CSXS")).unwrap();
        std::fs::create_dir_all(source.join("empty")).unwrap();
        std::fs::write(source.join(".debug"), "ports").unwrap();
        std::fs::write(source.join("CSXS/manifest.xml"), "one").unwrap();
        let target = dir.path().join("Adobe/CEP/extensions/extension");
        let manifest = || std::fs::read_to_string(target.join("CSXS/manifest.xml")).unwrap();

        assert_eq!(mirror(&source, &target), Ok(true));
        assert_eq!(manifest(), "one");
        assert_eq!(mirror(&source, &target), Ok(false));

        std::fs::write(source.join("CSXS/manifest.xml"), "two").unwrap();
        std::fs::write(target.join("old.js"), "x").unwrap();
        assert_eq!(mirror(&source, &target), Ok(true));
        assert_eq!(manifest(), "two");
        assert!(!target.join("old.js").exists());
        // Nothing of the copy stays behind.
        assert_eq!(std::fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);

        let error = mirror(&dir.path().join("nothing"), &target).unwrap_err();
        assert!(error.starts_with("read "), "{error}");
        assert_eq!(manifest(), "two");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_read_only_volume_is_not_a_place_to_stay() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_temporary(dir.path()));
        // The system's own volume can't be written to.
        assert!(is_temporary(Path::new("/System/Library")));
        assert!(is_temporary(Path::new("/private/var/folders/x/AppTranslocation/1/d/SubtitulosDaVinci.app")));
    }
}
