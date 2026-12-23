import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getSubtitleDocumentPath } from "@/lib/file-utils";
import { ResolveApiError, type FontSwapInfo } from "@/api/resolve-api";

/** A caption that is not where it should be. Frames are the timeline's own, so the first one is its start frame. */
export interface InsertMismatch {
  /** Counts from 1, in the order of the transcript. */
  index: number;
  wantStart: number;
  wantDuration: number;
  /** Missing when Resolve did not place the caption at all. */
  gotStart?: number;
  gotDuration?: number;
}

/** What the script found when it read the timeline again. */
export interface InsertReport {
  ok: boolean;
  trackIndex?: number;
  trackName?: string;
  requested: number;
  placed: number;
  mismatches: InsertMismatch[];
  /** Everything the app had added was taken out again. */
  rolledBack: boolean;
  /** It failed, and something the app had added may still be on the timeline. */
  leftBehind: boolean;
  /** Captions left out because they are empty or outside the timeline. */
  skipped: number;
  /** Captions that end before their time, because the next one begins. */
  shortened: number;
  /** Captions shown together with another one that is on screen at the same time. */
  together: number;
  /** Subtitles on the new track that the app did not ask for. */
  extra: number;
  /** Animated captions whose words don't come in when they are said. */
  untimed: number;
  /** The text is smaller than the style asks for, to stay inside the picture. */
  isFitted: boolean;
  fontSwap?: FontSwapInfo | null;
}

/** Where a subtitle belongs, sent back when checking. */
export interface NativeCue {
  index: number;
  start: number;
  duration: number;
}

/** The subtitles are in the media pool, waiting for the user to put them on the timeline. */
export interface NativeInsertTicket {
  /** With these the script can check and clean up also after it was started again. */
  timelineId?: string;
  srtPath?: string;
  clipName: string;
  binName: string;
  trackIndex: number;
  trackName?: string;
  cues: NativeCue[];
  requested: number;
  skipped: number;
  shortened: number;
  together: number;
}

export type NativeCheck = { waiting: true } | { waiting: false; report: InsertReport };

/** A failed insert, with what the script says about the timeline it left behind. */
export class InsertError extends ResolveApiError {
  public report: InsertReport;

  constructor(message: string, detail: string | undefined, func: string, code: string | undefined, report: InsertReport) {
    super(message, detail, func, code);
    this.name = "InsertError";
    this.report = report;
  }
}

/** How far the script is: it adds the clips ("place") and then writes them ("text"). */
export interface InsertProgress {
  stage: string;
  done: number;
  total: number;
}

// Counts from the script's last sign of life. Reading a long timeline again
// at the end gives none for a while.
const INSERT_TIMEOUT_SECS = 5 * 60;
const CHECK_TIMEOUT_SECS = 60;

type Reply = Record<string, any>;

const count = (value: unknown): number | undefined =>
  typeof value === "number" && Number.isFinite(value) ? value : Array.isArray(value) ? value.length : undefined;
// An empty Lua table arrives as {} rather than [].
const list = <T,>(value: unknown): T[] => (Array.isArray(value) ? value : []);

function toReport(reply: Reply): InsertReport {
  return {
    ok: reply.ok === true,
    trackIndex: count(reply.trackIndex),
    trackName: typeof reply.trackName === "string" ? reply.trackName : undefined,
    requested: count(reply.requested) ?? 0,
    placed: count(reply.placed) ?? 0,
    mismatches: list<InsertMismatch>(reply.mismatches),
    rolledBack: reply.rolledBack === true,
    // The script only says it when it had added something.
    leftBehind: reply.ok !== true && reply.rolledBack === false,
    skipped: count(reply.skippedCaptions) ?? 0,
    shortened: count(reply.shortened) ?? 0,
    together: count(reply.together) ?? 0,
    extra: count(reply.extra) ?? 0,
    untimed: count(reply.untimed) ?? 0,
    isFitted: Boolean(reply.textFit),
    fontSwap: reply.fontSwap ?? null,
  };
}

