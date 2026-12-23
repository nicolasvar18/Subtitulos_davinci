#!/usr/bin/env node

// Installs Resolve-Integration/diagnostics/timeline_probe.lua into Resolve's
// Scripts menu, and turns what it measured into a readable report.
//
//   npm run timeline-probe -- install   fixtures, work folder and menu entry
//   npm run timeline-probe -- report    analyse the latest run
//   npm run timeline-probe -- clean     remove the menu entry and the work folder

import fs from 'fs';
import os from 'os';
import path from 'path';
import { fileURLToPath, pathToFileURL } from 'url';

const SCRIPTS_DIR = path.dirname(fileURLToPath(import.meta.url));
const PROBE_SOURCE = path.join(SCRIPTS_DIR, '..', '..', 'Resolve-Integration', 'diagnostics', 'timeline_probe.lua');
const CAPTION_BIN = path.join(SCRIPTS_DIR, '..', 'src-tauri', 'resources', 'caption-bin.drb');
const MENU_NAME = 'SubtitulosDaVinci Timeline Probe.lua';
const WORK_DIR_PLACEHOLDER = '__TIMELINE_PROBE_WORK_DIR__';

// These four must match timeline_probe.lua.
const EXTERNAL_TEXT = 'PROBE-EXTERNAL ñ á 日本語 Привет العربية\nLINE2\n';
const SPECIAL_DIRS = ['con espacios y tildes ñ á é', '日本語 Ελληνικά العربية'];
const SPECIAL_WAVS = ['beeps copia ñ.wav', 'beeps 日本.wav'];
const RENDER_SPECIAL_DIR = 'render ñ 日本';

const SAMPLE_RATE = 48000;
const FIXTURE_SECONDS = 12;
export const BEEP_ONSETS_S = [1.0, 2.5, 4.0, 6.25, 9.0];
const BEEP_HZ = 2000;
const BEEP_SECONDS = 0.08;
export const TONE_HZ = 440;

// --- locations -------------------------------------------------------------

export function workDir(env = process.env, platform = process.platform, home = os.homedir()) {
  if (platform === 'win32') {
    return path.join(env.LOCALAPPDATA ?? path.join(home, 'AppData', 'Local'), 'com.subtitulosdavinci', 'timeline-probe');
  }
  if (platform === 'darwin') {
    return path.join(home, 'Library', 'Application Support', 'com.subtitulosdavinci', 'timeline-probe');
  }
  return path.join(env.XDG_DATA_HOME ?? path.join(home, '.local', 'share'), 'com.subtitulosdavinci', 'timeline-probe');
}

function resolveScriptsDir() {
  const home = os.homedir();
  if (process.platform === 'win32') {
    const roaming = process.env.APPDATA ?? path.join(home, 'AppData', 'Roaming');
    return path.join(roaming, 'Blackmagic Design', 'DaVinci Resolve', 'Support', 'Fusion', 'Scripts', 'Utility');
  }
  if (process.platform === 'darwin') {
    return path.join(home, 'Library', 'Application Support', 'Blackmagic Design', 'DaVinci Resolve', 'Fusion', 'Scripts', 'Utility');
  }
  return path.join(home, '.local', 'share', 'DaVinciResolve', 'Fusion', 'Scripts', 'Utility');
}

// --- fixtures --------------------------------------------------------------

export function encodeWav(samples, sampleRate = SAMPLE_RATE) {
  const data = Buffer.alloc(44 + samples.length * 2);
  data.write('RIFF', 0, 'latin1');
  data.writeUInt32LE(36 + samples.length * 2, 4);
  data.write('WAVEfmt ', 8, 'latin1');
  data.writeUInt32LE(16, 16);
  data.writeUInt16LE(1, 20);
  data.writeUInt16LE(1, 22);
  data.writeUInt32LE(sampleRate, 24);
  data.writeUInt32LE(sampleRate * 2, 28);
  data.writeUInt16LE(2, 32);
  data.writeUInt16LE(16, 34);
  data.write('data', 36, 'latin1');
  data.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((value, i) => data.writeInt16LE(Math.round(Math.max(-1, Math.min(1, value)) * 32767), 44 + i * 2));
  return data;
}

