import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import { AudioLines, ChevronsUpDown, Info, Loader2, Square } from "lucide-react";
import { useTranslation } from "react-i18next";
import { retranscribeRange } from "@/api/local-api";
import {
  Dialog,
  DialogActions,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Label,
  Notice,
  PillButton,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Segmented,
  Select,
} from "@/components/kit";
import { LanguageList } from "@/components/shared/language-list";
import { formatTimecode, type TranscribeAgainTarget } from "@/components/panes/subtitles/subtitle-row";
import { getActiveCensorWords } from "@/censor/merge";
import { useErrorDialog } from "@/contexts/ErrorDialogContext";
import { useModelDownloads } from "@/contexts/ModelDownloadContext";
import { useModels } from "@/contexts/ModelsContext";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useTranscriptionRun } from "@/contexts/TranscriptionRunContext";
import { isCancellation } from "@/lib/error-codes";
import { explainError } from "@/lib/explain-error";
import { languageName } from "@/lib/language-names";
import { AUTO_MODEL_ID, modelLabel, modelSupportsLanguage } from "@/lib/models";
import { engineName } from "@/lib/recognition";
import { toEnsureModelsRequest, toTranscriptionOptions } from "@/lib/run-options";
import { sectionAround } from "@/lib/section-update";
import { useSettingsStore } from "@/stores/settings-store";
import type { EnsureModelsResponse, Model, Settings } from "@/types";

/** The automatic model and each of its two engines on its own. */
const AUTOMATIC_ENGINES = [AUTO_MODEL_ID, "parakeet", "base"];

interface RetranscribeDialogProps {
  /** What to transcribe again. Null hides the dialog. */
  target: TranscribeAgainTarget | null;
  onClose: () => void;
  /** The new captions are in place, and this is the first one. */
  onDone: (firstIndex: number) => void;
}

/** Writes a part of the transcript again, in a language or with an engine the user corrects. */
export function RetranscribeDialog({ target, onClose, onDone }: RetranscribeDialogProps) {
  const [isRunning, setIsRunning] = React.useState(false);
  const stop = () => {
    void invoke("cancel_transcription").catch((error) => console.error("Stopping the section failed:", error));
  };
  return (
    <Dialog
      open={target !== null}
      closeOnOutsidePress={false}
      onOpenChange={(open) => {
        if (open) return;
        if (isRunning) stop();
        else onClose();
      }}
    >
      {target && (
        <DialogContent closeButton={false} className="max-w-[440px]" data-region="retranscribe">
          <RetranscribeForm
            target={target}
            isRunning={isRunning}
            onRunningChange={setIsRunning}
            onStop={stop}
            onClose={onClose}
            onDone={onDone}
          />
        </DialogContent>
      )}
    </Dialog>
  );
}

interface RetranscribeFormProps extends Omit<RetranscribeDialogProps, "target"> {
  target: TranscribeAgainTarget;
  isRunning: boolean;
  onRunningChange: (isRunning: boolean) => void;
  onStop: () => void;
}

