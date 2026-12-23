import { create } from "zustand";
import type { ErrorCode } from "@/lib/error-codes";

/**
 * Whether the app can talk to Resolve. `nothing_open` is Resolve answering
 * that no project or timeline is open, and `held` is the script being there
 * while Resolve keeps it waiting, as it does while a timeline plays. Both need
 * other help than Resolve being closed or the script not running.
 */
export type ResolveConnection = "checking" | "offline" | "held" | "nothing_open" | "connected";

interface ConnectionStore {
  resolve: ResolveConnection;
  /** Why it is offline, when that is more than Resolve not answering. */
  problem: ErrorCode | null;
  /** As Resolve reports it, for example 21.0.4. Null until it answers. */
  resolveVersion: string | null;
  isStudio: boolean | null;
  setResolve: (
    resolve: ResolveConnection,
    about?: { version?: string; isStudio?: boolean; problem?: ErrorCode | null },
  ) => void;
}

/** A store because the error dialog, outside the editor providers, needs it too. */
export const useConnectionStore = create<ConnectionStore>((set) => ({
  resolve: "checking",
  problem: null,
  resolveVersion: null,
  isStudio: null,
  setResolve: (resolve, about) =>
    set((state) => ({
      resolve,
      problem: about?.problem ?? null,
      resolveVersion: about?.version ?? state.resolveVersion,
      isStudio: about?.isStudio ?? state.isStudio,
    })),
}));
