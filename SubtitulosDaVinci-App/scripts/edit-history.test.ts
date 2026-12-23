import assert from 'node:assert/strict';
import test from 'node:test';
import { emptyHistory, HISTORY_LIMIT, recordEdit, redoEdit, TYPING_PAUSE_MS, undoEdit } from '../src/lib/edit-history.ts';

test('undo and redo walk the same steps in both directions', () => {
    let history = emptyHistory<string>();
    history = recordEdit(history, 'a', { focus: 0, now: 0 });
    history = recordEdit(history, 'b', { focus: 1, now: 1 });
    const first = undoEdit(history, { state: 'c', focus: 2 });
    assert.deepEqual(first?.step, { state: 'b', focus: 1 });
    const second = undoEdit(first!.history, { state: 'b', focus: 1 });
    assert.deepEqual(second?.step, { state: 'a', focus: 0 });
    assert.equal(undoEdit(second!.history, { state: 'a', focus: 0 }), null);
    const third = redoEdit(second!.history, { state: 'a', focus: 0 });
    assert.deepEqual(third?.step, { state: 'b', focus: 1 });
    const fourth = redoEdit(third!.history, { state: 'b', focus: 1 });
    assert.deepEqual(fourth?.step, { state: 'c', focus: 2 });
    assert.equal(redoEdit(fourth!.history, { state: 'c', focus: 2 }), null);
    assert.deepEqual(undoEdit(fourth!.history, { state: 'c', focus: 2 })?.step.state, 'b');
});

test('typing in one caption undoes together until a pause or another edit', () => {
    let history = emptyHistory<string>();
    history = recordEdit(history, '', { key: 'text:1', focus: 1, now: 0 });
    history = recordEdit(history, 'h', { key: 'text:1', focus: 1, now: 100 });
    history = recordEdit(history, 'ho', { key: 'text:1', focus: 1, now: 900 });
    assert.equal(history.past.length, 1);
    history = recordEdit(history, 'hol', { key: 'text:1', focus: 1, now: 900 + TYPING_PAUSE_MS + 1 });
    assert.equal(history.past.length, 2);
    history = recordEdit(history, 'hola', { key: 'text:2', focus: 2, now: 2000 });
    assert.equal(history.past.length, 3);
    history = recordEdit(history, 'x', { focus: 2, now: 2001 });
    history = recordEdit(history, 'y', { focus: 2, now: 2002 });
    assert.equal(history.past.length, 5);
    assert.equal(undoEdit(history, { state: 'z', focus: 2 })?.step.state, 'y');
});

test('typing after an undo starts its own step and drops the redo', () => {
    let history = recordEdit(emptyHistory<string>(), 'a', { key: 'text:0', focus: 0, now: 0 });
    history = recordEdit(history, 'b', { key: 'text:1', focus: 1, now: 10 });
    history = undoEdit(history, { state: 'c', focus: 1 })!.history;
    history = recordEdit(history, 'b', { key: 'text:0', focus: 0, now: 20 });
    assert.equal(history.past.length, 2);
    assert.equal(history.future.length, 0);
});

test('the history is bounded', () => {
    let history = emptyHistory<number>();
    for (let index = 0; index < HISTORY_LIMIT + 10; index++) history = recordEdit(history, index, { focus: null, now: index });
    assert.equal(history.past.length, HISTORY_LIMIT);
    assert.equal(history.past[0].state, 10);
});
