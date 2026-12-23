/// <reference lib="es2022.intl" />
import type { Subtitle } from '../types';

const graphemes = typeof Intl !== 'undefined' && 'Segmenter' in Intl
    ? new Intl.Segmenter(undefined, { granularity: 'grapheme' })
    : null;

/** Characters a viewer reads, counted as the formatter does: spaces count, line breaks don't. */
export function readingCharacters(text: string): number {
    const value = text.replace(/\n/g, '');
    if (!graphemes) return Array.from(value).length;
    let count = 0;
    for (const _part of graphemes.segment(value)) count++;
    return count;
}

/** Characters per second the caption asks a viewer to read. 0 when there is nothing to read. */
export function readingSpeed(subtitle: Pick<Subtitle, 'start' | 'end' | 'text'>): number {
    const characters = readingCharacters((subtitle.text ?? '').trim());
    if (characters === 0) return 0;
    const duration = Number(subtitle.end) - Number(subtitle.start);
    return duration > 0 ? characters / duration : Infinity;
}

/**
 * Whether the caption reads faster than `limit`. The formatter holds a caption
 * for exactly the time its text needs, so half a character of rounding room
 * keeps those from being reported.
 */
export function readsTooFast(subtitle: Pick<Subtitle, 'start' | 'end' | 'text'>, limit: number | undefined): boolean {
    return !!limit && limit > 0 && readingSpeed(subtitle) > limit + 0.5;
}
