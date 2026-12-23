import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import manifest from "../../models.json";
import { DURATION, HEARD, SPEECH, STYLES, UNWRITTEN, layOut, sayAgain } from "@/dev/mock-speech";
import { normalizeUiLanguage } from "@/i18n";
import { useSettingsStore } from "@/stores/settings-store";
import type { BackendSegment } from "@/types";

/**
 * A stand-in for everything outside the web view, so the whole app runs in a
 * plain browser: `npx vite`, then open `/?mock`. Builds leave it out.
 *
 *   resolve=offline | empty           Resolve is closed, or has no timeline open
 *   models=none                       nothing is downloaded yet
 *   new                               first start, with the welcome screens
 *   settings={"language":"es"}        a returning user with these stored settings
 *   lang=es   theme=dark              how the app looks
 *   system=linux | windows            the computer it believes it runs on
 *   files=3                           how many files the file picker returns
 *   pace=10                           runs, exports and downloads ten times as fast
 *   fail=AddSubtitles:insert_failed   that command, or request to Resolve, fails with that code
 *   warn=parakeet_unavailable         the transcript comes with that warning
 *
 * `window.mock.files` holds what the app has written. `window.mock.timeline` can
 * be changed to open another timeline, and `window.mock.quit()` closes the app:
 * it answers whether the last edits were saved.
 */
const query = new URLSearchParams(window.location.search);

const HOME = "/Users/demo";
const DATA = `${HOME}/Library/Application Support/com.autosubs`;
const FOLDERS: Record<number, string> = { 6: `${HOME}/Documents`, 7: `${HOME}/Downloads`, 10: `${HOME}/Movies`, 12: "/tmp", 15: DATA, 21: HOME };

const pace = Number(query.get("pace")) || 1;
const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms / pace));

/** What the app asked for, as it arrives: the fields differ by command. */
type Args = Record<string, any>;

// --- Files, stores and dialogs ----------------------------------------------

const files = new Map<string, Uint8Array>();
const folders = new Set<string>();
const stores = new Map<number, Map<string, unknown>>();
const storeIds = new Map<string, number>();

const isFolder = (path: string) => folders.has(path) || [...files.keys()].some((file) => file.startsWith(`${path}/`));
const readJson = (path: string) => JSON.parse(new TextDecoder().decode(files.get(path)));
function readFile(path: string): Uint8Array {
  const bytes = files.get(path);
  if (!bytes) throw new Error(`No such file: ${path}`);
  return bytes;
}
const nameOf = (path: string) => path.split("/").pop() ?? "";

function openStore(path: string): number {
  let id = storeIds.get(path);
  if (id === undefined) {
    id = storeIds.size + 1;
    storeIds.set(path, id);
    stores.set(id, new Map());
  }
  return id;
}

function pickFile({ directory, multiple, filters }: Args) {
  if (directory) return "/Volumes/USB/models";
  const extensions: string[] = filters?.[0]?.extensions ?? [];
  if (extensions.includes("srt")) {
    const path = `${HOME}/Downloads/Entrevista.srt`;
    const text = "1\n00:00:01,000 --> 00:00:03,000\nHola a todos\n\n2\n00:00:03,500 --> 00:00:06,000\nEsto viene de un archivo\n";
    if (!files.has(path)) files.set(path, new TextEncoder().encode(text));
    return path;
  }
  if (extensions.includes("bin")) return `${HOME}/Downloads/ggml-custom.bin`;
  const media = ["Entrevista con Ana.mp4", "Toma 2, exterior.wav", "Presentación.m4a", "Making of.mov"];
  const picked = media.slice(0, Number(query.get("files")) || 1).map((name) => `${HOME}/Movies/${name}`);
  return multiple ? picked : picked[0];
}

/** The first button, which is the one that goes ahead. */
function answerDialog({ message, buttons }: Args) {
  console.info("[mock] dialog:", message);
  if (typeof buttons !== "object" || !buttons) return buttons === "YesNo" ? "Yes" : "Ok";
  return [Object.values(buttons)[0]].flat()[0];
}

