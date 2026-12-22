import assert from 'node:assert/strict';
import { test } from 'node:test';
import { frameTimecode } from '../src/lib/frame-timecode.ts';

const rate = (num: number, den: number, dropFrame = false) => ({ num, den, dropFrame });

test('counts frames from the start of the timeline', () => {
    assert.equal(frameTimecode(0, rate(24000, 1001)), '00:00:00:00');
    assert.equal(frameTimecode(86400, rate(24000, 1001)), '01:00:00:00');
    assert.equal(frameTimecode(86400 + 24 * 5 + 7, rate(24, 1)), '01:00:05:07');
    assert.equal(frameTimecode(60 * 61 + 59, rate(60, 1)), '00:01:01:59');
});

test('drop frame skips two labels a minute, except every tenth', () => {
    const df = rate(30000, 1001, true);
    assert.equal(frameTimecode(1799, df), '00:00:59;29');
    assert.equal(frameTimecode(1800, df), '00:01:00;02');
    assert.equal(frameTimecode(17981, df), '00:09:59;29');
    assert.equal(frameTimecode(17982, df), '00:10:00;00');
    assert.equal(frameTimecode(107892, df), '01:00:00;00');
});

test('drop frame at 59.94 skips four', () => {
    const df = rate(60000, 1001, true);
    assert.equal(frameTimecode(3599, df), '00:00:59;59');
    assert.equal(frameTimecode(3600, df), '00:01:00;04');
    assert.equal(frameTimecode(215784, df), '01:00:00;00');
});

test('without drop frame 29.97 counts every label', () => {
    assert.equal(frameTimecode(1800, rate(30000, 1001)), '00:01:00:00');
});
