import type { ReviewSpan, Speaker, Subtitle } from '../types';
import { isFlagged } from './asr-review.ts';
import { speakerIdBase, speakerIndexOf } from './speaker-label.ts';
import { findMatches, type TextSearchOptions } from './text-search.ts';

export interface CaptionFilter {
    query: string;
    search: TextSearchOptions;
    /** An index into the speakers, or null for all of them. */
    speaker: number | null;
    /** Only captions with something to check. */
    review: boolean;
}

/** Captions the filter lets through, as their positions in the transcript. */
export function filterCaptions(subtitles: Subtitle[], speakers: Speaker[], filter: CaptionFilter): number[] {
    const { query, search, speaker, review } = filter;
    const hasQuery = query.trim() !== '';
    const base = speakerIdBase(subtitles);
    const matching: number[] = [];
    subtitles.forEach((subtitle, index) => {
        const speakerAt = subtitle.speaker_id ? speakerIndexOf(subtitle.speaker_id, speakers.length, base) : null;
        if (speaker !== null && speakerAt !== speaker) return;
        if (review && !isFlagged(subtitle)) return;
        if (hasQuery && !findMatches(subtitle.text ?? '', query, search).length) {
            const name = speakerAt === null ? undefined : speakers[speakerAt]?.name;
            if (!name || !findMatches(name, query, search).length) return;
        }
        matching.push(index);
    });
    return matching;
}

export type ListItem =
    | { type: 'caption'; index: number }
    /** Speech without text, `span` being its position in the transcript's list of them. */
    | { type: 'gap'; span: number };

/**
 * What the list shows, in time order. The selected caption stays even when the
 * filter would hide it, so it doesn't vanish while it is being edited. Speech
 * without text only appears while reviewing.
 */
export function listItems(
    subtitles: Subtitle[],
    matching: number[],
    selected: number | null,
    gaps: ReviewSpan[],
): ListItem[] {
    const indexes = [...matching];
    if (selected !== null && subtitles[selected] && !indexes.includes(selected)) {
        const at = indexes.findIndex(index => index > selected);
        indexes.splice(at < 0 ? indexes.length : at, 0, selected);
    }
    const items: ListItem[] = [];
    let span = 0;
    for (const index of indexes) {
        while (span < gaps.length && gaps[span].start < Number(subtitles[index].start)) {
            items.push({ type: 'gap', span: span++ });
        }
        items.push({ type: 'caption', index });
    }
    while (span < gaps.length) items.push({ type: 'gap', span: span++ });
    return items;
}
