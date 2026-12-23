import type { DetectedLanguage, ReviewSpan, Subtitle } from '../types';

export interface SectionRange {
    start: number;
    end: number;
}

export interface SectionDocument {
    /** The captions on screen. */
    subtitles: Subtitle[];
    /** The recognised segments a reformat starts from. */
    source: Subtitle[];
    reviewSpans: ReviewSpan[];
}

export interface SectionResult {
    segments: Subtitle[];
    originalSegments: Subtitle[];
    reviewSpans: ReviewSpan[];
}

const middle = (span: { start: number; end: number }) => (Number(span.start) + Number(span.end)) / 2;
const inside = (range: SectionRange, time: number) => time >= range.start && time <= range.end;

/** Who spoke for most of the time a new segment covers, so a second pass keeps the speakers. */
function speakerOf(segment: Subtitle, replaced: Subtitle[]): string | undefined {
    const spoken = new Map<string, number>();
    for (const old of replaced) {
        if (!old.speaker_id) continue;
        const overlap = Math.min(Number(segment.end), Number(old.end)) - Math.max(Number(segment.start), Number(old.start));
        if (overlap > 0) spoken.set(old.speaker_id, (spoken.get(old.speaker_id) ?? 0) + overlap);
    }
    let best: string | undefined;
    for (const [speaker, time] of spoken) {
        if (best === undefined || time > (spoken.get(best) ?? 0)) best = speaker;
    }
    return best ?? replaced.find(old => old.speaker_id)?.speaker_id;
}

const withSpeaker = (segments: Subtitle[], replaced: Subtitle[]) =>
    segments.map(segment => {
        const speaker = segment.speaker_id ?? speakerOf(segment, replaced);
        return speaker ? { ...segment, speaker_id: speaker } : segment;
    });

/**
 * New captions between the ones that stay. Anything past a neighbour belongs
 * to that neighbour, which the user did not ask to change. The gap is given up
 * where keeping it would leave no caption.
 */
function fitBetween(segments: Subtitle[], from: number | undefined, to: number | undefined, gap: number): Subtitle[] {
    const within = (segment: Subtitle, space: number) => ({
        start: Math.max(Number(segment.start), from === undefined ? 0 : from + space),
        end: Math.min(Number(segment.end), to === undefined ? Infinity : to - space),
    });
    return segments.flatMap(segment => {
        const spaced = within(segment, gap);
        const { start, end } = spaced.end > spaced.start ? spaced : within(segment, 0);
        if (end <= start) return [];
        if (start === Number(segment.start) && end === Number(segment.end)) return [segment];
        const clamp = (time: number) => Math.min(Math.max(Number(time), start), end);
        return [{
            ...segment,
            start,
            end,
            words: (segment.words ?? []).map(word => ({ ...word, start: clamp(word.start), end: clamp(word.end) })),
        }];
    });
}

/** A recognised segment without the words in `range`: what is left before it, and after it. */
function cutSegment(segment: Subtitle, range: SectionRange): Subtitle[] {
    const words = segment.words ?? [];
    if (!words.length) return inside(range, middle(segment)) ? [] : [segment];
    const kept = words.map(word => !inside(range, middle(word)));
    if (kept.every(Boolean)) return [segment];
    const parts: Subtitle[] = [];
    let open = false;
    words.forEach((word, index) => {
        if (!kept[index]) {
            open = false;
            return;
        }
        if (open) {
            parts[parts.length - 1].words.push(word);
        } else {
            parts.push({ ...segment, words: [word] });
            open = true;
        }
    });
    return parts.map(part => {
        const separated = part.words.some(word => /^\s/.test(word.word));
        return {
            ...part,
            start: Number(part.words[0].start),
            end: Number(part.words[part.words.length - 1].end),
            text: part.words.map((word, index) => (index === 0 ? word.word.trimStart() : separated ? word.word : word.word.trim())).join('').trim(),
        };
    });
}

const byTime = (a: Subtitle, b: Subtitle) => Number(a.start) - Number(b.start);
const reindex = (segments: Subtitle[]) => segments.map((segment, id) => ({ ...segment, id }));

/**
 * Put a section that was transcribed again into its transcript. Captions
 * whose middle lies in the range are replaced and every other one stays as it
 * is. The recognised segments are cut the same way, so a later reformat
 * starts from the new text.
 */
export function replaceSection(
    document: SectionDocument,
    range: SectionRange,
    result: SectionResult,
    /** Seconds to leave between a new caption and the ones around the section. */
    gap = 0,
): SectionDocument & { firstIndex: number } {
    const replaced = document.subtitles.filter(cue => inside(range, middle(cue)));
    const before = document.subtitles.filter(cue => middle(cue) < range.start);
    const after = document.subtitles.filter(cue => middle(cue) > range.end);
    const fitted = fitBetween(
        [...withSpeaker(result.segments, replaced)].sort(byTime),
        before.length ? Number(before[before.length - 1].end) : undefined,
        after.length ? Number(after[0].start) : undefined,
        gap,
    );
    return {
        subtitles: reindex([...before, ...fitted, ...after]),
        source: reindex([
            ...document.source.flatMap(segment => cutSegment(segment, range)),
            ...withSpeaker(result.originalSegments, replaced),
        ].sort(byTime)),
        reviewSpans: [
            ...document.reviewSpans.filter(span => !inside(range, middle(span))),
            ...result.reviewSpans,
        ].sort((a, b) => a.start - b.start),
        firstIndex: before.length,
    };
}

/** The languages of a transcript after some of its sections changed, most speech first. */
export function languagesOf(segments: Subtitle[]): DetectedLanguage[] {
    const totals = new Map<string, { seconds: number; weighted: number; rated: number }>();
    for (const segment of segments) {
        const language = segment.asr?.language;
        if (!language) continue;
        const seconds = Math.max(0, Number(segment.end) - Number(segment.start));
        const total = totals.get(language) ?? { seconds: 0, weighted: 0, rated: 0 };
        total.seconds += seconds;
        if (segment.asr?.language_confidence !== undefined) {
            total.weighted += segment.asr.language_confidence * seconds;
            total.rated += seconds;
        }
        totals.set(language, total);
    }
    return [...totals]
        .map(([language, { seconds, weighted, rated }]) => ({
            language,
            confidence: rated > 0 ? weighted / rated : 0,
            seconds,
        }))
        .sort((a, b) => b.seconds - a.seconds);
}

/** The run of neighbouring captions recognised in the same language as the one at `index`. */
export function sectionAround(subtitles: Subtitle[], index: number): { first: number; last: number } {
    const language = subtitles[index]?.asr?.language;
    let first = index;
    let last = index;
    if (language) {
        while (first > 0 && subtitles[first - 1].asr?.language === language) first--;
        while (last < subtitles.length - 1 && subtitles[last + 1].asr?.language === language) last++;
    }
    return { first, last };
}
