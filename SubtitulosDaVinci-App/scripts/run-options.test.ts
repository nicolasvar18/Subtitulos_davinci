import assert from 'node:assert/strict'
import test from 'node:test'
import { toEnsureModelsRequest, toRunInfo, toTranscriptionOptions, usesForcedAlignment } from '../src/lib/run-options.ts'
import type { Model, Settings } from '../src/types'

const model = (value: string, engine: string): Model =>
  ({ value, engine, languageSupport: { kind: 'multilingual' } }) as Model

const settings = (changes: Partial<Settings> = {}): Settings =>
  ({
    language: 'auto',
    languageMode: 'single',
    allowedLanguages: [],
    translate: false,
    targetLanguage: 'en',
    enableDTW: true,
    enableVad: true,
    enableForcedAlignment: false,
    enableGpu: false,
    enableDiarize: false,
    maxSpeakers: null,
    diarizeBackend: 'sortformer',
    formatStyle: 'standard',
    textDensity: 'auto',
    maxLinesPerSubtitle: 2,
    textCase: 'none',
    removePunctuation: false,
    censorStyle: 'middle',
    keyTerms: ['Neiva', 'Huila'],
    customPrompt: '',
    ...changes,
  }) as Settings

const paths = { asrModelPath: '/models/asr' }
const audio = { path: '/tmp/a.wav', offset: 12.34567 }

test('the automatic model gets how to choose languages, the others do not', () => {
  const several = settings({ languageMode: 'list', allowedLanguages: ['es', 'en'] })
  const auto = toTranscriptionOptions(several, model('auto', 'auto'), audio, paths, [])
  assert.equal(auto.lang, 'auto')
  assert.equal(auto.languageMode, 'multi')
  assert.deepEqual(auto.allowedLanguages, ['es', 'en'])
  const whisper = toTranscriptionOptions(several, model('small', 'whisper'), audio, paths, [])
  assert.equal(whisper.languageMode, undefined)
  assert.equal(whisper.allowedLanguages, undefined)
})

test('the offset keeps whole milliseconds and the vocabulary reaches the model', () => {
  const options = toTranscriptionOptions(settings(), model('auto', 'auto'), audio, paths, ['caray'])
  assert.equal(options.offset, 12.346)
  assert.equal(options.customPrompt, 'Neiva, Huila')
  assert.deepEqual(options.censoredWords, ['caray'])
  assert.equal(options.captionStyle, 'standard')
})

test('the word aligner is left out while translating', () => {
  const both = settings({ enableForcedAlignment: true, translate: true, language: 'es' })
  assert.equal(usesForcedAlignment(both, model('small', 'whisper')), false)
  assert.equal(toEnsureModelsRequest(both, model('small', 'whisper')).enableForcedAlignment, false)
  // The automatic model never translates, so the switch has no effect on it.
  assert.equal(usesForcedAlignment(both, model('auto', 'auto')), true)
})

test('a speaker limit that is not a number means no limit', () => {
  assert.equal(toEnsureModelsRequest(settings({ maxSpeakers: Number.NaN }), model('auto', 'auto')).maxSpeakers, null)
  assert.equal(toEnsureModelsRequest(settings({ maxSpeakers: 0 }), model('auto', 'auto')).maxSpeakers, null)
  assert.equal(toEnsureModelsRequest(settings({ maxSpeakers: 3.7 }), model('auto', 'auto')).maxSpeakers, 3)
})

test('asking about models never allows a download by itself', () => {
  assert.equal(toEnsureModelsRequest(settings(), model('auto', 'auto')).allowDownload, undefined)
})

test('a transcript remembers the run that made it', () => {
  const options = toTranscriptionOptions(
    settings({ languageMode: 'list', allowedLanguages: ['es', 'en'] }), model('auto', 'auto'), audio, paths, [])
  assert.deepEqual(toRunInfo(options, '/app/Audio/session-1.wav'), {
    audioPath: '/app/Audio/session-1.wav',
    offset: 12.346,
    model: 'auto',
    language: 'auto',
    languageMode: 'multi',
    allowedLanguages: ['es', 'en'],
  })
  const fixed = toTranscriptionOptions(settings({ language: 'es' }), model('small', 'whisper'), audio, paths, [])
  assert.deepEqual(toRunInfo(fixed, undefined), { offset: 12.346, model: 'small', language: 'es' })
})

test('the exact rate of the timeline goes with the run and stays with its transcript', () => {
  const onTimeline = { ...audio, frameRate: { num: 30000, den: 1001, dropFrame: true } }
  const options = toTranscriptionOptions(settings(), model('auto', 'auto'), onTimeline, paths, [])
  assert.deepEqual(options.frameRate, { num: 30000, den: 1001 })
  assert.deepEqual(toRunInfo(options, undefined).frameRate, { num: 30000, den: 1001 })
  const fromFile = toTranscriptionOptions(settings(), model('auto', 'auto'), audio, paths, [])
  assert.equal('frameRate' in fromFile, false)
  assert.equal('frameRate' in toRunInfo(fromFile, undefined), false)
})
