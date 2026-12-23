//! Commands for the models on this computer: list, delete, import from a folder,
//! and what a run would still have to download. None of them uses the network.
//!
//! Errors are `code: sentence`, with the codes of [`ModelError::code`], so the
//! interface can translate them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::Deserialize;
use tauri::{AppHandle, Manager, Runtime};
use transcription_engine::model_manager::{DeleteReport, ImportReport, MissingModel, ModelError};
use transcription_engine::{DiarizeBackend, EngineConfig, ModelManager, TranscribeOptions};

/// The folder the models are kept in, created if needed.
pub fn models_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let known = |folder: tauri::Result<PathBuf>| folder.map_err(|e| format!("No folder for the models: {e}"));
    let folder = known(app.path().app_local_data_dir())?.join("models");
    let before = known(app.path().app_cache_dir())?.join("models");
    settle(folder, before).map_err(|e| format!("The folder for the models could not be created: {e}"))
}

/// The models of Subtítulos DaVinci 3 are in the folder for caches, which cleaning programs empty,
/// and a computer without internet can't get them again. They are moved to `folder`, or
/// used where they are if that can't be done, as between two disks.
fn settle(folder: PathBuf, before: PathBuf) -> std::io::Result<PathBuf> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if !folder.exists() && before.is_dir() {
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Err(e) = std::fs::rename(&before, &folder) {
            // Unless another copy of the app has just moved them.
            if !folder.exists() {
                tracing::warn!("the models stay in {}: {e}", before.display());
                return Ok(before);
            }
        }
    }
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// Runs work that reads and hashes model files, which can take seconds, away
/// from the main thread.
async fn on_disk<T, E>(work: impl FnOnce() -> Result<T, E> + Send + 'static) -> Result<T, String>
where
    T: Send + 'static,
    E: IntoMessage + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
        .map_err(IntoMessage::into_message)
}

trait IntoMessage {
    fn into_message(self) -> String;
}

impl IntoMessage for ModelError {
    fn into_message(self) -> String {
        self.ipc_message()
    }
}

impl IntoMessage for eyre::Report {
    fn into_message(self) -> String {
        match self.downcast_ref::<ModelError>() {
            Some(error) => error.ipc_message(),
            None => format!("{self:#}"),
        }
    }
}

/// Ids of the models that are ready to use.
#[tauri::command]
pub async fn get_downloaded_models<R: Runtime>(app: AppHandle<R>) -> Result<Vec<String>, String> {
    let manager = ModelManager::new(models_dir(&app)?);
    on_disk(move || manager.list_cached_models()).await
}

/// Deletes a model. For the automatic model this keeps the parts the user also
/// has on their own; the report says which.
#[tauri::command]
pub async fn delete_model<R: Runtime>(model: String, app: AppHandle<R>) -> Result<DeleteReport, String> {
    let manager = ModelManager::new(models_dir(&app)?);
    on_disk(move || manager.delete_model(&model)).await
}

/// The settings of a run that decide which models it needs. The names match the
/// options of `transcribe_audio` and `ensure_models`; other fields are ignored.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ModelNeeds {
    pub model: String,
    pub enable_vad: Option<bool>,
    pub enable_diarize: Option<bool>,
    pub enable_forced_alignment: Option<bool>,
    pub max_speakers: Option<usize>,
    pub diarize_backend: Option<String>,
    /// An imported Whisper model file, used in place of a download.
    pub asr_model_path: Option<String>,
}

/// What a run with these settings would download, with sizes, sources and
/// licences, so the interface can ask first. Empty when the run can start.
#[tauri::command]
pub async fn missing_models<R: Runtime>(
    app: AppHandle<R>,
    options: ModelNeeds,
) -> Result<Vec<MissingModel>, String> {
    let cache_dir = models_dir(&app)?;
    on_disk(move || missing_in(cache_dir, options)).await
}

fn missing_in(cache_dir: PathBuf, needs: ModelNeeds) -> Result<Vec<MissingModel>, ModelError> {
    let manager = ModelManager::new(cache_dir.clone());
    let config = EngineConfig { cache_dir, asr_model_path: needs.asr_model_path, ..Default::default() };
    let options = TranscribeOptions {
        model: needs.model,
        enable_vad: needs.enable_vad,
        enable_diarize: needs.enable_diarize,
        enable_forced_alignment: needs.enable_forced_alignment,
        // The interface sends 0 for "find out".
        max_speakers: needs.max_speakers.filter(|&n| n > 0),
        diarize_backend: needs.diarize_backend.as_deref().and_then(DiarizeBackend::from_name),
        ..Default::default()
    };
    manager.missing_models(&options, &config)
}

/// One import at a time: they share the progress display and the cancel button.
static IMPORT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static IMPORT_CANCELLED: AtomicBool = AtomicBool::new(false);

/// Copies every supported model found in a folder into the app's model folder,
/// after checking its content. For computers without an internet connection.
/// `progress` receives percentages.
#[tauri::command]
pub async fn import_models_folder<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    progress: tauri::ipc::Channel<i32>,
) -> Result<ImportReport, String> {
    let _import = IMPORT.try_lock().map_err(|_| "busy: Models are already being imported.".to_string())?;
    IMPORT_CANCELLED.store(false, Ordering::SeqCst);
    let manager = ModelManager::new(models_dir(&app)?);
    on_disk(move || {
        let report = move |percent: i32| {
            let _ = progress.send(percent);
        };
        let cancelled = || IMPORT_CANCELLED.load(Ordering::SeqCst);
        manager.import_folder(Path::new(&path), Some(&report), Some(&cancelled))
    })
    .await
}