// Cosine bursts: the first sample of each beep is already at full level, so its
// onset can be located to the sample.
export function beeps() {
  const samples = new Array(FIXTURE_SECONDS * SAMPLE_RATE).fill(0);
  for (const onset of BEEP_ONSETS_S) {
    const first = Math.round(onset * SAMPLE_RATE);
    for (let i = 0; i < BEEP_SECONDS * SAMPLE_RATE; i += 1) {
      samples[first + i] = 0.5 * Math.cos((2 * Math.PI * BEEP_HZ * i) / SAMPLE_RATE);
    }
  }
  return samples;
}

export function tone() {
  return Array.from({ length: FIXTURE_SECONDS * SAMPLE_RATE }, (_, i) => 0.25 * Math.sin((2 * Math.PI * TONE_HZ * i) / SAMPLE_RATE));
}

// --- install / clean ---------------------------------------------------------

function install() {
  const work = workDir();
  for (const dir of ['fixtures', 'out/render', `out/${RENDER_SPECIAL_DIR}`, 'out/user_render', 'out/srt', 'out/stills',
    ...SPECIAL_DIRS.map((name) => `paths/${name}`)]) {
    fs.mkdirSync(path.join(work, dir), { recursive: true });
  }
  const beepWav = encodeWav(beeps());
  fs.writeFileSync(path.join(work, 'fixtures', 'beeps_48k.wav'), beepWav);
  fs.writeFileSync(path.join(work, 'fixtures', 'tone_48k.wav'), encodeWav(tone()));
  fs.writeFileSync(path.join(work, 'fixtures', 'external_utf8.txt'), EXTERNAL_TEXT);
  fs.copyFileSync(CAPTION_BIN, path.join(work, 'fixtures', 'caption-bin.drb'));
  SPECIAL_DIRS.forEach((dir, i) => fs.writeFileSync(path.join(work, 'paths', dir, SPECIAL_WAVS[i]), beepWav));

  const source = fs.readFileSync(PROBE_SOURCE, 'utf8');
  if (source.split(WORK_DIR_PLACEHOLDER).length !== 2) {
    throw new Error(`${PROBE_SOURCE} must contain ${WORK_DIR_PLACEHOLDER} exactly once`);
  }
  const menuEntry = path.join(resolveScriptsDir(), MENU_NAME);
  fs.mkdirSync(path.dirname(menuEntry), { recursive: true });
  fs.writeFileSync(menuEntry, source.replace(WORK_DIR_PLACEHOLDER, () => work));

  console.log(`Installed ${menuEntry}`);
  console.log(`Work folder ${work}`);
  console.log(`\nIn Resolve: create an empty project named "SDV PROBE", open it, then run`);
  console.log(`Workspace > Scripts > ${MENU_NAME.replace(/\.lua$/, '')}. Follow the steps it prints and run it again.`);
  console.log('A fractional rate needs a project of its own that says so in its name, like "SDV PROBE 29.97 DF".');
}

function clean() {
  const menuEntry = path.join(resolveScriptsDir(), MENU_NAME);
  fs.rmSync(menuEntry, { force: true });
  fs.rmSync(workDir(), { recursive: true, force: true });
  console.log(`Removed ${menuEntry} and ${workDir()}`);
}

// --- WAV analysis ------------------------------------------------------------

export function decodeWav(buffer) {
  if (buffer.length < 12 || buffer.toString('latin1', 0, 4) !== 'RIFF' || buffer.toString('latin1', 8, 12) !== 'WAVE') {
    throw new Error('not a RIFF/WAVE file');
  }
  let format = null;
  for (let at = 12; at + 8 <= buffer.length;) {
    const id = buffer.toString('latin1', at, at + 4);
    const size = buffer.readUInt32LE(at + 4);
    const body = at + 8;
    if (id === 'fmt ') {
      const tag = buffer.readUInt16LE(body);
      format = {
        // WAVE_FORMAT_EXTENSIBLE keeps the real tag in its sub-format GUID.
        tag: tag === 0xfffe ? buffer.readUInt16LE(body + 24) : tag,
        channels: buffer.readUInt16LE(body + 2),
        sampleRate: buffer.readUInt32LE(body + 4),
        bits: buffer.readUInt16LE(body + 14),
      };
    } else if (id === 'data') {
      if (!format) throw new Error('data chunk before fmt chunk');
      const width = format.bits / 8;
      const frames = Math.floor(Math.min(size, buffer.length - body) / (width * format.channels));
      const read = sampleReader(buffer, format);
      const channels = Array.from({ length: format.channels }, (_, c) =>
        Float32Array.from({ length: frames }, (_, i) => read(body + (i * format.channels + c) * width)));
      return { ...format, frames, channels };
    }
    at = body + size + (size % 2);
  }
  throw new Error('no data chunk');
}

