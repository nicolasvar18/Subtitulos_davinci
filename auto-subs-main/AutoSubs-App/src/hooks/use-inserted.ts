import { useCallback } from "react";
import type { InsertReport } from "@/api/insert-api";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useInsertStore } from "@/stores/insert-store";

/** Whether the open transcript is on the timeline just as it is now. Any edit after sending it makes this false. */
export function useInserted() {
  const { currentSubtitleDocumentFilename: filename, editGeneration, reformatGeneration } = useSubtitleDocument();
  const last = useInsertStore((s) => s.inserted);
  const version = `${editGeneration}.${reformatGeneration}`;
  const markInserted = useCallback(
    (report: InsertReport | null) => {
      if (filename) useInsertStore.setState({ inserted: { filename, version, report } });
    },
    [filename, version],
  );
  const inserted = Boolean(filename) && last?.filename === filename && last.version === version;
  return { inserted, report: inserted ? (last?.report ?? null) : null, markInserted };
}
