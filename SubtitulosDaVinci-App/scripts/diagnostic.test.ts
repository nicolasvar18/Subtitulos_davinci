import assert from 'node:assert/strict';
import test from 'node:test';
import { buildDiagnostic, DIAGNOSTIC_LOG_LINES, redactPaths } from '../src/lib/diagnostic.ts';

test('paths are hidden on every system, whatever is in their names', () => {
    const cases: Array<[string, string]> = [
        ['open /Users/ana/Películas/mi vídeo final.mov', 'open <path>.mov'],
        ['open "/Users/ana/A b/c.wav" now', 'open "<path>.wav" now'],
        ["open '/Users/ana/A b/c.wav' now", "open '<path>.wav' now"],
        ["/Users/ana/L'été/clip.wav", '<path>.wav'],
        ['C:\\Users\\Ana María\\Videos\\x.mp4', '<path>.mp4'],
        ['{"path":"C:\\\\Users\\\\Ana\\\\x.mp4"}', '{"path":"<path>.mp4"}'],
        ['\\\\server\\share\\Proyecto\\x.srt', '<path>.srt'],
        ['~/Movies/SubtitulosDaVinci', '<path>'],
        ['file:///home/ana/x.json', '<path>.json'],
        ['/home/ana/日本語/字幕.json', '<path>.json'],
        ['saved (/tmp/a b/c.json)', 'saved (<path>'],
    ];
    for (const [input, expected] of cases) assert.equal(redactPaths(input), expected);
});

test('the reason after a path stays, but never another part of the path', () => {
    assert.equal(redactPaths('/Users/ana/a b.wav: No such file or directory (os error 2)'),
        '<path>.wav: No such file or directory (os error 2)');
    assert.equal(redactPaths('/Users/ana/clip.wav (os error 13)'), '<path>.wav (os error 13)');
    assert.equal(redactPaths('at /Users/ana/app/main.ts:12:5: boom'), 'at <path>.ts:12:5: boom');
    assert.equal(redactPaths('/Users/ana/v1.2 - boda/clip.wav'), '<path>.wav');
    assert.equal(redactPaths('/Users/ana/v1.2 - boda de Luis.wav'), '<path>.wav');
    assert.equal(redactPaths('/a/b.wav: copied to /Users/ana/c.wav'), '<path>.wav');
});

test('several paths, lines and ordinary slashes', () => {
    assert.equal(redactPaths('"/Users/ana/a.wav" to "/Users/ana/b.wav"'), '"<path>.wav" to "<path>.wav"');
    assert.equal(redactPaths('one /Users/ana/a\ntwo /Users/ana/b'), 'one <path>\ntwo <path>');
    for (const text of ['24000/1001 fps', 'and/or', 'https://huggingface.co/nvidia/parakeet', 'a / b', 'es-419']) {
        assert.equal(redactPaths(text), text);
    }
});

test('a diagnostic lists what is known and keeps only the newest log lines', () => {
    const logs = Array.from({ length: DIAGNOSTIC_LOG_LINES + 5 }, (_, index) => `line ${index}`).join('\n');
    const text = buildDiagnostic({
        title: 'Transcription failed',
        message: 'Could not read /Users/ana/x.wav',
        detail: 'Could not read /Users/ana/x.wav',
        code: 'render_failed',
        time: '2026-01-01T00:00:00Z',
        logs,
    });
    assert.ok(text.startsWith('Error: Transcription failed\nMessage: Could not read <path>.wav\nCode: render_failed\nTime:'));
    assert.ok(!text.includes('Detail:'));
    assert.ok(!text.includes('undefined'));
    assert.ok(!text.includes('line 4\n'));
    assert.ok(text.includes('line 5\n'));
    assert.ok(text.endsWith(`line ${DIAGNOSTIC_LOG_LINES + 4}`));
});
