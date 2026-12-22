//! Getting ONNX Runtime ready.
//!
//! Macs with an Intel processor get it as a file inside the app, because there is no
//! version to build in for them. `ort` can't cope with a file that is missing, broken or
//! too old: it panics or waits for itself forever, since even its errors are made with
//! that library. Trying the file here first turns all of that into an error like any
//! other, and the app can go on with Whisper.

use eyre::Result;
use ort::environment::EnvironmentBuilder;
use std::sync::{Mutex, PoisonError};

/// Loads ONNX Runtime if it isn't built in, and turns off the usage reports that some
/// builds of it send. This has to come before anything else that uses `ort`; after it
/// worked once, it does nothing.
///
/// Where it isn't built in, the file is the one that the environment variable
/// `ORT_DYLIB_PATH` names. Without it, the first of these that exists:
/// 1. on macOS, `libonnxruntime.dylib` in `Contents/Frameworks` of the app;
/// 2. `libonnxruntime.dylib`, `onnxruntime.dll` or `libonnxruntime.so` next to the program;
/// 3. on Linux, `libonnxruntime.so` where the system keeps its libraries.
pub fn prepare() -> Result<()> {
    static IS_READY: Mutex<bool> = Mutex::new(false);
    let mut is_ready = IS_READY.lock().unwrap_or_else(PoisonError::into_inner);
    if !*is_ready {
        environment()?.with_telemetry(false).commit();
        *is_ready = true;
    }
    Ok(())
}

#[cfg(not(feature = "load-dynamic"))]
fn environment() -> Result<EnvironmentBuilder> {
    Ok(ort::init())
}

#[cfg(feature = "load-dynamic")]
fn environment() -> Result<EnvironmentBuilder> {
    let path = match std::env::var_os("ORT_DYLIB_PATH").filter(|path| !path.is_empty()) {
        Some(path) => path.into(),
        // The terminal command is a link to the program inside the app.
        None => find(&std::env::current_exe()?.canonicalize()?)?,
    };
    let _library = try_out(&path)?;
    ort::init_from(&path).map_err(|error| eyre::eyre!("{error}"))
}

/// The file for a program.
///
/// Given only a name, macOS and Windows would also look in the folder the program is
/// started from, where anybody could have put a file with that name.
#[cfg(any(feature = "load-dynamic", test))]
fn find(program: &std::path::Path) -> Result<std::path::PathBuf> {
    let folder = program.parent().unwrap_or(program);
    let places = if cfg!(target_os = "macos") {
        let name = "libonnxruntime.dylib";
        vec![folder.with_file_name("Frameworks").join(name), folder.join(name)]
    } else if cfg!(target_os = "windows") {
        vec![folder.join("onnxruntime.dll")]
    } else {
        vec![folder.join("libonnxruntime.so")]
    };
    if let Some(found) = places.iter().find(|path| path.is_file()) {
        return Ok(found.clone());
    }
    if cfg!(target_os = "linux") {
        return Ok("libonnxruntime.so".into());
    }
    let places: Vec<_> = places.iter().map(|path| path.display().to_string()).collect();
    Err(eyre::eyre!("ONNX Runtime is missing: there is no {}", places.join(" or ")))
}

/// Loads the file, as long as `ort` can use it.
#[cfg(feature = "load-dynamic")]
fn try_out(path: &std::path::Path) -> Result<libloading::Library> {
    use eyre::{eyre, WrapErr};
    use ort::sys::{OrtApiBase, ORT_API_VERSION};
    use std::ffi::CStr;

    // SAFETY: loading ONNX Runtime has no conditions, and this is how its header declares
    // the function that every version has.
    let (library, version) = unsafe {
        let library = libloading::Library::new(path)
            .wrap_err_with(|| format!("ONNX Runtime can't be loaded from {}", path.display()))?;
        let base = library
            .get::<unsafe extern "C" fn() -> *const OrtApiBase>(b"OrtGetApiBase")
            .wrap_err_with(|| format!("{} isn't ONNX Runtime", path.display()))?;
        let base = base().as_ref().ok_or_else(|| eyre!("{} doesn't work", path.display()))?;
        let version = CStr::from_ptr((base.GetVersionString)()).to_string_lossy().into_owned();
        (library, version)
    };
    let minor = version.split('.').nth(1).and_then(|minor| minor.parse::<u32>().ok());
    if minor.is_none_or(|minor| minor < ORT_API_VERSION) {
        eyre::bail!("{} has version {version}, but 1.{ORT_API_VERSION} or later is needed", path.display());
    }
    Ok(library)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("onnx-runtime-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn looks_inside_the_app_first() {
        let contents = folder("app").join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::create_dir_all(contents.join("Frameworks")).unwrap();
        let program = contents.join("MacOS/autosubs");
        let error = find(&program).unwrap_err().to_string();
        assert!(error.contains("Contents/Frameworks/libonnxruntime.dylib or "), "{error}");
        for place in ["MacOS/libonnxruntime.dylib", "Frameworks/libonnxruntime.dylib"] {
            fs::write(contents.join(place), "").unwrap();
            assert_eq!(find(&program).unwrap(), contents.join(place));
        }
        fs::remove_dir_all(contents.parent().unwrap()).unwrap();
    }

    #[test]
    #[cfg(feature = "load-dynamic")]
    fn a_file_that_is_no_use_is_an_error() {
        let folder = folder("broken");
        let broken = folder.join("libonnxruntime.dylib");
        let error = try_out(&broken).unwrap_err().to_string();
        assert!(error.contains("can't be loaded") && error.contains("libonnxruntime.dylib"), "{error}");
        fs::write(&broken, "not a library").unwrap();
        assert!(try_out(&broken).unwrap_err().to_string().contains("can't be loaded"));
        fs::remove_dir_all(&folder).unwrap();
        // A library, but another one.
        if cfg!(target_os = "macos") {
            let other = try_out(std::path::Path::new("/usr/lib/libz.dylib")).unwrap_err().to_string();
            assert!(other.contains("isn't ONNX Runtime"), "{other}");
        }
    }
}
