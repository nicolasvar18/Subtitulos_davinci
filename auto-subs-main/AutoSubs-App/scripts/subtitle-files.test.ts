import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { decodeText, formatTimecode, generateSrt, generateVtt, parseSrt } from "../src/lib/srt-utils.ts";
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

const times = (srt: string) => parseSrt(srt).map(({ start, end, text }) => [start, end, text]);

test("times are read in every way that programs write them", () => {
  assert.deepEqual(times("1\n00:00:01,500 --> 00:00:02,000\nhola"), [[1.5, 2, "hola"]]);
  assert.deepEqual(times("1\n0:00:01.5 --> 0:00:02.25\nhola"), [[1.5, 2.25, "hola"]]);
  assert.deepEqual(times("1\n01:02,040 --> 01:03\nhola"), [[62.04, 63, "hola"]]);
  assert.deepEqual(times("1\n100:00:00,000 --> 100:00:01,000\nhola"), [[360000, 360001, "hola"]]);
  assert.deepEqual(times("1\n00:00:01,000-->00:00:02,000  X1:201 X2:516 Y1:397 Y2:423\nhola"), [[1, 2, "hola"]]);
  assert.deepEqual(times("1\n00:00:01.000 --> 00:00:02.000 align:start position:0%\nhola"), [[1, 2, "hola"]]);
  // An end before the start keeps its text.
  assert.deepEqual(times("1\n00:00:03,000 --> 00:00:02,000\nhola"), [[3, 3, "hola"]]);
});

test("a caption keeps its text whatever its blank lines are like", () => {
  const cues = "1\n00:00:01,000 --> 00:00:02,000\nuno\n\ndos\n2\n00:00:03,000 --> 00:00:04,000\ntres\n\n\n\n3\n00:00:05,000 --> 00:00:06,000\n1984\n";
  assert.deepEqual(times(cues), [[1, 2, "uno\ndos"], [3, 4, "tres"], [5, 6, "1984"]]);
  assert.deepEqual(times(cues.replaceAll("\n", "\r\n")), times(cues));
  assert.deepEqual(times(cues.replaceAll("\n", "\r")), times(cues));
  // Without numbers, one on the line above the times is text.
  assert.deepEqual(times("00:00:01,000 --> 00:00:02,000\nel año\n1984\n00:00:03,000 --> 00:00:04,000\ntres"), [[1, 2, "el año\n1984"], [3, 4, "tres"]]);
  // A caption that is only its number has no text.
  assert.deepEqual(times("1\n00:00:01,000 --> 00:00:02,000\n2\n00:00:03,000 --> 00:00:04,000\ndos"), [[3, 4, "dos"]]);
});

test("captions come in the order they are shown, without markup", () => {
  assert.deepEqual(
    times("2\n00:00:03,000 --> 00:00:04,000\n<font color=\"#FFFFFF\">dos</font>\n\n1\n00:00:01,000 --> 00:00:02,000\n{\\an8}<i>uno</i> <b>y</b> 3 < 4"),
    [[1, 2, "uno y 3 < 4"], [3, 4, "dos"]],
  );
});

test("a file without captions gives none", () => {
  for (const text of ["", "\uFEFF", "hola", "{\"segments\": []}", "1\n2\n3"]) assert.deepEqual(parseSrt(text), []);
});

test("files from before Unicode are read too", () => {
  const encode = (text: string) => new TextEncoder().encode(text);
  assert.equal(decodeText(encode("¿Qué año?")), "¿Qué año?");
  assert.equal(decodeText(Uint8Array.of(0xbf, 0x51, 0x75, 0xe9, 0x20, 0x61, 0xf1, 0x6f, 0x3f)), "¿Qué año?");
  assert.equal(decodeText(Uint8Array.of(0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2), "ru"), "Привет");
  assert.equal(decodeText(Uint8Array.of(0x93, 0xfa, 0x96, 0x7b), "ja-JP"), "日本");
  const wide = Buffer.from("\uFEFFaño", "utf16le");
  assert.equal(decodeText(wide), "año");
  assert.equal(decodeText(Buffer.from(wide).swap16()), "año");
});
