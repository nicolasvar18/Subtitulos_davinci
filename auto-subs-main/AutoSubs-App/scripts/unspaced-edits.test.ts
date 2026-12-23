import assert from 'node:assert/strict';
import test from 'node:test';
import { backendSegmentToSubtitle } from '../src/api/formatting-api.ts';
import { splitCaptionAt, mergeWithNext } from '../src/lib/subtitle-caption-ops.ts';
import { preserveSubtitleEdits, usesWordSpaces } from '../src/lib/subtitle-edits.ts';
import type { Subtitle } from '../src/types.ts';

/** A caption as the formatter gives it: `|` divides its words, 0.1 s a character. */
function caption(text: string, start = 0): Subtitle {
    let at = start;
    const words = text.split('|').map(piece => {
        const word = piece.replace('\n', '');
        const from = at;
        at += word.trim().length / 10;
        return { word, start: Number(from.toFixed(3)), end: Number(at.toFixed(3)) };
    });
    return backendSegmentToSubtitle({ start, end: at, text: text.replaceAll('|', ''), words }, 0);
}
const plain = (text: string) => caption(text.replace('\n', ''));
const words = (captions: Subtitle[]) => captions.flatMap(cue => cue.words.map(word => word.word));

const JAPANESE = '全|員|が|2024|年|に|YouTube|で|\n見|ま|し|た。';
const THAI = 'เ|ร|า|ดู| YouTube| ทุ|ก|\nวั|น|ห|ยุ|ด';

test('each word knows its line in scripts without spaces', () => {
    assert.deepEqual(caption(JAPANESE).words.map(word => word.line_number), [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
    assert.deepEqual(caption(THAI).words.map(word => word.line_number), [0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1]);
    assert.deepEqual(caption('Muy| buenos|\ndías,| dijo').words.map(word => word.line_number), [0, 0, 1, 1]);
});

test('a second line is not an edit, whatever the language of the transcript', () => {
    for (const [text, language] of [[JAPANESE, 'ja'], [JAPANESE, 'es'], [JAPANESE, 'auto'], [THAI, 'th'], [THAI, 'auto']]) {
        const source = [plain(text)];
        assert.deepEqual(preserveSubtitleEdits(source, [caption(text)], language), { segments: source, changed: false });
    }
});

test('a line can break inside a token of an older version', () => {
    const word = { word: 'one two three', start: 0, end: 3, line_number: 0 };
    const source: Subtitle[] = [{ id: 0, start: 0, end: 3, text: 'one two three', words: [word] }];
    assert.equal(preserveSubtitleEdits(source, [{ ...source[0], text: 'one two\nthree' }]).changed, false);
    assert.equal(preserveSubtitleEdits(source, [{ ...source[0], text: 'one two\nfour' }]).changed, true);
});

test('a correction changes only its own words', () => {
    const japanese = preserveSubtitleEdits([plain(JAPANESE)], [{ ...caption(JAPANESE), text: '全員が2024年にYouTubeで\n聞きました。' }], 'ja');
    assert.deepEqual(words(japanese.segments), ['全', '員', 'が', '2024', '年', 'に', 'YouTube', 'で', '聞', 'き', 'ま', 'し', 'た。']);
    assert.equal(japanese.segments[0].text, '全員が2024年にYouTubeで聞きました。');
    const source = plain(JAPANESE).words;
    assert.deepEqual(japanese.segments[0].words.slice(0, 8), source.slice(0, 8));
    assert.deepEqual(japanese.segments[0].words.slice(-3), source.slice(-3));

    const thai = preserveSubtitleEdits([plain(THAI)], [{ ...caption(THAI), text: 'เราดู TikTok ทุก\nวันหยุด' }], 'th');
    assert.deepEqual(words(thai.segments), ['เ', 'ร', 'า', 'ดู', ' TikTok', ' ทุ', 'ก', 'วั', 'น', 'ห', 'ยุ', 'ด']);
    assert.equal(thai.segments[0].text, 'เราดู TikTok ทุกวันหยุด');
});

test('a space is typed and removed as it is written', () => {
    const typed = preserveSubtitleEdits([plain('東|京|タ|ワ|ー')], [{ ...caption('東|京|タ|ワ|ー'), text: '東京 タワー' }], 'ja');
    assert.equal(typed.changed, true);
    assert.equal(typed.segments[0].text, '東京 タワー');
    assert.equal(preserveSubtitleEdits(typed.segments, typed.segments, 'ja').changed, false);
    const removed = preserveSubtitleEdits(typed.segments, [{ ...typed.segments[0], text: '東京タワー' }], 'ja');
    assert.equal(removed.segments[0].text, '東京タワー');
    assert.deepEqual(removed.segments[0].words.map(word => word.start), typed.segments[0].words.map(word => word.start));
});

test('each caption follows its own script', () => {
    const spaces = (text: string) => usesWordSpaces([{ text } as Subtitle], 'es');
    assert.deepEqual(['Hola a todos', '今日はYouTubeを見た', 'ขอบคุณ', '감사합니다', 'The word 你好 means hello'].map(spaces), [true, false, false, true, true]);
    // Without letters, the language of the transcript tells.
    assert.equal(usesWordSpaces([{ text: '2024' } as Subtitle], 'ja'), false);
    assert.equal(usesWordSpaces([{ text: '2024' } as Subtitle], 'es'), true);

    const mixed = [caption('Hola| a| todos'), caption(THAI.replace('\n', ''), 5)];
    const split = splitCaptionAt(mixed, 1, 'เราดู'.length, 'es');
    assert.ok(split.ok);
    assert.deepEqual(split.subtitles.map(cue => cue.text), ['Hola a todos', 'เราดู', 'YouTube ทุกวันหยุด']);
    const parts = splitCaptionAt([caption(JAPANESE.replace('\n', ''))], 0, '全員が'.length, 'es');
    assert.ok(parts.ok);
    assert.deepEqual(mergeWithNext(parts.subtitles, 0, 'es').map(cue => cue.text), [plain(JAPANESE).text]);
});
