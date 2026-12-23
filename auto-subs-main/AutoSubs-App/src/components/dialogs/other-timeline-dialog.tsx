import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  DialogActions,
  DialogHeader,
} from "@/components/kit";

export interface OtherTimelineQuestion {
  /** The timeline the subtitles were made from. */
  made: string;
  /** The one that is open now. */
  open: string;
  answer: (goOn: boolean) => void;
}

/** Asks before subtitles go to a timeline they were not made from. Null hides it. */
export function OtherTimelineDialog({ question }: { question: OtherTimelineQuestion | null }) {
  const { t } = useTranslation();
  // The names stay while the dialog goes away.
  const lastRef = React.useRef(question);
  if (question) lastRef.current = question;
  const names = { made: lastRef.current?.made ?? "", open: lastRef.current?.open ?? "" };
  return (
    <AlertDialog open={question !== null} onOpenChange={(open) => !open && question?.answer(false)}>
      <AlertDialogContent data-region="other-timeline">
        <DialogHeader>
          <AlertDialogTitle>{t("captions.otherTimeline.title")}</AlertDialogTitle>
          <AlertDialogDescription>{t("captions.otherTimeline.message", names)}</AlertDialogDescription>
        </DialogHeader>
        <DialogActions>
          <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
          <AlertDialogAction
            data-agent-confirm={t("captions.otherTimeline.message", names)}
            onClick={() => question?.answer(true)}
          >
            {t("captions.otherTimeline.confirm")}
          </AlertDialogAction>
        </DialogActions>
      </AlertDialogContent>
    </AlertDialog>
  );
}
