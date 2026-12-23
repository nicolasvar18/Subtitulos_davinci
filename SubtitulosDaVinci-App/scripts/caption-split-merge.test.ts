import assert from 'node:assert/strict';
import test from 'node:test';
import { deleteCaptionAt, insertCaptionAt, mergeWithNext, splitCaptionAt } from '../src/lib/subtitle-caption-ops.ts';
import { preserveSubtitleEdits } from '../src/lib/subtitle-edits.ts';
import type { SegmentAsr, Subtitle } from '../src/types.ts';

const asr: SegmentAsr = { engine: 'parakeet', language: 'es', reason: 'supported', confidence: 0.9, review: ['too_fast'] };

/** Words one second long, with a half second of silence after each. */
function cue(text: string, start = 0, overrides: Partial<Subtitle> = {}): Subtitle {
    const tokens = text.split(/\s+/).filter(Boolean);
    const words = tokens.map((word, index) => ({
        word: index ? ` ${word}` : word,
        start: start + index * 1.5,
        end: start + index * 1.5 + 1,
        line_number: 0,
    }));
    return { id: 0, start, end: start + tokens.length * 1.5, text, words, speaker_id: '1', asr, ...overrides };
}

function split(captions: Subtitle[], index: number, offset: number, language = 'es') {
    const result = splitCaptionAt(captions, index, offset, language);
    assert.ok(result.ok, `split failed: ${JSON.stringify(result)}`);
    result.subtitles.forEach((caption, id) => {
        assert.equal(caption.id, id);
        assert.ok(caption.end > caption.start);
        if (id) assert.ok(caption.start >= result.subtitles[id - 1].end);
    });
    return result;
}
const texts = (captions: Subtitle[]) => captions.map(caption => caption.text);
const tokens = (caption: Subtitle) => caption.words.map(word => word.word.trim());

test('a split takes its times from the words on each side', () => {
    const { subtitles, selectedIndex } = split([cue('uno dos tres cuatro')], 0, 'uno dos'.length);
    assert.deepEqual(texts(subtitles), ['uno dos', 'tres cuatro']);
    assert.deepEqual(subtitles.map(({ start, end }) => [start, end]), [[0, 2.5], [3, 6]]);
    assert.deepEqual(subtitles.map(tokens), [['uno', 'dos'], ['tres', 'cuatro']]);
    assert.equal(selectedIndex, 1);
    for (const caption of subtitles) {
        assert.equal(caption.speaker_id, '1');
        assert.deepEqual(caption.asr, asr);
    }
});

test('the cursor inside a word moves to its nearest edge', () => {
    assert.deepEqual(texts(split([cue('uno dos tres')], 0, 'uno d'.length).subtitles), ['uno', 'dos tres']);
    assert.deepEqual(texts(split([cue('uno doce tres')], 0, 'uno doc'.length).subtitles), ['uno doce', 'tres']);
});

test('nothing splits at the ends, in an empty caption or in no time', () => {
    const captions = [cue('uno dos')];
    assert.deepEqual(splitCaptionAt(captions, 0, 0), { ok: false, reason: 'edge' });
    assert.deepEqual(splitCaptionAt(captions, 0, 1), { ok: false, reason: 'edge' });
    assert.deepEqual(splitCaptionAt(captions, 0, 99), { ok: false, reason: 'edge' });
    assert.deepEqual(splitCaptionAt([cue('', 0, { end: 1 })], 0, 0), { ok: false, reason: 'edge' });
    assert.deepEqual(splitCaptionAt(captions, 5, 0), { ok: false, reason: 'out_of_range' });
    assert.deepEqual(splitCaptionAt([cue('uno dos', 0, { end: 0.05 })], 0, 3), { ok: false, reason: 'too_short' });
});

test('a corrected caption splits where its unchanged words say', () => {
    const edited = { ...cue('uno dos tres cuatro'), text: 'uno dos, 3 cuatro cinco' };
    const { subtitles } = split([edited], 0, 'uno dos, 3'.length);
    assert.deepEqual(texts(subtitles), ['uno dos, 3', 'cuatro cinco']);
    assert.deepEqual(subtitles.map(tokens), [['uno', 'dos', 'tres'], ['cuatro']]);
    assert.equal(subtitles[1].start, 4.5);
});

test('text that no longer matches any word splits by its share of the caption', () => {
    const edited = { ...cue('uno dos tres cuatro'), text: 'aaaa bbbb' };
    const { subtitles } = split([edited], 0, 4);
    assert.deepEqual(subtitles.map(({ start, end }) => [start, end]), [[0, 3], [3, 6]]);
    assert.equal(subtitles[0].words.length + subtitles[1].words.length, 4);
});

test('captions without words split by characters', () => {
    const { subtitles } = split([cue('uno dos', 0, { words: [], end: 6 })], 0, 3);
    assert.deepEqual(subtitles.map(({ start, end }) => [start, end]), [[0, 3], [3, 6]]);
});