const plugins: Record<string, (args: Args, headers: Record<string, string>) => unknown> = {
  "path|resolve_directory": ({ directory, path }) => [FOLDERS[directory] ?? HOME, path].filter(Boolean).join("/"),
  "path|join": ({ paths }) => paths.join("/").replace(/\/+/g, "/"),
  "path|dirname": ({ path }) => path.replace(/\/[^/]*$/, ""),
  "path|basename": ({ path, ext }) => (ext && path.endsWith(ext) ? nameOf(path).slice(0, -ext.length) : nameOf(path)),

  "fs|exists": ({ path }) => files.has(path) || isFolder(path),
  "fs|mkdir": ({ path }) => void folders.add(path),
  "fs|read_text_file": ({ path }) => readFile(path),
  "fs|read_file": ({ path }) => readFile(path),
  "fs|write_text_file": (bytes, headers) => void files.set(decodeURIComponent(headers.path), bytes as Uint8Array),
  "fs|read_dir": ({ path }) =>
    [...files.keys()]
      .filter((file) => file.startsWith(`${path}/`) && !file.slice(path.length + 1).includes("/"))
      .map((file) => ({ name: nameOf(file), isFile: true, isDirectory: false, isSymlink: false })),
  "fs|remove": ({ path }) => void files.delete(path),
  "fs|rename": ({ oldPath, newPath }) => {
    files.set(newPath, files.get(oldPath) ?? new Uint8Array());
    files.delete(oldPath);
  },
  "fs|copy_file": ({ fromPath, toPath }) => void files.set(toPath, files.get(fromPath) ?? new Uint8Array()),
  "fs|stat": ({ path }) => ({ isFile: files.has(path), isDirectory: isFolder(path), isSymlink: false, size: files.get(path)?.length ?? 0 }),

  "store|load": ({ path }) => openStore(path),
  "store|get_store": ({ path }) => storeIds.get(path) ?? null,
  "store|get": ({ rid, key }) => [stores.get(rid)?.get(key), stores.get(rid)?.has(key) ?? false],
  "store|has": ({ rid, key }) => stores.get(rid)?.has(key) ?? false,
  // The real one keeps JSON on disk, so nothing the app holds is shared with it.
  "store|set": ({ rid, key, value }) => void stores.get(rid)?.set(key, JSON.parse(JSON.stringify(value))),
  "store|delete": ({ rid, key }) => stores.get(rid)?.delete(key) ?? false,
  "store|save": () => null,

  "dialog|open": ({ options }) => pickFile(options),
  "dialog|save": ({ options }) => `${HOME}/Downloads/${nameOf(options.defaultPath)}`,
  "dialog|message": answerDialog,

  "app|version": () => "0.0.0-mock",
  "opener|open_url": ({ url }) => console.info("[mock] would open", url),
  "clipboard-manager|write_text": ({ text }) => void Object.assign(window.mock, { clipboard: text }),
};

// --- Models -----------------------------------------------------------------

type Entry = { id: string; repo?: string; files?: Array<{ size: number }>; source?: Args; license?: Args };
const AUTO_PARTS = ["parakeet", "base", manifest.vad.id];
const entries = [...manifest.models, manifest.vad, manifest.diarize, manifest.diarizeSortformer, manifest.aligner] as unknown as Entry[];
const installed = new Set(query.get("models") === "none" ? [] : [...AUTO_PARTS, "small", manifest.diarizeSortformer.id]);

const sizeOf = ({ source, files = source?.files }: Entry): number =>
  source?.size ?? files?.reduce((sum: number, file: { size: number }) => sum + file.size, 0) ?? 0;

function neededModels(options: Args): string[] {
  return [
    ...(options.asrModelPath ? [] : options.model === "auto" ? AUTO_PARTS.slice(0, 2) : [options.model]),
    ...(options.enableVad || options.model === "auto" ? [manifest.vad.id] : []),
    ...(options.enableDiarize ? [options.diarizeBackend === "pyannote" ? manifest.diarize.id : manifest.diarizeSortformer.id] : []),
    ...(options.enableForcedAlignment ? [manifest.aligner.id] : []),
  ];
}

const missingModels = (options: Args) =>
  neededModels(options)
    .filter((id) => !installed.has(id))
    .map((id) => {
      const entry = entries.find((known) => known.id === id) as Entry;
      return {
        id,
        sizeBytes: sizeOf(entry),
        source: `https://huggingface.co/${entry.repo ?? entry.source?.repo ?? manifest.whisperGgml.repo}`,
        license: entry.license?.spdx ?? "MIT",
        licenseUrl: entry.license?.url,
        attribution: entry.license?.attribution,
        commercialUse: entry.license?.commercialUse ?? null,
      };
    });

// --- Runs -------------------------------------------------------------------

let isCancelled = false;

