import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { test } from "node:test";
import manifest from "../models.json" with { type: "json" };

// Persisted settings refer to these models by their array index.
const existingModelIds = [
  "orukeet",
  "parakeet",
  "tiny",
  "tiny.en",
  "base",
  "base.en",
  "small",
  "small.en",
  "medium",
  "medium.en",
  "large-v3-turbo",
  "large-v3",
  "moonshine-tiny",
  "moonshine-tiny-ar",
  "moonshine-tiny-zh",
  "moonshine-tiny-ja",
  "moonshine-tiny-ko",
  "moonshine-tiny-uk",
  "moonshine-tiny-vi",
  "moonshine-base",
  "sense-voice",
  "canary",
  "cohere",
  "gigaam-v3",
  "gigaam-multilingual",
  "omni-asr-1b-ctc",
  "gigaam-v4-ctc",
  "cohere-2-nano",
  "cohere-2",
  "auto",
];

test("preserves model selections saved by earlier versions", () => {
  const modelIds = manifest.models.map((model) => model.id);
  assert.deepEqual(modelIds.slice(0, existingModelIds.length), existingModelIds);
});

test("the automatic model is made of models that exist", () => {
  const auto = manifest.models.find((model) => model.id === "auto");
  assert.ok(auto && "models" in auto.source);
  assert.deepEqual(auto.source.models, ["parakeet", "base"]);
  for (const id of auto.source.models) assert.ok(existingModelIds.includes(id));
});

test("the notices credit the makers of every model and link its licence", async () => {
  const rows = (await readFile(new URL("../../THIRD_PARTY_NOTICES.md", import.meta.url), "utf8")).split("\n");
  const { models, vad, diarize, diarizeSortformer, aligner } = manifest;
  for (const model of [...models, vad, diarize, diarizeSortformer, aligner]) {
    if (!("license" in model)) continue; // Automatic, made of two others
    const row = rows.find((line) => line.startsWith("|") && line.includes(`\`${model.id}\``));
    assert.ok(row?.includes(model.license.attribution) && row.includes(model.license.url), model.id);
  }
});
