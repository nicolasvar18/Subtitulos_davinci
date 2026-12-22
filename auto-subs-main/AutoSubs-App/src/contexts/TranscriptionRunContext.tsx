import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { toast } from "@ui-sdk/react/toast";
import { useModels } from "@/contexts/ModelsContext";
import { useProgress } from "@/contexts/ProgressContext";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useShallow } from "zustand/react/shallow";
import { useSettingsStore } from "@/stores/settings-store";
import { useResolve } from "@/contexts/ResolveContext";
import { useAdobe } from "@/contexts/AdobeContext";
import { useIntegration } from "@/contexts/IntegrationContext";
import { useErrorDialog } from "@/contexts/ErrorDialogContext";
import { useModelDownloads } from "@/contexts/ModelDownloadContext";
import { ResolveApiError } from "@/api/resolve-api";
import { deleteSessionAudio } from "@/api/local-api";
import type { EnsureModelsRequest, EnsureModelsResponse, Model, Settings, TimelineInfo } from "@/types";
import type { Integration } from "@/contexts/IntegrationContext";
import type { ProcessingStep } from "@/lib/transcription";
import { getActiveCensorWords } from "@/censor/merge";
import { isCancellation } from "@/lib/error-codes";
import { explainError } from "@/lib/explain-error";
import { isAutoModel } from "@/lib/models";
import { toEnsureModelsRequest, toRunInfo, toTranscriptionOptions, usesForcedAlignment } from "@/lib/run-options";
import { useWorkspaceStore } from "@/stores/workspace-store";
import { useBatchStore, type BatchItem } from "@/stores/batch-store";
import { inspectWhisperModel } from "@/components/dialogs/import-model-dialog";
import { tryClaimRun } from "@/lib/run-lock";

/** The parts of a finished transcription this file reads. */
interface TranscriptionResult {
  segments?: unknown[];
  reviewSpans?: unknown[];
  /** 16 kHz copy of what was transcribed, kept for this session. */
  audioPath?: string;
  /** Why the text was left in its own language. */
  translationError?: string | null;
}

/** Nobody speaks in the audio: there is neither text nor speech to look at. */
const isSilent = (result: TranscriptionResult) => !result.segments?.length && !result.reviewSpans?.length;

/** The settings and model a run uses, read once when it starts. */
interface RunSetup {
  settings: Settings;
  model: Model;
}

/**
 * One transcription run, shared by both workspace panes: the right pane picks
 * the source and starts, follows and cancels the run; the left pane holds the
 * settings it uses and locks them while it runs.
 */
interface TranscriptionRunContextValue {
  /** File or timeline. Always "file" when no editor is integrated. */
  audioInputMode: "file" | "timeline";
  setAudioInputMode: (mode: "file" | "timeline") => void;
  selectedIntegration: Integration;
  timelineInfo: TimelineInfo;
  refreshAudioTracks: () => Promise<void>;
  /** The first chosen file: the one a single run transcribes. */
  fileInput: string | null;
  /** Replace the chosen files with this one (or none). */
  setFileInput: (file: string | null) => void;
  /** Every chosen file. Two or more run as a batch. */
  fileInputs: string[];
  addFiles: (paths: string[]) => void;
  removeFile: (path: string) => void;
  /** Run one file of the last batch again (after a failure or cancel). */
  retryBatchItem: (itemId: string) => Promise<void>;
  processingSteps: ProcessingStep[];
  isProcessing: boolean;
  /**
   * A run holds the start lock: it is checking the model file before
   * processing shows, or a cancelled run is still winding down.
   */
  isStarting: boolean;
  start: () => Promise<void>;
  cancel: () => Promise<void>;
  /** Clear the finished run and go back to choosing a source. */
  startNew: () => Promise<void>;
}

const TranscriptionRunContext = React.createContext<TranscriptionRunContextValue | null>(null);

export function useTranscriptionRun() {
  const value = React.useContext(TranscriptionRunContext);
  if (!value) {
    throw new Error("useTranscriptionRun must be used within TranscriptionRunProvider");
  }
  return value;
}

