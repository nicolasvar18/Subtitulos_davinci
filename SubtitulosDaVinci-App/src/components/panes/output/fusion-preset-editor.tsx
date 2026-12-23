import * as React from "react";
import { AlertCircle, MonitorPlay } from "lucide-react";
import { useTranslation } from "react-i18next";

import { toast } from "@ui-sdk/react/toast";
import { FieldLabel, Input, Notice, PillButton, Spinner, Textarea } from "@/components/kit";
import {
    cancelPresetEdit,
    ensureCaptionPreviewDir,
    openPresetEdit,
    savePresetEdit,
    type PresetEditSaveResult,
} from "@/api/resolve-api";
import { usePresets } from "@/contexts/PresetsContext";
import { useSettingsStore } from "@/stores/settings-store";
import { errorCodeOf, isOffline } from "@/lib/error-codes";
import { errorLine } from "@/lib/explain-error";
import { storePresetPreview } from "@/lib/caption-previews";
import { beforeClosing } from "@/lib/closing";
import type { CaptionPreset } from "@/types";

interface FusionPresetEditorProps {
    /** Preset being edited, or `null` to start from the macro's defaults. */
    preset: CaptionPreset | null;
    onDone: () => void;
}

/** After "failed" there is nothing left in Resolve to save. */
type Phase = "opening" | "editing" | "saving" | "failed";

/**
 * Editing wrapper around Fusion.
 *
 * The caption's look is edited in Resolve, where the macro's own inspector
 * lives and where the animation actually plays. AutoSubs holds the clip open
 * for the whole session and keeps just the library concerns: what this style
 * is called, and whether to keep it.
 *
 * There is deliberately no "capture settings" step. The session stays live, so
 * Save reads the values whenever the user is ready.
 */
