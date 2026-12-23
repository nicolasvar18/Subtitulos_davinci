import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
// @ts-expect-error - plain JavaScript build script without types
import { BEEP_ONSETS_S, amplitudeAt, analyseRender, beeps, burstOnsets, decodeWav, encodeWav, mergeRuns, tone, workDir } from "./timeline-probe.js";

const APP_DIR = path.join(path.dirname(fileURLToPath(import.meta.url)), "..");
const SOURCE = fs.readFileSync(path.join(APP_DIR, "scripts", "timeline-probe.js"), "utf8");
const LUA = fs.readFileSync(path.join(APP_DIR, "..", "Resolve-Integration", "diagnostics", "timeline_probe.lua"), "utf8");

// "a \195\177" as Lua writes it, back to "a ñ".
function luaStrings(source: string): string {
  return [...source.matchAll(/"((?:[^"\\]|\\.)*)"/g)]
    .map(([, body]) => {
      const bytes: number[] = [];
      for (const [, code, escape, char] of body.matchAll(/\\(\d{3})|\\(.)|([^\\])/g)) {
        if (code) bytes.push(Number(code));
        else bytes.push(...Buffer.from(escape === "n" ? "\n" : (escape ?? char)));
      }
      return Buffer.from(bytes).toString("utf8");
    })
    .join("");
}

function luaBlock(start: string, end: string): string {
  const from = LUA.indexOf(start);
  assert.notEqual(from, -1, start);
  return LUA.slice(from, LUA.indexOf(end, from));
}

function jsStrings(name: string): string {
  const [, body] = SOURCE.match(new RegExp(`const ${name} = ([^;]+);`)) ?? [];
  assert.ok(body, name);
  return [...body.matchAll(/'((?:[^'\\]|\\.)*)'/g)].map(([, s]) => s.replaceAll("\\n", "\n")).join("");
}

test("fixtures match what the Lua probe looks for", () => {
  assert.equal(jsStrings("EXTERNAL_TEXT"), luaStrings(luaBlock("local EXTERNAL_TEXT", "\nlocal CONFIGS").split("\n--")[0]));
  assert.equal(jsStrings("SPECIAL_DIRS"), luaStrings(luaBlock("local SPECIAL_DIRS", "\n}")));
  assert.equal(jsStrings("SPECIAL_WAVS"), luaStrings(luaBlock("local SPECIAL_WAVS", "\n")));
  assert.equal(jsStrings("RENDER_SPECIAL_DIR"), luaStrings(luaBlock("local RENDER_SPECIAL_DIR", "\n")));
  const [, onsets] = LUA.match(/local BEEP_ONSETS_S = \{([^}]+)\}/) ?? [];
  assert.deepEqual(onsets.split(",").map(Number), BEEP_ONSETS_S);
  assert.equal(LUA.split("__TIMELINE_PROBE_WORK_DIR__").length, 2);
});

test("the work folder follows SubtitulosDaVinci' data folder on every platform", () => {
  assert.equal(workDir({}, "darwin", "/Users/ñ"), "/Users/ñ/Library/Application Support/com.subtitulosdavinci/timeline-probe");
  assert.equal(workDir({}, "linux", "/home/a"), "/home/a/.local/share/com.subtitulosdavinci/timeline-probe");
  assert.equal(workDir({ XDG_DATA_HOME: "/data" }, "linux", "/home/a"), "/data/com.subtitulosdavinci/timeline-probe");
});

test("beep onsets are located to the sample", () => {
  const { channels, sampleRate } = decodeWav(encodeWav(beeps()));
  assert.deepEqual(burstOnsets(channels[0], sampleRate), BEEP_ONSETS_S.map((s) => s * 48000));
});