interface TranscriptionRunProviderProps {
  onTranscriptCreated?: () => void | Promise<void>;
  children: React.ReactNode;
}

export function TranscriptionRunProvider({
  onTranscriptCreated,
  children,
}: TranscriptionRunProviderProps) {
  const { processTranscriptionResults, saveTranscriptionResult } = useSubtitleDocument();
  const showRunning = useWorkspaceStore((s) => s.showRunning);
  const showDocument = useWorkspaceStore((s) => s.showDocument);
  const showSource = useWorkspaceStore((s) => s.showSource);
  const showQueue = useWorkspaceStore((s) => s.showQueue);
  const updateBatchItem = useBatchStore((s) => s.update);
  const cancelRemainingBatch = useBatchStore((s) => s.cancelRemaining);
  const { selectedInputTracksByApp, audioInputMode } = useSettingsStore(
    useShallow((s) => ({
      selectedInputTracksByApp: s.selectedInputTracksByApp,
      audioInputMode: s.audioInputMode,
    })),
  );
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const { modelsState, checkDownloadedModels } = useModels();
  const {
    timelineInfo: resolveTimeline,
    refresh: refreshResolve,
    cancelExport: resolveCancelExport,
    isExporting: resolveIsExporting,
    exportProgress: resolveExportProgress,
    setIsExporting: resolveSetIsExporting,
    setExportProgress: resolveSetExportProgress,
    cancelRequestedRef: resolveCancelRequestedRef,
    getSourceAudio: resolveGetSourceAudio,
  } = useResolve();

  const {
    timelineInfo: premiereTimeline,
    refresh: refreshPremiere,
    isExporting: premiereIsExporting,
    exportProgress: premiereExportProgress,
    getSourceAudio: premiereGetSourceAudio,
  } = useAdobe();

  const { selectedIntegration } = useIntegration();

  // The Timeline tab is always offered; with no editor chosen it shows the
  // editor picker and nothing can be started from it.
  const effectiveMode: "file" | "timeline" = audioInputMode;

  const isPremiereActive =
    selectedIntegration === "premiere" || selectedIntegration === "aftereffects";
  const timelineInfo = isPremiereActive ? premiereTimeline : resolveTimeline;
  const refreshAudioTracks = isPremiereActive ? refreshPremiere : refreshResolve;
  const getSourceAudio = isPremiereActive
    ? premiereGetSourceAudio
    : resolveGetSourceAudio;
  const cancelRequestedRef = resolveCancelRequestedRef;
  const isExporting = isPremiereActive
    ? premiereIsExporting
    : resolveIsExporting;
  const exportProgress = isPremiereActive
    ? premiereExportProgress
    : resolveExportProgress;

  // Senior Pattern: derive active tracks from the app-aware map instead of a global list
  const activeSelectedTracks =
    selectedInputTracksByApp[selectedIntegration] || [];
  const cancelExport = resolveCancelExport; // Fallback for cancel
  const setIsExporting = resolveSetIsExporting; // Fallback
  const setExportProgress = resolveSetExportProgress; // Fallback
  const {
    processingSteps,
    clearProgressSteps,
    completeAllProgressSteps,
    cancelAllProgressSteps,
    updateProgressStep,
    setupEventListeners,
  } = useProgress();
  const { showError } = useErrorDialog();
  const { requestModels } = useModelDownloads();
  const { t } = useTranslation();

  const [isProcessing, setIsProcessing] = React.useState(false);
  const [, setTranscriptionProgress] = React.useState(0);
  const [, setLabeledProgress] = React.useState<{
    progress: number;
    type?: string;
    label?: string;
  } | null>(null);
  const [fileInputs, setFileInputs] = React.useState<string[]>([]);
  const fileInput = fileInputs[0] ?? null;
  const setFileInput = React.useCallback(
    (file: string | null) => setFileInputs(file ? [file] : []),
    [],
  );
  const addFiles = React.useCallback(
    (paths: string[]) =>
      setFileInputs((current) => [...current, ...paths.filter((path) => !current.includes(path))]),
    [],
  );
  const removeFile = React.useCallback(
    (path: string) => setFileInputs((current) => current.filter((p) => p !== path)),
    [],
  );
  // Set by Cancel; the batch loop stops before its next file.
  const batchCancelRef = React.useRef(false);

  React.useEffect(() => {
    if (effectiveMode === "timeline" && isExporting) {
      updateProgressStep({
        progress: exportProgress,
        type: "Prepare",
        label: "progressSteps.prepare.export",
      });
    }
  }, [
    isExporting,
    exportProgress,
    effectiveMode,
    updateProgressStep,
  ]);

  const handleStartNewTranscription = React.useCallback(async () => {
    clearProgressSteps();
    setIsProcessing(false);
    setTranscriptionProgress(0);
    setIsExporting(false);
    setExportProgress(0);
    setLabeledProgress(null);
    cancelRequestedRef.current = false;
    setFileInputs([]);
    showSource();
    if (effectiveMode === "timeline") {
      await refreshAudioTracks();
    }
  }, [
    showSource,
    cancelRequestedRef,
    clearProgressSteps,
    refreshAudioTracks,
    effectiveMode,
    setExportProgress,
    setIsExporting,
  ]);

  /** The steps this run will go through, for the progress list. */
  const followProgress = ({ settings, model }: RunSetup, mode: "file" | "timeline") =>
    setupEventListeners({
      enableForcedAlignment: usesForcedAlignment(settings, model),
      enableDiarize: settings.enableDiarize,
      detectsLanguage: isAutoModel(model) && settings.language === "auto",
      audioInputMode: mode,
    });

  // One run at a time, from the click until the run has fully settled. That
  // covers the imported-model file check before isProcessing is set, and a
  // cancelled export that is still waiting for the editor after isProcessing
  // is cleared; a new run started then would share progress and cleanup with
  // the old one. runPending mirrors the lock so Generate shows it is busy
  // instead of ignoring clicks.
  const startLockRef = React.useRef(false);
  const [runPending, setRunPending] = React.useState(false);

  const handleStartTranscription = async () => {
    const release = tryClaimRun(startLockRef);
    if (!release) return;
    setRunPending(true);
    try {
      if (effectiveMode === "file" && fileInputs.length > 1) {
        await runBatch(useBatchStore.getState().start(fileInputs));
      } else {
        await runTranscription();
      }
    } finally {
      release();
      setRunPending(false);
    }
  };

  /**
   * Checks every run needs before anything starts, and asks before it has to
   * download a model. Null: don't start.
   */
  const prepareRun = async ({ settings, model }: RunSetup): Promise<EnsureModelsRequest | null> => {
    // An imported model is used where it was saved, so it can have been moved
    // or deleted since. Check before anything starts, in the user's language.
    if (model.importedPath) {
      const info = await inspectWhisperModel(model.importedPath, t, t("models.imported.errors.missingTitle"));
      if (!info) return null;
    }
    try {
      return await requestModels(toEnsureModelsRequest(settings, model));
    } catch (error) {
      console.error("Checking the models failed:", error);
      showError(explainError(error, t, t("errorDialog.modelsFailed")));
      return null;
    }
  };

  /** The audio of earlier runs was only for listening to their transcripts. */
  const forgetSessionAudio = () =>
    deleteSessionAudio().catch((error) => console.error("Deleting the session audio failed:", error));

  const readSetup = (): RunSetup => {
    const settings = useSettingsStore.getState();
    return { settings, model: modelsState[settings.model] };
  };

  /**
   * Transcribe files one after another with the settings as they are now.
   * Each result is saved, not opened, so a file finishing never takes over
   * the screen; a failure is recorded on its file and the rest carry on.
   */
  const runBatch = async (items: BatchItem[], { isRetry = false } = {}) => {
    // Read once, so every file in the batch is transcribed the same way.
    const { settings: current, model } = readSetup();
    const setup: RunSetup = { settings: { ...current, audioInputMode: "file" }, model };
    const { settings } = setup;
    const request = items.length > 0 ? await prepareRun(setup) : null;
    if (!request) {
      for (const item of items) updateBatchItem(item.id, { status: "cancelled" });
      return;
    }

    batchCancelRef.current = false;
    cancelRequestedRef.current = false;
    setIsProcessing(true);
    showQueue();
    if (!isRetry) await forgetSessionAudio();

    try {
      let modelPaths: EnsureModelsResponse;
      try {
        modelPaths = await invoke<EnsureModelsResponse>("ensure_models", { request });
      } catch (error) {
        const cancelled = batchCancelRef.current || isCancellation(error);
        const { title, message } = explainError(error, t, t("errorDialog.modelsFailed"));
        for (const item of items) {
          updateBatchItem(item.id, cancelled ? { status: "cancelled" } : { status: "failed", error: `${title}. ${message}` });
        }
        return;
      }

      for (const item of items) {
        if (batchCancelRef.current) break;
        updateBatchItem(item.id, { status: "running", error: undefined });
        clearProgressSteps();
        followProgress(setup, "file");

        try {
          const audioInfo = await getSourceAudio("file", item.path, []);
          if (!audioInfo) throw new Error("cancelled");
          const options = toTranscriptionOptions(settings, model, audioInfo, modelPaths, getActiveCensorWords(settings));
          const transcript = await invoke<TranscriptionResult>("transcribe_audio", { options });
          completeAllProgressSteps();
          if (isSilent(transcript)) {
            updateBatchItem(item.id, { status: "failed", error: t("errorDialog.noSpeech.title") });
            continue;
          }
          const saved = await saveTranscriptionResult(
            transcript,
            settings,
            item.path,
            "",
            toRunInfo(options, transcript.audioPath),
          );
          updateBatchItem(item.id, {
            status: "done",
            filename: saved.filename,
            speakerCount: saved.speakers.length,
          });
          await onTranscriptCreated?.();
        } catch (error) {
          if (batchCancelRef.current || isCancellation(error)) {
            updateBatchItem(item.id, { status: "cancelled" });
            break;
          }
          console.error(`Transcription of ${item.name} failed:`, error);
          const { code, title, message } = explainError(error, t, t("errorDialog.transcriptionFailed"));
          updateBatchItem(item.id, { status: "failed", error: code ? `${title}. ${message}` : message });
          cancelAllProgressSteps();
        }
      }
    } finally {
      if (batchCancelRef.current) cancelRemainingBatch();
      setIsProcessing(false);
      setTranscriptionProgress(0);
      await checkDownloadedModels();
    }
  };

  const retryBatchItem = async (itemId: string) => {
    const item = useBatchStore.getState().items.find((i) => i.id === itemId);
    if (!item) return;
    const release = tryClaimRun(startLockRef);
    if (!release) return;
    setRunPending(true);
    try {
      updateBatchItem(item.id, { status: "queued", error: undefined });
      await runBatch([item], { isRetry: true });
    } finally {
      release();
      setRunPending(false);
    }
  };

  const runTranscription = async () => {
    if (effectiveMode === "timeline" && !timelineInfo.timelineId) {
      console.error("No timeline selected");
      return;
    }

    cancelRequestedRef.current = false;
    if (effectiveMode === "file" && !fileInput) {
      console.error("No file selected");
      return;
    }

    const setup = readSetup();
    const { settings, model } = setup;
    const request = await prepareRun(setup);
    if (!request) return;

    setIsProcessing(true);
    setTranscriptionProgress(0);
    clearProgressSteps();
    showRunning();
    await forgetSessionAudio();
    // Anything short of a saved transcript (failure, cancel, a cancelled
    // export) sends the right pane back to the source it came from.
    let succeeded = false;

    followProgress(setup, effectiveMode);

    try {
      const exporting = getSourceAudio(effectiveMode, fileInput, activeSelectedTracks);
      const preparing = invoke<EnsureModelsResponse>("ensure_models", { request });
      let audioInfo: { path: string; offset: number } | null;
      let modelPaths: EnsureModelsResponse;
      try {
        [audioInfo, modelPaths] = await Promise.all([exporting, preparing]);
      } catch (error) {
        // One of them failed. Stop the other and wait for it, or the next run
        // would find it still going.
        cancelRequestedRef.current = true;
        await invoke("cancel_transcription").catch((reason) => console.error("Stopping the run failed:", reason));
        await Promise.allSettled([exporting, preparing]);
        throw error;
      }

      if (!audioInfo) {
        // `getSourceAudio` returns null only on user-initiated cancellation.
        // Silently clean up without showing an error dialog.
        console.log("Audio source unavailable (cancelled or missing)");
        return;
      }

      const options = toTranscriptionOptions(
        settings,
        model,
        { ...audioInfo, frameRate: effectiveMode === "timeline" ? timelineInfo.frameRate : undefined },
        modelPaths,
        getActiveCensorWords(settings),
      );

      const transcript = await invoke<TranscriptionResult>("transcribe_audio", { options });

      completeAllProgressSteps();

      if (isSilent(transcript)) {
        showError({
          title: t("errorDialog.noSpeech.title"),
          message: t(effectiveMode === "timeline" ? "errorDialog.noSpeech.timeline" : "errorDialog.noSpeech.file"),
          reportable: false,
        });
        return;
      }

      if (transcript.translationError) {
        toast.warning(t("errorDialog.notTranslated.title"), {
          description: t("errorDialog.notTranslated.message"),
          duration: 10000,
        });
      }

      await processTranscriptionResults(
        transcript,
        settings,
        fileInput,
        timelineInfo.timelineId,
        toRunInfo(options, transcript.audioPath),
      );
      await onTranscriptCreated?.();
      succeeded = true;
      showDocument();
    } catch (error) {
      // User-initiated cancellation is a normal path, not an error.
      if (isCancellation(error)) return;
      console.error("Transcription failed:", error);

      // End the run explicitly. Nothing else does, and a run that is neither
      // complete nor cancelled leaves the stepper mid-flight and pins the right
      // panel to a draft transcript that will never finish.
      cancelAllProgressSteps();

      // Distinguish export-stage failures (thrown by `getSourceAudio` via
      // `exportAudio`) from transcription-stage failures so the dialog title
      // accurately reflects where things went wrong.
      const isExportFailure =
        error instanceof ResolveApiError &&
        (error.func === "ExportAudio" || error.func === "GetExportProgress");
      showError(
        explainError(error, t, t(isExportFailure ? "errorDialog.exportFailed" : "errorDialog.transcriptionFailed")),
      );
    } finally {
      setIsProcessing(false);
      setTranscriptionProgress(0);
      setIsExporting(false);
      setExportProgress(0);
      setLabeledProgress(null);
      if (!succeeded) showSource();
      await checkDownloadedModels();
    }
  };

  const handleCancelTranscription = async () => {
    console.log("Cancelling process...");
    cancelRequestedRef.current = true;
    batchCancelRef.current = true;

    try {
      if (isProcessing) {
        await invoke("cancel_transcription");
        console.log("Transcription cancellation request sent to backend");
      }

      if (isExporting && !isProcessing) {
        const cancelResult = await cancelExport();
        console.log("Export cancellation result:", cancelResult);
      }

      cancelAllProgressSteps();
      setIsProcessing(false);
      setTranscriptionProgress(0);
      setIsExporting(false);
      setExportProgress(0);
      setLabeledProgress(null);
    } catch (error) {
      console.error("Failed to cancel process:", error);
      setIsProcessing(false);
      setTranscriptionProgress(0);
      setIsExporting(false);
      setExportProgress(0);
      setLabeledProgress(null);
    } finally {
      cancelRequestedRef.current = true;
    }
  };

  const value: TranscriptionRunContextValue = {
    audioInputMode: effectiveMode,
    setAudioInputMode: (mode) => updateSetting("audioInputMode", mode),
    selectedIntegration,
    timelineInfo,
    refreshAudioTracks,
    fileInput,
    setFileInput,
    fileInputs,
    addFiles,
    removeFile,
    retryBatchItem,
    processingSteps,
    isProcessing,
    isStarting: runPending,
    start: handleStartTranscription,
    cancel: handleCancelTranscription,
    startNew: handleStartNewTranscription,
  };

  return (
    <TranscriptionRunContext.Provider value={value}>
      {children}
    </TranscriptionRunContext.Provider>
  );
}