/** Count up to 100 over some time, stopping when the user cancels. */
async function countUp(ms: number, onPercent: (percent: number) => void) {
  for (let percent = 0; percent <= 100; percent += 5) {
    if (isCancelled) throw "cancelled: cancelled";
    onPercent(percent);
    await wait(ms / 20);
  }
}

const step = (label: string, type: string, ms: number, onPercent?: (percent: number) => void) =>
  countUp(ms, (progress) => {
    void emit("labeled-progress", { progress, type, label: `progressSteps.${label}` });
    onPercent?.(progress);
  });

/** The sample speech as `model` would write it: only the automatic model says how. */
function speechFor({ model, lang, languageMode }: Args): BackendSegment[] {
  if (model !== "auto") return SPEECH.map(({ asr: _asr, ...segment }) => segment);
  return languageMode === "multi" || lang !== "auto" ? SPEECH : SPEECH.filter(({ asr }) => asr?.language === "es");
}

async function transcribe({ options }: Args) {
  isCancelled = false;
  const automatic = options.model === "auto";
  const spoken = speechFor(options).map((segment) => (options.enableDiarize ? segment : { ...segment, speaker_id: undefined }));
  await step("prepare.normalize", "Prepare", 500);
  if (options.audioPath === exportedAudio()) files.delete(options.audioPath);
  if (options.enableDiarize) {
    await step("analyze.diarize", "Analyze", 900);
    void emit("speakers-identified", { count: 2 });
  }
  await step("analyze.vad", "Analyze", 500);
  if (automatic) await step("analyze.language", "Analyze", 900);
  await step("analyze.loading", "Analyze", 700);
  let shown = 0;
  await step("transcribe", "Transcribe", 4000, (percent) => {
    for (; shown < Math.ceil((spoken.length * percent) / 100); shown++) {
      void emit("segment-updated", { index: shown, segment: spoken[shown], stage: "transcribe" });
    }
  });
  await step("finish", "Finish", 300);

  const audioPath = `${DATA}/Audio/session-demo.wav`;
  files.set(audioPath, new Uint8Array(64));
  const heard = HEARD.filter(({ language }) => spoken.some(({ asr }) => asr?.language === language));
  return {
    language: "es",
    processing_time_sec: 3.4,
    mediaEnd: options.offset + DURATION,
    segments: shift(layOut(spoken, { ...options, customMaxCharsPerLine: options.customMaxCharsPerLine ?? 38 }), options.offset),
    originalSegments: shift(spoken, options.offset),
    speakers: options.enableDiarize ? ["1", "2"].map((id) => ({ name: `Speaker ${id}`, style: "Fill", color: id === "1" ? "#3b82f6" : "#f59e0b", sample: { start: 0.8, end: 3.1 } })) : [],
    detectedLanguages: automatic ? heard : [],
    reviewSpans: automatic ? UNWRITTEN.map((span) => ({ ...span, start: span.start + options.offset, end: span.end + options.offset })) : [],
    warnings: query.get("warn")?.split(",") ?? [],
    audioPath,
  };
}

const shift = (segments: ReturnType<typeof layOut>, offset: number) =>
  segments.map((segment) => ({
    ...segment,
    start: segment.start + offset,
    end: segment.end + offset,
    words: segment.words?.map((word) => ({ ...word, start: word.start + offset, end: word.end + offset })),
  }));

/** Tones where somebody speaks, so playing a caption can be heard and starts and ends in the right place. */
function sampleAudio(): string {
  const rate = 16000;
  const samples = new Int16Array(rate * DURATION);
  for (const { start, end } of SPEECH) {
    for (let at = Math.floor(start * rate); at < end * rate; at++) {
      const seconds = at / rate;
      samples[at] = 5000 * Math.sin(2 * Math.PI * 220 * seconds) * Math.abs(Math.sin(Math.PI * 3 * seconds));
    }
  }
  const header = new DataView(new ArrayBuffer(44));
  const text = (at: number, value: string) => [...value].forEach((char, index) => header.setUint8(at + index, char.charCodeAt(0)));
  text(0, "RIFF");
  header.setUint32(4, 36 + samples.byteLength, true);
  text(8, "WAVEfmt ");
  header.setUint32(16, 16, true);
  header.setUint16(20, 1, true);
  header.setUint16(22, 1, true);
  header.setUint32(24, rate, true);
  header.setUint32(28, rate * 2, true);
  header.setUint16(32, 2, true);
  header.setUint16(34, 16, true);
  text(36, "data");
  header.setUint32(40, samples.byteLength, true);
  return URL.createObjectURL(new Blob([header, samples], { type: "audio/wav" }));
}

