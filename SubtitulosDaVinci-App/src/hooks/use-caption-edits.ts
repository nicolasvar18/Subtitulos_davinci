import * as React from "react";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { markReviewed } from "@/lib/asr-review";
import { retimeSubtitle, type RetimeError } from "@/lib/caption-timing";
import { speakerIdBase } from "@/lib/speaker-label";
import { reassignCaptionSpeaker } from "@/lib/speaker-reassign";
import {
  deleteCaptionAt,
  insertCaptionAfter,
  insertCaptionAt,
  mergeWithNext,
  splitCaptionAt,
  type SplitCaptionResult,
} from "@/lib/subtitle-caption-ops";
import { replaceMatches, type TextSearchOptions } from "@/lib/text-search";
import { moveEdgeWord, type WordMoveDirection } from "@/lib/word-move";
import type { ReviewSpan } from "@/types";

type SplitError = Extract<SplitCaptionResult, { ok: false }>["reason"];

/**
 * Everything a person can do to the captions. Each is one step for Undo.
 * Those that can move the selection return the caption to select, or null
 * when nothing changed.
 */
export function useCaptionEdits() {
  const { latestSubtitles, updateSubtitles, editDocument, reviewSpans, subtitleLanguage } = useSubtitleDocument();

  return React.useMemo(() => {
    const removeSpan = (span: ReviewSpan) => reviewSpans.filter((other) => other !== span);

    return {
      setText(index: number, text: string) {
        const current = latestSubtitles();
        if (!current[index] || current[index].text === text) return;
        const next = [...current];
        next[index] = { ...current[index], text };
        updateSubtitles(next, { key: `text:${index}`, focus: index });
      },

      /** `offset` is the text cursor. Without one, the caption divides near its middle. */
      split(index: number, offset: number | null): { selected: number } | { error: SplitError } {
        const current = latestSubtitles();
        const text = current[index]?.text ?? "";
        const result = splitCaptionAt(current, index, offset ?? Math.round(text.length / 2), subtitleLanguage);
        if (!result.ok) return { error: result.reason };
        updateSubtitles(result.subtitles, { focus: index });
        return { selected: result.selectedIndex };
      },

      /** Returns the caption and where the second one's text begins in it. */
      merge(index: number): { selected: number; caret: number } | null {
        const current = latestSubtitles();
        const next = mergeWithNext(current, index, subtitleLanguage);
        if (next === current) return null;
        updateSubtitles(next, { focus: index });
        return { selected: index, caret: (current[index].text ?? "").trimEnd().length };
      },

      moveWord(index: number, direction: WordMoveDirection): number | null {
        const current = latestSubtitles();
        const result = moveEdgeWord(current, index, direction, current[index]?.text ?? "");
        if (!result) return null;
        updateSubtitles(result.subtitles, { focus: index });
        return result.selectedIndex;
      },

      insertAfter(index: number): number | null {
        const current = latestSubtitles();
        const next = insertCaptionAfter(current, index);
        if (next === current) return null;
        updateSubtitles(next, { focus: index });
        return index + 1;
      },

      /** An empty caption for speech that has no text. */
      insertOver(span: ReviewSpan): number | null {
        const result = insertCaptionAt(latestSubtitles(), span.start, span.end);
        if (!result) return null;
        editDocument({ subtitles: result.subtitles, reviewSpans: removeSpan(span) }, { focus: result.selectedIndex });
        return result.selectedIndex;
      },

      dismissSpan(span: ReviewSpan) {
        editDocument({ reviewSpans: removeSpan(span) });
      },

      remove(index: number): number | null {
        const result = deleteCaptionAt(latestSubtitles(), index, subtitleLanguage);
        if (!result.ok) return null;
        updateSubtitles(result.subtitles, { focus: index });
        return result.selectedIndex;
      },

      retime(index: number, start: number, end: number): RetimeError | null {
        const result = retimeSubtitle(latestSubtitles(), index, start, end);
        if ("error" in result) return result.error;
        updateSubtitles(result.subtitles, { focus: index });
        return null;
      },

      assignSpeaker(index: number, speaker: number) {
        const current = latestSubtitles();
        const next = reassignCaptionSpeaker(current, index, speaker, speakerIdBase(current));
        if (next) updateSubtitles(next, { focus: index });
      },

      markReviewed(index: number) {
        const current = latestSubtitles();
        const next = markReviewed(current, index);
        if (next !== current) updateSubtitles(next, { focus: index });
      },

      /** Nothing left to check: neither captions nor speech without text. */
      markAllReviewed() {
        editDocument({ subtitles: markReviewed(latestSubtitles()), reviewSpans: [] });
      },

      /** Replaces in these captions only, and returns how many times. */
      replaceAll(indexes: readonly number[], query: string, replacement: string, options: TextSearchOptions): number {
        const next = [...latestSubtitles()];
        let count = 0;
        for (const index of indexes) {
          const result = replaceMatches(next[index]?.text ?? "", query, replacement, options);
          if (!result.count) continue;
          next[index] = { ...next[index], text: result.text };
          count += result.count;
        }
        if (count) updateSubtitles(next);
        return count;
      },
    };
  }, [editDocument, latestSubtitles, reviewSpans, subtitleLanguage, updateSubtitles]);
}

export type CaptionEdits = ReturnType<typeof useCaptionEdits>;