export function FusionPresetEditor({ preset, onDone }: FusionPresetEditorProps) {
    const { t } = useTranslation();
    const { createPreset, updatePreset, setPresetPreview } = usePresets();
    const updateSetting = useSettingsStore((s) => s.updateSetting);

    const [phase, setPhase] = React.useState<Phase>("opening");
    const [error, setError] = React.useState<string | null>(null);
    const [name, setName] = React.useState(preset?.name ?? "");
    const [description, setDescription] = React.useState(preset?.description ?? "");

    // The caption in Resolve belongs to this editor. Leaving it in any way but
    // with a save takes the caption out again, also while it is still opening:
    // Resolve gets the requests in the order they are made.
    const hasSessionRef = React.useRef(false);
    // What Resolve answered to a save that could not be stored here. Its
    // caption is gone by then, so another try uses this.
    const readRef = React.useRef<PresetEditSaveResult | null>(null);

    React.useEffect(() => {
        let hasLeft = false;
        // Not at once: in development React mounts twice, and the first time
        // is over before this runs.
        const timer = window.setTimeout(() => {
            hasSessionRef.current = true;
            openPresetEdit(preset?.macroSettings)
                .then(() => !hasLeft && setPhase("editing"))
                .catch((err) => {
                    console.error("Opening the style in Resolve failed:", err);
                    if (hasLeft) return;
                    setError(errorLine(err, t, t("captions.preset.errors.openFailed")));
                    setPhase("failed");
                });
        }, 0);

        const endSession = async () => {
            if (hasSessionRef.current) {
                hasSessionRef.current = false;
                await cancelPresetEdit().catch((err) => console.warn("Closing the style in Resolve failed:", err));
            }
            return true;
        };
        const stayOpen = beforeClosing(endSession);

        return () => {
            hasLeft = true;
            window.clearTimeout(timer);
            stayOpen();
            void endSession();
        };
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    /** The values as they are in Resolve now. Null when they could not be read, which is then on screen. */
    async function readStyle(): Promise<PresetEditSaveResult | null> {
        let exportDir: string | undefined;
        try {
            exportDir = await ensureCaptionPreviewDir();
        } catch (err) {
            console.warn("Preset preview directory unavailable:", err);
        }
        try {
            const result = await savePresetEdit(exportDir);
            hasSessionRef.current = false;
            return result;
        } catch (err) {
            console.error("Reading the style from Resolve failed:", err);
            setError(errorLine(err, t, t("captions.preset.errors.captureFailed")));
            // It is still open when Resolve was busy or didn't answer.
            setPhase(errorCodeOf(err) === "render_busy" || isOffline(err) ? "editing" : "failed");
            return null;
        }
    }

    async function handleSave() {
        const trimmed = name.trim();
        if (!trimmed) {
            setError(t("captions.preset.errors.nameRequired"));
            return;
        }

        setPhase("saving");
        setError(null);
        readRef.current ??= await readStyle();
        if (!readRef.current) return;
        const { settings, previewPath, previewError } = readRef.current;

        try {
            let id: string;
            if (preset) {
                id = preset.id;
                await updatePreset(id, { name: trimmed, description, macroSettings: settings });
            } else {
                id = (await createPreset(trimmed, settings, description)).id;
            }

            if (previewPath) {
                try {
                    await setPresetPreview(id, await storePresetPreview(id, previewPath));
                } catch (err) {
                    console.warn("Could not store preset preview:", err);
                }
            }
            if (previewError) {
                console.warn("Preset preview render failed:", previewError);
                toast.warning(t("captions.preset.previewFailed"), {
                    description: errorLine(previewError, t, "") || undefined,
                });
            }

            updateSetting("captionStyle", { source: "autosubs", presetId: id });
            onDone();
        } catch (err) {
            setError(errorLine(err, t, t("captions.preset.errors.saveFailed")));
            setPhase("editing");
        }
    }

    const busy = phase !== "editing";

    return (
        <div className="space-y-4">
            <h3 className="text-sm font-medium">
                {preset
                    ? t("captions.preset.editTitle")
                    : t("captions.preset.createTitle")}
            </h3>

            {error && (
                <Notice tone="destructive" icon={<AlertCircle />}>
                    {error}
                </Notice>
            )}

            {phase !== "failed" && (
                <div className="rounded-lg border bg-muted/40 p-5">
                    <div className="flex items-start gap-4">
                        <div className="shrink-0 rounded-md border bg-background p-2">
                            {busy ? (
                                <Spinner className="size-6 text-primary" />
                            ) : (
                                <MonitorPlay className="size-6 text-primary" />
                            )}
                        </div>
                        <div className="space-y-1">
                            <h4 className="text-sm font-medium">
                                {phase === "opening"
                                    ? t("captions.preset.phase.openingTitle")
                                    : phase === "saving"
                                      ? t("captions.preset.phase.savingTitle")
                                      : t("captions.preset.phase.editingTitle")}
                            </h4>
                            <p className="text-xs leading-relaxed text-muted-foreground">
                                {phase === "saving"
                                    ? t("captions.preset.phase.savingBody")
                                    : t("captions.preset.phase.editingBody")}
                            </p>
                        </div>
                    </div>
                </div>
            )}

            <div className="space-y-2">
                <FieldLabel htmlFor="preset-name-input">
                    {t("captions.preset.nameLabel")}
                </FieldLabel>
                <Input
                    id="preset-name-input"
                    autoFocus
                    value={name}
                    onChange={(e) => setName(e.target.value)}
                    placeholder={t("captions.preset.namePlaceholder")}
                    onKeyDown={(e) => {
                        if (e.key === "Enter" && !busy) void handleSave();
                    }}
                />
            </div>

            <div className="space-y-2">
                <FieldLabel htmlFor="preset-desc-input">
                    {t("captions.preset.descriptionLabel")}
                </FieldLabel>
                <Textarea
                    id="preset-desc-input"
                    value={description}
                    onChange={(e) => setDescription(e.target.value)}
                    placeholder={t("captions.preset.descriptionPlaceholder")}
                    rows={2}
                />
            </div>

            <div className="flex items-center justify-between gap-2">
                <PillButton
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={onDone}
                    disabled={phase === "saving"}
                >
                    {t("captions.preset.action.cancel")}
                </PillButton>
                <PillButton variant="action" type="button" onClick={handleSave} disabled={busy}>
                    {phase === "saving" && <Spinner className="size-3.5" />}
                    {phase === "saving"
                        ? t("captions.preset.action.saving")
                        : t("captions.preset.action.save")}
                </PillButton>
            </div>
        </div>
    );
}