const commands: Record<string, (args: Args) => unknown> = {
  get_downloaded_models: () => [
    ...[...installed].filter((id) => id !== manifest.vad.id),
    ...(AUTO_PARTS.every((id) => installed.has(id)) ? ["auto"] : []),
  ],
  missing_models: ({ options }) => missingModels(options),
  ensure_models: ({ request }) => {
    const missing = missingModels(request).map(({ id }) => id);
    if (missing.length > 0 && !request.allowDownload) throw `models_missing: these models are not installed: ${missing.join(", ")}`;
    missing.forEach((id) => installed.add(id));
    return { asrModelPath: `${DATA}/models/${request.model}` };
  },
  download_model: async ({ model, progress }) => {
    isCancelled = false;
    await countUp(2500, (percent) => progress.onmessage(percent));
    installed.add(model);
  },
  delete_model: ({ model }) => {
    installed.delete(model);
    return { deleted: [model], kept: [] };
  },
  import_models_folder: async ({ progress }) => {
    isCancelled = false;
    await countUp(2500, (percent) => progress.onmessage(percent));
    const imported = AUTO_PARTS.filter((id) => !installed.has(id));
    imported.forEach((id) => installed.add(id));
    return { imported, alreadyInstalled: imported.length > 0 ? [] : AUTO_PARTS, skipped: [{ file: "ggml-small.bin", reason: "wrong_hash" }] };
  },
  cancel_models_import: () => void (isCancelled = true),
  inspect_whisper_model: () => ({ multilingual: true, baseModel: "small" }),

  transcribe_audio: transcribe,
  retranscribe_range: async ({ start, end, options }) => {
    isCancelled = false;
    await countUp(1500, () => {});
    const again = sayAgain(start, end, options.lang);
    return {
      segments: layOut(again, { ...options, customMaxCharsPerLine: options.customMaxCharsPerLine ?? 38 }),
      originalSegments: again,
      detectedLanguages: [{ language: again[0].asr?.language, confidence: 0.96, seconds: end - start }],
      reviewSpans: [],
      warnings: [],
    };
  },
  cancel_transcription: () => void (isCancelled = true),
  find_saved_audio: ({ path }) => files.has(path),
  delete_session_audio: () => [...files.keys()].filter((path) => path.includes("/Audio/")).forEach((path) => files.delete(path)),
  reformat_subtitles: ({ segments, options }) => layOut(segments, { ...options, customMaxCharsPerLine: options.customMaxCharsPerLine ?? 38 }),
  caption_styles: () => STYLES,
  density_char_limits: () => ({ less: 24, standard: 38, more: 50 }),
  extract_audio_peaks: ({ count }) => Array.from({ length: count }, (_, index) => 0.25 + 0.6 * Math.abs(Math.sin(index * 0.7) * Math.cos(index * 0.21))),

  get_backend_logs: () => `INFO run finished\nWARN ${HOME}/Library/Application Support/com.autosubs/Audio/session-demo.wav was already gone`,
  open_log_dir: () => null,
  ensure_caption_preview_dir: () => `${DATA}/caption-previews`,
  cli_command_status: () => ({ installed: false, manageable: true, location: null }),
  installation_notice: () => (query.has("diskimage") ? "move_to_applications" : null),
  ensure_adobe_extension: () => "installed",
  can_remove_from_computer: () => true,
  remove_from_computer: async () => {
    await wait(1500);
    return query.has("stays") ? [`${HOME}/Library/Caches/com.autosubs: Permission denied (os error 13)`] : [];
  },
  finish_removal: () => null,
  ready_to_close: ({ saved }) => hasAnswered?.(saved),
  open_from_resolve_status: () => ({ supported: true, enabled: false }),
  set_open_from_resolve: ({ enabled }) => ({ supported: true, enabled }),
  resolve_bridge: async ({ args }) => JSON.stringify(await askResolve(args.payload)),
  // The Adobe side answers with an event of its own, and nobody is there to send it.
  send_to_adobe: () => "",
};

let hasAnswered: ((saved: boolean) => void) | undefined;

function quit(): Promise<boolean> {
  const answered = new Promise<boolean>((resolve) => (hasAnswered = resolve));
  void emit("app-closing");
  return answered;
}

