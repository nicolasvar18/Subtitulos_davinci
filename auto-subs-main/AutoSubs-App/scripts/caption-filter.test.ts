import assert from 'node:assert/strict';
import { test } from 'node:test';
import { filterCaptions, listItems, type CaptionFilter } from '../src/lib/caption-filter.ts';
import type { Speaker, Subtitle } from '../src/types.ts';

const speaker = (name: string): Speaker => ({ name, color: '', style: 'None' }) as Speaker;
const caption = (id: number, text: string, extra: Partial<Subtitle> = {}): Subtitle => ({
    id,
    start: id,
    end: id + 0.9,
    text,
    words: [],
    ...extra,
});
const flagged = { asr: { engine: 'parakeet', language: 'es', reason: 'supported', review: ['low_confidence'] } };

const captions = [
    caption(0, 'Buenos días', { speaker_id: '1' }),
    caption(1, 'El café cuesta $5', { speaker_id: '2', ...flagged }),
    caption(2, 'Hasta mañana', { speaker_id: '1' }),
    caption(3, 'Cafetería', { speaker_id: '2' }),
];
const speakers = [speaker('Ana'), speaker('Luis')];
const everything: CaptionFilter = { query: '', search: {}, speaker: null, review: false };

test('without a filter every caption passes', () => {
    assert.deepEqual(filterCaptions(captions, speakers, everything), [0, 1, 2, 3]);
});

test('finds text and speaker names', () => {
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, query: 'café' }), [1]);
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, query: '$5' }), [1]);
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, query: 'ana' }), [0, 2]);
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, query: 'ana', search: { wholeWord: true } }), [0, 2]);
});

test('filters add up', () => {
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, speaker: 1 }), [1, 3]);
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, review: true }), [1]);
    assert.deepEqual(filterCaptions(captions, speakers, { ...everything, speaker: 0, review: true }), []);
});

test('a caption without a speaker is hidden while one speaker is shown', () => {
    assert.deepEqual(filterCaptions([caption(0, 'Solo')], speakers, { ...everything, speaker: 0 }), []);
});

test('the selected caption stays in the list, in its place', () => {
    assert.deepEqual(listItems(captions, [0, 3], 1, []), [
        { type: 'caption', index: 0 },
        { type: 'caption', index: 1 },
        { type: 'caption', index: 3 },
    ]);
    assert.deepEqual(listItems(captions, [0], 3, []), [
        { type: 'caption', index: 0 },
        { type: 'caption', index: 3 },
    ]);
});

test('speech without text goes where it was heard', () => {
    const gaps = [
        { start: 0.95, end: 0.99, reason: 'no_text' },
        { start: 9, end: 12, reason: 'no_text' },
    ];
    assert.deepEqual(listItems(captions, [0, 1], null, gaps), [
        { type: 'caption', index: 0 },
        { type: 'gap', span: 0 },
        { type: 'caption', index: 1 },
        { type: 'gap', span: 1 },
    ]);
    assert.deepEqual(listItems(captions, [], null, gaps), [
        { type: 'gap', span: 0 },
        { type: 'gap', span: 1 },
    ]);
});
