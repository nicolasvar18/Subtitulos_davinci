import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { formatTimecode, generateSrt, generateVtt, parseSrt } from "../src/lib/srt-utils.ts";
import type { Speaker, Subtitle } from "../src/types.ts";

interface FixtureCase {
  name: string;
  cues: { start: number; end: number; text: string }[];
  srt: string[];
  vtt: string[];
}

// The Rust writer reads the same file; see `crates/transcription-engine/src/export.rs`.
const fixture: { cases: FixtureCase[] } = JSON.parse(
  readFileSync(new URL("./fixtures/subtitle-export.json", import.meta.url), "utf8"),
);

const subtitles = (cues: FixtureCase["cues"]): Subtitle[] => cues.map((cue, id) => ({ id, ...cue, words: [] }));

const speaker = (name: string): Speaker => ({ name, style: "Fill", color: "#ff0000", sample: { start: 0, end: 1 } });

assert.ok(fixture.cases.length >= 10);
for (const { name, cues, srt, vtt } of fixture.cases) {
  test(`SRT and WebVTT agree with the Rust writer: ${name}`, () => {
    const input = subtitles(cues);
    const before = JSON.stringify(input);
    assert.equal(generateSrt(input), srt.join("\n"));
    assert.equal(generateVtt(input), vtt.join("\n"));
    assert.equal(JSON.stringify(input), before, "exporting must not change the captions");
  });
}

test("a written SRT reads back with the same text and times to the millisecond", () => {
  for (const { cues } of fixture.cases) {
    const read = parseSrt(generateSrt(subtitles(cues)));
    const again = parseSrt(generateSrt(read.map((cue, id) => ({ ...cue, id, words: [] }))));
    assert.deepEqual(again, read);
  }
});

test("exporting writes nothing to the console", (context) => {
  const log = context.mock.method(console, "log", () => undefined);
  generateSrt(subtitles([{ start: 0, end: 1, text: "private" }]));
  generateVtt(subtitles([{ start: 0, end: 1, text: "private" }]));
  assert.equal(log.mock.callCount(), 0);
});

test("a single time is rounded, and nonsense reads as zero", () => {
  assert.equal(formatTimecode(3.279), "00:00:03,279");
  assert.equal(formatTimecode(59.9996), "00:01:00,000");
  assert.equal(formatTimecode(-2), "00:00:00,000");
  assert.equal(formatTimecode(Number.NaN), "00:00:00,000");
});

test("WebVTT can carry speaker names, escaped, and never font tags", () => {
  const spoken: Subtitle[] = [
    { id: 0, start: 0, end: 1, text: "Hi", words: [], speaker_id: "1" },
    { id: 1, start: 1, end: 2, text: "There", words: [], speaker_id: "?" },
  ];
  const options = { includeSpeakerLabels: true, colorBySpeaker: true, speakers: [speaker("Ann & <Bob>")] };
  assert.equal(
    generateVtt(spoken, options),
    "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nAnn &amp; &lt;Bob&gt;: Hi\n\n00:00:01.000 --> 00:00:02.000\nThere\n",
  );
  assert.match(generateSrt(spoken, options), /<font color="#FF0000">Ann & <Bob>: Hi<\/font>/);
});

test("malformed entries are skipped, and a missing list is an error", () => {
  const broken = [null, {}, { start: "1", end: "2.5", text: "kept" }, { start: 3, end: 4 }] as unknown as Subtitle[];
  assert.equal(generateSrt(broken), "1\n00:00:01,000 --> 00:00:02,500\nkept\n");
  assert.throws(() => generateSrt(undefined as unknown as Subtitle[]), /must be an array/);
});
