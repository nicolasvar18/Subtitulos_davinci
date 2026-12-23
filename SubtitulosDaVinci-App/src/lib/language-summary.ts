import type { Model, Settings } from '../types';
import { languageChoice } from './language-options.ts';
import { languageName } from './language-names.ts';
import { willTranslate } from './translation.ts';

type Translate = (key: string, values?: Record<string, unknown>) => string;

const NAMED_LANGUAGES = 2;

/** What the language control is set to, short enough for a button. */
export function languageSummary(
    settings: Pick<Settings, 'language' | 'languageMode' | 'allowedLanguages'>,
    model: Pick<Model, 'value'> | undefined,
    t: Translate,
    uiLanguage: string,
): string {
    const auto = t('actionBar.common.auto');
    if (settings.language !== 'auto') return languageName(settings.language, uiLanguage);
    if (model?.value !== 'auto') return auto;
    const choice = languageChoice(settings);
    if (choice === 'list' && settings.allowedLanguages.length > 0) {
        const allowed = settings.allowedLanguages;
        const listed = allowed.length <= NAMED_LANGUAGES
            ? allowed.map(code => languageName(code, uiLanguage)).join(', ')
            : t('actionBar.language.count', { count: allowed.length });
        return `${auto} · ${listed}`;
    }
    return `${auto} · ${t(choice === 'single' ? 'actionBar.language.shortSingle' : 'actionBar.language.shortMulti')}`;
}

/** The language a run translates into, or null when it keeps the spoken one. */
export function translationSummary(
    settings: Pick<Settings, 'translate' | 'targetLanguage' | 'language'>,
    model: Pick<Model, 'value' | 'engine' | 'languageSupport'> | undefined,
    uiLanguage: string,
): string | null {
    return willTranslate(settings, model) ? languageName(settings.targetLanguage, uiLanguage) : null;
}
