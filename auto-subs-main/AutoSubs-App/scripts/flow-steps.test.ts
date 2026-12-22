import assert from 'node:assert/strict';
import test from 'node:test';
import { flowSteps } from '../src/lib/flow-steps.ts';

type Input = Parameters<typeof flowSteps>[0];
const show = (overrides: Partial<Input> = {}) =>
    flowSteps({ mode: 'timeline', connected: true, view: 'source', outputOpen: false, inserted: false, ...overrides })
        .map(({ id, state }) => (state === 'done' ? `+${id}` : state === 'current' ? `[${id}]` : id)).join(' ');

test('a timeline goes from connecting to inserting', () => {
    assert.equal(show({ connected: false }), '[connect] configure transcribe review insert');
    assert.equal(show(), '+connect [configure] transcribe review insert');
    assert.equal(show({ view: 'running' }), '+connect +configure [transcribe] review insert');
    assert.equal(show({ view: 'document' }), '+connect +configure +transcribe [review] insert');
    assert.equal(show({ view: 'document', outputOpen: true }), '+connect +configure +transcribe +review [insert]');
    assert.equal(show({ view: 'document', inserted: true }), '+connect +configure +transcribe +review +insert');
});

test('a file needs no editor and ends in an export without one', () => {
    assert.equal(show({ mode: 'file', connected: false }), '[configure] transcribe review export');
    assert.equal(show({ mode: 'file', connected: true, view: 'document' }), '+configure +transcribe [review] insert');
    assert.equal(show({ mode: 'file', connected: false, view: 'queue' }), '+configure [transcribe] review export');
});

test('a transcript opened without Resolve is still in review', () => {
    assert.equal(show({ connected: false, view: 'document' }), '+connect +configure +transcribe [review] insert');
});
