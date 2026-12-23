//! Getting ONNX Runtime ready.
//!
//! On Macs with an Intel processor and on Linux it is a separate file: for the first there
//! is no version to build in, and the one for the second needs a newer system than many
//! people have. `ort` can't cope with a file that is missing, broken or too old: it panics
//! or waits for itself forever, since even its errors are made with that library. Trying
//! the file here first turns all of that into an error like any other, and the app can go
//! on with Whisper.

use eyre::Result;
use ort::environment::EnvironmentBuilder;
use std::sync::{Mutex, PoisonError};

/// Loads ONNX Runtime if it isn't built in, and turns off the usage reports that some
/// builds of it send. This has to come before anything else that uses `ort`; after it
/// worked once, it does nothing.
///
/// Where it isn't built in, the file is the one that the environment variable
/// `ORT_DYLIB_PATH` names. Without it, the first of these that exists:
/// - on macOS, `libonnxruntime.dylib` in `Contents/Frameworks` of the app, then next to the
///   program;
/// - on Linux, `libonnxruntime.so` next to the program, then in `../lib/subtitulos-davinci` from there
///   (`/usr/lib/subtitulos-davinci` for the installed app), then the one of the system;
/// - on Windows, `onnxruntime.dll` next to the program.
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
        None => find(
            std::env::consts::OS,
            &std::env::current_exe()?.canonicalize()?,
        )?,
    };
    let _library = try_out(&path)?;
    ort::init_from(&path).map_err(|error| eyre::eyre!("{error}"))
}

/// The file for a program on a system, named as in [`std::env::consts::OS`].
///
/// Given only a name, macOS and Windows would also look in the folder the program is
/// started from, where anybody could have put a file with that name. Linux doesn't.
#[cfg(any(feature = "load-dynamic", test))]
fn find(system: &str, program: &std::path::Path) -> Result<std::path::PathBuf> {
    let folder = program.parent().unwrap_or(program);
    let places = match system {
        "macos" => vec![
            folder
                .with_file_name("Frameworks")
                .join("libonnxruntime.dylib"),
            folder.join("libonnxruntime.dylib"),
        ],
        "windows" => vec![folder.join("onnxruntime.dll")],
        _ => vec![
            folder.join("libonnxruntime.so"),
            folder
                .with_file_name("lib")
                .join("subtitulos-davinci")
                .join("libonnxruntime.so"),
        ],
    };
    if let Some(found) = places.iter().find(|path| path.is_file()) {
        return Ok(found.clone());
    }
    if system == "linux" {
        return Ok("libonnxruntime.so".into());
    }
    let places: Vec<_> = places
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    Err(eyre::eyre!(
        "ONNX Runtime is missing: there is no {}",
        places.join(" or ")
    ))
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
        let base = base()
            .as_ref()
            .ok_or_else(|| eyre!("{} doesn't work", path.display()))?;
        let version = CStr::from_ptr((base.GetVersionString)())
            .to_string_lossy()
            .into_owned();
        (library, version)
    };
    let minor = version
        .split('.')
        .nth(1)
        .and_then(|minor| minor.parse::<u32>().ok());
    if minor.is_none_or(|minor| minor < ORT_API_VERSION) {
        eyre::bail!(
            "{} has version {version}, but 1.{ORT_API_VERSION} or later is needed",
            path.display()
        );
    }
    Ok(library)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn folder(name: &str) -> std::path::PathBuf {
        let folder =
            std::env::temp_dir().join(format!("onnx-runtime-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    #[test]
    fn looks_where_the_installers_put_it() {
        let root = folder("places");
        for (system, program, places) in [
            (
                "macos",
                "AutoSubs.app/Contents/MacOS/autosubs",
                vec![
                    "AutoSubs.app/Contents/Frameworks/libonnxruntime.dylib",
                    "AutoSubs.app/Contents/MacOS/libonnxruntime.dylib",
                ],
            ),
            (
                "linux",
                "usr/bin/autosubs",
                vec![
                    "usr/bin/libonnxruntime.so",
                    "usr/lib/subtitulos-davinci/libonnxruntime.so",
                ],
            ),
            (
                "windows",
                "AutoSubs/autosubs.exe",
                vec!["AutoSubs/onnxruntime.dll"],
            ),
        ] {
            let program = root.join(program);
            match find(system, &program) {
                Ok(name) => assert_eq!((system, name), ("linux", "libonnxruntime.so".into())),
                Err(error) => {
                    let place = root.join(places[0]).display().to_string();
                    assert!(
                        system != "linux" && error.to_string().contains(&place),
                        "{error}"
                    );
                }
            }
            // From the last place to the first, so each file found is better than the ones before.
            for place in places.iter().rev() {
                let file = root.join(place);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, "").unwrap();
                assert_eq!(find(system, &program).unwrap(), file, "{system}");
            }
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(feature = "load-dynamic")]
    fn a_file_that_is_no_use_is_an_error() {
        let folder = folder("broken");
        let broken = folder.join("libonnxruntime.dylib");
        let error = try_out(&broken).unwrap_err().to_string();
        assert!(
            error.contains("can't be loaded") && error.contains("libonnxruntime.dylib"),
            "{error}"
        );
        fs::write(&broken, "not a library").unwrap();
        assert!(try_out(&broken)
            .unwrap_err()
            .to_string()
            .contains("can't be loaded"));
        fs::remove_dir_all(&folder).unwrap();
        let another_library = match std::env::consts::OS {
            "macos" => "/usr/lib/libz.dylib",
            "windows" => "kernel32.dll",
            _ => "libc.so.6",
        };
        let error = try_out(std::path::Path::new(another_library))
            .unwrap_err()
            .to_string();
        assert!(error.contains("isn't ONNX Runtime"), "{error}");
    }
}
