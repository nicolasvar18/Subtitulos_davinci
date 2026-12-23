import assert from 'node:assert/strict'
import test from 'node:test'
import { formatSize } from '../src/lib/format-size.ts'

// Intl separates the number and the unit with different spaces per language.
const plain = (text: string) => text.replace(/\s/g, ' ')

test('sizes use the units of a download page', () => {
  assert.equal(plain(formatSize(670_480_000, 'en')), '670 MB')
  assert.equal(plain(formatSize(1_240_000_000, 'en')), '1.2 GB')
  assert.equal(plain(formatSize(1_240_000_000, 'es')), '1,2 GB')
  assert.equal(plain(formatSize(2_300_000, 'es')), '2,3 MB')
  assert.equal(plain(formatSize(643_854, 'en')), '644 kB')
})

test('an unknown or negative size never breaks the dialog', () => {
  assert.equal(plain(formatSize(0, 'en')), '0 kB')
  assert.equal(plain(formatSize(-5, 'en')), '0 kB')
})