test('two line captions split at the line and start again on the first one', () => {
    const lines = cue('uno dos tres cuatro');
    lines.text = 'uno dos\ntres cuatro';
    lines.words = lines.words.map((word, index) => ({ ...word, line_number: index < 2 ? 0 : 1 }));
    const { subtitles } = split([lines], 0, 'uno dos\n'.length);
    assert.deepEqual(texts(subtitles), ['uno dos', 'tres cuatro']);
    assert.deepEqual(subtitles[1].words.map(word => word.line_number), [0, 0]);
});

test('scripts without spaces split exactly at the cursor', () => {
    const japanese: Subtitle = {
        id: 0, start: 0, end: 4, text: '今日は天気がいい',
        words: ['今日', 'は', '天気', 'がいい'].map((word, index) => ({ word, start: index, end: index + 1, line_number: 0 })),
    };
    assert.deepEqual(split([japanese], 0, 3, 'ja').subtitles.map(({ text, start, end }) => [text, start, end]),
        [['今日は', 0, 2], ['天気がいい', 2, 4]]);
    const inside = split([japanese], 0, 4, 'ja').subtitles;
    assert.deepEqual(texts(inside), ['今日は天', '気がいい']);
    assert.equal(inside[1].start, 2.5);
});

test('a split changes no recognised word', () => {
    const source = [cue('uno dos tres cuatro')];
    const { subtitles } = split(source, 0, 'uno dos'.length);
    assert.deepEqual(preserveSubtitleEdits(source, subtitles, 'es'), { segments: source, changed: false });
});

test('merging covers both captions and keeps words, times and review codes', () => {
    const captions = [cue('uno dos', 0), cue('tres', 5, { speaker_id: '2', asr: { ...asr, review: ['repeated'] } }), cue('fin', 9)];
    const merged = mergeWithNext(captions, 0, 'es');
    assert.deepEqual(texts(merged), ['uno dos tres', 'fin']);
    assert.deepEqual([merged[0].start, merged[0].end], [0, 6.5]);
    assert.deepEqual(tokens(merged[0]), ['uno', 'dos', 'tres']);
    assert.equal(merged[0].speaker_id, '1');
    assert.deepEqual(merged[0].asr?.review, ['too_fast', 'repeated']);
    assert.deepEqual(merged.map(caption => caption.id), [0, 1]);
    assert.equal(mergeWithNext(captions, 2, 'es'), captions);
    assert.equal(mergeWithNext([cue('東京', 0), cue('です', 2)], 0, 'ja')[0].text, '東京です');
});

test('merging an empty caption still takes its time', () => {
    const merged = mergeWithNext([cue('uno', 0), cue('', 2, { words: [], end: 4 })], 0, 'es');
    assert.deepEqual(texts(merged), ['uno']);
    assert.equal(merged[0].end, 4);
});

test('splitting and merging give the caption back', () => {
    const original = [cue('uno dos tres cuatro')];
    const { subtitles } = split(original, 0, 'uno dos'.length);
    const [back] = mergeWithNext(subtitles, 0, 'es');
    assert.equal(back.text, original[0].text);
    assert.deepEqual(back.words, original[0].words);
    assert.deepEqual([back.start, back.end], [original[0].start, original[0].end]);
});

test('deleting a caption keeps the review codes of the text that moves', () => {
    const result = deleteCaptionAt([cue('uno', 0, { asr: undefined }), cue('dos', 2)], 1, 'es');
    assert.ok(result.ok);
    assert.deepEqual(result.subtitles[0].asr, asr);
});

test('speech without text gets an empty caption in the time its neighbours leave free', () => {
    const captions = [cue('uno dos', 0), cue('tres', 10)];
    const added = insertCaptionAt(captions, 2.8, 6);
    assert.ok(added);
    assert.equal(added.selectedIndex, 1);
    const [first, caption, last] = added.subtitles;
    assert.deepEqual([caption.start, caption.end, caption.text, caption.words], [3, 6, '', []]);
    assert.equal(caption.speaker_id, '1');
    assert.equal(caption.asr, undefined);
    assert.deepEqual([first.end, last.start], [3, 10]);
    assert.deepEqual(added.subtitles.map(({ id }) => id), [0, 1, 2]);
});

test('a caption for speech fits before the first one, after the last one and in an empty transcript', () => {
    const only = [cue('uno', 5)];
    assert.deepEqual(insertCaptionAt(only, 1, 4)?.subtitles.map(({ start }) => start), [1, 5]);
    assert.deepEqual(insertCaptionAt(only, 8, 9)?.subtitles.map(({ start }) => start), [5, 8]);
    assert.deepEqual(insertCaptionAt([], 1, 2)?.subtitles.map(({ start, end }) => [start, end]), [[1, 2]]);
});

test('speech covered by its neighbours takes room from the caption before it', () => {
    const captions = [cue('uno dos', 0, { end: 4 }), cue('tres', 4)];
    const added = insertCaptionAt(captions, 3, 4.1);
    assert.ok(added);
    assert.equal(added.selectedIndex, 1);
    assert.equal(added.subtitles.length, 3);
    assert.ok(added.subtitles[1].start >= added.subtitles[0].end);
    assert.ok(added.subtitles[1].end <= added.subtitles[2].start);
    assert.equal(insertCaptionAt([cue('uno', 0, { end: 5 })], 0, 1), null);
});
