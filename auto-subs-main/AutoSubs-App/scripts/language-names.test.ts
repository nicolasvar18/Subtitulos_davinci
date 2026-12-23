import assert from 'node:assert/strict'
import test from 'node:test'
import { languageName, languageOptions, matchesLanguage } from '../src/lib/language-names.ts'
import { languageSummary, translationSummary } from '../src/lib/language-summary.ts'
import { languages } from '../src/lib/languages.ts'

const t = (key: string, values?: Record<string, unknown>) => {
  const texts: Record<string, string> = {
    'actionBar.common.auto': 'Auto',
    'actionBar.language.shortSingle': 'one language',
    'actionBar.language.shortMulti': 'several languages',
  }
  return texts[key] ?? `${key}:${values?.count}`
}

const settings = { language: 'auto', languageMode: 'single' as const, allowedLanguages: [] as string[] }

test('languages are named in the language of the app, with a capital', () => {
  assert.equal(languageName('es', 'es'), 'Español')
  assert.equal(languageName('de', 'fr'), 'Allemand')
  assert.equal(languageName('ja', 'ja'), '日本語')
})

test('codes Whisper made up and unknown codes still get a name', () => {
  assert.equal(languageName('jw', 'en'), 'Javanese')
  assert.equal(languageName('not a code', 'en'), 'Not a code')
})

test('the list has every language once, without the automatic choice', () => {
  const options = languageOptions('es')
  assert.equal(options.length, languages.length - 1)
  assert.equal(new Set(options.map((o) => o.value)).size, options.length)
  assert.ok(!options.some((o) => o.value === 'auto'))
})

test('a language is found by its name in English, in the app and in itself', () => {
  const german = languageOptions('es').find((o) => o.value === 'de')
  assert.equal(german?.label, 'Alemán')
  assert.deepEqual(german?.keywords, ['de', 'German', 'Deutsch'])
})

test('accents do not send a language to the end of the list', () => {
  const labels = languageOptions('es').map((o) => o.label)
  assert.ok(labels.indexOf('Árabe') < labels.indexOf('Bretón'))
})

test('typing the start of a name in any of its spellings finds the language', () => {
  const found = (query: string) => languageOptions('es').filter((o) => matchesLanguage(o, query)).map((o) => o.value)
  assert.deepEqual(found('ing'), ['en'])
  assert.deepEqual(found('ale'), ['de'])
  assert.deepEqual(found('aleman'), ['de'])
  assert.deepEqual(found('Deutsch '), ['de'])
  assert.deepEqual(found('日本'), ['ja'])
  assert.deepEqual(found('hait'), ['ht'])
  assert.deepEqual(found('xyz'), [])
  assert.equal(found('').length, languages.length - 1)
})

test('the language button says what the automatic model will do', () => {
  const auto = { value: 'auto' }
  assert.equal(languageSummary(settings, auto, t, 'en'), 'Auto · one language')
  assert.equal(languageSummary({ ...settings, languageMode: 'multi' }, auto, t, 'en'), 'Auto · several languages')
  assert.equal(
    languageSummary({ ...settings, languageMode: 'list', allowedLanguages: ['es', 'en'] }, auto, t, 'en'),
    'Auto · Spanish, English',
  )
  assert.equal(
    languageSummary({ ...settings, languageMode: 'list', allowedLanguages: ['es', 'en', 'fr'] }, auto, t, 'en'),
    'Auto · actionBar.language.count:3',
  )
  assert.equal(languageSummary({ ...settings, language: 'es' }, auto, t, 'es'), 'Español')
})

test('an empty list means any language, and other models only say Auto', () => {
  assert.equal(
    languageSummary({ ...settings, languageMode: 'list' }, { value: 'auto' }, t, 'en'),
    'Auto · several languages',
  )
  assert.equal(languageSummary({ ...settings, languageMode: 'multi' }, { value: 'small' }, t, 'en'), 'Auto')
})

test('a translation is only announced when the model can do it', () => {
  const whisper = { value: 'small', engine: 'whisper', languageSupport: { kind: 'multilingual' as const } }
  const automatic = { value: 'auto', engine: 'auto', languageSupport: { kind: 'multilingual' as const } }
  const asked = { translate: true, targetLanguage: 'en', language: 'es' }
  assert.equal(translationSummary(asked, whisper, 'es'), 'Inglés')
  assert.equal(translationSummary(asked, automatic, 'es'), null)
  assert.equal(translationSummary({ ...asked, translate: false }, whisper, 'es'), null)
})
