import { create } from "zustand";
import type { InsertProgress, InsertReport, NativeInsertTicket } from "@/api/insert-api";

interface InsertStore {
  /** The transcript last put on a timeline, which version of it that was, and what the editor answered. */
  inserted: { filename: string; version: string; report: InsertReport | null } | null;
  /** Captions on their way to a timeline. That goes on while the user looks at something else. */
  running: {
    /** Only the titles can be stopped, and only they say how far they are. */
    canCancel: boolean;
    /** Null until the script says it. */
    progress: InsertProgress | null;
    isCancelling: boolean;
  } | null;
  /** Subtitles waiting for the user to put them on the timeline. */
  ticket: NativeInsertTicket | null;
}

/** A store because the steps at the foot of the window show it too. */
export const useInsertStore = create<InsertStore>(() => ({ inserted: null, running: null, ticket: null }));
