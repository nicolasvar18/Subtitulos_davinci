import assert from 'node:assert/strict';
import test from 'node:test';
import {
    carryReviewed,
    engineReason,
    flaggedCount,
    isFlagged,
    markReviewed,
    mergeAsr,
    nextFlagged,
    reviewReasons,
} from '../src/lib/asr-review.ts';
import type { SegmentAsr, Subtitle } from '../src/types.ts';

const asr = (overrides: Partial<SegmentAsr> = {}): SegmentAsr =>
    ({ engine: 'parakeet', language: 'es', reason: 'supported', confidence: 0.9, language_confidence: 0.98, ...overrides });
const cue = (id: number, start: number, end: number, value?: SegmentAsr, words = 1): Subtitle => ({
    id, start, end, text: 'hola', ...(value ? { asr: value } : {}),
    words: Array.from({ length: words }, () => ({ word: 'hola', start, end, line_number: 0 })),
});

test('reasons come out in display order and unknown codes are never lost', () => {
    assert.deepEqual(reviewReasons(asr({ review: ['too_fast', 'wrong_language'] })), ['wrong_language', 'too_fast']);
    assert.deepEqual(reviewReasons(asr({ review: ['too_fast', 'from_the_future'] })), ['too_fast', 'other']);
    assert.deepEqual(reviewReasons(asr()), []);
    assert.deepEqual(reviewReasons(undefined), []);
    assert.equal(engineReason(asr()), 'supported');
    assert.equal(engineReason(asr({ reason: 'x' })), null);
});

test('marking as reviewed clears only the review codes', () => {
    const captions = [cue(0, 0, 1, asr({ review: ['too_fast'] })), cue(1, 1, 2, asr({ review: ['repeated'] })), cue(2, 2, 3)];
    const one = markReviewed(captions, 0);
    assert.equal(flaggedCount(one), 1);
    assert.deepEqual(one[0].asr, asr());
    assert.equal(one[1], captions[1]);
    assert.equal(flaggedCount(markReviewed(captions)), 0);
    assert.equal(markReviewed(captions, 2), captions);
});

test('next and previous go around the ends', () => {
    const flagged = asr({ review: ['too_fast'] });
    const captions = [cue(0, 0, 1), cue(1, 1, 2, flagged), cue(2, 2, 3), cue(3, 3, 4, flagged)];
    assert.equal(nextFlagged(captions, null), 1);
    assert.equal(nextFlagged(captions, 1), 3);
    assert.equal(nextFlagged(captions, 3), 1);
    assert.equal(nextFlagged(captions, null, -1), 3);
    assert.equal(nextFlagged(captions, 1, -1), 3);
    assert.equal(nextFlagged([cue(0, 0, 1)], 0), null);
    assert.equal(nextFlagged([], null), null);
});

test('joining captions keeps every review code and weighs confidence by words', () => {
    const joined = mergeAsr(
        cue(0, 0, 1, asr({ confidence: 1, review: ['too_fast'] }), 1),
        cue(1, 1, 2, asr({ engine: 'whisper-base', language: 'ja', reason: 'unsupported', confidence: 0.5, review: ['repeated', 'too_fast'] }), 3),
    );
    assert.equal(joined?.engine, 'whisper-base');
    assert.equal(joined?.language, 'ja');
    assert.equal(joined?.confidence, 0.625);
    assert.deepEqual(joined?.review, ['too_fast', 'repeated']);
    assert.deepEqual(mergeAsr(cue(0, 0, 1), cue(1, 1, 2, asr())), asr());
    assert.equal(mergeAsr(cue(0, 0, 1), cue(1, 1, 2)), undefined);
    assert.equal('review' in (mergeAsr(cue(0, 0, 1, asr()), cue(1, 1, 2, asr())) ?? {}), false);
});

test('captions reviewed before a reformat stay reviewed after it', () => {
    const flagged = asr({ review: ['too_fast'] });
    const before = [cue(0, 0, 2, asr()), cue(1, 2, 4, flagged), cue(2, 6, 7, asr())];
    const after = [cue(0, 0, 1, flagged), cue(1, 1, 2, flagged), cue(2, 2, 3, flagged), cue(3, 3, 6.5, flagged), cue(4, 8, 9, flagged)];
    assert.deepEqual(carryReviewed(before, after).map(isFlagged), [false, false, true, true, true]);
});
