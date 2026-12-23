import type { DetectedLanguage, SegmentAsr, Subtitle } from '../types';
import { languageName } from './language-names.ts';

const ENGINE_NAMES: Record<string, string> = {
    parakeet: 'Parakeet',
    'whisper-base': 'Whisper',
};

export const engineName = (engine: string): string => ENGINE_NAMES[engine] ?? engine;

export interface Recognition {
    engine: string;
    language: string;
}

/** The engine and language that wrote most of the transcript, or null when it isn't known. */
export function mainRecognition(subtitles: Subtitle[]): Recognition | null {
    const seconds = new Map<string, number>();
    let main: Recognition | null = null;
    let most = -1;
    for (const { asr, start, end } of subtitles) {
        if (!asr) continue;
        const key = `${asr.engine}/${asr.language}`;
        const total = (seconds.get(key) ?? 0) + Math.max(0, Number(end) - Number(start));
        seconds.set(key, total);
        if (total > most) {
            most = total;
            main = { engine: asr.engine, language: asr.language };
        }
    }
    return main;
}

/** The engines that wrote the transcript and how many captions each, most first. */
export function enginesUsed(subtitles: Subtitle[]): Array<{ engine: string; captions: number }> {
    const counts = new Map<string, number>();
    for (const { asr } of subtitles) {
        if (asr) counts.set(asr.engine, (counts.get(asr.engine) ?? 0) + 1);
    }
    return [...counts]
        .map(([engine, captions]) => ({ engine, captions }))
        .sort((a, b) => b.captions - a.captions);
}

/** Whether a caption was recognised unlike most of the transcript, which is worth saying on it. */
export const isUnusual = (asr: SegmentAsr | undefined, main: Recognition | null): boolean =>
    !!asr && !!main && (asr.engine !== main.engine || asr.language !== main.language);

/** How sure the app is of something, as people read it: 0.98 is "98%". */
export const percentText = (ratio: number, uiLanguage: string): string =>
    new Intl.NumberFormat(uiLanguage, { style: 'percent', maximumFractionDigits: 0 }).format(
        Math.min(1, Math.max(0, ratio)),
    );

/** The languages heard that Parakeet doesn't know, so the small Whisper model wrote them. */
export const fallbackLanguages = (
    detected: DetectedLanguage[],
    parakeetKnows: (language: string) => boolean,
): string[] => detected.map(({ language }) => language).filter(language => !parakeetKnows(language));

const NAMED_LANGUAGES = 2;

/**
 * The languages of a transcript in a few words, with how sure the app is when
 * there is only one. Null when nothing is known about them.
 */
export function languageLine(
    detected: DetectedLanguage[],
    fallback: string | undefined,
    uiLanguage: string,
    countText: (count: number) => string,
): string | null {
    if (detected.length > NAMED_LANGUAGES) return countText(detected.length);
    if (detected.length > 1) return detected.map(({ language }) => languageName(language, uiLanguage)).join(', ');
    if (detected.length === 1) {
        const [{ language, confidence }] = detected;
        const name = languageName(language, uiLanguage);
        // A language the user fixed was not detected, so nothing says how sure it is.
        return confidence > 0 ? `${name} ${percentText(confidence, uiLanguage)}` : name;
    }
    return fallback && fallback !== 'auto' ? languageName(fallback, uiLanguage) : null;
}
