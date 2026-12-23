import type { CustomFormat, FormatStyleId } from '../types';
import type { CaptionStyles, CaptionStyleValues } from './format-presets';

/**
 * The Custom preset: a style with the user's own line count, length or timing
 * on top. It is not a separate mode. Any such change makes the format Custom,
 * and it is saved so picking Custom later brings it back.
 */
const CUSTOM_FORMAT_KEYS = [
    'formatStyle',
    'textDensity',
    'maxLinesPerSubtitle',
    'customMaxCharsPerLine',
    'customMaxWordsPerLine',
    'customDensityUnit',
    'customTiming',
    'readingSpeed',
    'minCueDuration',
    'maxCueDuration',
    'minCueGap',
] as const satisfies readonly (keyof CustomFormat)[];

export function pickCustomFormat(format: CustomFormat): CustomFormat {
    return Object.fromEntries(CUSTOM_FORMAT_KEYS.map(key => [key, format[key]])) as unknown as CustomFormat;
}

/** Whether the format differs from its style. Without `styles` the line count can't be compared yet. */
export function isCustomFormat(format: CustomFormat, styles: Partial<CaptionStyles> | null): boolean {
    if (format.formatStyle === 'custom' || format.textDensity !== 'auto' || format.customTiming) return true;
    const values = styles?.[format.formatStyle];
    return !!values && values.maxLinesPerSubtitle !== format.maxLinesPerSubtitle;
}

/** A first Custom format: the current style's numbers, now the user's to change. */
export function customFromStyle(format: CustomFormat, values: CaptionStyleValues | null | undefined): CustomFormat {
    if (!values) return { ...pickCustomFormat(format), textDensity: 'custom', customTiming: true };
    return {
        ...pickCustomFormat(format),
        textDensity: 'custom',
        customTiming: true,
        maxLinesPerSubtitle: values.maxLinesPerSubtitle,
        customDensityUnit: values.customDensityUnit,
        ...(values.customDensityUnit === 'words'
            ? { customMaxWordsPerLine: values.amount }
            : { customMaxCharsPerLine: values.amount }),
        readingSpeed: values.readingSpeed,
        minCueDuration: values.minCueDuration,
        maxCueDuration: values.maxCueDuration,
        minCueGap: values.minCueGap,
    };
}

/** A saved Custom format, or null when it can't be used by this version. */
export function readCustomFormat(value: unknown, styles: readonly FormatStyleId[]): CustomFormat | null {
    if (!value || typeof value !== 'object') return null;
    const format = value as CustomFormat;
    const numbers = [
        format.maxLinesPerSubtitle,
        format.customMaxCharsPerLine,
        format.customMaxWordsPerLine,
        format.readingSpeed,
        format.minCueDuration,
        format.maxCueDuration,
        format.minCueGap,
    ];
    const usable = numbers.every(number => typeof number === 'number' && Number.isFinite(number) && number >= 0)
        && (format.formatStyle === 'custom' || styles.includes(format.formatStyle))
        && ['auto', 'less', 'standard', 'more', 'single', 'custom'].includes(format.textDensity)
        && ['chars', 'words'].includes(format.customDensityUnit)
        && typeof format.customTiming === 'boolean';
    return usable ? pickCustomFormat(format) : null;
}

/** The presets most people want, first. `social` is the one for vertical video. */
const MAIN_STYLES: readonly FormatStyleId[] = ['standard', 'youtube', 'social'];

export const orderedStyles = (ids: readonly FormatStyleId[]): FormatStyleId[] => [
    ...MAIN_STYLES.filter(id => ids.includes(id)),
    ...ids.filter(id => !MAIN_STYLES.includes(id)),
];
