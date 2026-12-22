import * as React from "react";
import { useTranslation } from "react-i18next";
import { InsertError, insertNative, type InsertReport, type NativeInsertTicket } from "@/api/insert-api";
import { useAdobe } from "@/contexts/AdobeContext";
import { useErrorDialog } from "@/contexts/ErrorDialogContext";
import { useIntegration } from "@/contexts/IntegrationContext";
import { useResolve } from "@/contexts/ResolveContext";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useInserted } from "@/hooks/use-inserted";
import type { ResolvedCaptionStyle } from "@/lib/caption-style";
import { explainError } from "@/lib/explain-error";
import { describeMismatches } from "@/lib/insert-report";
import type { InsertMode } from "@/types";

/** Puts the open transcript on the timeline, and keeps what the editor answered. */
export function useInsertCaptions() {
  const { t } = useTranslation();
  const { selectedIntegration } = useIntegration();
  const { pushToTimeline, timelineInfo } = useResolve();
  const { pushToTimeline: pushToAdobe } = useAdobe();
  const { showError } = useErrorDialog();
  const { currentSubtitleDocumentFilename: filename, flushPendingSubtitleSave, editGeneration, reformatGeneration } =
    useSubtitleDocument();
  const { inserted, markInserted } = useInserted();

  const [isInserting, setIsInserting] = React.useState(false);
  const [report, setReport] = React.useState<InsertReport | null>(null);
  /** Subtitles waiting for the user to put them on the timeline. */
  const [ticket, setTicket] = React.useState<NativeInsertTicket | null>(null);

  // The report is about the transcript as it was sent.
  React.useEffect(() => setReport(null), [filename, editGeneration, reformatGeneration]);

  const explainFailure = (error: unknown) => {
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
    if (!filename || isInserting) return;
    setIsInserting(true);
    setReport(null);
    try {
      // The script reads the file, so the last edits have to be in it.
      if (!(await flushPendingSubtitleSave())) {
        showError({ title: t("subtitles.saveFailed.title"), message: t("subtitles.saveFailed.message") });
        return;
      }
      if (selectedIntegration !== "davinci") {
        await pushToAdobe(filename);
        markInserted();
      } else if (mode === "native") {
        setTicket(await insertNative(filename));
      } else {
        setReport(await pushToTimeline(filename, style.templateName, style.presetSettings));
        markInserted();
      }
    } catch (error) {
      console.error("Adding the captions to the timeline failed:", error);
      explainFailure(error);
    } finally {
      setIsInserting(false);
    }
  };

  /** The user has put the subtitles on the timeline, and this is where they landed. */
  const finishNative = (result: InsertReport) => {
    setTicket(null);
    setReport({ ...result, skipped: ticket?.skipped ?? 0 });
    markInserted();
  };

  return {
    insert,
    isInserting,
    inserted,
    report,
    dismissReport: () => setReport(null),
    ticket,
    finishNative,
    cancelNative: () => setTicket(null),
    frameRate: timelineInfo.frameRate,
  };
}