// --- The script in Resolve ---------------------------------------------------

const FRAME_RATE = { num: 24000, den: 1001, dropFrame: false };
const START_FRAME = 86400;
const toFrame = (seconds: number) => START_FRAME + Math.round((seconds * FRAME_RATE.num) / FRAME_RATE.den);

let exportPercent = 0;
const exportedAudio = () => [...files.keys()].find((path) => path.endsWith("/export.wav"));
let isInserting = false;
let isInsertCancelled = false;
let isEditingStyle = false;
let nativeChecks = 0;

const refuse = (code: string, message: string) => ({ error: message, code, requested: 0, placed: 0, rolledBack: true, mismatches: [] });

/** The app says which timeline it means, and nothing goes to another one. */
const refuseOther = ({ timelineId }: Args) =>
  timelineId && timelineId !== window.mock.timeline.id && refuse("timeline_changed", "Another timeline is open");

async function addTitles(captions: number) {
  isInserting = true;
  isInsertCancelled = false;
  try {
    for (const stage of ["place", "text"]) {
      for (let done = 0; done <= captions; done++) {
        if (isInsertCancelled) return refuse("insert_cancelled", "Adding the captions was cancelled");
        void emit("resolve-progress", { id: "1", func: "AddSubtitles", stage, done, total: captions });
        await wait(150);
      }
    }
  } finally {
    isInserting = false;
  }
  return {
    ok: true, mode: "textplus", templateName: "AutoSubs Caption", trackIndex: 2, trackName: "AutoSubs",
    requested: captions, placed: captions, mismatches: [], rolledBack: false, shortened: 0, together: 0, adjusted: 0, skippedCaptions: [],
  };
}

const resolveRequests: Record<string, (payload: Args) => unknown> = {
  GetTimelineInfo: () => ({
    name: window.mock.timeline.name, timelineId: window.mock.timeline.id, projectName: "Demo", projectId: "project-1",
    inputTracks: [{ value: "1", label: "Voz" }, { value: "2", label: "Música" }, { value: "3", label: "Ambiente" }],
    outputTracks: [{ value: "0", label: "New track" }],
    frameRate: FRAME_RATE, startFrame: START_FRAME, endFrame: toFrame(DURATION), startTimecode: "01:00:00:00",
    subtitleTracks: 0, resolveVersion: "21.0.4", isStudio: false, isEditingStyle,
  }),
  GetTemplates: () => [{ value: "AutoSubs Caption", label: "AutoSubs Caption" }, { value: "Text+", label: "Text+" }],
  ExportAudio: ({ outputDir, timelineId }) => {
    const refusal = refuseOther({ timelineId });
    if (refusal) return refusal;
    exportPercent = 0;
    files.set(`${outputDir}/export.wav`, new Uint8Array(64));
    return { started: true };
  },
  CleanExportedAudio: () => ({ deleted: 0 }),
  DeleteExportedAudio: ({ path }) => ({ deleted: files.delete(path) ? 1 : 0 }),
  GetExportProgress: () => {
    exportPercent = Math.min(100, exportPercent + 20 * pace);
    return exportPercent < 100
      ? { active: true, progress: exportPercent }
      : { completed: true, progress: 100, audioInfo: { path: exportedAudio(), offset: 0 } };
  },
  CancelExport: () => ({ success: true, cancelled: true, path: exportedAudio() }),
  CancelRequest: () => {
    isInsertCancelled = isInserting;
    return { cancelled: isInserting };
  },
  AddSubtitles: async ({ mode, filePath, timelineId }) => {
    const refusal = refuseOther({ timelineId });
    if (refusal) return refusal;
    const { segments } = readJson(filePath);
    if (mode !== "native") return addTitles(segments.length);
    nativeChecks = 0;
    await wait(800);
    const cues = segments.map(({ start, end }: { start: number; end: number }, index: number) => ({
      index: index + 1, start: toFrame(start), duration: toFrame(end) - toFrame(start),
    }));
    return {
      ok: true, mode, awaitingUser: true, timelineId: window.mock.timeline.id, clipName: "Entrevista, corte 3.srt",
      srtPath: `${DATA}/resolve-bridge/Entrevista, corte 3.srt`, binName: "AutoSubs", trackIndex: 1, trackName: "AutoSubs",
      requested: cues.length, cues, skippedCaptions: [], shortened: 0, together: 0,
    };
  },
  // The user takes a while to insert them.
  CheckNativeSubtitles: ({ trackIndex, cues }) =>
    ++nativeChecks < 4
      ? { ok: false, waiting: true, code: "native_waiting", placed: 0, mismatches: [] }
      : { ok: true, mode: "native", trackIndex, trackName: "AutoSubs", requested: cues.length, placed: cues.length, mismatches: [], extra: 0 },
  CancelNativeSubtitles: () => ({ ok: true, rolledBack: true }),
  OpenPresetEdit: async () => {
    await wait(1500);
    isEditingStyle = true;
    return { ok: true };
  },
  SavePresetEdit: async () => {
    if (!isEditingStyle) return { error: "No style is open", code: "style_not_open" };
    await wait(800);
    isEditingStyle = false;
    return { settings: { Size: 0.07 }, previewError: "The still could not be exported", previewCode: "render_failed" };
  },
  CancelPresetEdit: () => {
    isEditingStyle = false;
    return { ok: true };
  },
  BatchApplyStyle: () => ({ matched: 12, updated: 12, failed: 0 }),
  JumpToTime: () => ({}),
};

