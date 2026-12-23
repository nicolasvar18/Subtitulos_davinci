import type { Subtitle, Word } from '../types';
import { mergeAsr } from './asr-review.ts';
import { matchWords, usesWordSpaces } from './subtitle-edits.ts';

/** Shortest span an added caption gets before it borrows time from a neighbour. */
export const MIN_INSERTED_DURATION = 0.5;
/** Span of a caption added after the last one, where no neighbour bounds it. */
export const TAIL_INSERTED_DURATION = 2;

const reindex = (subtitles: Subtitle[]) => subtitles.map((cue, id) => ({ ...cue, id }));

/**
 * Choose the span for a caption added after `current`:
 * 1. the gap before `next`, when it lasts at least MIN_INSERTED_DURATION;
 * 2. otherwise the silence between `current`'s last word and `next`'s first
 *    word, trimming both cues to it, when that lasts long enough;
 * 3. otherwise the second half of `current`, up to where `next` starts.
 * Returns null when `next` starts no later than `current`, leaving no room.
 */
function insertedSpan(current: Subtitle, next: Subtitle | undefined) {
    const start = Number(current.start);
    const end = Number(current.end);
    if (!next) {
        return { start: end, end: end + TAIL_INSERTED_DURATION, currentEnd: end, nextStart: undefined };
    }
    const nextStart = Number(next.start);
    if (nextStart - end >= MIN_INSERTED_DURATION) {
        return { start: end, end: nextStart, currentEnd: end, nextStart };
    }

    const lastWord = current.words?.[current.words.length - 1];
    const firstWord = next.words?.[0];
    const from = Math.min(end, Math.max(start, lastWord ? Number(lastWord.end) : end));
    const to = Math.max(nextStart, Math.min(Number(next.end), firstWord ? Number(firstWord.start) : nextStart));
    if (to - from >= MIN_INSERTED_DURATION) {
        return { start: from, end: to, currentEnd: from, nextStart: to };
    }

    const limit = Math.min(end, nextStart);
    if (limit <= start) return null;
    const middle = (start + limit) / 2;
    return { start: middle, end: limit, currentEnd: middle, nextStart };
}

/**
 * Insert an empty caption after `index`, following `insertedSpan`. Words stay
 * on the captions that own them. Returns the input unchanged when there is
 * no room for a caption.
 */
export function insertCaptionAfter(subtitles: Subtitle[], index: number): Subtitle[] {
    const current = subtitles[index];
    if (!current) return subtitles;
    const next = subtitles[index + 1];
    const span = insertedSpan(current, next);
    if (!span) return subtitles;

    const result = [...subtitles];
    result[index] = { ...current, end: span.currentEnd };
    if (next && span.nextStart !== undefined) {
        result[index + 1] = { ...next, start: span.nextStart };
    }
    result.splice(index + 1, 0, {
        id: 0,
        start: span.start,
        end: span.end,
        text: '',
        words: [],
        speaker_id: current.speaker_id ?? next?.speaker_id,
    });
    return reindex(result);
}

/** Shortest free time worth a caption of its own. */
const MIN_FREE_DURATION = 0.2;

/**
 * Insert an empty caption over a stretch of speech that has no text. It takes
 * the time its neighbours leave free there, or a place after the caption
 * before it when they leave none. Returns null when it doesn't fit at all.
 */
export function insertCaptionAt(
    subtitles: Subtitle[],
    start: number,
    end: number,
): { subtitles: Subtitle[]; selectedIndex: number } | null {
    const following = subtitles.findIndex(cue => (Number(cue.start) + Number(cue.end)) / 2 > (start + end) / 2);
    const at = following < 0 ? subtitles.length : following;
    const previous = subtitles[at - 1];
    const next = subtitles[at];
    const from = Math.max(0, start, previous ? Number(previous.end) : 0);
    const to = Math.min(end, next ? Number(next.start) : Infinity);
    if (to - from < MIN_FREE_DURATION) {
        const result = insertCaptionAfter(subtitles, at - 1);
        return result === subtitles ? null : { subtitles: result, selectedIndex: at };
    }
    const speaker = previous?.speaker_id ?? next?.speaker_id;
    const caption: Subtitle = {
        id: 0,
        start: from,
        end: to,
        text: '',
        words: [],
        ...(speaker ? { speaker_id: speaker } : {}),
    };
    return { subtitles: reindex([...subtitles.slice(0, at), caption, ...subtitles.slice(at)]), selectedIndex: at };
}

export type DeleteCaptionResult =
    | { ok: true; subtitles: Subtitle[]; selectedIndex: number }
    | { ok: false; reason: 'out_of_range' | 'only_caption' };

