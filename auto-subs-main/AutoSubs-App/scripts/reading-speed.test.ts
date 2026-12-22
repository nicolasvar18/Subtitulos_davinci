import assert from 'node:assert/strict';
import test from 'node:test';
import { readingCharacters, readingSpeed, readsTooFast } from '../src/lib/reading-speed.ts';

test('characters are counted as the formatter counts them', () => {
    assert.equal(readingCharacters('hola, ¿qué tal?'), 15);
    assert.equal(readingCharacters('uno\ndos'), 6);
    assert.equal(readingCharacters('cancio\u0301n'), 7);
    assert.equal(readingCharacters('👨‍👩‍👧 ok'), 4);
});

test('speed is characters over time on screen', () => {
    assert.equal(readingSpeed({ start: 1, end: 3, text: ' veinte caracteres y. ' }), 10);
    assert.equal(readingSpeed({ start: 1, end: 3, text: '  ' }), 0);
    assert.equal(readingSpeed({ start: 1, end: 1, text: 'a' }), Infinity);
});

test('a caption held for exactly the time it needs is not too fast', () => {
    const text = 'x'.repeat(34);
    assert.equal(readsTooFast({ start: 0, end: 2, text }, 17), false);
    assert.equal(readsTooFast({ start: 0, end: 1.999, text }, 17), false);
    assert.equal(readsTooFast({ start: 0, end: 1.8, text }, 17), true);
    assert.equal(readsTooFast({ start: 0, end: 0.1, text }, 0), false);
    assert.equal(readsTooFast({ start: 0, end: 0.1, text }, undefined), false);
});
