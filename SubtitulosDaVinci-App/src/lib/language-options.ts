import type { AutoLanguageMode, Settings } from '../types';

/** What the language control of the automatic model is set to. */
export type LanguageChoice = 'single' | 'multi' | 'list' | 'fixed';
export const LANGUAGE_CHOICES: readonly LanguageChoice[] = ['single', 'multi', 'list', 'fixed'];

export type LanguageSettings = Pick<Settings, 'language' | 'languageMode' | 'allowedLanguages'>;

export const languageChoice = (settings: LanguageSettings): LanguageChoice =>
    settings.language !== 'auto' ? 'fixed' : settings.languageMode;

/**
 * The language part of a run's options. Only the automatic model reads the
 * mode and the allowed languages, so other models get what they always did.
 */
export function toLanguageOptions(
    settings: LanguageSettings,
    automaticModel: boolean,
): { lang: string; languageMode?: 'single' | 'multi'; allowedLanguages?: string[] } {
    if (!automaticModel) return { lang: settings.language };
    if (settings.language !== 'auto') {
        return { lang: settings.language, languageMode: 'single', allowedLanguages: [] };
    }
    if (settings.languageMode !== 'list') {
        return { lang: 'auto', languageMode: settings.languageMode, allowedLanguages: [] };
    }
    const allowed = [...new Set(settings.allowedLanguages)];
    // A list of one leaves nothing to detect.
    if (allowed.length === 1) return { lang: allowed[0], languageMode: 'single', allowedLanguages: [] };
    return { lang: 'auto', languageMode: 'multi', allowedLanguages: allowed };
}

export const isAutoLanguageMode = (value: unknown): value is AutoLanguageMode =>
    value === 'single' || value === 'multi' || value === 'list';
