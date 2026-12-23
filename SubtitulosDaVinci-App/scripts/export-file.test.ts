import assert from 'node:assert/strict';
import test from 'node:test';
import { buildSubtitleExportContent, subtitleExportDialogOptions } from '../src/lib/export-file.ts';
import type { Speaker, Subtitle } from '../src/types.ts';

const captions: Subtitle[] = [
    { id: 0, start: 1.5, end: 3, text: 'Hola\n<mundo>', words: [], speaker_id: '1' },
    { id: 1, start: 3600, end: 3601.25, text: 'Adiós', words: [], speaker_id: '2' },
];
const speaker = (name: string, color: string): Speaker => ({ name, color, style: 'Fill', sample: { start: 0, end: 1 } });
const speakers = [speaker('Alex', '#ffcc00'), speaker('Blair', '#00ccff')];

test('web subtitles are saved as .vtt', () => {
    assert.deepEqual(subtitleExportDialogOptions('vtt', 'clip'), {
        defaultPath: 'clip.vtt',
        filters: [{ name: 'WebVTT Files', extensions: ['vtt'] }],
    });
});

test('web subtitles hold only what is said, starting from zero hours', () => {
    assert.equal(
        buildSubtitleExportContent('vtt', captions, speakers),
        [
            'WEBVTT\n',
            '00:00:01.500 --> 00:00:03.000\nHola\n&lt;mundo&gt;\n',
            '01:00:00.000 --> 01:00:01.250\nAdiós\n',
        ].join('\n'),
    );
});

test('every format has its own content', () => {
    const contents = (['srt', 'srt-speakers', 'srt-colors', 'vtt', 'txt'] as const).map(format =>
        buildSubtitleExportContent(format, captions, speakers),
    );
    assert.equal(new Set(contents).size, contents.length);
});
