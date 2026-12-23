import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
    engineName,
    enginesUsed,
    fallbackLanguages,
    isUnusual,
    languageLine,
    mainRecognition,
    percentText,
} from '../src/lib/recognition.ts';
import type { Subtitle } from '../src/types.ts';

const caption = (start: number, end: number, engine?: string, language = 'es'): Subtitle => ({
    id: 0,
    start,
    end,
    text: '',
    words: [],
    ...(engine ? { asr: { engine, language, reason: 'supported' } } : {}),
});

test('the main engine and language are those with most time', () => {
    const captions = [caption(0, 2, 'whisper-base', 'ja'), caption(2, 3, 'parakeet'), caption(3, 8, 'parakeet')];
    const main = mainRecognition(captions);
    assert.deepEqual(main, { engine: 'parakeet', language: 'es' });
    assert.equal(isUnusual(captions[0].asr, main), true);
    assert.equal(isUnusual(captions[1].asr, main), false);
});

test('transcripts without recognition details have no main one', () => {
    assert.equal(mainRecognition([caption(0, 1)]), null);
    assert.equal(isUnusual(undefined, null), false);
});

test('an engine this version does not know keeps its own name', () => {
    assert.equal(engineName('parakeet'), 'Parakeet');
    assert.equal(engineName('canary'), 'canary');
});

test('engines are counted by caption, the most used first', () => {
    const captions = [caption(0, 9, 'whisper-base', 'ja'), caption(9, 10, 'parakeet'), caption(10, 11, 'parakeet'), caption(11, 12)];
    assert.deepEqual(enginesUsed(captions), [
        { engine: 'parakeet', captions: 2 },
        { engine: 'whisper-base', captions: 1 },
    ]);
    assert.deepEqual(enginesUsed([caption(0, 1)]), []);
});

test('confidence is written the way the app language writes percentages', () => {
    assert.equal(percentText(0.984, 'en'), '98%');
    assert.match(percentText(0.984, 'es'), /^98\s%$/);
    assert.equal(percentText(1.7, 'en'), '100%');
});

test('the small Whisper model wrote the languages Parakeet does not know', () => {
    const heard = (language: string) => ({ language, confidence: 0.9, seconds: 10 });
    const knows = (language: string) => ['es', 'en'].includes(language);
    assert.deepEqual(fallbackLanguages([heard('es'), heard('ja'), heard('ar')], knows), ['ja', 'ar']);
    assert.deepEqual(fallbackLanguages([heard('es')], knows), []);
    assert.deepEqual(fallbackLanguages([], knows), []);
});

test('the languages of a transcript fit in a few words', () => {
    const count = (languages: number) => `${languages} languages`;
    const heard = (language: string, confidence = 0.97) => ({ language, confidence, seconds: 10 });
    assert.equal(languageLine([heard('es')], undefined, 'en', count), 'Spanish 97%');
    assert.equal(languageLine([heard('es', 0)], undefined, 'en', count), 'Spanish');
    assert.equal(languageLine([heard('es'), heard('en')], undefined, 'en', count), 'Spanish, English');
    assert.equal(languageLine([heard('es'), heard('en'), heard('ja')], undefined, 'en', count), '3 languages');
    assert.equal(languageLine([], 'fr', 'en', count), 'French');
    assert.equal(languageLine([], 'auto', 'en', count), null);
    assert.equal(languageLine([], undefined, 'en', count), null);
});
