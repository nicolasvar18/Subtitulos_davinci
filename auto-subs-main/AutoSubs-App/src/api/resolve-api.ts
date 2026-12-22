import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { videoDir } from '@tauri-apps/api/path';
import { getSubtitleDocumentPath, getAudioExportDir } from '@/lib/file-utils';
import { Speaker, Template, TimelineInfo } from '@/types';

/**
 * Error thrown when the AutoSubs Lua server (inside Resolve) reports a failure
 * in its response body. Carries both the short user-facing message and the
 * underlying Resolve error so the frontend error dialog can surface both.
 */
export class ResolveApiError extends Error {
  public detail?: string;
  public func?: string;
  /** Machine-readable failure reason the UI can map to localized copy. */
  public code?: string;

  constructor(message: string, detail?: string, func?: string, code?: string) {
    super(message);
    this.name = "ResolveApiError";
    this.detail = detail;
    this.func = func;
    this.code = code;
  }
}

/**
 * Inspect a Lua-server JSON response and throw if it indicates failure. The
 * Lua server returns `{ error: "<short>", detail: "<raw>" }` (or
 * `{ error: true, message, detail }` for legacy handlers) on failure; on
 * success it returns handler-specific shapes that never have a non-empty
 * `error` field.
 */
function throwIfError(data: any, fallbackFunc?: string): void {
  if (data == null || typeof data !== "object") return;
  const err = (data as { error?: unknown }).error;
  if (!err) return;

  // Two supported shapes:
  //   { error: "short reason", detail?: "..." }
  //   { error: true, message: "short reason", detail?: "..." }
  const shortMessage =
    typeof err === "string"
      ? err
      : typeof (data as any).message === "string"
      ? (data as any).message
      : "Resolve reported an error";
  const detail =
    typeof (data as any).detail === "string"
      ? (data as any).detail
      : undefined;
  const func =
    typeof (data as any).func === "string"
      ? (data as any).func
      : fallbackFunc;
  const code =
    typeof (data as any).code === "string" ? (data as any).code : undefined;

  throw new ResolveApiError(shortMessage, detail, func, code);
}

/** What `resolve_bridge` rejects with when a request got no result. */
function toResolveError(error: unknown, func: string): ResolveApiError {
  if (error && typeof error === 'object') {
    const { message, detail, code } = error as { message?: string; detail?: string; code?: string };
    if (message) return new ResolveApiError(message, detail, func, code);
  }
  return new ResolveApiError(String(error), undefined, func);
}

/**
 * Sends `payload` to the AutoSubs script inside Resolve and returns what its
 * handler answered. `src-tauri/src/resolve_bridge.rs` explains how it gets there.
 *
 * `timeoutSecs` counts from the last sign of life of the script, so a long job
 * that reports progress is never cut off.
 */
async function callResolve(
  payload: { func: string } & Record<string, unknown>,
  timeoutSecs?: number,
): Promise<any> {
  try {
    const text = await invoke<string>('resolve_bridge', { args: { payload, timeoutSecs } });
    return JSON.parse(text);
  } catch (error) {
    throw toResolveError(error, payload.func);
  }
}

/** How far a long request in Resolve is, like `{ func: "AddSubtitles", stage: "text", done: 40, total: 200 }`. */
export interface ResolveProgress {
  id: string;
  func: string;
  /** For `AddSubtitles`: "place" while clips are added, then "text" while they are written. */
  stage: string;
  done: number;
  total: number;
}

export function onResolveProgress(listener: (progress: ResolveProgress) => void): Promise<UnlistenFn> {
  return listen<ResolveProgress>('resolve-progress', (event) => listener(event.payload));
}

/**
 * Stops the captions that are being added. The script takes out what it had
 * added, and the pending `AddSubtitles` call fails with `insert_cancelled`.
 * Returns false when no captions were being added.
 */
export async function cancelAddSubtitles(): Promise<boolean> {
  const data = await callResolve({ func: 'CancelRequest', target: 'AddSubtitles' });
  return data.cancelled === true;
}