async function askResolve(payload: Args): Promise<unknown> {
  const connection = query.get("resolve");
  await wait(60);
  if (connection === "offline") throw { code: "script_not_running", message: "DaVinci Resolve is not running or the AutoSubs bridge is unavailable." };
  if (connection === "empty") return { error: "No timeline is open in Resolve", code: "no_timeline" };
  const failure = failures.get(payload.func);
  if (failure) return refuse(failure, "Resolve said no");
  const answer = resolveRequests[payload.func];
  if (!answer) return { error: `Unknown function ${payload.func}`, code: "unknown_function" };
  return answer(payload);
}

// --- Start ------------------------------------------------------------------

const failures = new Map(query.getAll("fail").map((entry) => entry.split(":") as [string, string]));

async function answer(command: string, args: Args, headers: Record<string, string>): Promise<unknown> {
  if (command.startsWith("plugin:")) {
    const name = command.slice("plugin:".length);
    if (name === "menu|new") return [1, "menu"];
    if (/^(window|webview|resources|menu)\|/.test(name)) return null;
    if (!plugins[name]) throw new Error(`[mock] nothing answers ${command}`);
    return (await plugins[name](args, headers)) ?? null;
  }
  const failure = failures.get(command);
  if (failure) throw `${failure}: this is what the engine says`;
  if (!commands[command]) throw new Error(`[mock] nothing answers ${command}`);
  return (await commands[command](args)) ?? null;
}

export function installMockBackend() {
  window.mock = { files, timeline: { id: "timeline-1", name: "Entrevista, corte 3" }, quit };
  mockWindows("main");
  // Only its events and callbacks: it doesn't pass on the headers that say where a file goes.
  mockIPC(() => null, { shouldMockEvents: true });
  const internals = window.__TAURI_INTERNALS__;
  const events = internals.invoke;
  internals.invoke = (command, args = {}, options) =>
    command.startsWith("plugin:event|") ? events(command, args) : answer(command, args, options?.headers ?? {});
  let audio: string | undefined;
  internals.convertFileSrc = () => (audio ??= sampleAudio());
  const system = (query.get("system") ?? "macos") as "macos" | "linux" | "windows";
  window.__TAURI_OS_PLUGIN_INTERNALS__ = {
    platform: system, version: "15.0", arch: "aarch64", os_type: system, family: "unix", eol: "\n", exe_extension: "",
  };

  const theme = query.get("theme");
  if (theme) localStorage.setItem("vite-ui-theme", theme);
  const stored = query.get("settings");
  if (stored) stores.get(openStore("autosubs-store.json"))?.set("settings", { onboardingCompleted: true, ...JSON.parse(stored) });
  const stop = useSettingsStore.subscribe(({ isHydrated, updateSetting }) => {
    if (!isHydrated) return;
    stop();
    if (!query.has("new")) updateSetting("onboardingCompleted", true);
    updateSetting("uiLanguage", normalizeUiLanguage(query.get("lang")));
  });
}

declare global {
  interface Window {
    mock: {
      files: Map<string, Uint8Array>;
      timeline: { id: string; name: string };
      quit: () => Promise<boolean>;
      clipboard?: string;
    };
    __TAURI_INTERNALS__: {
      invoke: (command: string, args?: Args, options?: { headers?: Record<string, string> }) => Promise<unknown>;
      convertFileSrc: (path: string) => string;
    };
  }
}
