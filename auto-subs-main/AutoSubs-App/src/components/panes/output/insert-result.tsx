import { AlertTriangle, CheckCircle2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { InsertProgress, InsertReport } from "@/api/insert-api";
import { IconButton, Notice, PillButton, Progress } from "@/components/kit";
import { describeMismatches } from "@/lib/insert-report";
import type { FrameRate } from "@/types";

/** The lines of a report: how many are in place, and everything that isn't. */
export function InsertReportText({ report, frameRate }: { report: InsertReport; frameRate?: FrameRate }) {
  const { t } = useTranslation();
  const lines = describeMismatches(report.mismatches, frameRate, t);
  const complete = report.ok && report.mismatches.length === 0;
  return (
    <div className="flex flex-col gap-1">
      <p className="font-medium">
        {complete
          ? t("captions.result.placed", { count: report.placed })
          : t("captions.result.partial", { placed: report.placed, count: report.requested })}
      </p>
      {report.trackName && (
        <p className="text-xs text-muted-foreground">{t("captions.result.track", { track: report.trackName })}</p>
      )}
      {report.skipped > 0 && (
        <p className="text-xs text-muted-foreground">{t("captions.result.skipped", { count: report.skipped })}</p>
      )}
      {report.shortened > 0 && (
        <p className="text-xs text-muted-foreground">{t("captions.result.shortened", { count: report.shortened })}</p>
      )}
      {report.together > 0 && (
        <p className="text-xs text-muted-foreground">{t("captions.result.together", { count: report.together })}</p>
      )}
      {report.extra > 0 && (
        <p className="text-xs text-muted-foreground">{t("captions.result.extra", { count: report.extra })}</p>
      )}
      {report.untimed > 0 && (
        <p className="text-xs text-muted-foreground">{t("captions.result.untimed", { count: report.untimed })}</p>
      )}
      {report.isFitted && <p className="text-xs text-muted-foreground">{t("captions.result.fitted")}</p>}
      {lines.length > 0 && (
        <ul className="list-disc ps-4 text-xs text-muted-foreground">
          {lines.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** What happened on the timeline the last time, above the button that sends again. */
export function InsertResult({
  report,
  frameRate,
  onDismiss,
}: {
  report: InsertReport;
  frameRate?: FrameRate;
  onDismiss: () => void;
}) {
  const { t } = useTranslation();
  const isClean = report.ok && report.skipped === 0 && report.untimed === 0;
  return (
    <Notice
      data-region="output-result"
      tone={isClean ? "default" : "warning"}
      icon={isClean ? <CheckCircle2 className="text-green-600 dark:text-green-500" /> : <AlertTriangle />}
    >
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <InsertReportText report={report} frameRate={frameRate} />
        </div>
        <IconButton size="xs" variant="bare" label={t("common.close")} tooltip={false} onClick={onDismiss}>
          <X size={12} aria-hidden="true" />
        </IconButton>
      </div>
    </Notice>
  );
}

/** How far the script is with the captions, and the way to stop it. */
export function InsertProgressBar({
  progress,
  isCancelling,
  onCancel,
}: {
  progress: InsertProgress | null;
  isCancelling: boolean;
  onCancel: () => void;
}) {
  const { t } = useTranslation();
  const label = isCancelling
    ? t("captions.send.removing")
    : t(progress?.stage === "text" ? "captions.send.text" : "captions.send.place");
  const shown = isCancelling ? null : progress;
  return (
    <div data-region="output-progress" className="flex items-center gap-3">
      <div className="flex min-w-0 flex-1 flex-col gap-1.5">
        <div className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
          <span className="min-w-0 truncate">{label}</span>
          {shown && (
            <span className="shrink-0 tabular-nums">
              {t("captions.send.count", { done: shown.done, total: shown.total })}
            </span>
          )}
        </div>
        <Progress value={shown ? shown.done : null} max={shown?.total || 100} aria-label={label} />
      </div>
      <PillButton size="sm" disabled={isCancelling} onClick={onCancel}>
        {t("common.cancel")}
      </PillButton>
    </div>
  );
}