/** Exports of crashed sessions stay behind. Later ones are removed once they have been read. */
const LEFTOVER_AUDIO_HOURS = 24;

export async function exportAudio(inputTracks: Array<string>, exportRange: 'entire' | 'inout' = 'entire') {
  const outputDir = await getAudioExportDir();
  await callResolve({ func: 'CleanExportedAudio', dir: outputDir, olderThanHours: LEFTOVER_AUDIO_HOURS });
  const data = await callResolve({
    func: 'ExportAudio',
    outputDir,
    // Resolve has no empty render folder, so one that had none gets this.
    defaultRenderDir: await videoDir().catch(() => undefined),
    inputTracks,
    exportRange,
  });

  // Surface any Resolve-side error with underlying detail so the frontend
  // error dialog can show it to the user.
  throwIfError(data, 'ExportAudio');

  // New non-blocking API returns started: true instead of timeline data.
  if (!data.started) {
    throw new ResolveApiError(
      'Export did not start successfully',
      typeof data.detail === 'string' ? data.detail : undefined,
      'ExportAudio',
    );
  }

  return data;
}

/** An export that ended early leaves part of a file. Resolve 21.1 doesn't let the script delete it. */
async function discardPartialAudio(data: { error?: unknown; cancelled?: boolean; path?: unknown }) {
  if (!(data.error || data.cancelled) || typeof data.path !== 'string') return;
  try {
    await callResolve({ func: 'DeleteExportedAudio', path: data.path });
  } catch (error) {
    console.warn('[resolve-api] Could not delete the unfinished audio export:', error);
  }
}

export async function jumpToTime(seconds: number) {
  return callResolve({ func: 'JumpToTime', seconds });
}

export async function getTimelineInfo() {
  const data = await callResolve({ func: 'GetTimelineInfo' });
  if (!data.timelineId) {
    throw new ResolveApiError('No timeline detected in Resolve.', undefined, 'GetTimelineInfo', 'no_timeline');
  }
  return data as TimelineInfo;
}

export async function getTemplates(force = false): Promise<Template[]> {
  // The Lua side caches the template list per project and only re-scans the
  // media pool when its shape changes, but a cold scan of a large pool still
  // costs one marshaled API call per clip — allow a full minute for it.
  const data = await callResolve({ func: 'GetTemplates', force }, 60);
  throwIfError(data, 'GetTemplates');
  return Array.isArray(data) ? data : [];
}

export interface ConflictInfo {
  hasConflicts: boolean;
  conflictingClips?: Array<{ start: number; end: number; name: string }>;
  trackName?: string;
  subtitleRange?: { start: number; end: number };
  totalConflicts?: number;
  trackExists?: boolean;
  message?: string;
  error?: string;
}

export type ConflictMode = 'replace' | 'skip' | 'new_track' | null;

// Emitted by the Resolve Lua server when the AutoSubs Caption macro's default
// font was auto-swapped to something that supports the transcript's script
// (e.g. Japanese). `to` is null when the script is known but no candidate font
// is installed on the host (`missing: true`) so the UI can warn the user.
export interface FontSwapInfo {
  from: string;
  to: string | null;
  language: string;
  script: string;
  missing: boolean;
}

export interface AddSubtitlesResult {
  message?: string;
  result?: {
    ok?: boolean;
    fontSwap?: FontSwapInfo | null;
    /** Placement stats so the UI can localize a partial-failure warning. */
    failed?: number;
    total?: number;
    /** Clips Resolve refused to place (dead handles / no Fusion comp). */
    noFusionComp?: number;
    /** Segments skipped for falling outside the timeline's range. */
    skipped?: number;
    detail?: string;
  } | false;
}

export interface BatchApplyStyleResult {
  ok: boolean;
  matched: number;
  updated: number;
  skipped: number;
  failed: number;
  scanned: number;
  inspectionFailed: number;
  migrated: number;
  warning?: string;
  detail?: string;
  fontSwap?: FontSwapInfo | null;
}