/// Stops a running import. Models copied before this stay.
#[tauri::command]
pub fn cancel_models_import() {
    IMPORT_CANCELLED.store(true, Ordering::SeqCst);
}

/// What the header of an imported Whisper model file says about it.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WhisperModelInfo {
    /// Whether the model transcribes more than English.
    pub multilingual: bool,
    /// The whisper.cpp model it was built from, or `None` when the shape is
    /// unknown (word timing is then turned off for it).
    pub base_model: Option<String>,
}

/// Checks that `path` is a complete whisper.cpp GGML model and reads its
/// header. Errors are stable codes (`model_file_not_found`,
/// `model_file_not_ggml`, `model_file_incomplete`, `model_file_unreadable`)
/// that the frontend translates.
#[tauri::command]
pub async fn inspect_whisper_model(path: String) -> Result<WhisperModelInfo, String> {
    // Walking a large model's tensor table touches the disk; keep it off the
    // main thread.
    let header = tauri::async_runtime::spawn_blocking(move || {
        transcription_engine::ggml_header::WhisperHeader::inspect(std::path::Path::new(&path))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    Ok(WhisperModelInfo {
        multilingual: header.is_multilingual(),
        base_model: header.base_model().map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn needs(options: serde_json::Value) -> ModelNeeds {
        serde_json::from_value(options).unwrap()
    }

    fn missing_ids(options: serde_json::Value) -> Vec<String> {
        let cache = tempfile::tempdir().unwrap();
        let missing = missing_in(cache.path().to_path_buf(), needs(options)).unwrap();
        missing.into_iter().map(|m| m.id).collect()
    }

    #[test]
    fn models_of_the_version_before_are_moved_once() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, before) = (dir.path().join("data/models"), dir.path().join("cache/models"));
        std::fs::create_dir_all(&before).unwrap();
        std::fs::write(before.join("ggml-base.bin"), b"old").unwrap();

        assert_eq!(settle(folder.clone(), before.clone()).unwrap(), folder);
        assert_eq!(std::fs::read(folder.join("ggml-base.bin")).unwrap(), b"old");
        assert!(!before.exists());

        // The version before was opened again and left its own.
        std::fs::create_dir_all(&before).unwrap();
        std::fs::write(before.join("ggml-base.bin"), b"again").unwrap();
        assert_eq!(settle(folder.clone(), before.clone()).unwrap(), folder);
        assert_eq!(std::fs::read(folder.join("ggml-base.bin")).unwrap(), b"old");
        assert!(before.join("ggml-base.bin").exists());
    }

    #[test]
    fn without_older_models_the_folder_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("data/models");
        assert_eq!(settle(folder.clone(), dir.path().join("cache/models")).unwrap(), folder);
        assert!(folder.is_dir());
        // On Windows both are the same.
        assert_eq!(settle(folder.clone(), folder.clone()).unwrap(), folder);
    }

    #[cfg(unix)]
    #[test]
    fn models_that_cannot_be_moved_stay_in_use() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (data, before) = (dir.path().join("data"), dir.path().join("cache/models"));
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&before).unwrap();
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert_eq!(settle(data.join("models"), before.clone()).unwrap(), before);
        std::fs::set_permissions(&data, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn lists_what_a_first_run_downloads() {
        assert_eq!(missing_ids(json!({ "model": "auto" })), ["parakeet", "base", "silero-vad"]);
        assert_eq!(missing_ids(json!({ "model": "base", "enableVad": false })), ["base"]);
    }

    #[test]
    fn reads_the_options_of_a_transcription() {
        // The interface passes its whole set of options, with 0 for "find out".
        let options = json!({
            "audioPath": "/tmp/a.wav", "model": "tiny", "lang": "es", "enableVad": true,
            "enableDiarize": true, "maxSpeakers": 0, "diarizeBackend": "pyannote",
            "enableForcedAlignment": true, "asrModelPath": "/models/mine.bin"
        });
        // The model file is the user's own, so only the helpers are missing.
        assert_eq!(missing_ids(options), ["silero-vad", "speaker-diarize", "mms-forced-aligner"]);
    }

    #[test]
    fn describes_a_download_for_the_interface() {
        let cache = tempfile::tempdir().unwrap();
        let missing = missing_in(cache.path().to_path_buf(), needs(json!({ "model": "auto" }))).unwrap();
        let parakeet = serde_json::to_value(&missing[0]).unwrap();
        assert_eq!(parakeet["id"], "parakeet");
        assert_eq!(parakeet["license"], "CC-BY-4.0");
        assert_eq!(parakeet["commercialUse"], true);
        assert!(parakeet["sizeBytes"].as_u64().unwrap() > 600_000_000);
        assert!(parakeet["source"].as_str().unwrap().starts_with("https://huggingface.co/"));
    }

    #[test]
    fn names_an_unknown_model() {
        let cache = tempfile::tempdir().unwrap();
        let error = missing_in(cache.path().to_path_buf(), needs(json!({ "model": "gpt" }))).unwrap_err();
        assert!(error.into_message().starts_with("unknown_model: "));
    }

    #[tokio::test]
    async fn keeps_the_code_of_an_error_from_the_engine() {
        let wrapped = eyre::Report::from(ModelError::Cancelled).wrap_err("while downloading");
        let message = on_disk(move || Err::<(), _>(wrapped)).await.unwrap_err();
        assert!(message.starts_with("cancelled: "), "{message}");
    }
}