function sampleReader(buffer, { tag, bits }) {
  if (tag === 3 && bits === 32) return (at) => buffer.readFloatLE(at);
  if (tag === 1 && bits === 16) return (at) => buffer.readInt16LE(at) / 2 ** 15;
  if (tag === 1 && bits === 24) return (at) => buffer.readIntLE(at, 3) / 2 ** 23;
  if (tag === 1 && bits === 32) return (at) => buffer.readInt32LE(at) / 2 ** 31;
  throw new Error(`unsupported WAV format: tag ${tag}, ${bits} bits`);
}

// First sample of every burst that follows at least 50 ms below the threshold.
export function burstOnsets(samples, sampleRate, threshold = 0.1) {
  const onsets = [];
  let lastLoud = -Infinity;
  for (let i = 0; i < samples.length; i += 1) {
    if (Math.abs(samples[i]) >= threshold) {
      if (i - lastLoud > sampleRate * 0.05) onsets.push(i);
      lastLoud = i;
    }
  }
  return onsets;
}

// Level of one frequency, as an amplitude (Goertzel).
export function amplitudeAt(samples, sampleRate, hz) {
  const k = 2 * Math.cos((2 * Math.PI * hz) / sampleRate);
  let a = 0;
  let b = 0;
  for (const x of samples) {
    const c = x + k * a - b;
    b = a;
    a = c;
  }
  return samples.length ? (2 * Math.sqrt(Math.max(0, a * a + b * b - k * a * b))) / samples.length : 0;
}

// Compares a rendered WAV with the range the probe asked for. Beeps are at least
// 1.5 s apart, so the closest one within half a second is the right one.
export function analyseRender(render, wav) {
  const samplesPerFrame = (wav.sampleRate * render.fps_den) / render.fps_num;
  const inclusive = (render.mark_out - render.mark_in + 1) * samplesPerFrame;
  const clipAt = (render.a1_start - render.mark_in) * samplesPerFrame;
  const expected = render.beep_onsets_s
    .map((seconds) => clipAt + seconds * wav.sampleRate)
    .filter((at) => at >= 0 && at < wav.frames);
  const found = burstOnsets(wav.channels[0], wav.sampleRate);
  const onsetErrorsMs = expected.map((at) => {
    const offsets = found.map((onset) => ((onset - at) / wav.sampleRate) * 1000);
    const closest = offsets.reduce((best, ms) => (Math.abs(ms) < Math.abs(best) ? ms : best), Infinity);
    return Math.abs(closest) < 500 ? closest : null;
  });
  return {
    lengthErrorSamples: wav.frames - inclusive,
    markOutIsInclusive: Math.abs(wav.frames - inclusive) < samplesPerFrame / 2,
    onsetErrorsMs,
    unexpectedBeeps: found.length - onsetErrorsMs.filter((ms) => ms !== null).length,
    disabledTrackLevel: Math.max(...wav.channels.map((samples) => amplitudeAt(samples, wav.sampleRate, TONE_HZ))),
  };
}

// --- report ------------------------------------------------------------------

// The probe writes an empty Lua table as {}, whether it was a list or not.
function list(value) {
  return Array.isArray(value) ? value : Object.values(value ?? {});
}

