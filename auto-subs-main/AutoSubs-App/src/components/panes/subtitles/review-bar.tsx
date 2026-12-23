import * as React from "react";
import { AlertTriangle, CheckCheck, ChevronDown, ChevronUp, Info, Redo2, Undo2, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Chip, IconButton, Notice, PillButton, Popover, PopoverContent, PopoverTrigger, Tooltip } from "@/components/kit";
import { RecognitionDetails } from "@/components/panes/subtitles/recognition-details";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { flaggedCount } from "@/lib/asr-review";
import { languageName } from "@/lib/language-names";
import { models, modelSupportsLanguage } from "@/lib/models";
import { engineName, fallbackLanguages, languageLine, mainRecognition } from "@/lib/recognition";
import { KEYS, withKeys } from "@/lib/shortcuts";
import { useOutputPanelStore } from "@/stores/output-panel-store";
import { useWorkspaceStore } from "@/stores/workspace-store";

interface ReviewBarProps {
  /** The list shows only what needs checking. */
  isReviewing: boolean;
  onReviewingChange: (isReviewing: boolean) => void;
  selectedIndex: number | null;
  /** Go to the caption to check after the chosen one, or before it. */
  onStep: (direction: 1 | -1) => void;
  onMarkAllReviewed: () => void;
  onHistory: (direction: "undo" | "redo") => void;
  /** Missing when the audio is gone. */
  onTranscribeAgain?: (index: number) => void;
}

/** How the transcript was recognised, what is left to check, and Undo. */
export function ReviewBar({
  isReviewing,
  onReviewingChange,
  selectedIndex,
  onStep,
  onMarkAllReviewed,
  onHistory,
  onTranscribeAgain,
}: ReviewBarProps) {
  const { t, i18n } = useTranslation();
  const { subtitles, reviewSpans, detectedLanguages, subtitleLanguage, canUndo, canRedo } = useSubtitleDocument();
  const [detailsOpen, setDetailsOpen] = React.useState(false);
  const flagged = React.useMemo(() => flaggedCount(subtitles), [subtitles]);
  const main = React.useMemo(() => mainRecognition(subtitles), [subtitles]);
  const pending = flagged + reviewSpans.length;
  const chosen = selectedIndex === null ? undefined : subtitles[selectedIndex];

  const summary = [
    languageLine(detectedLanguages, subtitleLanguage, i18n.language, (count) => t("subtitles.recognition.count", { count })),
    main && engineName(main.engine),
  ].filter(Boolean);

  return (
    <div
      data-region="subtitles-review"
      // Its buttons work on the chosen caption, so pressing them keeps it chosen.
      data-keep-selection=""
      className="flex shrink-0 flex-col gap-1.5 border-b px-3.5 py-1.5"
    >
      <div className="flex min-w-0 items-center gap-1">
        {summary.length > 0 && (
          <Popover open={detailsOpen} onOpenChange={setDetailsOpen}>
            <PopoverTrigger
              render={
                <PillButton
                  variant="ghost"
                  size="sm"
                  aria-label={`${t("subtitles.recognition.title")}: ${summary.join(" · ")}`}
                  className="-ms-2 min-w-0 shrink gap-1 px-2 font-normal text-muted-foreground"
                >
                  {/* The engine drops to a hidden second line when there is no room for it. */}
                  <span className="flex h-5 min-w-0 flex-wrap items-center gap-x-1 overflow-hidden leading-5">
                    <span className="max-w-full truncate">{summary[0]}</span>
                    {summary[1] && <span>· {summary[1]}</span>}
                  </span>
                  <ChevronDown size={12} aria-hidden="true" className="shrink-0" />
                </PillButton>
              }
            />
            <PopoverContent align="start" className="w-80 p-0" aria-label={t("subtitles.recognition.title")}>
              <RecognitionDetails
                caption={chosen && selectedIndex !== null ? { number: selectedIndex + 1, subtitle: chosen } : null}
                onTranscribeAgain={
                  onTranscribeAgain && selectedIndex !== null
                    ? () => {
                        setDetailsOpen(false);
                        onTranscribeAgain(selectedIndex);
                      }
                    : undefined
                }
              />
            </PopoverContent>
          </Popover>
        )}

        <div className="ms-auto flex shrink-0 items-center gap-0.5">
          {(pending > 0 || isReviewing) && (
            <>
              <Tooltip label={t("subtitles.review.filterHint")}>
                <Chip size="sm" className="me-1" pressed={isReviewing} onPressedChange={onReviewingChange}>
                  {t("subtitles.review.filter")} {pending}
                </Chip>
              </Tooltip>
              <IconButton
                size="sm"
                variant="bare"
                label={withKeys(t("subtitles.review.previous"), KEYS.alt, "↑")}
                disabled={flagged === 0}
                onClick={() => onStep(-1)}
              >
                <ChevronUp size={16} aria-hidden="true" />
              </IconButton>
              <IconButton
                size="sm"
                variant="bare"
                label={withKeys(t("subtitles.review.next"), KEYS.alt, "↓")}
                disabled={flagged === 0}
                onClick={() => onStep(1)}
              >
                <ChevronDown size={16} aria-hidden="true" />
              </IconButton>
              <span aria-hidden="true" className="mx-1 h-4 w-px bg-border" />
            </>
          )}
          <IconButton
            size="sm"
            variant="bare"
            label={withKeys(t("workspace.undo"), KEYS.modifier, "Z")}
            disabled={!canUndo}
            onClick={() => onHistory("undo")}
          >
            <Undo2 size={15} aria-hidden="true" />
          </IconButton>
          <IconButton
            size="sm"
            variant="bare"
            label={withKeys(t("workspace.redo"), KEYS.modifier, KEYS.shift, "Z")}
            disabled={!canRedo}
            onClick={() => onHistory("redo")}
          >
            <Redo2 size={15} aria-hidden="true" />
          </IconButton>
        </div>
      </div>

      {isReviewing && pending > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 pb-1">
          <span role="status" className="text-xs text-muted-foreground">
            {t("subtitles.review.pending", { count: pending })}
          </span>
          <PillButton size="sm" onClick={onMarkAllReviewed}>
            <CheckCheck size={14} aria-hidden="true" />
            {t("subtitles.review.markAll")}
          </PillButton>
        </div>
      )}
    </div>
  );
}

