import assert from 'node:assert/strict';
import test from 'node:test';
import { createDocumentSaver } from '../src/lib/document-saver.ts';

type Patch = { text?: string; speakers?: string };

/** A disk that is as slow, and as broken, as each test needs. */
function disk() {
    const files: Record<string, Patch> = {};
    const log: string[] = [];
    let hold: Promise<void> | null = null;
    let release = () => {};
    let broken: string | null = null;
    const saver = createDocumentSaver<Patch>({
        write: async (filename, patch) => {
            log.push(filename);
            await hold;
            if (broken === filename) throw new Error('disk full');
            files[filename] = { ...files[filename], ...patch };
        },
        delayMs: 5,
        onSaved: () => log.push('saved'),
        onFailed: (error) => log.push(`failed: ${(error as Error).message}`),
    });
    return {
        files,
        log,
        saver,
        pause: () => {
            hold = new Promise((resolve) => {
                release = resolve;
            });
        },
        resume: () => {
            hold = null;
            release();
        },
        breakFile: (filename: string | null) => {
            broken = filename;
        },
    };
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

test('changes are written together after a moment', async () => {
    const { files, log, saver } = disk();
    saver.schedule('a', { text: 'h' });
    saver.schedule('a', { text: 'ho' });
    saver.schedule('a', { speakers: 'Ana' });
    assert.deepEqual(files, {});
    await wait(20);
    assert.deepEqual(files, { a: { text: 'ho', speakers: 'Ana' } });
    assert.deepEqual(log, ['a', 'saved']);
});

test('a flush waits for the write that another one started', async () => {
    const { files, pause, resume, saver } = disk();
    pause();
    saver.schedule('a', { text: 'last words' });
    void saver.flush();
    let isSaved = false;
    const second = saver.flush().then((ok) => {
        isSaved = ok;
        assert.equal(files.a?.text, 'last words');
    });
    await wait(10);
    assert.equal(isSaved, false);
    resume();
    await second;
    assert.equal(isSaved, true);
});

test('a flush also writes what was changed while it was writing', async () => {
    const { files, pause, resume, saver } = disk();
    pause();
    saver.schedule('a', { text: 'one' });
    const first = saver.flush();
    saver.schedule('a', { text: 'two' });
    resume();
    assert.equal(await first, true);
    assert.equal(files.a.text, 'two');
    assert.equal(await saver.flush(), true);
});

test('what could not be written waits for the next try, under newer changes', async () => {
    const { files, log, breakFile, saver } = disk();
    breakFile('a');
    saver.schedule('a', { text: 'one', speakers: 'Ana' });
    saver.schedule('b', { text: 'other' });
    assert.equal(await saver.flush(), false);
    // One bad file doesn't hold back the others.
    assert.equal(files.b.text, 'other');
    assert.deepEqual(log, ['a', 'b', 'failed: disk full']);
    saver.schedule('a', { text: 'two' });
    breakFile(null);
    assert.equal(await saver.flush(), true);
    assert.deepEqual(files.a, { text: 'two', speakers: 'Ana' });
});

test('a change made while the same file fails to write goes on top', async () => {
    const { files, breakFile, pause, resume, saver } = disk();
    breakFile('a');
    pause();
    saver.schedule('a', { text: 'one', speakers: 'Ana' });
    const first = saver.flush();
    saver.schedule('a', { text: 'two' });
    resume();
    assert.equal(await first, false);
    breakFile(null);
    assert.equal(await saver.flush(), true);
    assert.deepEqual(files.a, { text: 'two', speakers: 'Ana' });
});

test('a deleted file is not written again', async () => {
    const { files, log, breakFile, pause, resume, saver } = disk();
    saver.schedule('a', { text: 'one' });
    saver.drop('a');
    assert.equal(await saver.flush(), true);
    assert.deepEqual(log, []);
    // Nor when it was deleted during a write that failed.
    breakFile('b');
    pause();
    saver.schedule('b', { text: 'one' });
    const writing = saver.flush();
    saver.drop('b');
    resume();
    assert.equal(await writing, true);
    breakFile(null);
    assert.equal(await saver.flush(), true);
    assert.deepEqual(files, {});
});

test('there is nothing to say when nothing waits', async () => {
    const { log, saver } = disk();
    assert.equal(await saver.flush(), true);
    assert.deepEqual(log, []);
});
