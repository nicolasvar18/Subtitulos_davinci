import { AlertTriangle, Gauge, Languages } from "lucide-react";
import { useTranslation } from "react-i18next";
import { reviewReasons } from "@/lib/asr-review";
import { languageName } from "@/lib/language-names";
import { readingSpeed, readsTooFast } from "@/lib/reading-speed";
import { engineName, isUnusual, type Recognition } from "@/lib/recognition";
import type { Subtitle } from "@/types";

interface CaptionNotesProps {
  id: string;
  subtitle: Subtitle;
  /** Characters per second a viewer can follow. 0 for no limit. */
  speedLimit: number;
  /** How most of the transcript was recognised. Only what differs from it is named. */
  main: Recognition | null;
}

export const hasNotes = ({ subtitle, speedLimit, main }: Omit<CaptionNotesProps, "id">): boolean =>
  reviewReasons(subtitle.asr).length > 0 || readsTooFast(subtitle, speedLimit) || isUnusual(subtitle.asr, main);

/** What is worth knowing about a caption, under its text. */
export function CaptionNotes({ id, subtitle, speedLimit, main }: CaptionNotesProps) {
  const { t, i18n } = useTranslation();
  const reasons = reviewReasons(subtitle.asr);
  const speed = readingSpeed(subtitle);
  return (
    <span id={id} className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-0.5 text-xs leading-normal">
      {reasons.length > 0 && (
        <span className="flex items-start gap-1.5 text-[hsl(var(--warning))]">
          <AlertTriangle size={12} aria-hidden="true" className="mt-[3px] shrink-0" />
          {reasons.map((reason) => t(`subtitles.review.reasons.${reason}`)).join(". ")}
        </span>
      )}
      {readsTooFast(subtitle, speedLimit) && (
        <span className="flex items-center gap-1.5 text-[hsl(var(--warning))]">
          <Gauge size={12} aria-hidden="true" className="shrink-0" />
          {Number.isFinite(speed)
            ? t("subtitles.speed.tooFast", { speed: Math.round(speed) })
            : t("subtitles.speed.noTime")}
        </span>
      )}
      {subtitle.asr && isUnusual(subtitle.asr, main) && (
        <span className="flex items-center gap-1.5 text-muted-foreground">
          <Languages size={12} aria-hidden="true" className="shrink-0" />
          {languageName(subtitle.asr.language, i18n.language)} · {engineName(subtitle.asr.engine)}
        </span>
      )}
    </span>
  );
}
