import { useTranslation } from "react-i18next";
import { Slab } from "@/components/kit";
import { useSettingsStore } from "@/stores/settings-store";
import { useLanguageSummary } from "@/hooks/use-language-summary";
import { isCustomFormat } from "@/lib/custom-format";
import { modelLabel } from "@/lib/models";
import { willTranslate } from "@/lib/translation";
import type { Model } from "@/types";

interface RunSummaryCardProps {
  modelsState: Model[];
  selectedModelIndex: number;
}

export function RunSummaryCard({
  modelsState,
  selectedModelIndex,
}: RunSummaryCardProps) {
  const summary = useRunSummary(modelsState, selectedModelIndex);

  return (
    <Slab data-region="setup-run-summary" className="z-50 rounded-2xl p-3">
      <div className="min-w-0 rounded-2xl border bg-muted/35 px-3.5 py-3">
        <p className="text-sm font-medium leading-relaxed">{summary}</p>
      </div>
    </Slab>
  );
}

function useRunSummary(
  modelsState: Model[],
  selectedModelIndex: number,
): string {
  const { t } = useTranslation();
  const audioInputMode = useSettingsStore((s) => s.audioInputMode);
  const translates = useSettingsStore((s) => willTranslate(s, modelsState[selectedModelIndex]));
  const { source, target } = useLanguageSummary();
  const enableDiarize = useSettingsStore((s) => s.enableDiarize);
  const maxSpeakers = useSettingsStore((s) => s.maxSpeakers);
  const formatStyle = useSettingsStore((s) => (isCustomFormat(s, null) ? "custom" : s.formatStyle));
  const textCase = useSettingsStore((s) => s.textCase);
  const enableGpu = useSettingsStore((s) => s.enableGpu);
  const enableDTW = useSettingsStore((s) => s.enableDTW);
  const enableForcedAlignment = useSettingsStore((s) => s.enableForcedAlignment);
  const removePunctuation = useSettingsStore((s) => s.removePunctuation);

  const sourceModeLabel =
    audioInputMode === "timeline"
      ? t("actionBar.mode.timeline")
      : t("actionBar.mode.fileInput");

  const selectedModel = modelsState[selectedModelIndex];
  const selectedModelLabel = selectedModel ? modelLabel(selectedModel, t) : "";

  const languageSummary = target ? `${source} → ${target}` : source;

  const diarizeLabel = enableDiarize
    ? maxSpeakers === null
      ? t("actionBar.common.auto")
      : maxSpeakers
    : t("actionBar.common.off");

  const textCaseLabel =
    textCase !== "none"
      ? t(`actionBar.format.textCase.${textCase === "titlecase" ? "titleCase" : textCase}`)
      : "";

  // Forced alignment replaces DTW in the engine, so only one of them is ever
  // really in play — don't advertise both.
  const willUseForcedAlignment = enableForcedAlignment && !translates;
  const willUseDtw = enableDTW && !willUseForcedAlignment;

  const gpuLabel = enableGpu ? t("settings.gpu.title") : "";
  const dtwLabel = willUseDtw ? t("settings.dtw.title") : "";
  const punctuationLabel = removePunctuation
    ? t("actionBar.format.removePunctuationTitle")
    : "";

  const summaryParts: (string | number)[] = [
    sourceModeLabel,
    selectedModelLabel,
    languageSummary,
  ];

  if (enableDiarize) {
    summaryParts.push(`${t("actionBar.speakers.title")}: ${diarizeLabel}`);
  }
  summaryParts.push(t(`format.style.${formatStyle}`));
  if (enableGpu) {
    summaryParts.push(gpuLabel);
  }
  if (willUseForcedAlignment) {
    summaryParts.push(t("settings.forcedAlignment.summary"));
  }
  if (willUseDtw) {
    summaryParts.push(dtwLabel);
  }
  if (textCase !== "none") {
    summaryParts.push(textCaseLabel);
  }
  if (removePunctuation) {
    summaryParts.push(punctuationLabel);
  }

  return summaryParts.join(" · ");
}
