import { RefreshCw, Sparkles, Type } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Label, PillButton, RadioCards, Spinner } from "@/components/kit";
import { PresetGallery } from "@/components/panes/output/preset-gallery";
import type { CaptionPresetActions } from "@/components/panes/output/use-caption-presets";
import type { ResolveTemplatesState } from "@/components/panes/output/use-resolve-templates";
import { useSettingsStore } from "@/stores/settings-store";
import type { CaptionPreset, CaptionStyle } from "@/types";

interface CaptionStyleSectionProps {
    captionStyle: CaptionStyle;
    presets: CaptionPresetActions;
    templates: ResolveTemplatesState;
    isConnected: boolean;
    /** Opens the Fusion editor. `null` means "start from the macro defaults". */
    onEditPreset: (preset: CaptionPreset | null) => void;
}

/**
 * The caption style picker: two mutually exclusive sources, then the detail
 * for whichever is chosen.
 *
 * The sources used to be two adjacent lists distinguished only by their group
 * heading, which said where each came from but never what you got. Picking a
 * source first makes the choice explicit, and leaves one obvious place to say
 * what the difference actually is.
 */
export function CaptionStyleSection({
    captionStyle,
    presets,
    templates,
    isConnected,
    onEditPreset,
}: CaptionStyleSectionProps) {
    const { t } = useTranslation();
    const updateSetting = useSettingsStore((s) => s.updateSetting);

    const source = captionStyle.source;
    const macroMissing = templates.loaded && !templates.hasAutoSubsTemplate;

    const selectAutoSubs = () => {
        if (source === "autosubs") return;
        const fallback = presets.presets[0];
        if (!fallback) return;
        presets.select(fallback.id);
    };

    const selectResolve = () => {
        if (source === "resolve") return;
        const first = templates.templates[0];
        updateSetting("captionStyle", {
            source: "resolve",
            templateName: first?.value ?? "",
        });
    };

    return (
        <section className="space-y-3">
            <Label className="flex pl-1">{t("captions.style.label")}</Label>

            <RadioCards<CaptionStyle["source"]>
                aria-label={t("captions.style.label")}
                value={source}
                onValueChange={(next) => (next === "autosubs" ? selectAutoSubs() : selectResolve())}
                options={[
                    {
                        value: "autosubs",
                        label: (
                            <>
                                <Sparkles className="size-4" aria-hidden="true" />
                                {t("captions.style.autosubs.name")}
                            </>
                        ),
                        description: macroMissing
                            ? t("captions.style.autosubs.unavailable")
                            : t("captions.style.autosubs.description"),
                        disabled: macroMissing,
                    },
                    {
                        value: "resolve",
                        label: (
                            <>
                                <Type className="size-4" aria-hidden="true" />
                                {t("captions.style.resolve.name")}
                            </>
                        ),
                        description: t("captions.style.resolve.description"),
                    },
                ]}
            />

            {source === "autosubs" ? (
                <PresetGallery
                    presets={presets}
                    selectedPresetId={captionStyle.presetId}
                    isConnected={isConnected}
                    onEditPreset={onEditPreset}
                />
            ) : (
                <ResolveTemplateList
                    state={templates}
                    selectedTemplate={captionStyle.templateName}
                    onSelect={(templateName) =>
                        updateSetting("captionStyle", { source: "resolve", templateName })
                    }
                />
            )}
        </section>
    );
}

// ----------------------------------------------------------------------------

function ResolveTemplateList({
    state,
    selectedTemplate,
    onSelect,
}: {
    state: ResolveTemplatesState;
    selectedTemplate: string;
    onSelect: (templateName: string) => void;
}) {
    const { t } = useTranslation();
    const { templates, loading, loaded, error, refresh } = state;

    if (loading) {
        return (
            <div className="flex items-center gap-2 px-1 py-3 text-xs text-muted-foreground">
                <Spinner className="size-3.5" />
                <span>{t("captions.style.loading")}</span>
            </div>
        );
    }

    if (error) {
        return (
            <div className="space-y-2 px-1 py-3">
                <p className="text-xs text-muted-foreground">{error}</p>
                <PillButton type="button" variant="outline" size="sm" onClick={refresh}>
                    <RefreshCw className="size-3.5" />
                    {t("captions.style.refresh")}
                </PillButton>
            </div>
        );
    }

    return (
        <div className="space-y-2">
            {loaded && templates.length === 0 ? (
                <p className="px-1 py-3 text-xs text-muted-foreground">
                    {t("captions.style.noTemplates")}
                </p>
            ) : (
                <RadioCards
                    size="sm"
                    aria-label={t("captions.style.resolve.name")}
                    value={selectedTemplate || null}
                    onValueChange={onSelect}
                    options={templates}
                />
            )}
            <PillButton
                type="button"
                variant="ghost"
                size="sm"
                className="gap-1.5 px-1.5 font-normal text-muted-foreground hover:text-foreground"
                onClick={refresh}
            >
                <RefreshCw className="size-3.5" />
                {t("captions.style.refresh")}
            </PillButton>
        </div>
    );
}
