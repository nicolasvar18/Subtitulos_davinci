import { Globe } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle, PillButton, Select } from "@/components/kit";
import { ScriptMenuPath } from "@/components/shared/menu-path";
import { useAdobe } from "@/contexts/AdobeContext";
import { useResolve } from "@/contexts/ResolveContext";
import { initI18n, normalizeUiLanguage } from "@/i18n";
import { uiLanguages } from "@/lib/languages";
import { useSettingsStore } from "@/stores/settings-store";

/**
 * The first start: the app's language, and how to connect Resolve. What is
 * spoken is found automatically, so nothing here asks about it.
 */
export function GettingStartedOverlay() {
  const uiLanguage = useSettingsStore((s) => s.uiLanguage);
  const onboardingCompleted = useSettingsStore((s) => s.onboardingCompleted);
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const isHydrated = useSettingsStore((s) => s.isHydrated);
  const { t } = useTranslation();
  const { timelineInfo: resolveTimeline } = useResolve();
  const { isConnected: isPremiereConnected } = useAdobe();

  const isEditorConnected = resolveTimeline.timelineId !== "" || isPremiereConnected;
  if (!isHydrated || onboardingCompleted) return null;

  return (
    <Dialog open>
      <DialogContent closeButton={false} data-region="getting-started" className="gap-5 p-8">
        <DialogHeader className="items-center text-center">
          <span className="mb-2 flex size-16 items-center justify-center rounded-full bg-purple-100 dark:bg-purple-900/30">
            <Globe aria-hidden="true" className="size-8 text-purple-600 dark:text-purple-400" />
          </span>
          <DialogTitle className="!pe-0">{t("gettingStarted.title")}</DialogTitle>
          <DialogDescription>{t("gettingStarted.description")}</DialogDescription>
        </DialogHeader>

        <Select
          size="lg"
          className="w-full"
          aria-label={t("settings.uiLanguage.title")}
          value={normalizeUiLanguage(uiLanguage)}
          onValueChange={(value) => {
            const language = normalizeUiLanguage(value);
            updateSetting("uiLanguage", language);
            initI18n(language);
          }}
          options={uiLanguages}
        />

        {!isEditorConnected && (
          <div className="flex flex-col gap-1.5 rounded-[18px] border bg-slab px-4 py-3 text-sm">
            <span className="text-muted-foreground">{t("gettingStarted.resolveNote")}</span>
            <ScriptMenuPath />
          </div>
        )}

        <PillButton variant="action" size="lg" onClick={() => updateSetting("onboardingCompleted", true)}>
          {t("gettingStarted.continue")}
        </PillButton>
      </DialogContent>
    </Dialog>
  );
}
