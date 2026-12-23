import * as React from "react";
import { AlertTriangle, CheckCircle2, Loader2, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "@ui-sdk/react/toast";
import {
  cancelNativeSubtitles,
  checkNativeSubtitles,
  type InsertReport,
  type NativeInsertTicket,
} from "@/api/insert-api";
import {
  Dialog,
  DialogActions,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Notice,
  PillButton,
} from "@/components/kit";
import { InsertReportText } from "@/components/panes/output/insert-result";
import { InsertSubtitlesMenuPath, MenuPath } from "@/components/shared/menu-path";
import { NumberedStep, NumberedSteps } from "@/components/shared/numbered-steps";
import { isOffline } from "@/lib/error-codes";
import { errorLine } from "@/lib/explain-error";
import type { FrameRate } from "@/types";

const POLL_MS = 2500;

export type NativeInsertState =
  | { phase: "waiting" }
  /** Resolve doesn't answer: busy, or closed. */
  | { phase: "unreachable" }
  | { phase: "failed"; error: unknown }
  | { phase: "done"; report: InsertReport };

const WAITING: NativeInsertState = { phase: "waiting" };

/** Asks Resolve every few seconds, and as soon as the user comes back to the app. */
function useNativeCheck(ticket: NativeInsertTicket | null) {
  const [state, setState] = React.useState<NativeInsertState>(WAITING);
  const [isChecking, setIsChecking] = React.useState(false);
  const checkRef = React.useRef<() => void>(() => {});

  React.useEffect(() => {
    setState(WAITING);
    if (!ticket) return;
    let stopped = false;
    let running = false;
    let timer: number | undefined;
    let lastPlaced = -1;

    const check = async () => {
      if (stopped || running) return;
      running = true;
      window.clearTimeout(timer);
      let finished = false;
      try {
        const result = await checkNativeSubtitles(ticket);
        if (stopped) return;
        if (result.waiting) {
          lastPlaced = -1;
          setState(WAITING);
        } else {
          const { report } = result;
          // Resolve may still be placing them, so gaps only count once the
          // number stops changing.
          if (report.ok || report.placed === lastPlaced) setState({ phase: "done", report });
          lastPlaced = report.placed;
          finished = report.ok;
        }
      } catch (error) {
        if (stopped) return;
        lastPlaced = -1;
        if (!isOffline(error)) console.error("Checking the subtitles in Resolve failed:", error);
        setState(isOffline(error) ? { phase: "unreachable" } : { phase: "failed", error });
      } finally {
        running = false;
        if (!stopped && !finished) timer = window.setTimeout(() => void check(), POLL_MS);
      }
    };

    checkRef.current = () => {
      setIsChecking(true);
      void check().finally(() => setIsChecking(false));
    };
    const onFocus = () => void check();
    timer = window.setTimeout(() => void check(), POLL_MS);
    window.addEventListener("focus", onFocus);
    return () => {
      stopped = true;
      window.clearTimeout(timer);
      window.removeEventListener("focus", onFocus);
    };
  }, [ticket]);

  return { state, setState, isChecking, checkNow: () => checkRef.current() };
}

interface NativeInsertDialogProps {
  /** What the script left ready in Resolve. Null hides the dialog. */
  ticket: NativeInsertTicket | null;
  frameRate?: FrameRate;
  /** The subtitles are on the timeline. */
  onDone: (report: InsertReport) => void;
  /** The user gave up before inserting them. */
  onCancel: () => void;
}

/**
 * The part of a native insert only the user can do, step by step, while the
 * app watches the new track for the subtitles to appear.
 */
export function NativeInsertDialog({ ticket, frameRate, onDone, onCancel }: NativeInsertDialogProps) {
  const { t } = useTranslation();
  const { state, setState, isChecking, checkNow } = useNativeCheck(ticket);
  const [isCancelling, setIsCancelling] = React.useState(false);

  const cancel = async () => {
    if (!ticket || isCancelling) return;
    setIsCancelling(true);
    let isCleanedUp = false;
    try {
      // Cancelling takes the new track out, so look first: the subtitles may
      // have just landed on it. With another timeline open there is no telling,
      // and the script finds the track where it is.
      const result = await checkNativeSubtitles(ticket).catch((error) => {
        console.warn("Checking the subtitles before cancelling failed:", error);
        return null;
      });
      if (result && !result.waiting) {
        setState({ phase: "done", report: result.report });
        return;
      }
      isCleanedUp = await cancelNativeSubtitles(ticket);
    } catch (error) {
      console.error("Taking out the empty subtitle track failed:", error);
    } finally {
      setIsCancelling(false);
    }
    if (!isCleanedUp) {
      toast.warning(t("captions.native.trackLeft.title"), {
        description: t("captions.native.trackLeft.message"),
        duration: Infinity,
      });
    }
    onCancel();
  };

  return (
    <Dialog
      open={ticket !== null}
      closeOnOutsidePress={false}
      onOpenChange={(open) => {
        if (open) return;
        if (state.phase === "done") onDone(state.report);
        else void cancel();
      }}
    >
      {ticket && (
        <DialogContent closeButton={false} className="max-w-[500px]" data-region="native-insert">
          <NativeInsertView
            ticket={ticket}
            state={state}
            frameRate={frameRate}
            isChecking={isChecking}
            isCancelling={isCancelling}
            onCheck={checkNow}
            onCancel={() => void cancel()}
            onDone={onDone}
          />
        </DialogContent>
      )}
    </Dialog>
  );
}

interface NativeInsertViewProps {
  ticket: NativeInsertTicket;
  state: NativeInsertState;
  frameRate?: FrameRate;
  isChecking: boolean;
  isCancelling: boolean;
  onCheck: () => void;
  onCancel: () => void;
  onDone: (report: InsertReport) => void;
}

/** The guide itself, fed plain data so the dev gallery can show it. */
export function NativeInsertView({ ticket, state, frameRate, isChecking, isCancelling, onCheck, onCancel, onDone }: NativeInsertViewProps) {
  const { t } = useTranslation();
  const done = state.phase === "done" ? state.report : null;
  const problem = state.phase === "failed" ? errorLine(state.error, t, t("errorDialog.addToTimelineFailed")) : null;

  return (
    <>
      <DialogHeader>
        <DialogTitle>{done?.ok ? t("captions.native.done") : t("captions.native.title")}</DialogTitle>
        {!done?.ok && <DialogDescription>{t("captions.native.description")}</DialogDescription>}
      </DialogHeader>

      {!done?.ok && (
        <NumberedSteps>
          <NumberedStep number={1}>
            {t("captions.native.steps.find")}
            <MenuPath steps={[ticket.binName, ticket.clipName]} className="mt-1" />
          </NumberedStep>
          <NumberedStep number={2}>
            {t("captions.native.steps.insert")}
            <InsertSubtitlesMenuPath className="mt-1" />
          </NumberedStep>
          <NumberedStep number={3}>{t("captions.native.steps.back")}</NumberedStep>
        </NumberedSteps>
      )}

      {done ? (
        <Notice tone={done.ok ? "default" : "warning"} icon={done.ok ? <CheckCircle2 className="text-green-600 dark:text-green-500" /> : <AlertTriangle />}>
          <InsertReportText report={done} frameRate={frameRate} />
          {!done.ok && <p className="mt-2 text-xs">{t("captions.native.retry")}</p>}
        </Notice>
      ) : problem ? (
        <Notice tone="warning" icon={<AlertTriangle />}>
          {problem}
        </Notice>
      ) : (
        <p role="status" className="flex items-center gap-2.5 text-[13px] text-muted-foreground">
          <Loader2 size={14} aria-hidden="true" className="k-spinner" />
          {state.phase === "unreachable" ? t("captions.native.unreachable") : t("captions.native.waiting")}
        </p>
      )}

      <DialogActions>
        {done?.ok ? (
          <PillButton variant="action" onClick={() => onDone(done)}>
            {t("common.done")}
          </PillButton>
        ) : (
          <>
            {done ? (
              <PillButton onClick={() => onDone(done)}>{t("captions.native.keep")}</PillButton>
            ) : (
              <PillButton onClick={onCancel} disabled={isCancelling}>
                {t("common.cancel")}
              </PillButton>
            )}
            <PillButton variant="action" onClick={onCheck} disabled={isChecking || isCancelling}>
              <RefreshCw size={14} aria-hidden="true" className={isChecking ? "animate-spin motion-reduce:animate-none" : undefined} />
              {t("captions.native.check")}
            </PillButton>
          </>
        )}
      </DialogActions>
    </>
  );
}