// 24-bit stereo WAVE_FORMAT_EXTENSIBLE with an extra chunk, as editors write it.
function encodeExtensible24(samples: Float32Array | number[]): Buffer {
  const extra = Buffer.from("bext\x03\x00\x00\x00abc\x00", "latin1");
  const fmt = Buffer.alloc(48);
  fmt.write("fmt ", 0, "latin1");
  fmt.writeUInt32LE(40, 4);
  fmt.writeUInt16LE(0xfffe, 8);
  fmt.writeUInt16LE(2, 10);
  fmt.writeUInt32LE(48000, 12);
  fmt.writeUInt32LE(48000 * 6, 16);
  fmt.writeUInt16LE(6, 20);
  fmt.writeUInt16LE(24, 22);
  fmt.writeUInt16LE(1, 32);
  const data = Buffer.alloc(8 + samples.length * 6);
  data.write("data", 0, "latin1");
  data.writeUInt32LE(samples.length * 6, 4);
  Array.from(samples).forEach((v, i) => {
    data.writeIntLE(Math.round(v * (2 ** 23 - 1)), 8 + i * 6, 3);
    data.writeIntLE(Math.round(v * (2 ** 23 - 1)), 11 + i * 6, 3);
  });
  const body = Buffer.concat([Buffer.from("WAVE", "latin1"), extra, fmt, data]);
  const head = Buffer.alloc(8);
  head.write("RIFF", 0, "latin1");
  head.writeUInt32LE(body.length, 4);
  return Buffer.concat([head, body]);
}

// What Resolve should write: 240 frames of a 23.976 timeline from frame `markIn`,
// with the beeps clip recorded at frame `clipStart`.
const RATE = { fps_num: 24000, fps_den: 1001 };
const FRAME = (48000 * 1001) / 24000; // 2002 samples
function rendered({ markIn = 86424, frames = 240, clipStart = 86448, shift = 0, leak = 0 } = {}) {
  const source = beeps();
  const other = tone();
  const samples = new Array(frames * FRAME).fill(0).map((_, i) => {
    const at = i - (clipStart - markIn) * FRAME - shift;
    return (source[at] ?? 0) + leak * (other[at] ?? 0);
  });
  const render = { ...RATE, mark_in: markIn, mark_out: markIn + 239, a1_start: clipStart, beep_onsets_s: BEEP_ONSETS_S };
  return analyseRender(render, decodeWav(encodeExtensible24(samples)));
}

test("an exact render has no length or onset error", () => {
  const result = rendered();
  assert.equal(result.lengthErrorSamples, 0);
  assert.equal(result.markOutIsInclusive, true);
  assert.equal(result.onsetErrorsMs.length, 5, "the last beep starts 9 ms before the range ends");
  assert.ok(result.onsetErrorsMs.every((ms: number) => Math.abs(ms) < 0.001), String(result.onsetErrorsMs));
  assert.equal(result.unexpectedBeeps, 0);
  assert.ok(result.disabledTrackLevel < 0.001);
});

test("a shifted, shorter or leaking render is reported", () => {
  const late = rendered({ shift: 2002 });
  assert.equal(late.onsetErrorsMs.pop(), null, "one frame late pushes the last beep out of the file");
  assert.ok(late.onsetErrorsMs.every((ms: number) => Math.abs(ms - 41.708) < 0.01), String(late.onsetErrorsMs));
  const short = rendered({ frames: 239 });
  assert.equal(short.markOutIsInclusive, false);
  assert.equal(short.lengthErrorSamples, -2002);
  assert.ok(rendered({ leak: 1 }).disabledTrackLevel > 0.1, "the disabled track is audible");
});

test("tone level is measured as an amplitude", () => {
  assert.ok(Math.abs(amplitudeAt(tone(), 48000, 440) - 0.25) < 0.001);
  assert.ok(amplitudeAt(tone(), 48000, 1000) < 0.001);
});

test("sections missing from the second run come from the first", () => {
  const merged = mergeRuns([
    { version: { text: "21.0.4.5" }, renders: [{ pass: "R0" }], textplus: { passes: [] }, srt: {} },
    { version: { text: "21.0.4.5" }, srt: [{ timeline: "T1" }], renders: null },
  ]);
  assert.equal(merged.renders[0].pass, "R0");
  assert.equal(merged.srt[0].timeline, "T1");
});

test("the probe runs against a simulated Resolve", (t) => {
  if (process.platform === "win32" || spawnSync("luajit", ["-v"]).status !== 0) {
    t.skip("needs LuaJIT, the interpreter Resolve uses, and a POSIX shell");
    return;
  }
  const run = spawnSync("luajit", ["tests/timeline_probe_test.lua"], { cwd: APP_DIR, encoding: "utf8" });
  assert.equal(run.status, 0, run.stdout + run.stderr);
});
