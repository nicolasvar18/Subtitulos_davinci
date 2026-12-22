import { create } from "zustand";

interface InsertStore {
  /** The transcript last put on a timeline, and which version of it that was. */
  inserted: { filename: string; version: string } | null;
  markInserted: (filename: string, version: string) => void;
}

/** A store because the steps at the foot of the window show it too. */
export const useInsertStore = create<InsertStore>((set) => ({
  inserted: null,
  markInserted: (filename, version) => set({ inserted: { filename, version } }),
}));
