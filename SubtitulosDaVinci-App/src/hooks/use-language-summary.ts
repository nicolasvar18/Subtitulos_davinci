import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { languageSummary, translationSummary } from "@/lib/language-summary";
import { withImportedModels } from "@/lib/models";
import { useSettingsStore } from "@/stores/settings-store";

/** What the next run will listen for, and the language it translates into, if any. */
export function useLanguageSummary(): { source: string; target: string | null } {
  const { t, i18n } = useTranslation();
  const settings = useSettingsStore(
    useShallow((s) => ({
      language: s.language,
      languageMode: s.languageMode,
      allowedLanguages: s.allowedLanguages,
      translate: s.translate,
      targetLanguage: s.targetLanguage,
    })),
  );
  const index = useSettingsStore((s) => s.model);
  const importedModels = useSettingsStore((s) => s.importedModels);
  const model = withImportedModels(importedModels)[index];
  return {
    source: languageSummary(settings, model, t, i18n.language),
    target: translationSummary(settings, model, i18n.language),
  };
}
