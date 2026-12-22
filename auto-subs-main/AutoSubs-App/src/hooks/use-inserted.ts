import { useCallback } from "react";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useInsertStore } from "@/stores/insert-store";

/** Whether the open transcript is on the timeline just as it is now. Any edit after sending it makes this false. */
export function useInserted(): { inserted: boolean; markInserted: () => void } {
  const { currentSubtitleDocumentFilename: filename, editGeneration, reformatGeneration } = useSubtitleDocument();
  const last = useInsertStore((s) => s.inserted);
  const remember = useInsertStore((s) => s.markInserted);
  const version = `${editGeneration}.${reformatGeneration}`;
  const markInserted = useCallback(() => {
    if (filename) remember(filename, version);
  }, [filename, remember, version]);
  return {
    inserted: Boolean(filename) && last?.filename === filename && last.version === version,
    markInserted,
  };
}
