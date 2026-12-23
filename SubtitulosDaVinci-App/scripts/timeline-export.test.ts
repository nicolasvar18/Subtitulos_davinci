import assert from 'node:assert/strict';
import test from 'node:test';
import { exportTimeline, type ExportStatus, type TimelineExporter } from '../src/lib/timeline-export.ts';

const DONE: ExportStatus = { state: 'done', path: '/audio/export.wav', offset: 1.5 };
const running = (percent: number): ExportStatus => ({ state: 'running', percent });
const coded = (code: string) => Object.assign(new Error(code), { code });

/** An editor that answers from a list. The test cancels from inside any of its steps. */
function editor(answers: Array<ExportStatus | Error>, steps: Partial<TimelineExporter> = {}) {
    const calls: string[] = [];
    let cancelled = false;
    const progress: number[] = [];
    const all: TimelineExporter = {
        start: async () => {},
        cancelStart: async () => false,
        status: async () => {
            const answer = answers.shift() ?? DONE;
            if (answer instanceof Error) throw answer;
            return answer;
        },
        cancel: async () => {},
        check: async (path) => path,
        discard: async () => {},
        ...steps,
    };
    const logged = Object.fromEntries(
        Object.entries(all).map(([name, step]) => [
            name,
            (...args: [string]) => {
                calls.push(name);
                return (step as (...args: [string]) => Promise<unknown>)(...args);
            },
        ]),
    ) as unknown as TimelineExporter;
    return {
        calls,
        progress,
        cancel: () => {
            cancelled = true;
        },
        run: (sleep: (ms: number) => void = () => {}) =>
            exportTimeline(logged, {
                isCancelled: () => cancelled,
                onProgress: (percent) => progress.push(percent),
                sleep: async (ms) => {
                    sleep(ms);
                    await new Promise((resolve) => setImmediate(resolve));
                },
            }),
        count: (name: string) => calls.filter((call) => call === name).length,
    };
}

test('the audio comes back with its place on the timeline', async () => {
    const resolve = editor([running(10), running(60)], { check: async (path) => path.replace('.wav', '.mov') });
    assert.deepEqual(await resolve.run(), { path: '/audio/export.mov', offset: 1.5 });
    assert.deepEqual(resolve.progress, [10, 60]);
    assert.equal(resolve.count('cancel'), 0);
});

test('nothing starts after a cancel', async () => {
    const resolve = editor([]);
    resolve.cancel();
    assert.equal(await resolve.run(), null);
    assert.deepEqual(resolve.calls, []);
});

test('a cancel reaches the editor while it is still starting', async () => {
    let giveUp = (_error: Error) => {};
    let asked = 0;
    const resolve = editor([], {
        start: () => {
            setImmediate(() => resolve.cancel());
            return new Promise((_, reject) => {
                giveUp = reject;
            });
        },
        // The first times the editor doesn't have the request yet.
        cancelStart: async () => {
            if (++asked < 3) return false;
            giveUp(coded('render_cancelled'));
            return true;
        },
    });
    assert.equal(await resolve.run(), null);
    assert.equal(asked, 3);
    assert.equal(resolve.count('status'), 0);
});

test('a render that started in spite of the cancel is stopped', async () => {
    const resolve = editor([running(10)], {
        start: async () => {
            resolve.cancel();
        },
    });
    assert.equal(await resolve.run(), null);
    assert.equal(resolve.count('cancel'), 1);
    assert.equal(resolve.count('status'), 0);
});

test('a cancel while waiting for an answer, or between two, stops the render once', async () => {
    const asking = editor([], {
        status: async () => {
            asking.cancel();
            return running(20);
        },
    });
    assert.equal(await asking.run(), null);
    assert.equal(asking.count('cancel'), 1);

    const pausing = editor([running(20), running(40), running(60)]);
    assert.equal(await pausing.run(() => pausing.progress.length === 2 && pausing.cancel()), null);
    assert.equal(pausing.count('cancel'), 1);
    assert.equal(pausing.count('status'), 2);
});

test('some answers can be missing, but not ten in a row', async () => {
    const silence = (times: number) => Array.from({ length: times }, () => coded('bridge_timeout'));
    const slow = editor([...silence(9), running(50), ...silence(9)]);
    assert.deepEqual(await slow.run(), { path: '/audio/export.wav', offset: 1.5 });
    const gone = editor(silence(10));
    await assert.rejects(gone.run(), { code: 'bridge_timeout' });
    // And a cancel doesn't wait for them.
    const cancelled = editor(silence(10), {
        status: async () => {
            cancelled.cancel();
            throw coded('bridge_timeout');
        },
    });
    assert.equal(await cancelled.run(), null);
    assert.equal(cancelled.count('status'), 1);
    assert.equal(cancelled.count('cancel'), 1);
});

test('a failed export says why', async () => {
    const resolve = editor([running(10), { state: 'failed', error: coded('render_failed') }]);
    await assert.rejects(resolve.run(), { code: 'render_failed' });
    await assert.rejects(editor([], { start: async () => Promise.reject(coded('timeline_changed')) }).run(), {
        code: 'timeline_changed',
    });
});

test('a cancel after the render deletes the file', async () => {
    const resolve = editor([], {
        check: async (path) => {
            resolve.cancel();
            return path;
        },
    });
    assert.equal(await resolve.run(), null);
    assert.equal(resolve.count('discard'), 1);
    assert.equal(resolve.count('cancel'), 0);
});

test('a cancel that gets no answer is said again, and in the end reported', async () => {
    let failures = 2;
    const busy = editor([], {
        start: async () => busy.cancel(),
        cancel: async () => {
            if (failures-- > 0) throw coded('bridge_timeout');
        },
    });
    assert.equal(await busy.run(), null);
    assert.equal(busy.count('cancel'), 3);

    const gone = editor([], {
        start: async () => gone.cancel(),
        cancel: async () => Promise.reject(coded('bridge_timeout')),
    });
    await assert.rejects(gone.run(), { code: 'bridge_timeout' });
});
