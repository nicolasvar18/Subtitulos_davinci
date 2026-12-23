import assert from 'node:assert/strict';
import test from 'node:test';
import { errorCodeOf, errorSentence, isCancellation, isNothingOpen, isOffline } from '../src/lib/error-codes.ts';
import { explainError } from '../src/lib/explain-error.ts';

test('codes are found in fields, messages and JSON, as whole words', () => {
    assert.equal(errorCodeOf({ code: 'render_failed', message: 'x' }), 'render_failed');
    assert.equal(errorCodeOf(new Error('bridge_timeout: no answer in 30 s')), 'bridge_timeout');
    assert.equal(errorCodeOf('{"code":"locked_timeline"}'), 'locked_timeline');
    assert.equal(errorCodeOf('error [no_timeline]'), 'no_timeline');
    assert.equal(errorCodeOf('my_render_failed_flag'), null);
    assert.equal(errorCodeOf({ code: 'something_else', message: 'insert_failed' }), 'insert_failed');
    assert.equal(errorCodeOf({ code: 'unknown_function', message: 'Unknown function' }), 'bridge_protocol');
    assert.equal(errorCodeOf(undefined), null);
    assert.equal(errorCodeOf(new Error('Something broke')), null);
});

test('model commands reject with "code: sentence"', () => {
    const missing = 'models_missing: these models are not installed: parakeet, base';
    assert.equal(errorCodeOf(missing), 'models_missing');
    assert.equal(errorSentence(missing), 'these models are not installed: parakeet, base');
    assert.equal(errorSentence('Error: 3 of 4 files'), 'Error: 3 of 4 files');
    assert.equal(errorSentence('plain sentence without a code'), 'plain sentence without a code');
});

test('offline and nothing open are told apart from failures', () => {
    assert.equal(isOffline({ code: 'script_not_running' }), true);
    assert.equal(isOffline(new Error('DaVinci Resolve is not running or the script is closed')), true);
    assert.equal(isOffline(new Error('SubtitulosDaVinci bridge is unavailable')), true);
    assert.equal(isOffline({ code: 'render_failed' }), false);
    assert.equal(isNothingOpen({ code: 'no_timeline' }), true);
    assert.equal(isNothingOpen(new Error('No timeline detected in Resolve.')), true);
    assert.equal(isNothingOpen({ code: 'script_not_running' }), false);
});

test('stopping something is not a failure', () => {
    assert.equal(isCancellation('cancelled: cancelled'), true);
    assert.equal(isCancellation(new Error('Transcription cancelled')), true);
    assert.equal(isCancellation({ code: 'render_cancelled', message: 'x' }), true);
    assert.equal(isCancellation({ code: 'insert_cancelled', message: 'x' }), true);
    assert.equal(isCancellation('disk_full: the disk is full'), false);
    assert.equal(isCancellation(undefined), false);
});

test('a known code gets its translated explanation and keeps the original text', () => {
    const t = (key: string) => `<${key}>`;
    assert.deepEqual(explainError('disk_full: not enough disk space: 900 MB needed, 12 MB free', t, 'Download failed'), {
        title: '<errors.disk_full.title>',
        message: '<errors.disk_full.message>',
        detail: 'not enough disk space: 900 MB needed, 12 MB free',
        code: 'disk_full',
    });
    const coded = Object.assign(new Error('Resolve refused'), { code: 'locked_timeline', detail: 'AddTrack returned false' });
    assert.equal(explainError(coded, t, 'x').detail, 'Resolve refused\nAddTrack returned false');
});

test('anything else keeps its own words', () => {
    const t = (key: string) => key;
    assert.deepEqual(explainError(new Error('The file has no audio'), t, 'Transcription failed'), {
        title: 'Transcription failed',
        message: 'The file has no audio',
        code: null,
    });
    assert.equal(explainError(undefined, t, 'Transcription failed').message, 'Transcription failed');
});