function describeRender(render) {
  const title = `${render.pass} (${render.kind}, frames ${render.mark_in}..${render.mark_out} at ${render.fps_num}/${render.fps_den})`;
  if (!fs.existsSync(render.output_path)) {
    return [`${title}: no file. outcome=${render.outcome}${render.error ? `, error=${render.error}` : ''}`];
  }
  const wav = decodeWav(fs.readFileSync(render.output_path));
  const result = analyseRender(render, wav);
  const onsets = result.onsetErrorsMs.map((ms) => (ms === null ? 'missing' : ms.toFixed(3))).join(', ');
  return [
    `${title}: ${wav.sampleRate} Hz, ${wav.bits} bits, ${wav.channels.length} channel(s), format selected with ${render.wav?.chosen}`,
    `  length: ${result.lengthErrorSamples.toFixed(1)} samples off the inclusive range (MarkOut inclusive: ${result.markOutIsInclusive})`,
    `  beep onset errors in ms: ${onsets}; unexpected beeps: ${result.unexpectedBeeps}`,
    `  level of the disabled track: ${result.disabledTrackLevel.toFixed(5)} (0.25 when it is audible)`,
    `  user state differences: ${list(render.state_differences).join(' ; ') || 'none'}`,
  ];
}

function describeSubtitles(entry) {
  const tracks = list(entry.tracks).map((track, i) => `${i + 1}${track.locked ? ' (locked)' : ''}: ${track.items}`);
  return [
    `${entry.timeline} (${entry.fps}${entry.drop ? ' DF' : ''}, start frame ${entry.start_frame}): ${entry.found}/${entry.planned} cues found, `
      + `${entry.text_ok} with the exact text`,
    `  start rule: ${list(entry.best_start).join(' = ') || 'none'}; end rule: ${list(entry.best_end).join(' = ') || 'none'}`,
    `  subtitle tracks before: ${entry.tracks_before}; captions per track after: ${tracks.join(', ')}`,
  ];
}

// Each section comes from the latest run that measured it.
export function mergeRuns(runs) {
  const merged = {};
  for (const run of runs) {
    for (const key of ['version', 'renders', 'textplus', 'srt', 'results']) {
      const value = run[key];
      if (value && Object.keys(value).length > 0) merged[key] = value;
    }
  }
  return merged;
}

function report() {
  const out = path.join(workDir(), 'out');
  const files = fs.existsSync(out) ? fs.readdirSync(out).filter((name) => /^results_.*\.json$/.test(name)).sort() : [];
  if (files.length === 0) {
    console.error(`No results in ${out}. Run the probe in Resolve first.`);
    process.exitCode = 1;
    return;
  }
  const data = mergeRuns(files.map((name) => JSON.parse(fs.readFileSync(path.join(out, name), 'utf8'))));
  const lines = [`Resolve ${data.version?.text} ${data.version?.edition} on ${data.version?.platform}, ${files.length} run(s)`];
  lines.push('', '== Audio export', ...(data.renders ? list(data.renders).flatMap(describeRender) : ['not measured yet']));
  lines.push('', '== Text+ placement');
  if (data.textplus) {
    lines.push(`template ${data.textplus.template_fps} fps`);
    for (const pass of list(data.textplus.passes)) {
      lines.push(`${pass.timeline} ${pass.fps}${pass.drop ? ' DF' : ''} ${pass.pass}: start ${pass.exact_start}/${pass.planned_inside}, `
        + `duration ${pass.exact_duration}/${pass.planned_inside}, rules ${JSON.stringify(pass.rule_hits)}`);
    }
    for (const kind of ['perf_basic', 'perf_macro']) {
      const perf = data.textplus[kind];
      if (perf) lines.push(`${kind}: ${perf.placed}/${perf.asked} placed in ${perf.append_s} s, text in ${perf.text_s} s`);
    }
  } else {
    lines.push('not measured yet');
  }
  lines.push('', '== SRT', ...(data.srt ? list(data.srt).flatMap(describeSubtitles) : ['not measured yet (insert the SRT clips by hand, then run the probe again)']));
  const problems = list(data.results).filter((r) => r.status === 'FAIL' || r.status === 'WARN');
  lines.push('', `== Problems in the latest run: ${problems.length}`, ...problems.map((r) => `${r.status} ${r.id} :: ${r.detail}`));
  console.log(lines.join('\n'));
}

if (process.argv[1] && import.meta.url === pathToFileURL(fs.realpathSync(process.argv[1])).href) {
  const command = { install, report, clean }[process.argv[2]];
  if (command) {
    command();
  } else {
    console.error('usage: npm run timeline-probe -- install|report|clean');
    process.exitCode = 2;
  }
}
