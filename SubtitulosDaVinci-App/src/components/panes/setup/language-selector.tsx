import * as React from "react"
import { Globe, Languages } from "lucide-react"
import { useShallow } from "zustand/react/shallow"
import { Dot, PillButton, RadioCards, Segmented, Switch } from "@/components/kit"
import { LanguageList } from "@/components/shared/language-list"
import { useSettingsStore } from "@/stores/settings-store"
import { LANGUAGE_CHOICES, languageChoice, type LanguageChoice } from "@/lib/language-options"
import { translationTargets, willTranslate } from "@/lib/translation"
import { isAutoModel, models, modelSupportsLanguage, withImportedModels } from "@/lib/models"
import { useTranslation } from "react-i18next"
import type { Model } from "@/types"

export function LanguageSelector() {
    const model = useSettingsStore((s) => s.model)
    const importedModels = useSettingsStore((s) => s.importedModels)
    const currentModel = withImportedModels(importedModels)[model]
    return isAutoModel(currentModel)
        ? <AutomaticLanguage />
        : <ModelLanguage model={currentModel} />
}

/** How the automatic model finds out which languages are spoken. */
function AutomaticLanguage() {
    const { t, i18n } = useTranslation()
    const settings = useSettingsStore(
        useShallow((s) => ({
            language: s.language,
            languageMode: s.languageMode,
            allowedLanguages: s.allowedLanguages,
        })),
    )
    const updateSetting = useSettingsStore((s) => s.updateSetting)
    const choice = languageChoice(settings)
    const { allowedLanguages } = settings
    // The language to go back to when the user tries other choices first.
    const lastFixed = React.useRef(settings.language)

    const choose = (next: LanguageChoice) => {
        if (settings.language !== "auto") lastFixed.current = settings.language
        if (next === "fixed") {
            updateSetting("language", lastFixed.current === "auto" ? i18n.language : lastFixed.current)
            return
        }
        updateSetting("language", "auto")
        updateSetting("languageMode", next)
    }

    return (
        <div data-region="language-automatic" className="flex flex-col">
            <RadioCards<LanguageChoice>
                size="sm"
                className="p-2.5"
                aria-label={t("actionBar.language.title")}
                value={choice}
                onValueChange={choose}
                options={LANGUAGE_CHOICES.map((value) => ({
                    value,
                    label: t(`actionBar.language.choice.${value}.title`),
                    description: t(`actionBar.language.choice.${value}.description`),
                }))}
            />
            {choice === "fixed" && (
                <LanguageList
                    className="max-h-[230px] border-t"
                    selected={[settings.language]}
                    onPick={(code) => updateSetting("language", code)}
                />
            )}
            {choice === "list" && (
                <>
                    <p role="status" className="border-t px-4 pt-3 text-xs text-muted-foreground">
                        {allowedLanguages.length === 0
                            ? t("actionBar.language.listEmpty")
                            : t("actionBar.language.count", { count: allowedLanguages.length })}
                    </p>
                    <LanguageList
                        className="max-h-[230px]"
                        selected={allowedLanguages}
                        onPick={(code) =>
                            updateSetting(
                                "allowedLanguages",
                                allowedLanguages.includes(code)
                                    ? allowedLanguages.filter((allowed) => allowed !== code)
                                    : [...allowedLanguages, code],
                            )
                        }
                    />
                </>
            )}
        </div>
    )
}

// Omni-ASR knows 1600+ languages, many more than the list, so a language that
// isn't listed is a cue to use it and let it find out.
const omniAsrIndex = models.findIndex((m) => m.value === "omni-asr-1b-ctc")

/** The language control of every other model, and what it can translate into. */
function ModelLanguage({ model }: { model: Model | undefined }) {
    const { t } = useTranslation()
    const settings = useSettingsStore(
        useShallow((s) => ({ language: s.language, targetLanguage: s.targetLanguage, translate: s.translate })),
    )
    const updateSetting = useSettingsStore((s) => s.updateSetting)
    const [tab, setTab] = React.useState<"source" | "translate">("source")
    const inputRef = React.useRef<HTMLInputElement>(null)
    const targets = translationTargets(model, settings.language)
    const translates = willTranslate(settings, model)
    const showTranslation = targets.length > 0 && tab === "translate"

    React.useEffect(() => {
        const timer = setTimeout(() => {
            inputRef.current?.focus()
            inputRef.current?.select()
        }, 50)
        return () => clearTimeout(timer)
    }, [tab])

    const switchTranslation = (on: boolean) => {
        if (on && !targets.includes(settings.targetLanguage)) updateSetting("targetLanguage", targets[0])
        updateSetting("translate", on)
    }

    return (
        <div data-region="language-model">
            {showTranslation ? (
                <LanguageList
                    key="translate"
                    inputRef={inputRef}
                    className="max-h-[280px] rounded-b-none"
                    codes={targets}
                    searchLabel={t("actionBar.language.searchTargetPlaceholder")}
                    selected={translates ? [settings.targetLanguage] : []}
                    onPick={(code) => {
                        updateSetting("targetLanguage", code)
                        updateSetting("translate", true)
                    }}
                    endControl={
                        <Switch
                            aria-label={t("actionBar.language.translate")}
                            checked={translates}
                            onCheckedChange={switchTranslation}
                        />
                    }
                />
            ) : (
                <LanguageList
                    key="source"
                    inputRef={inputRef}
                    className="max-h-[280px] rounded-b-none"
                    withAuto
                    selected={[settings.language]}
                    onPick={(code) => updateSetting("language", code)}
                    dimmed={(code) => Boolean(model) && !modelSupportsLanguage(model!, code)}
                    notFound={omniAsrIndex !== -1 && (
                        <>
                            <p className="mt-1 text-xs text-muted-foreground">
                                {t("actionBar.language.notListedHint")}
                            </p>
                            <PillButton
                                variant="outline"
                                size="sm"
                                className="mt-2"
                                onClick={() => {
                                    updateSetting("language", "auto")
                                    updateSetting("model", omniAsrIndex)
                                }}
                            >
                                {t("actionBar.language.useOmniAsr")}
                            </PillButton>
                        </>
                    )}
                />
            )}
            {targets.length > 0 && (
                <div className="border-t p-2">
                    <Segmented
                        aria-label={t("actionBar.language.title")}
                        value={showTranslation ? "translate" : "source"}
                        onValueChange={setTab}
                        options={[
                            {
                                value: "source",
                                label: (
                                    <span className="inline-flex items-center gap-1.5">
                                        <Globe aria-hidden="true" />
                                        {t("actionBar.language.source")}
                                    </span>
                                ),
                            },
                            {
                                value: "translate",
                                label: (
                                    <span className="inline-flex items-center gap-1.5">
                                        <Languages aria-hidden="true" />
                                        {t("actionBar.language.translate")}
                                        {translates && <Dot />}
                                    </span>
                                ),
                            },
                        ]}
                    />
                </div>
            )}
        </div>
    )
}