export interface GeneratePreviewResult {
  path: string;
  fontSwap?: FontSwapInfo | null;
}

export async function checkTrackConflicts(
  filename: string,
  outputTrack: string,
): Promise<ConflictInfo> {
  const filePath = await getSubtitleDocumentPath(filename);
  return callResolve({
    func: 'CheckTrackConflicts',
    filePath,
    trackIndex: outputTrack,
  });
}

export async function addSubtitlesToTimeline(
  filename: string,
  currentTemplate: string,
  outputTrack: string,
  conflictMode: ConflictMode = null,
  presetSettings?: Record<string, unknown>,
): Promise<AddSubtitlesResult> {
  const filePath = await getSubtitleDocumentPath(filename);
  const data = await callResolve({
    func: 'AddSubtitles',
    filePath,
    templateName: currentTemplate,
    trackIndex: outputTrack,
    conflictMode,
    presetSettings,
  });
  // Top-level failure (e.g. the server-side handler's pcall caught an error).
  throwIfError(data, 'AddSubtitles');
  // Nested failure: `AddSubtitles()` returns `{ error, detail }` inside `result`.
  if (data && typeof data === 'object' && data.result) {
    throwIfError(data.result, 'AddSubtitles');
  }
  return data;
}

export async function applyStylesToTimeline(
  filename: string,
  targetSpeakerId?: string,
  presetSettings?: Record<string, unknown>,
): Promise<BatchApplyStyleResult> {
  const filePath = await getSubtitleDocumentPath(filename);
  const data = await callResolve({
    func: 'BatchApplyStyle',
    filePath,
    targetSpeakerId,
    presetSettings,
  });
  throwIfError(data, 'BatchApplyStyle');
  return data;
}

export async function getExportProgress() {
  const data = await callResolve({ func: 'GetExportProgress' });
  await discardPartialAudio(data);
  return data;
}

export async function cancelExport() {
  const data = await callResolve({ func: 'CancelExport' });
  await discardPartialAudio(data);
  return data;
}

export async function generatePreview(
  templateName: string,
  exportDir: string,
  presetSettings?: Record<string, unknown>,
  speaker?: Speaker,
  language?: string,
): Promise<GeneratePreviewResult> {
  const data = await callResolve({
    func: 'GeneratePreview',
    speaker,
    templateName,
    exportDir,
    presetSettings,
    language,
  });
  throwIfError(data, 'GeneratePreview');
  return data;
}

export interface PresetEditSaveResult {
  settings?: Record<string, unknown>;
  previewPath?: string;
  previewError?: string;
  error?: string;
}

/**
 * Opens a caption for editing in Resolve: adds a temporary video track, drops
 * an AutoSubs Caption clip on it, seeds it with `initialSettings` and parks the
 * playhead over the middle of the clip. Resolve stays on whichever page the
 * user was on; the inspector shows the macro's controls either way.
 *
 * The clip stays on the timeline until `savePresetEdit` or `cancelPresetEdit`,
 * so the user can tweak the macro's inspector for as long as they like and
 * watch the animation play in Resolve's viewer.
 */
export async function openPresetEdit(
  initialSettings?: Record<string, unknown>,
): Promise<{ ok?: true; error?: string }> {
  return callResolve({ func: 'OpenPresetEdit', initialSettings });
}

/**
 * Reads the open caption's current input values, renders its thumbnail and
 * closes the session. Always closes, so the caller can assume the temporary
 * clip is gone whichever way this returns.
 */
export async function savePresetEdit(
  exportDir?: string,
): Promise<PresetEditSaveResult> {
  return callResolve({ func: 'SavePresetEdit', exportDir });
}

/** Closes the session without reading anything. Safe with no session open. */
export async function cancelPresetEdit(): Promise<{ ok?: true; error?: string }> {
  return callResolve({ func: 'CancelPresetEdit' });
}

export async function ensureCaptionPreviewDir(): Promise<string> {
  return invoke<string>('ensure_caption_preview_dir');
}