function RetranscribeForm({ target, isRunning, onRunningChange, onStop, onClose, onDone }: RetranscribeFormProps) {
  const { t, i18n } = useTranslation();
  const { subtitles, subtitleLanguage, documentFormatSettings, runInfo, applyRetranscription } = useSubtitleDocument();
  const { modelsState } = useModels();
  const { requestModels } = useModelDownloads();
  const { showError } = useErrorDialog();
  const { isProcessing, isStarting } = useTranscriptionRun();

  const caption = "index" in target ? subtitles[target.index] : undefined;
  const section = "index" in target ? sectionAround(subtitles, target.index) : null;
  const sectionSize = section ? section.last - section.first + 1 : 0;

  const [scope, setScope] = React.useState<"caption" | "section">("caption");
  const [language, setLanguage] = React.useState(caption?.asr?.language ?? subtitleLanguage ?? "auto");
  const [languagesOpen, setLanguagesOpen] = React.useState(false);
  const [foundNothing, setFoundNothing] = React.useState(false);

  const modelById = (id: string) => modelsState.find((model) => model.value === id);
  // A transcript made with another model can be corrected with that one too.
  const own = runInfo && !AUTOMATIC_ENGINES.includes(runInfo.model) ? modelById(runInfo.model) : undefined;
  const [engine, setEngine] = React.useState(own?.value ?? AUTO_MODEL_ID);
  const engines = [
    ...(own ? [{ model: own, label: modelLabel(own, t) }] : []),
    ...AUTOMATIC_ENGINES.flatMap((id) => {
      const model = modelById(id);
      const label = id === AUTO_MODEL_ID ? t("subtitles.transcribeAgain.automatic") : engineName(id === "base" ? "whisper-base" : id);
      return model ? [{ model, label }] : [];
    }),
  ].map((option) => ({ ...option, isUsable: modelSupportsLanguage(option.model, language) }));
  const chosen = engines.find(({ model, isUsable }) => isUsable && model.value === engine)?.model ?? modelById(AUTO_MODEL_ID);

  const range = "span" in target
    ? { start: target.span.start, end: target.span.end }
    : scope === "section" && section
      ? { start: Number(subtitles[section.first].start), end: Number(subtitles[section.last].end) }
      : { start: Number(caption?.start), end: Number(caption?.end) };
  const showHours = range.end >= 3600;

  const run = async (model: Model) => {
    if (!runInfo?.audioPath) return;
    onRunningChange(true);
    setFoundNothing(false);
    try {
      const settings: Settings = {
        ...useSettingsStore.getState(),
        ...documentFormatSettings,
        language,
        languageMode: "single",
        allowedLanguages: [],
        translate: false,
        enableDiarize: false,
      };
      // Each engine of the automatic model still needs the rest of it, to find the language.
      const needed = model === own ? model : modelById(AUTO_MODEL_ID) ?? model;
      const request = await requestModels(toEnsureModelsRequest(settings, needed));
      if (!request) return;
      const paths = await invoke<EnsureModelsResponse>("ensure_models", { request });
      const { audioPath, offset, frameRate } = runInfo;
      const result = await retranscribeRange({
        audioPath,
        ...range,
        offset,
        options: toTranscriptionOptions(
          settings,
          model,
          { path: audioPath, offset, frameRate },
          paths,
          getActiveCensorWords(settings),
        ),
      });
      if (result.segments.length === 0) {
        setFoundNothing(true);
        return;
      }
      onDone(await applyRetranscription(range, result));
    } catch (error) {
      if (isCancellation(error)) return;
      console.error("Transcribing the section again failed:", error);
      showError(explainError(error, t, t("subtitles.transcribeAgain.failed")));
    } finally {
      onRunningChange(false);
    }
  };

  const isBusy = isProcessing || isStarting;
  const languageLabel = language === "auto" ? t("subtitles.transcribeAgain.automatic") : languageName(language, i18n.language);

  return (
    <>
      <DialogHeader>
        <DialogTitle>{t("subtitles.captionActions.transcribeAgain")}</DialogTitle>
        <DialogDescription>
          {t("subtitles.transcribeAgain.description", {
            start: formatTimecode(range.start, showHours),
            end: formatTimecode(range.end, showHours),
          })}
        </DialogDescription>
      </DialogHeader>

      {isRunning ? (
        <p role="status" className="flex items-center gap-2.5 text-[13px] text-muted-foreground">
          <Loader2 size={14} aria-hidden="true" className="k-spinner" />
          {t("subtitles.transcribeAgain.running")}
        </p>
      ) : (
        <div className="flex flex-col gap-4">
          {sectionSize > 1 && (
            <div className="flex flex-col gap-2">
              <Label>{t("subtitles.transcribeAgain.scope")}</Label>
              <Segmented
                aria-label={t("subtitles.transcribeAgain.scope")}
                value={scope}
                onValueChange={setScope}
                options={[
                  { value: "caption", label: t("subtitles.transcribeAgain.onlyCaption") },
                  { value: "section", label: t("subtitles.transcribeAgain.section", { count: sectionSize }) },
                ]}
              />
              {scope === "section" && (
                <p className="text-xs text-muted-foreground">
                  {t("subtitles.transcribeAgain.sectionHint", {
                    language: languageName(caption?.asr?.language ?? "", i18n.language),
                  })}
                </p>
              )}
            </div>
          )}

          <div className="flex flex-col gap-2">
            <Label>{t("subtitles.transcribeAgain.language")}</Label>
            <Popover open={languagesOpen} onOpenChange={setLanguagesOpen}>
              <PopoverTrigger
                render={
                  <PillButton
                    aria-label={`${t("subtitles.transcribeAgain.language")}: ${languageLabel}`}
                    className="w-full justify-between font-normal"
                  >
                    <span className="min-w-0 truncate">{languageLabel}</span>
                    <ChevronsUpDown size={14} aria-hidden="true" className="shrink-0 text-muted-foreground" />
                  </PillButton>
                }
              />
              <PopoverContent align="start" className="w-72 p-0" aria-label={t("subtitles.transcribeAgain.language")}>
                <LanguageList
                  withAuto
                  className="max-h-[260px]"
                  selected={[language]}
                  onPick={(code) => {
                    setLanguage(code);
                    setLanguagesOpen(false);
                  }}
                />
              </PopoverContent>
            </Popover>
          </div>

          <div className="flex flex-col gap-2">
            <Label>{t("subtitles.recognition.engine")}</Label>
            <Select
              aria-label={t("subtitles.recognition.engine")}
              className="w-full"
              value={chosen?.value ?? null}
              onValueChange={(value) => value && setEngine(value)}
              options={engines.map(({ model, label, isUsable }) => ({
                value: model.value,
                label,
                disabled: !isUsable,
                description: isUsable ? undefined : t("subtitles.transcribeAgain.notThisLanguage"),
              }))}
            />
          </div>

          {foundNothing && (
            <Notice tone="warning" icon={<Info />}>
              {t("subtitles.transcribeAgain.nothingFound")}
            </Notice>
          )}
          {isBusy && <Notice icon={<Info />}>{t("subtitles.transcribeAgain.busy")}</Notice>}
        </div>
      )}

      <DialogActions>
        {isRunning ? (
          <PillButton onClick={onStop}>
            <Square size={12} aria-hidden="true" className="fill-current" />
            {t("subtitles.transcribeAgain.stop")}
          </PillButton>
        ) : (
          <>
            <PillButton onClick={onClose}>{t("common.cancel")}</PillButton>
            <PillButton variant="action" disabled={isBusy || !chosen} onClick={() => chosen && void run(chosen)}>
              <AudioLines size={14} aria-hidden="true" />
              {t("subtitles.captionActions.transcribeAgain")}
            </PillButton>
          </>
        )}
      </DialogActions>
    </>
  );
}
