import assert from "node:assert/strict";
import test from "node:test";
import { toLayoutOptions } from "../src/lib/layout-options.ts";
import { CAPTION_STYLE_IDS, styleTiming, type CaptionStyleValues } from "../src/lib/format-presets.ts";
import { readStoredFormatSettings } from "../src/lib/format-settings.ts";

const layout = {
  formatStyle: "youtube" as const,
  maxLinesPerSubtitle: 1,
  textDensity: "auto" as const,
  customDensityUnit: "chars" as const,
  customMaxCharsPerLine: 35,
  customMaxWordsPerLine: 3,
  customTiming: false,
  readingSpeed: 15,
  minCueDuration: 1,
  maxCueDuration: 6,
  minCueGap: 0.1,
};

test("every style of 3.11.0 is still there, after Standard", () => {
  assert.deepEqual(CAPTION_STYLE_IDS, ["standard", "youtube", "social", "broadcast", "film"]);
});

test("a transcript stored with any style opens with it", () => {
  const stored = {
    ...layout, textCase: "none", removePunctuation: false,
    enableCensor: false, censoredWords: [], activeCensorLists: [], censorStyle: "middle",
  };
  for (const formatStyle of CAPTION_STYLE_IDS) {
    assert.equal(readStoredFormatSettings({ ...stored, formatStyle })?.formatStyle, formatStyle);
    assert.equal(toLayoutOptions({ ...layout, formatStyle }).captionStyle, formatStyle);
  }
});

test("a style alone sends only the style and line count", () => {
  const options = toLayoutOptions(layout);
  assert.equal(options.captionStyle, "youtube");
  assert.equal(options.maxLines, 1);
  assert.equal(options.textDensity, undefined);
  assert.equal(options.customMaxCharsPerLine, undefined);
  assert.equal(options.maxCharsPerSecond, undefined);
  assert.equal(options.minCueGap, undefined);
});

test("a maximum line length leaves the style's timing alone", () => {
  const options = toLayoutOptions({ ...layout, textDensity: "custom" });
  assert.equal(options.captionStyle, "youtube");
  assert.equal(options.customMaxCharsPerLine, 35);
  assert.equal(options.maxCharsPerSecond, undefined);
});

test("edited timing leaves the style's line length alone", () => {
  const options = toLayoutOptions({ ...layout, customTiming: true });
  assert.equal(options.textDensity, undefined);
  assert.equal(options.maxCharsPerSecond, 15);
  assert.equal(options.minCueGap, 0.1);
});

test("a word maximum sends words only", () => {
  const options = toLayoutOptions({ ...layout, textDensity: "custom", customDensityUnit: "words" });
  assert.equal(options.customMaxWordsPerLine, 3);
  assert.equal(options.customMaxCharsPerLine, undefined);
});

test("a format from before styles sends all of its own settings", () => {
  const options = toLayoutOptions({ ...layout, formatStyle: "custom", textDensity: "standard", customTiming: true });
  assert.equal(options.captionStyle, undefined);
  assert.equal(options.textDensity, "standard");
  assert.equal(options.maxCharsPerSecond, 15);
});

test("a style's timing is its timing settings", () => {
  const values: CaptionStyleValues = {
    maxLinesPerSubtitle: 1, customDensityUnit: "chars", amount: 42,
    readingSpeed: 20, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083,
  };
  assert.deepEqual(styleTiming(values), { readingSpeed: 20, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083 });
});
