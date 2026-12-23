import assert from 'node:assert/strict';
import test from 'node:test';
import { customFromStyle, isCustomFormat, orderedStyles, pickCustomFormat, readCustomFormat } from '../src/lib/custom-format.ts';
import type { CaptionStyleValues } from '../src/lib/format-presets.ts';
import type { CustomFormat } from '../src/types.ts';

const base: CustomFormat = {
    formatStyle: 'youtube',
    textDensity: 'auto',
    maxLinesPerSubtitle: 1,
    customMaxCharsPerLine: 38,
    customMaxWordsPerLine: 3,
    customDensityUnit: 'words',
    customTiming: false,
    readingSpeed: 0,
    minCueDuration: 1,
    maxCueDuration: 6,
    minCueGap: 0,
};
const values: CaptionStyleValues = {
    maxLinesPerSubtitle: 1, customDensityUnit: 'chars', amount: 35,
    readingSpeed: 17, minCueDuration: 1, maxCueDuration: 7, minCueGap: 0.08,
};
const styles = { youtube: values };

test('a format is Custom once a line count, length or timing differs from its style', () => {
    assert.equal(isCustomFormat(base, styles), false);
    assert.equal(isCustomFormat({ ...base, maxLinesPerSubtitle: 2 }, styles), true);
    assert.equal(isCustomFormat({ ...base, textDensity: 'custom' }, styles), true);
    assert.equal(isCustomFormat({ ...base, customTiming: true }, styles), true);
    assert.equal(isCustomFormat({ ...base, formatStyle: 'custom' }, styles), true);
    assert.equal(isCustomFormat({ ...base, maxLinesPerSubtitle: 2 }, null), false);
});

test('a first Custom format has the numbers of the style it came from', () => {
    const custom = customFromStyle(base, values);
    assert.equal(isCustomFormat(custom, styles), true);
    assert.equal(custom.customMaxCharsPerLine, 35);
    assert.equal(custom.customMaxWordsPerLine, 3);
    assert.equal(custom.readingSpeed, 17);
    assert.equal(custom.minCueGap, 0.08);
    assert.equal(isCustomFormat(customFromStyle(base, null), null), true);
});

test('a saved Custom format reads back, and a broken one is ignored', () => {
    const custom = customFromStyle(base, values);
    assert.deepEqual(readCustomFormat(JSON.parse(JSON.stringify({ ...custom, extra: 1 })), ['youtube']), custom);
    assert.deepEqual(Object.keys(pickCustomFormat({ ...custom, extra: 1 } as CustomFormat)).includes('extra'), false);
    for (const broken of [null, 'x', { ...custom, readingSpeed: 'fast' }, { ...custom, minCueGap: -1 },
        { ...custom, textDensity: 'huge' }, { ...custom, formatStyle: 'gone' }, { ...custom, customTiming: 1 }]) {
        assert.equal(readCustomFormat(broken, ['youtube']), null);
    }
});

test('the main presets come first and older ones stay available', () => {
    assert.deepEqual(orderedStyles(['film', 'youtube', 'social', 'broadcast', 'standard']),
        ['standard', 'youtube', 'social', 'film', 'broadcast']);
    assert.deepEqual(orderedStyles(['youtube', 'film']), ['youtube', 'film']);
});
