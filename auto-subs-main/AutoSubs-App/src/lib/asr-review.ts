import type { SegmentAsr, Subtitle } from '../types';

/** What the automatic model can ask a person to check, in display order. */
export const REVIEW_CODES = [
    'wrong_language',
    'wrong_script',
    'language_uncertain',
    'low_confidence',
    'repeated',
    'too_fast',
    'too_slow',
] as const;
export type ReviewCode = (typeof REVIEW_CODES)[number];

/** Why an engine was used for a section. */
export const ENGINE_REASONS = [
    'supported',
    'unsupported',
    'parakeet_failed',
    'parakeet_kept',
    'parakeet_unavailable',
    'manual',
] as const;
export type EngineReason = (typeof ENGINE_REASONS)[number];

const isReviewCode = (code: string): code is ReviewCode => (REVIEW_CODES as readonly string[]).includes(code);

/** Reasons to show for a caption. A code this version doesn't know reads as 'other'. */
export function reviewReasons(asr: SegmentAsr | undefined): Array<ReviewCode | 'other'> {
    const codes = asr?.review ?? [];
    const known = REVIEW_CODES.filter(code => codes.includes(code));
    return codes.every(isReviewCode) ? known : [...known, 'other'];
}

export const engineReason = (asr: SegmentAsr): EngineReason | null =>
    (ENGINE_REASONS as readonly string[]).includes(asr.reason) ? (asr.reason as EngineReason) : null;

export const isFlagged = (subtitle: Pick<Subtitle, 'asr'>): boolean => (subtitle.asr?.review?.length ?? 0) > 0;

export const flaggedCount = (subtitles: Subtitle[]): number =>
    subtitles.reduce((count, subtitle) => count + (isFlagged(subtitle) ? 1 : 0), 0);

/** The caption without its review codes. Everything else about how it was recognised stays. */
export function withoutReview<T extends Pick<Subtitle, 'asr'>>(subtitle: T): T {
    if (!subtitle.asr || !isFlagged(subtitle)) return subtitle;
    const { review: _review, ...asr } = subtitle.asr;
    return { ...subtitle, asr };
}

/** Mark the caption at `index` as reviewed, or every caption without an index. */
export function markReviewed(subtitles: Subtitle[], index?: number): Subtitle[] {
    let changed = false;
    const next = subtitles.map((subtitle, at) => {
        if (index !== undefined && at !== index) return subtitle;
        const cleared = withoutReview(subtitle);
        if (cleared !== subtitle) changed = true;
        return cleared;
    });
    return changed ? next : subtitles;
}

/** The flagged caption after `from` (or before it), going around at the ends. */
export function nextFlagged(subtitles: Subtitle[], from: number | null, direction: 1 | -1 = 1): number | null {
    const count = subtitles.length;
    if (count === 0) return null;
    const start = from ?? (direction === 1 ? -1 : count);
    for (let step = 1; step <= count; step++) {
        const index = (((start + direction * step) % count) + count) % count;
        if (isFlagged(subtitles[index])) return index;
    }
    return null;
}

const wordCount = (subtitle: Subtitle) => Math.max(1, subtitle.words?.length ?? 0);

function weightedMean(a: number | undefined, b: number | undefined, weightA: number, weightB: number) {
    if (a === undefined) return b;
    if (b === undefined) return a;
    return (a * weightA + b * weightB) / (weightA + weightB);
}

/**
 * How two captions joined into one were recognised. The one with more words
 * names the engine and language, and nothing left to check is forgotten.
 */
export function mergeAsr(first: Subtitle, second: Subtitle): SegmentAsr | undefined {
    if (!first.asr || !second.asr) return first.asr ?? second.asr;
    const [a, b] = [first.asr, second.asr];
    const [weightA, weightB] = [wordCount(first), wordCount(second)];
    const main = weightB > weightA ? b : a;
    const review = [...new Set([...(a.review ?? []), ...(b.review ?? [])])];
    const confidence = weightedMean(a.confidence, b.confidence, weightA, weightB);
    const { review: _review, ...rest } = main;
    return {
        ...rest,
        ...(confidence !== undefined ? { confidence } : {}),
        ...(review.length ? { review } : {}),
    };
}

/**
 * Reformatting rebuilds captions from the recognised segments, which still
 * carry their review codes. Clear them on every new caption whose time was
 * covered only by captions the user had already reviewed.
 */
export function carryReviewed(previous: Subtitle[], next: Subtitle[]): Subtitle[] {
    let from = 0;
    return next.map(subtitle => {
        if (!isFlagged(subtitle)) return subtitle;
        const start = Number(subtitle.start);
        const end = Number(subtitle.end);
        while (from < previous.length && Number(previous[from].end) <= start) from++;
        let covered = false;
        for (let index = from; index < previous.length && Number(previous[index].start) < end; index++) {
            const overlap = Math.min(end, Number(previous[index].end)) - Math.max(start, Number(previous[index].start));
            if (overlap <= 0.001) continue;
            if (isFlagged(previous[index])) return subtitle;
            covered = true;
        }
        return covered ? withoutReview(subtitle) : subtitle;
    });
}