interface TranscriptNoticeProps {
  region: string;
  tone: "default" | "warning";
  icon: React.ReactElement;
  children: React.ReactNode;
}

/** Something to know about the open transcript, until the user closes it. */
function TranscriptNotice({ region, tone, icon, children }: TranscriptNoticeProps) {
  const { t } = useTranslation();
  const { currentSubtitleDocumentFilename: filename } = useSubtitleDocument();
  const [closedFor, setClosedFor] = React.useState<string | null>();
  if (closedFor === filename) return null;

  return (
    <div data-region={region} className="shrink-0 border-b px-3.5 py-2.5">
      <Notice tone={tone} icon={icon}>
        <div className="flex items-start gap-2">
          <div className="min-w-0 flex-1">{children}</div>
          <IconButton
            size="xs"
            variant="bare"
            tooltip={false}
            label={t("common.close")}
            onClick={() => setClosedFor(filename)}
          >
            <X size={12} aria-hidden="true" />
          </IconButton>
        </div>
      </Notice>
    </div>
  );
}

const EXPLAINED_WARNINGS = ["parakeet_unavailable"];

/** What the run had to do differently. */
export function RunWarnings() {
  const { t } = useTranslation();
  const { warnings } = useSubtitleDocument();
  if (warnings.length === 0) return null;

  return (
    <TranscriptNotice region="subtitles-warnings" tone="warning" icon={<AlertTriangle />}>
      <ul className="flex flex-col gap-2">
        {warnings.map((code) => (
          <li key={code}>
            {EXPLAINED_WARNINGS.includes(code) ? (
              <>
                <p className="font-medium">{t(`subtitles.warnings.${code}.title`)}</p>
                <p className="mt-0.5">{t(`subtitles.warnings.${code}.message`)}</p>
              </>
            ) : (
              t("subtitles.warnings.other", { code })
            )}
          </li>
        ))}
      </ul>
    </TranscriptNotice>
  );
}

const parakeet = models.find((model) => model.value === "parakeet");

/** Says when the small Whisper model wrote a language, because it makes more mistakes there. */
export function LanguageHint() {
  const { t, i18n } = useTranslation();
  const { detectedLanguages, warnings } = useSubtitleDocument();
  const languages = fallbackLanguages(detectedLanguages, (code) =>
    parakeet ? modelSupportsLanguage(parakeet, code) : true,
  );
  // A warning says more, and two notices leave the captions no room.
  if (languages.length === 0 || warnings.length > 0) return null;

  const openModels = () => {
    // The output settings share the left pane, and would stay on top of the list.
    useOutputPanelStore.getState().requestClose();
    const { setLeftSubpage, setNarrowPane } = useWorkspaceStore.getState();
    setLeftSubpage("models");
    setNarrowPane("left");
  };

  return (
    <TranscriptNotice region="subtitles-language-hint" tone="default" icon={<Info />}>
      <p>
        {t("subtitles.weakLanguage.hint", {
          count: languages.length,
          languages: languages.map((code) => languageName(code, i18n.language)).join(", "),
        })}
      </p>
      <PillButton variant="link" size="sm" className="mt-1" onClick={openModels}>
        {t("subtitles.weakLanguage.models")}
      </PillButton>
    </TranscriptNotice>
  );
}
