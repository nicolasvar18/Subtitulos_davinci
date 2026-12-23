import * as React from "react";
import { ChevronLeft } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Label, PillButton, RadioCards, ScrollArea } from "@/components/kit";
import { SpeakerChips } from "@/components/panes/output/speaker-chips";
import { CaptionStyleSection } from "@/components/panes/output/caption-style-section";
import type { CaptionPresetActions } from "@/components/panes/output/use-caption-presets";
import type { ResolveTemplatesState } from "@/components/panes/output/use-resolve-templates";
import { useSpeakerTracks } from "@/hooks/use-speaker-tracks";
import { useSettingsStore } from "@/stores/settings-store";
import type { OutputSection } from "@/stores/output-panel-store";
import { cn } from "@/lib/utils";
import type { CaptionPreset, CaptionStyle, InsertMode, Speaker } from "@/types";

interface OutputSheetProps {
  closing: boolean;
  isConnected: boolean;
  /** The two ways of adding captions, and their style, are Resolve's. Adobe has one way and no styles. */
  isResolve: boolean;
  focusSection: OutputSection | null;
  onFocusHandled: () => void;
  /** Omitted where a surrounding header already leads back. */
  onBack?: () => void;
  speakers: Speaker[];
  onSpeakerChange: (index: number, speaker: Speaker) => void;
  captionStyle: CaptionStyle;
  presets: CaptionPresetActions;
  templates: ResolveTemplatesState;
  onEditPreset: (preset: CaptionPreset | null) => void;
}

/**
 * The output configuration surface: a distinct sheet over the transcript
 * rather than a silent replacement of it, so the header names where you are
 * and how to get back.
 */
export function OutputSheet({
  closing,
  isConnected,
  isResolve,
  focusSection,
  onFocusHandled,
  onBack,
  speakers,
  onSpeakerChange,
  captionStyle,
  presets,
  templates,
  onEditPreset,
}: OutputSheetProps) {
  const { t } = useTranslation();
  const insertMode = useSettingsStore((s) => s.insertMode);
  const updateSetting = useSettingsStore((s) => s.updateSetting);
  const offerTrack = useSpeakerTracks();

  const sheetRef = React.useRef<HTMLDivElement>(null);
  const modeRef = React.useRef<HTMLElement>(null);
  const styleRef = React.useRef<HTMLDivElement>(null);
  const speakersRef = React.useRef<HTMLElement>(null);

  React.useEffect(() => {
    if (!focusSection) return;
    const sections = { mode: modeRef, style: styleRef, speakers: speakersRef };
    sections[focusSection].current?.scrollIntoView({ block: "start", behavior: "smooth" });
    onFocusHandled();
  }, [focusSection, onFocusHandled]);

  // The row that opens this goes away with the focus on it.
  React.useEffect(() => {
    if (document.activeElement !== document.body) return;
    sheetRef.current?.querySelector<HTMLElement>('button:not([tabindex="-1"])')?.focus({ preventScroll: true });
  }, []);

  return (
    <div
      ref={sheetRef}
      data-region="output-sheet"
      className={cn(
        "absolute inset-0 z-10 flex flex-col bg-background duration-200",
        closing
          ? "animate-out fade-out slide-out-to-bottom-2"
          : "animate-in fade-in slide-in-from-bottom-2",
      )}
    >
      <ScrollArea className="min-h-0 flex-1">
        <div className="px-4 pb-4 pt-2">
          {onBack && (
            <PillButton size="sm"
              type="button"
              variant="ghost"
              className="-ml-1.5 mb-2 gap-1 px-1.5 text-xs font-medium text-muted-foreground hover:text-foreground"
              onClick={onBack}
            >
              <ChevronLeft className="size-4" />
              {t("common.back")}
            </PillButton>
          )}

          <div className="space-y-4">
            {!isConnected && (
              <p className="px-1 text-xs text-muted-foreground">
                {t("captions.notConnected")}
              </p>
            )}

            {isResolve && (
              <section ref={modeRef} className="space-y-1.5">
                <Label className="flex pl-1">{t("captions.mode.label")}</Label>
                <RadioCards<InsertMode>
                  aria-label={t("captions.mode.label")}
                  value={insertMode}
                  onValueChange={(value) => updateSetting("insertMode", value)}
                  options={[
                    {
                      value: "textplus",
                      label: t("captions.mode.textplus.name"),
                      description: t("captions.mode.textplus.description"),
                    },
                    {
                      value: "native",
                      label: t("captions.mode.native.name"),
                      description: t("captions.mode.native.description"),
                    },
                  ]}
                />
                <p className="px-1 text-xs text-muted-foreground">{t("captions.mode.newTrack")}</p>
              </section>
            )}

            {speakers.length > 1 && (
              <section ref={speakersRef} className="space-y-1.5">
                <Label className="flex pl-1">
                  {t("captions.speakers.label", { count: speakers.length })}
                </Label>
                <SpeakerChips
                  speakers={speakers}
                  onSpeakerChange={onSpeakerChange}
                  offerTrack={offerTrack}
                />
              </section>
            )}

            {/* Style last: it is the only section that grows, so it owns the
                page scroll instead of fighting a nested one. */}
            {isResolve && insertMode === "textplus" && (
              <div ref={styleRef}>
                <CaptionStyleSection
                  captionStyle={captionStyle}
                  presets={presets}
                  templates={templates}
                  isConnected={isConnected}
                  onEditPreset={onEditPreset}
                />
              </div>
            )}
          </div>
        </div>
      </ScrollArea>
    </div>
  );
}