/**
 * Remove the caption at `index`. An empty caption is dropped. A caption with
 * text joins the previous caption (the next one when it is first), keeping
 * its words and their timings so none are lost; the merged caption keeps the
 * receiving caption's speaker. The only caption cannot be removed.
 * `selectedIndex` is the caption that received the text. `language` is the
 * transcript's, so the join uses the same spacing as reformatting does.
 */
export function deleteCaptionAt(subtitles: Subtitle[], index: number, language?: string): DeleteCaptionResult {
    const target = subtitles[index];
    if (!target) return { ok: false, reason: 'out_of_range' };
    if (subtitles.length === 1) return { ok: false, reason: 'only_caption' };

    const result = [...subtitles];
    result.splice(index, 1);
    const receiver = index > 0 ? index - 1 : 0;
    if (!(target.text ?? '').trim() && !target.words?.length) {
        return { ok: true, subtitles: reindex(result), selectedIndex: receiver };
    }

    const [first, second] = index > 0 ? [subtitles[index - 1], target] : [target, subtitles[1]];
    const kept = subtitles[index > 0 ? index - 1 : 1];
    result[receiver] = joinCaptions(first, second, kept, usesWordSpaces([first, second], language));
    return { ok: true, subtitles: reindex(result), selectedIndex: receiver };
}

/** One caption from two neighbours: `kept` gives it everything but text, words and times. */
function joinCaptions(first: Subtitle, second: Subtitle, kept: Subtitle, usesSpaces: boolean): Subtitle {
    const firstWords = first.words ?? [];
    const left = (first.text ?? '').trimEnd();
    const right = (second.text ?? '').trimStart();
    const separator = left && right && usesSpaces ? ' ' : '';
    // The formatter separates words that lack a leading space only across a
    // line change, so give the joining word one to render the same text.
    const secondWords = (second.words ?? []).map((word, wordIndex) =>
        wordIndex === 0 && separator && firstWords.length && !/^\s/.test(word.word)
            && word.line_number === firstWords[firstWords.length - 1].line_number
            ? { ...word, word: ` ${word.word}` }
            : word,
    );
    const { asr: _asr, ...rest } = kept;
    const asr = mergeAsr(first, second);
    return {
        ...rest,
        start: Math.min(Number(first.start), Number(second.start)),
        end: Math.max(Number(first.end), Number(second.end)),
        text: `${left}${separator}${right}`,
        words: [...firstWords, ...secondWords],
        ...(asr ? { asr } : {}),
    };
}

/**
 * Join the caption at `index` with the one after it. The result covers both,
 * words and timings included, and keeps the first one's speaker. Returns the
 * input unchanged for the last caption.
 */
export function mergeWithNext(subtitles: Subtitle[], index: number, language?: string): Subtitle[] {
    const first = subtitles[index];
    const second = subtitles[index + 1];
    if (!first || !second) return subtitles;
    const result = [...subtitles];
    result.splice(index, 2, joinCaptions(first, second, first, usesWordSpaces([first, second], language)));
    return reindex(result);
}

const visible = (text: string) => text.replace(/\s+/g, '');
const lengthOf = (text: string) => Array.from(visible(text)).length;

/** A caption's words as they read: pieces without a space before them join the word before. */
function writtenWords(words: Word[]): { text: string; from: number; to: number }[] {
    const written: { text: string; from: number; to: number }[] = [];
    words.forEach((word, index) => {
        const previous = written[written.length - 1];
        const separate = index === 0 || /^\s/.test(word.word) || word.line_number !== words[index - 1].line_number;
        if (previous && !separate) {
            previous.text += word.word.trim();
            previous.to = index + 1;
        } else {
            written.push({ text: word.word.trim(), from: index, to: index + 1 });
        }
    });
    return written;
}

/** The word boundary nearest to `offset`, so a split never cuts a word in two. */
function nearestWordBreak(text: string, offset: number): number {
    const at = Math.min(Math.max(offset, 0), text.length);
    let before = at;
    while (before > 0 && !/\s/.test(text[before - 1])) before--;
    let after = at;
    while (after < text.length && !/\s/.test(text[after])) after++;
    return at - before <= after - at ? before : after;
}

/** Where the words divide for a split, and when the left side ends and the right one starts. */
interface WordSplit {
    count: number;
    leftEnd: number;
    rightStart: number;
}

