import { AudioLines } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Label, PillButton } from "@/components/kit";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { engineReason } from "@/lib/asr-review";
import { languageName } from "@/lib/language-names";
import { modelNameById } from "@/lib/models";
import { engineName, enginesUsed, percentText } from "@/lib/recognition";
import type { Subtitle } from "@/types";

interface RecognitionDetailsProps {
  /** The caption that is chosen in the list. */
  caption: { number: number; subtitle: Subtitle } | null;
  /** Missing when the audio is gone. */
  onTranscribeAgain?: () => void;
}

/** Which languages were heard, which engine wrote them, and how sure both are. */
export function RecognitionDetails({ caption, onTranscribeAgain }: RecognitionDetailsProps) {
  const { t, i18n } = useTranslation();
  const { subtitles, detectedLanguages, subtitleLanguage, runInfo } = useSubtitleDocument();
  const spoken = detectedLanguages.reduce((sum, { seconds }) => sum + seconds, 0);
  const engines = enginesUsed(subtitles);
  const sure = (ratio: number) => t("subtitles.recognition.sure", { percent: percentText(ratio, i18n.language) });

  const languages = detectedLanguages.length > 0
    ? detectedLanguages.map(({ language, confidence, seconds }) => ({
        name: languageName(language, i18n.language),
        notes: [
          detectedLanguages.length > 1 && spoken > 0
            ? t("subtitles.recognition.share", { percent: percentText(seconds / spoken, i18n.language) })
            : null,
          confidence > 0 ? sure(confidence) : null,
        ],
      }))
    : subtitleLanguage && subtitleLanguage !== "auto"
      ? [{ name: languageName(subtitleLanguage, i18n.language), notes: [] }]
      : [];

  const writers = engines.length > 0
    ? engines.map(({ engine, captions }) => ({
        name: engineName(engine),
        notes: engines.length > 1 ? [t("subtitles.recognition.captions", { count: captions })] : [],
      }))
    : runInfo
      ? [{ name: modelNameById(runInfo.model, t), notes: [] }]
      : [];

  const asr = caption?.subtitle.asr;
  const reason = asr ? engineReason(asr) : null;

  return (
    <div className="flex flex-col gap-4 p-4 text-[13px]">
      <Facts title={t("subtitles.recognition.languages")} facts={languages} />
      <Facts title={t("subtitles.recognition.engine")} facts={writers} />
      {caption && asr && (
        <section className="flex flex-col gap-1.5 border-t pt-4">
          <Label>{t("subtitles.recognition.caption", { number: caption.number })}</Label>
          <p>
            {[
              languageName(asr.language, i18n.language),
              engineName(asr.engine),
              asr.confidence !== undefined ? sure(asr.confidence) : null,
            ].filter(Boolean).join(" · ")}
          </p>
          {reason && <p className="text-xs text-muted-foreground">{t(`subtitles.recognition.reasons.${reason}`)}</p>}
        </section>
      )}
      {caption && onTranscribeAgain && (
        <PillButton size="sm" className="self-start" onClick={onTranscribeAgain}>
          <AudioLines size={14} aria-hidden="true" />
          {t("subtitles.captionActions.transcribeAgain")}
        </PillButton>
      )}
      {!caption && engines.length > 0 && (
        <p className="text-xs text-muted-foreground">{t("subtitles.recognition.chooseCaption")}</p>
      )}
    </div>
  );
}

function Facts({ title, facts }: { title: string; facts: Array<{ name: string; notes: Array<string | null> }> }) {
  if (facts.length === 0) return null;
  return (
    <section className="flex flex-col gap-1.5">
      <Label>{title}</Label>
      <ul className="flex flex-col gap-1">
        {facts.map(({ name, notes }) => (
          <li key={name} className="flex items-baseline justify-between gap-3">
            <span className="min-w-0 truncate">{name}</span>
            <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
              {notes.filter(Boolean).join(" · ")}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
