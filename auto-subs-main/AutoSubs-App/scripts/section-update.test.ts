import assert from 'node:assert/strict';
import test from 'node:test';
import { languagesOf, replaceSection, sectionAround } from '../src/lib/section-update.ts';
import { preserveSubtitleEdits } from '../src/lib/subtitle-edits.ts';
import type { SegmentAsr, Subtitle } from '../src/types.ts';

const asr = (language: string, language_confidence?: number): SegmentAsr =>
    ({ engine: 'parakeet', language, reason: 'supported', ...(language_confidence === undefined ? {} : { language_confidence }) });

/** One word a second. */
function cue(text: string, start: number, overrides: Partial<Subtitle> = {}): Subtitle {
    const tokens = text.split(' ').filter(Boolean);
    return {
        id: 0, start, end: start + tokens.length, text,
        words: tokens.map((word, index) => ({ word: index ? ` ${word}` : word, start: start + index, end: start + index + 1, line_number: 0 })),
        ...overrides,
    };
}
const texts = (segments: Subtitle[]) => segments.map(segment => segment.text);

const captions = [
    cue('uno dos', 0, { speaker_id: '1' }), cue('tres cuatro', 2, { speaker_id: '2' }), cue('cinco seis', 4, { speaker_id: '1' }),
];
const source = [cue('uno dos tres cuatro cinco seis', 0, { asr: asr('es', 0.9) })];

test('only the section changes, in the captions and in the recognised text', () => {
    const next = replaceSection(
        { subtitles: captions, source, reviewSpans: [{ start: 2.5, end: 3, reason: 'no_text' }, { start: 9, end: 10, reason: 'no_text' }] },
        { start: 2, end: 4 },
        {
            segments: [cue('three', 2, { asr: asr('en') }), cue('four', 3, { asr: asr('en') })],
            originalSegments: [cue('three four', 2, { asr: asr('en') })],
            reviewSpans: [{ start: 3.9, end: 4, reason: 'no_text' }],
        },
    );
    assert.deepEqual(texts(next.subtitles), ['uno dos', 'three', 'four', 'cinco seis']);
    assert.deepEqual(next.subtitles.map(caption => caption.id), [0, 1, 2, 3]);
    assert.deepEqual(next.subtitles.map(caption => caption.speaker_id), ['1', '2', '2', '1']);
    assert.deepEqual(texts(next.source), ['uno dos', 'three four', 'cinco seis']);
    assert.deepEqual(next.source.map(segment => [segment.start, segment.end]), [[0, 2], [2, 4], [4, 6]]);
    assert.deepEqual(next.source.map(segment => segment.asr?.language), ['es', 'en', 'es']);
    assert.deepEqual(next.reviewSpans.map(span => span.start), [3.9, 9]);
    assert.equal(next.firstIndex, 1);
    assert.equal(preserveSubtitleEdits(next.source, next.subtitles, 'es').changed, true);
});

test('new captions never run over the ones that stay', () => {
    const next = replaceSection({ subtitles: captions, source, reviewSpans: [] }, { start: 2, end: 4 }, {
        segments: [cue('early three four late', 1), cue('beyond', 6)],
        originalSegments: [],
        reviewSpans: [],
    });
    assert.deepEqual(next.subtitles.map(({ text, start, end }) => [text, start, end]),
        [['uno dos', 0, 2], ['early three four late', 2, 4], ['cinco seis', 4, 6]]);
    assert.ok(next.subtitles[1].words.every(word => word.start >= 2 && word.end <= 4));
});

test('new captions keep the gap to the ones around them', () => {
    const next = replaceSection({ subtitles: captions, source, reviewSpans: [] }, { start: 2, end: 4 }, {
        segments: [cue('early three four late', 1)], originalSegments: [], reviewSpans: [],
    }, 0.1);
    assert.deepEqual(next.subtitles.map(({ start, end }) => [start, end]), [[0, 2], [2.1, 3.9], [4, 6]]);
    // Where a gap would leave nothing to read, the caption matters more.
    const tight = [cue('uno', 0), cue('dos', 1.1)];
    const squeezed = replaceSection({ subtitles: tight, source: tight, reviewSpans: [] }, { start: 1, end: 1.1 }, {
        segments: [cue('ya', 1)], originalSegments: [], reviewSpans: [],
    }, 0.1);
    assert.deepEqual(squeezed.subtitles.map(({ text, start, end }) => [text, start, end]), [['uno', 0, 1], ['ya', 1, 1.1], ['dos', 1.1, 2.1]]);
    // Nothing comes before the first caption, so it starts with the speech.
    const first = replaceSection({ subtitles: [], source: [], reviewSpans: [] }, { start: 0, end: 1 }, {
        segments: [cue('hola', 0)], originalSegments: [], reviewSpans: [],
    }, 0.1);
    assert.deepEqual([first.subtitles[0].start, first.subtitles[0].end], [0, 1]);
});

test('speech without text gets its captions in the gap', () => {
    const gap = [cue('uno', 0), cue('dos', 8)];
    const next = replaceSection({ subtitles: gap, source: gap, reviewSpans: [{ start: 3, end: 5, reason: 'no_text' }] }, { start: 3, end: 5 }, {
        segments: [cue('nuevo', 3)], originalSegments: [cue('nuevo', 3)], reviewSpans: [],
    });
    assert.deepEqual(texts(next.subtitles), ['uno', 'nuevo', 'dos']);
    assert.deepEqual(texts(next.source), ['uno', 'nuevo', 'dos']);
    assert.deepEqual(next.reviewSpans, []);
    assert.equal(next.firstIndex, 1);
});

test('text without spaces is cut without adding any', () => {
    const japanese: Subtitle = { id: 0, start: 0, end: 3, text: '今日は',
        words: ['今', '日', 'は'].map((word, index) => ({ word, start: index, end: index + 1, line_number: 0 })) };
    const next = replaceSection({ subtitles: [], source: [japanese], reviewSpans: [] }, { start: 2, end: 3 },
        { segments: [], originalSegments: [], reviewSpans: [] });
    assert.deepEqual(texts(next.source), ['今日']);
});

test('languages are totalled from the segments, most speech first', () => {
    const languages = languagesOf([cue('a b', 0, { asr: asr('es', 0.5) }), cue('a b c d', 2, { asr: asr('en', 1) }), cue('a b', 6, { asr: asr('es', 1) }), cue('x', 9)]);
    assert.deepEqual(languages, [{ language: 'es', confidence: 0.75, seconds: 4 }, { language: 'en', confidence: 1, seconds: 4 }]);
});

test('a section is the neighbours in the same language', () => {
    const list = ['es', 'en', 'en', 'en', 'es'].map((language, index) => cue('a', index, { asr: asr(language) }));
    assert.deepEqual(sectionAround(list, 2), { first: 1, last: 3 });
    assert.deepEqual(sectionAround([cue('a', 0), cue('b', 1)], 1), { first: 1, last: 1 });
});
