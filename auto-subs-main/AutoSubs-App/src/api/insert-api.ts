import { invoke } from "@tauri-apps/api/core";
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
  /** Captions left out because they are empty or outside the timeline. */
  skipped: number;
  /** Subtitles on the new track that the app did not ask for. */
  extra: number;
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
  clipName: string;
  binName: string;
  trackIndex: number;
  trackName?: string;
  cues: NativeCue[];
  requested: number;
  skipped: number;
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

// Reading the timeline after a long insert takes a while, and Resolve answers
// nothing else meanwhile.
const INSERT_TIMEOUT_SECS = 30 * 60;
const CHECK_TIMEOUT_SECS = 60;

type Reply = Record<string, any>;

const count = (value: unknown): number | undefined =>
  typeof value === "number" && Number.isFinite(value) ? value : Array.isArray(value) ? value.length : undefined;
// An empty Lua table arrives as {} rather than [].
const list = <T,>(value: unknown): T[] => (Array.isArray(value) ? value : []);

function toReport(reply: Reply): InsertReport {
  const requested = count(reply.requested) ?? count(reply.total) ?? 0;
  const skipped = count(reply.skippedCaptions) ?? count(reply.skipped) ?? 0;
  return {
    ok: reply.ok === true,
    trackIndex: count(reply.trackIndex),
    trackName: typeof reply.trackName === "string" ? reply.trackName : undefined,
    requested,
    placed: count(reply.placed) ?? 0,
    mismatches: list<InsertMismatch>(reply.mismatches),
    rolledBack: reply.rolledBack === true,
    skipped,
    extra: count(reply.extra) ?? 0,
    fontSwap: reply.fontSwap ?? null,
  };
}

/** Send a request to the Resolve script. A reply with an `error` becomes an InsertError. */
async function call(func: string, payload: Record<string, unknown>, timeoutSecs: number): Promise<Reply> {
  const text = await invoke<string>("resolve_bridge", { args: { payload: { func, ...payload }, timeoutSecs } });
  let data: Reply;
  try {
    data = text ? JSON.parse(text) : {};
  } catch {
    throw new ResolveApiError("Resolve sent an answer the app can't read", text.slice(0, 200), func, "bridge_protocol");
  }
  // Older handlers wrap the answer in `result`.
  const reply: Reply = data.result && typeof data.result === "object" ? { ...data, ...data.result } : data;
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
  templateName: string,
  presetSettings?: Record<string, unknown>,
): Promise<InsertReport> {
  const filePath = await getSubtitleDocumentPath(filename);
  const report = toReport(
    await call("AddSubtitles", { mode: "textplus", filePath, templateName, presetSettings }, INSERT_TIMEOUT_SECS),
  );
  if (!report.ok) {
    throw new InsertError("Resolve did not place every caption where it belongs", undefined, "AddSubtitles", "insert_mismatch", report);
  }
  return report;
}

/** Put the subtitles in the media pool and add the track they go on. The user inserts them. */
export async function insertNative(filename: string): Promise<NativeInsertTicket> {
  const filePath = await getSubtitleDocumentPath(filename);
  const reply = await call("AddSubtitles", { mode: "native", filePath }, INSERT_TIMEOUT_SECS);
  const cues = list<NativeCue>(reply.cues);
  return {
    clipName: String(reply.clipName ?? ""),
    binName: String(reply.binName ?? "AutoSubs"),
    trackIndex: Number(reply.trackIndex),
    trackName: typeof reply.trackName === "string" ? reply.trackName : undefined,
    cues,
    requested: count(reply.requested) ?? cues.length,
    skipped: count(reply.skippedCaptions) ?? 0,
  };
}

/** Whether the user has inserted the subtitles yet, and whether they landed where they belong. */
export async function checkNativeSubtitles(ticket: Pick<NativeInsertTicket, "trackIndex" | "cues">): Promise<NativeCheck> {
  const reply = await call(
    "CheckNativeSubtitles",
    { trackIndex: ticket.trackIndex, cues: ticket.cues },
    CHECK_TIMEOUT_SECS,
  );
  if (reply.waiting === true) return { waiting: true };
  return { waiting: false, report: toReport(reply) };
}

/** Take out the empty track and the clip of the last `insertNative`, when the user changes their mind. */
export async function cancelNativeSubtitles(): Promise<void> {
  await call("CancelNativeSubtitles", {}, CHECK_TIMEOUT_SECS);
}