/** Send a request to the Resolve script. A reply with an `error` becomes an InsertError. */
async function call(func: string, payload: Record<string, unknown>, timeoutSecs: number): Promise<Reply> {
  const text = await invoke<string>("resolve_bridge", { args: { payload: { func, ...payload }, timeoutSecs } });
  let reply: Reply;
  try {
    reply = text ? JSON.parse(text) : {};
  } catch {
    throw new ResolveApiError("Resolve sent an answer the app can't read", text.slice(0, 200), func, "bridge_protocol");
  }
  if (reply.error) {
    const message = typeof reply.error === "string" ? reply.error : String(reply.message ?? "Resolve reported an error");
    throw new InsertError(
      message,
      typeof reply.detail === "string" ? reply.detail : undefined,
      func,
      typeof reply.code === "string" ? reply.code : undefined,
      toReport(reply),
    );
  }
  return reply;
}

/** One Text+ title per caption, on a new video track. */
export async function insertTextPlus(
  filename: string,
  timelineId: string,
  templateName: string,
  presetSettings?: Record<string, unknown>,
): Promise<InsertReport> {
  const filePath = await getSubtitleDocumentPath(filename);
  const report = toReport(
    await call("AddSubtitles", { mode: "textplus", filePath, timelineId, templateName, presetSettings }, INSERT_TIMEOUT_SECS),
  );
  if (!report.ok) {
    throw new InsertError("Resolve did not place every caption where it belongs", undefined, "AddSubtitles", "insert_mismatch", report);
  }
  return report;
}

/** Follow the captions while they are added. */
export function onInsertProgress(listener: (progress: InsertProgress) => void): Promise<UnlistenFn> {
  return listen<InsertProgress & { func: string }>("resolve-progress", ({ payload }) => {
    if (payload.func === "AddSubtitles") listener(payload);
  });
}

/**
 * Stop the captions being added. The script takes out what it had added, and
 * the pending insert fails with `insert_cancelled`. False when none was running.
 */
export async function cancelInsert(): Promise<boolean> {
  const reply = await call("CancelRequest", { target: "AddSubtitles" }, CHECK_TIMEOUT_SECS);
  return reply.cancelled === true;
}

/** Put the subtitles in the media pool and add the track they go on. The user inserts them. */
export async function insertNative(filename: string, timelineId: string): Promise<NativeInsertTicket> {
  const filePath = await getSubtitleDocumentPath(filename);
  const reply = await call("AddSubtitles", { mode: "native", filePath, timelineId }, INSERT_TIMEOUT_SECS);
  const cues = list<NativeCue>(reply.cues);
  return {
    timelineId: typeof reply.timelineId === "string" ? reply.timelineId : undefined,
    srtPath: typeof reply.srtPath === "string" ? reply.srtPath : undefined,
    clipName: String(reply.clipName ?? ""),
    binName: String(reply.binName ?? "SubtitulosDaVinci"),
    trackIndex: Number(reply.trackIndex),
    trackName: typeof reply.trackName === "string" ? reply.trackName : undefined,
    cues,
    requested: count(reply.requested) ?? cues.length,
    skipped: count(reply.skippedCaptions) ?? 0,
    shortened: count(reply.shortened) ?? 0,
    together: count(reply.together) ?? 0,
  };
}

/** What the script needs to find a ticket's track and clip again. */
const placeOf = ({ timelineId, trackIndex, trackName, clipName, srtPath, cues }: NativeInsertTicket) =>
  ({ timelineId, trackIndex, trackName, clipName, srtPath, cues });

/** Whether the user has inserted the subtitles yet, and whether they landed where they belong. */
export async function checkNativeSubtitles(ticket: NativeInsertTicket): Promise<NativeCheck> {
  const reply = await call("CheckNativeSubtitles", placeOf(ticket), CHECK_TIMEOUT_SECS);
  if (reply.waiting === true) return { waiting: true };
  return { waiting: false, report: toReport(reply) };
}

/**
 * Take out the empty track and the clip of an `insertNative`, when the user
 * changes their mind. False when something of it may still be in the project.
 */
export async function cancelNativeSubtitles(ticket: NativeInsertTicket): Promise<boolean> {
  const reply = await call("CancelNativeSubtitles", placeOf(ticket), CHECK_TIMEOUT_SECS);
  return reply.rolledBack === true;
}
