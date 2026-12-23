import assert from "node:assert/strict";
import test from "node:test";
import { speakerIdBase, speakerIndexOf, withPositionalSpeakers } from "../src/lib/speaker-label.ts";

const captions = (...ids: Array<string | undefined>) => ids.map((speaker_id, id) => ({ id, speaker_id }));
const idsOf = (subtitles: Array<{ speaker_id?: string }>) => subtitles.map(subtitle => subtitle.speaker_id);

test("a gap in the speaker numbers of an old transcript is closed", () => {
  const fixed = withPositionalSpeakers(captions("1", "3", "?", undefined, "1", "4"), 3);
  assert.deepEqual(idsOf(fixed), ["1", "2", "?", undefined, "1", "3"]);
  const base = speakerIdBase(fixed);
  assert.deepEqual(["1", "2", "3"].map(id => speakerIndexOf(id, 3, base)), [0, 1, 2]);
});

test("speakers that already fit the list keep their ids", () => {
  for (const [subtitles, count] of [
    [captions("1", "2", "1"), 2],
    [captions("0", "1"), 2],
    // Whoever has no caption any more is still in the list.
    [captions("1", "3"), 3],
    [captions(undefined, "?"), 0],
    [captions("1", "5"), 0],
  ] as const) {
    assert.equal(withPositionalSpeakers(subtitles as never, count), subtitles);
  }
});

test("names instead of numbers go by who speaks first", () => {
  assert.deepEqual(idsOf(withPositionalSpeakers(captions("Ana", "Luis", "Ana"), 2)), ["1", "2", "1"]);
  assert.deepEqual(idsOf(withPositionalSpeakers(captions("Speaker 2", "Speaker 9"), 2)), ["1", "2"]);
});
