import assert from 'node:assert/strict';
import test from 'node:test';
import { languageChoice, toLanguageOptions, type LanguageSettings } from '../src/lib/language-options.ts';

const settings = (overrides: Partial<LanguageSettings> = {}): LanguageSettings =>
    ({ language: 'auto', languageMode: 'single', allowedLanguages: [], ...overrides });

test('the automatic model gets the mode and the allowed languages', () => {
    assert.deepEqual(toLanguageOptions(settings(), true), { lang: 'auto', languageMode: 'single', allowedLanguages: [] });
    assert.deepEqual(toLanguageOptions(settings({ languageMode: 'multi', allowedLanguages: ['es'] }), true),
        { lang: 'auto', languageMode: 'multi', allowedLanguages: [] });
    assert.deepEqual(toLanguageOptions(settings({ languageMode: 'list', allowedLanguages: ['es', 'en', 'es'] }), true),
        { lang: 'auto', languageMode: 'multi', allowedLanguages: ['es', 'en'] });
    assert.deepEqual(toLanguageOptions(settings({ languageMode: 'list' }), true),
        { lang: 'auto', languageMode: 'multi', allowedLanguages: [] });
});

test('one allowed language, or a fixed one, leaves nothing to detect', () => {
    const fixed = { lang: 'es', languageMode: 'single', allowedLanguages: [] };
    assert.deepEqual(toLanguageOptions(settings({ languageMode: 'list', allowedLanguages: ['es'] }), true), fixed);
    assert.deepEqual(toLanguageOptions(settings({ language: 'es', languageMode: 'multi', allowedLanguages: ['en'] }), true), fixed);
});

test('other models get exactly what they did before', () => {
    assert.deepEqual(toLanguageOptions(settings({ languageMode: 'list', allowedLanguages: ['es'] }), false), { lang: 'auto' });
});

test('the control shows fixed whenever a language is set', () => {
    assert.equal(languageChoice(settings({ languageMode: 'multi' })), 'multi');
    assert.equal(languageChoice(settings({ language: 'fr', languageMode: 'multi' })), 'fixed');
});
