#!/usr/bin/env node

// Checks what an installed app wrote for the recordings in src-tauri/tests/speech:
//
//   node scripts/check-transcripts.mjs <folder with es.json, en.json, ja.json and es.srt>
//
// The scripts that check the installers make that folder. The words are the ones that
// every correct build gets right, not the whole sentence: Whisper base makes mistakes in
// Japanese.

import assert from 'assert/strict';
import fs from 'fs';
import path from 'path';

const EXPECTED = {
  es: { engine: 'parakeet', words: ['medicamentos para aliviar el dolor', 'está prohibido su uso'], seconds: 7.68 },
  en: { engine: 'parakeet', words: ['a lot of things about birds', 'look like a dinosaur'], seconds: 5.4 },
  ja: { engine: 'whisper-base', words: ['必ずしも', '必要ありません'], seconds: 7.0 },
};

const folder = process.argv[2];
if (!folder) {
  console.error('Usage: node scripts/check-transcripts.mjs <folder>');
  process.exit(2);
}
const read = (name) => fs.readFileSync(path.join(folder, name), 'utf8');

for (const [language, expected] of Object.entries(EXPECTED)) {
  const transcript = JSON.parse(read(`${language}.json`));
  // Japanese has no spaces, but its subtitles have line breaks.
  const space = language === 'ja' ? '' : ' ';
  const text = transcript.segments.map((segment) => segment.text).join(' ').replace(/\s+/g, space);
  console.log(`${language}: ${text}`);
  assert.equal(transcript.language, language);
  assert.deepEqual(transcript.warnings, []);
  for (const words of expected.words) assert.ok(text.includes(words), `"${words}" is missing`);
  let last = 0;
  for (const { start, end, asr } of transcript.segments) {
    assert.equal(asr.engine, expected.engine);
    assert.ok(start >= last && end > start && end <= expected.seconds + 0.5, `${start} to ${end}`);
    last = end;
  }
}

const srt = read('es.srt');
assert.match(srt, /^1\r?\n00:00:0\d,\d{3} --> 00:00:0\d,\d{3}\r?\n/);
assert.ok(srt.includes('está'), 'the accents of es.srt are wrong');
console.log('Every transcript is right.');