/** The caption still reads as its words, so count characters to the split. */
function splitByCharacters(words: Word[], leftLength: number): WordSplit | null {
    let consumed = 0;
    for (let index = 0; index < words.length; index++) {
        const length = lengthOf(words[index].word);
        if (consumed + length <= leftLength) {
            consumed += length;
            continue;
        }
        const start = Number(words[index].start);
        if (consumed === leftLength) {
            return index === 0 ? null : { count: index, leftEnd: Number(words[index - 1].end), rightStart: start };
        }
        // Inside a word, which only happens in scripts written without spaces.
        const inside = (leftLength - consumed) / length;
        const time = start + (Number(words[index].end) - start) * inside;
        return { count: inside >= 0.5 ? index + 1 : index, leftEnd: time, rightStart: time };
    }
    return null;
}

/** The text was edited, so use the words that still match on both sides of the split. */
function splitByMatches(words: Word[], left: string[], right: string[]): WordSplit | null {
    const written = writtenWords(words);
    const matches = [...matchWords(written.map(word => word.text), [...left, ...right])];
    const before = matches.filter(([token]) => token < left.length).pop();
    const after = matches.find(([token]) => token >= left.length);
    if (!before && !after) return null;
    const from = before ? before[1] + 1 : 0;
    const to = after ? after[1] : written.length;
    const typedLeft = left.length - (before ? before[0] + 1 : 0);
    const typedRight = (after ? after[0] : left.length + right.length) - left.length;
    const share = typedLeft + typedRight > 0 ? typedLeft / (typedLeft + typedRight) : 1;
    const at = from + Math.round((to - from) * share);
    if (at <= 0 || at >= written.length) return null;
    return {
        count: written[at].from,
        leftEnd: Number(words[written[at].from - 1].end),
        rightStart: Number(words[written[at].from].start),
    };
}

export type SplitCaptionResult =
    | { ok: true; subtitles: Subtitle[]; selectedIndex: number }
    | { ok: false; reason: 'out_of_range' | 'edge' | 'too_short' };

/** Shortest half a split may leave. */
export const MIN_SPLIT_DURATION = 0.05;

/**
 * Divide the caption at `index` where the text cursor is, `offset` characters
 * into its text. The time comes from the words on each side, or from their
 * share of the text when it was edited past recognition. Both halves keep the
 * speaker and how the text was recognised. `selectedIndex` is the new caption.
 */
export function splitCaptionAt(
    subtitles: Subtitle[],
    index: number,
    offset: number,
    language?: string,
): SplitCaptionResult {
    const current = subtitles[index];
    if (!current) return { ok: false, reason: 'out_of_range' };
    const text = current.text ?? '';
    const spaced = usesWordSpaces([current], language);
    const at = spaced ? nearestWordBreak(text, offset) : Math.min(Math.max(offset, 0), text.length);
    const left = text.slice(0, at).trim();
    const right = text.slice(at).trim();
    if (!left || !right) return { ok: false, reason: 'edge' };

    const start = Number(current.start);
    const end = Number(current.end);
    if (!(end - start >= MIN_SPLIT_DURATION * 2)) return { ok: false, reason: 'too_short' };

    const words = current.words ?? [];
    const timed = words.length > 0
        && words.every(word => Number.isFinite(Number(word.start)) && Number.isFinite(Number(word.end)));
    const reads = visible(words.map(word => word.word).join('')) === visible(text);
    let split: WordSplit | null = null;
    if (timed) {
        split = reads
            ? splitByCharacters(words, lengthOf(left))
            : spaced ? splitByMatches(words, left.split(/\s+/), right.split(/\s+/)) : null;
    }
    if (!split) {
        const time = start + (end - start) * lengthOf(left) / (lengthOf(left) + lengthOf(right));
        const count = timed ? words.filter(word => (Number(word.start) + Number(word.end)) / 2 < time).length : 0;
        split = { count, leftEnd: time, rightStart: time };
    }

    const clamp = (time: number) => Math.min(Math.max(time, start + MIN_SPLIT_DURATION), end - MIN_SPLIT_DURATION);
    const rightStart = clamp(split.rightStart);
    const leftEnd = Math.min(clamp(split.leftEnd), rightStart);
    const rightWords = words.slice(split.count);
    const firstLine = rightWords[0]?.line_number ?? 0;

    const result = [...subtitles];
    result.splice(
        index,
        1,
        { ...current, end: leftEnd, text: left, words: words.slice(0, split.count) },
        {
            ...current,
            start: rightStart,
            text: right,
            words: firstLine ? rightWords.map(word => ({ ...word, line_number: word.line_number - firstLine })) : rightWords,
        },
    );
    return { ok: true, subtitles: reindex(result), selectedIndex: index + 1 };
}
