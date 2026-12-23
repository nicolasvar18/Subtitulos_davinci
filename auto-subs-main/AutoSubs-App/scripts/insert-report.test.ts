import assert from 'node:assert/strict';
import { test } from 'node:test';
import { describeMismatch, describeMismatches } from '../src/lib/insert-report.ts';

const t = (key: string, values: Record<string, unknown> = {}) =>
    [key.split('.').pop(), ...Object.entries(values).map(([name, value]) => `${name}=${value}`)].join(' ');
const rate = { num: 25, den: 1, dropFrame: false };

test('says whether a caption is missing, moved or has another length', () => {
    assert.equal(
        describeMismatch({ index: 3, wantStart: 90000, wantDuration: 50 }, rate, t),
        'missing number=3 at=01:00:00:00',
    );
    assert.equal(
        describeMismatch({ index: 4, wantStart: 90000, wantDuration: 50, gotStart: 90025, gotDuration: 50 }, rate, t),
        'moved number=4 want=01:00:00:00 got=01:00:01:00',
    );
    assert.equal(
        describeMismatch({ index: 5, wantStart: 90000, wantDuration: 50, gotStart: 90000, gotDuration: 49 }, rate, t),
        'resized number=5 want=50 got=49',
    );
});

test('counts frames when the rate is unknown', () => {
    assert.equal(describeMismatch({ index: 1, wantStart: 12, wantDuration: 5 }, undefined, t), 'missing number=1 at=12');
});

test('shows five problems and the number of the rest', () => {
    const many = Array.from({ length: 8 }, (_, n) => ({ index: n + 1, wantStart: n, wantDuration: 1 }));
    const lines = describeMismatches(many, rate, t);
    assert.equal(lines.length, 6);
    assert.equal(lines[5], 'more count=3');
    assert.deepEqual(describeMismatches([], rate, t), []);
});
