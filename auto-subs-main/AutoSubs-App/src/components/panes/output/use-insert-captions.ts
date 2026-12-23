import { useTranslation } from "react-i18next";
import { toast } from "@ui-sdk/react/toast";
import {
  cancelInsert,
  InsertError,
  insertNative,
  onInsertProgress,
  type InsertProgress,
  type InsertReport,
} from "@/api/insert-api";
import { useAdobe } from "@/contexts/AdobeContext";
import { useErrorDialog } from "@/contexts/ErrorDialogContext";
import { useIntegration } from "@/contexts/IntegrationContext";
import { useResolve } from "@/contexts/ResolveContext";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useInserted } from "@/hooks/use-inserted";
import type { ResolvedCaptionStyle } from "@/lib/caption-style";
import { errorCodeOf } from "@/lib/error-codes";
import { explainError } from "@/lib/explain-error";
import { describeMismatches } from "@/lib/insert-report";
import { useInsertStore } from "@/stores/insert-store";
import type { InsertMode } from "@/types";

const updateRun = (patch: { progress?: InsertProgress; isCancelling?: boolean }) =>
  useInsertStore.setState(({ running }) => ({ running: running && { ...running, ...patch } }));

/** Puts the open transcript on the timeline, and keeps what the editor answered. */
export function useInsertCaptions() {
  const { t } = useTranslation();
  const { selectedIntegration } = useIntegration();
  const { pushToTimeline, timelineInfo } = useResolve();
  const { pushToTimeline: pushToAdobe } = useAdobe();
  const { showError } = useErrorDialog();
  const { currentSubtitleDocumentFilename: filename, flushPendingSubtitleSave } = useSubtitleDocument();
  const { inserted, report, markInserted } = useInserted();
  const running = useInsertStore((s) => s.running);
  const ticket = useInsertStore((s) => s.ticket);

  const explainFailure = (error: unknown) => {
    if (errorCodeOf(error) === "insert_cancelled" && error instanceof InsertError && error.report.rolledBack) {
      toast.info(t("errors.insert_cancelled.title"), { description: t("captions.result.rolledBack") });
      return;
    }
    const { title, message, detail, code } = explainError(error, t, t("errorDialog.addToTimelineFailed"));
    if (!(error instanceof InsertError)) {
      showError({ title, message, detail, code });
      return;
    }
    const lines = describeMismatches(error.report.mismatches, timelineInfo.frameRate, t);
    const left = error.report.rolledBack
      ? t("captions.result.rolledBack")
      : error.report.mismatches.length > 0
        ? t("captions.result.notRolledBack")
        : "";
    showError({
      title,
      message: [message, left].filter(Boolean).join(" "),
      detail: [...lines, detail].filter(Boolean).join("\n") || undefined,
      code,
    });
  };

  const insert = async (mode: InsertMode, style: ResolvedCaptionStyle) => {
    if (!filename || useInsertStore.getState().running) return;
    const isResolve = selectedIntegration === "davinci";
    if (inserted) markInserted(null);
    useInsertStore.setState({
      running: { canCancel: isResolve && mode === "textplus", progress: null, isCancelling: false },
    });
    try {
      // The script reads the file, so the last edits have to be in it.
      if (!(await flushPendingSubtitleSave())) {
        showError({ title: t("subtitles.saveFailed.title"), message: t("subtitles.saveFailed.message") });
        return;
      }
      if (!isResolve) {
        await pushToAdobe(filename);
        markInserted(null);
      } else if (mode === "native") {
        useInsertStore.setState({ ticket: await insertNative(filename) });
      } else {
        const stopListening = await onInsertProgress((progress) => updateRun({ progress }));
        try {
          markInserted(await pushToTimeline(filename, style.templateName, style.presetSettings));
        } finally {
          stopListening();
        }
      }
    } catch (error) {
      console.error("Adding the captions to the timeline failed:", error);
      explainFailure(error);
    } finally {
      useInsertStore.setState({ running: null });
    }
  };

  const cancel = async () => {
    updateRun({ isCancelling: true });
    try {
      // False when the script had already finished.
      if (!(await cancelInsert())) updateRun({ isCancelling: false });
    } catch (error) {
      console.error("Stopping the insert failed:", error);
      updateRun({ isCancelling: false });
      explainFailure(error);
    }
  };

  /** The user has put the subtitles on the timeline, and this is where they landed. */
  const finishNative = (result: InsertReport) => {
    useInsertStore.setState({ ticket: null });
    markInserted({ ...result, skipped: ticket?.skipped ?? 0 });
  };

  return {
    insert,
    running,
    cancel,
    inserted,
    report,
    dismissReport: () => markInserted(null),
    ticket,
    finishNative,
    cancelNative: () => useInsertStore.setState({ ticket: null }),
    frameRate: timelineInfo.frameRate,
  };
}
