import { languages } from './languages.ts';

const displayNames = new Map<string, Intl.DisplayNames | null>();

function namesIn(uiLanguage: string): Intl.DisplayNames | null {
    if (!displayNames.has(uiLanguage)) {
        let names: Intl.DisplayNames | null = null;
        try {
            names = new Intl.DisplayNames([uiLanguage], { type: 'language', fallback: 'none' });
        } catch {
            // The list's own English names below still work.
        }
        displayNames.set(uiLanguage, names);
    }
    return displayNames.get(uiLanguage) ?? null;
}

const englishName = (code: string): string => languages.find(language => language.value === code)?.label ?? code;

/** A language's name in the app's language, capitalised because it stands on its own in lists. */
export function languageName(code: string, uiLanguage: string): string {
    let name: string | undefined;
    try {
        name = namesIn(uiLanguage)?.of(code);
    } catch {
        // `of` throws for text that is not a language code at all.
    }
    const shown = name ?? englishName(code);
    const [first = ''] = shown;
    return first.toLocaleUpperCase(uiLanguage) + shown.slice(first.length);
}

export interface LanguageOption {
    value: string;
    label: string;
    /** What else finds it in a search: its code and its name in English and in itself. */
    keywords: string[];
}

const folded = (text: string) => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

/**
 * Whether a word in one of the language's names starts with what was typed.
 * Enter takes the first match, so "ing" must not offer Cingalés before Inglés.
 */
export function matchesLanguage({ label, keywords = [] }: Pick<LanguageOption, 'label'> & { keywords?: string[] }, query: string): boolean {
    const wanted = ` ${folded(query.trim())}`;
    return [label, ...keywords].some(name => ` ${folded(name).replace(/[^\p{L}]+/gu, ' ')}`.includes(wanted));
}

/** Every language a model can be told to expect, in the order of the app's language. */
export function languageOptions(uiLanguage: string, codes?: readonly string[]): LanguageOption[] {
    const values = codes ?? languages.map(language => language.value).filter(value => value !== 'auto');
    const order = new Intl.Collator(uiLanguage);
    return values
        .map(value => ({
            value,
            label: languageName(value, uiLanguage),
            keywords: [value, englishName(value), languageName(value, value)],
        }))
        .sort((a, b) => order.compare(a.label, b.label));
}
