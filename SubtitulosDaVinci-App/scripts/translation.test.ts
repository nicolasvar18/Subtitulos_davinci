import assert from 'node:assert/strict'
import test from 'node:test'
import manifest from '../models.json' with { type: 'json' }
import { translationTargets, willTranslate } from '../src/lib/translation.ts'
import type { Model } from '../src/types'

const model = (id: string): Pick<Model, 'value' | 'engine' | 'languageSupport'> => {
  const found = manifest.models.find((m) => m.id === id)
  assert.ok(found, id)
  return { value: found.id, engine: found.engine, languageSupport: found.ui.languageSupport as Model['languageSupport'] }
}

test('Whisper translates into English only', () => {
  assert.deepEqual(translationTargets(model('small'), 'es'), ['en'])
  assert.deepEqual(translationTargets(model('small'), 'auto'), ['en'])
  assert.deepEqual(translationTargets(model('small'), 'en'), [])
})

test('models that only write what they hear offer no translation', () => {
  for (const id of ['small.en', 'large-v3-turbo', 'parakeet', 'auto', 'sense-voice']) {
    assert.deepEqual(translationTargets(model(id), 'es'), [], id)
  }
  assert.deepEqual(translationTargets(undefined, 'es'), [])
})

test('an imported model translates when the one it was made from does', () => {
  const imported = (baseModel?: string) => ({ ...model('small'), value: 'custom:1', baseModel })
  assert.deepEqual(translationTargets(imported('large-v3'), 'es'), ['en'])
  assert.deepEqual(translationTargets(imported('large-v3-turbo'), 'es'), [])
  assert.deepEqual(translationTargets(imported(), 'es'), ['en'])
})

test('Canary translates between its own languages when it knows which one is spoken', () => {
  const targets = translationTargets(model('canary'), 'es')
  assert.ok(targets.includes('fr') && targets.includes('en'))
  assert.ok(!targets.includes('es') && !targets.includes('ja'))
  assert.deepEqual(translationTargets(model('canary'), 'auto'), [])
  assert.deepEqual(translationTargets(model('canary'), 'ja'), [])
})

test('a switch left on by another model does nothing', () => {
  const asked = { translate: true, targetLanguage: 'en', language: 'es' }
  assert.equal(willTranslate(asked, model('small')), true)
  assert.equal(willTranslate(asked, model('auto')), false)
  assert.equal(willTranslate({ ...asked, targetLanguage: 'fr' }, model('small')), false)
  assert.equal(willTranslate({ ...asked, targetLanguage: 'fr' }, model('canary')), true)
  assert.equal(willTranslate({ ...asked, translate: false }, model('small')), false)
})
