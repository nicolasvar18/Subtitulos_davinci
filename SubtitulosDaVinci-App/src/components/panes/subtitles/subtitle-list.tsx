import * as React from "react";
import { useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { defaultRangeExtractor, observeElementOffset, useVirtualizer, type Range } from "@tanstack/react-virtual";
import { toast } from "@ui-sdk/react/toast";
import { useTranslation } from "react-i18next";
import type { Point } from "@/components/panes/subtitles/caption-text-editor";
import {
    CAPTION_TEXT_SELECTOR,
    GapRow,
    SubtitleRow,
    type GapActions,
    type RowActions,
    type RowSearch,
    type TranscribeAgainTarget,
} from "@/components/panes/subtitles/subtitle-row";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import type { CaptionEdits } from "@/hooks/use-caption-edits";
import type { CaptionPlayer } from "@/hooks/use-caption-player";
import { nextFlagged } from "@/lib/asr-review";
import { listItems } from "@/lib/caption-filter";
import { prefersReducedMotion } from "@/lib/draft-motion";
import { mainRecognition } from "@/lib/recognition";
import { speakerIdBase as speakerIdBaseOf, speakerIndexOf } from "@/lib/speaker-label";
import { useSettingsStore } from "@/stores/settings-store";
import { useWorkspaceStore } from "@/stores/workspace-store";
import type { ReviewSpan } from "@/types";

const ESTIMATED_SUBTITLE_ROW_HEIGHT = 48;
const SUBTITLE_ROW_OVERSCAN = 8;
const PAGE_ROWS = 10;
// Half of the action pill's 30px height.
const ACTION_BAR_OVERHANG_PX = 15;
const LIST_PADDING_TOP = 8;
const LIST_PADDING_BOTTOM = ACTION_BAR_OVERHANG_PX + 8;

const NO_GAPS: ReviewSpan[] = [];

/** Presses on these don't count as leaving the caption that is chosen. */
const KEEPS_SELECTION = ".k-popup, .k-dialog, .k-backdrop, .k-toasts, [data-keep-selection]";

export interface RevealOptions {
    /** Open its text, with the text cursor after this many characters. */
    caret?: number;
    /** Move the keyboard focus to it. Off when a button elsewhere asks. */
    focus?: boolean;
}

export interface SubtitleListHandle {
    /** Choose a caption and bring it into view. */
    reveal: (index: number, options?: RevealOptions) => void;
    /** Take back or repeat the last edit, and choose the caption it was about. */
    history: (direction: "undo" | "redo", focus?: boolean) => void;
}

interface SubtitleListProps {
    /** The captions to show, as positions in the transcript. */
    matching: number[];
    /** Speech without text to show between them. */
    gaps?: ReviewSpan[];
    /** Marks what was searched for. */
    search: RowSearch | null;
    /** Shown when nothing matches. */
    emptyText: string;
    edits: CaptionEdits;
    player: CaptionPlayer;
    selectedIndex: number | null;
    onSelectedIndexChange: (index: number | null) => void;
    onJumpToTime?: (seconds: number) => void;
    /** Missing when the audio is gone. */
    onTranscribeAgain?: (target: TranscribeAgainTarget) => void;
    ref?: React.Ref<SubtitleListHandle>;
}

const gapId = (span: ReviewSpan) => `gap:${span.start}`;
const captionId = (index: number) => `caption:${index}`;

/**
 * The transcript, one row per caption. One row at a time can be chosen, and
 * its text opened as a field. Every action works from the keyboard: the arrow
 * keys choose, Enter opens the text, and the row's buttons follow with Tab.
 */
export function SubtitleList({
    matching,
    gaps = NO_GAPS,
    search,
    emptyText,
    edits,
    player,
    selectedIndex,
    onSelectedIndexChange,
    onJumpToTime,
    onTranscribeAgain,
    ref,
}: SubtitleListProps) {
    const { t } = useTranslation();
    const {
        subtitles,
        speakers,
        latestSubtitles,
        undo,
        redo,
        currentSubtitleDocumentFilename,
        documentFormatSettings,
        reformatGeneration,
    } = useSubtitleDocument();
    const selectSpeaker = useWorkspaceStore((s) => s.selectSpeaker);
    const revealSpeaker = useWorkspaceStore((s) => s.revealSpeaker);
    const defaultSpeedLimit = useSettingsStore((s) => s.readingSpeed);
    const speedLimit = documentFormatSettings?.readingSpeed ?? defaultSpeedLimit;

    const containerRef = useRef<HTMLDivElement>(null);
    /** The caption whose text is open, and where the click that opened it landed. */
    const [editing, setEditing] = useState<{ index: number; openedAt: Point | null } | null>(null);
    if (editing && editing.index !== selectedIndex) setEditing(null);
    const isEditing = editing !== null && editing.index === selectedIndex;
    /** What Escape puts back. */
    const openedTextRef = useRef("");
    const [speakerMenuId, setSpeakerMenuId] = useState<number | null>(null);
    const [timingSubtitleId, setTimingSubtitleId] = useState<number | null>(null);

    const items = useMemo(
        () => listItems(subtitles, matching, selectedIndex, gaps),
        [gaps, matching, selectedIndex, subtitles],
    );
    const main = useMemo(() => mainRecognition(subtitles), [subtitles]);

    // Keep open editors mounted offscreen so their text, caret and unsaved times survive.
    const timingRow = timingSubtitleId === null
        ? -1
        : items.findIndex((item) => item.type === "caption" && subtitles[item.index].id === timingSubtitleId);
    const selectedRow = selectedIndex === null
        ? -1
        : items.findIndex((item) => item.type === "caption" && item.index === selectedIndex);
    const rangeExtractor = useCallback((range: Range) => {
        const rows = defaultRangeExtractor(range);
        const visibleCount = rows.length;
        for (const index of [timingRow, selectedRow]) {
            if (index >= 0 && !rows.includes(index)) rows.push(index);
        }
        return rows.length === visibleCount ? rows : rows.sort((a, b) => a - b);
    }, [timingRow, selectedRow]);

    const rowVirtualizer = useVirtualizer({
        count: items.length,
        rangeExtractor,
        getScrollElement: () => containerRef.current?.parentElement ?? null,
        estimateSize: () => ESTIMATED_SUBTITLE_ROW_HEIGHT,
        getItemKey: (position: number) => {
            const item = items[position];
            if (!item) return position;
            return item.type === "caption" ? subtitles[item.index]?.id ?? item.index : gapId(gaps[item.span]);
        },
        paddingStart: LIST_PADDING_TOP,
        paddingEnd: LIST_PADDING_BOTTOM,
        overscan: SUBTITLE_ROW_OVERSCAN,
        observeElementOffset: (instance, onChange) => observeElementOffset(instance, (offset, isScrolling) => {
            if (!isScrolling) instance.shouldAdjustScrollPositionOnItemSizeChange = undefined;
            onChange(offset, isScrolling);
        }),
        // Synchronous re-renders on every scroll event are what made scrolling
        // stutter; React batches them fine on its own.
        useFlushSync: false,
    });

    // Reformatting replaces every cue, so the list would otherwise jump. Track
    // the time at the top of the view while scrolling, and after a reformat
    // bring the cue that now holds that moment back to the top.
    const spanOf = (position: number) => {
        const item = items[position];
        if (!item) return undefined;
        return item.type === "caption" ? subtitles[item.index] : gaps[item.span];
    };
    const topCueTimeRef = useRef<number | null>(null);
    const spanOfRef = useRef(spanOf);
    spanOfRef.current = spanOf;
    const hasRows = items.length > 0;
    useEffect(() => {
        const scrollElement = containerRef.current?.parentElement;
        if (!scrollElement) return;
        const recordTop = () => {
            const top = rowVirtualizer
                .getVirtualItems()
                .find((row) => row.end > scrollElement.scrollTop + 1);
            topCueTimeRef.current = top ? spanOfRef.current(top.index)?.start ?? null : null;
        };
        recordTop();
        scrollElement.addEventListener("scroll", recordTop, { passive: true });
        return () => scrollElement.removeEventListener("scroll", recordTop);
    }, [rowVirtualizer, hasRows]);

    const appliedLineCount = documentFormatSettings?.maxLinesPerSubtitle;
    const scrollFormatRef = useRef<{ filename: string | null; generation: number; lineCount: number } | null>(null);
    useLayoutEffect(() => {
        const previous = scrollFormatRef.current;
        const sameDocument = previous && previous.filename === currentSubtitleDocumentFilename;
        // Older transcripts have no stored format; use the line count shown when they opened.
        const lineCount = appliedLineCount ?? (sameDocument ? previous.lineCount : useSettingsStore.getState().maxLinesPerSubtitle);
        scrollFormatRef.current = { filename: currentSubtitleDocumentFilename, generation: reformatGeneration, lineCount };
        if (!sameDocument || previous.generation === reformatGeneration) return;

        const scrollElement = containerRef.current?.parentElement;
        if (previous.lineCount !== lineCount) {
            // Let the browser glide so the virtualizer keeps measuring rows along the way.
            const glide = !!scrollElement && scrollElement.scrollTop > 0 && !prefersReducedMotion();
            rowVirtualizer.shouldAdjustScrollPositionOnItemSizeChange = glide ? () => false : undefined;
            // Reflow reuses cue IDs, so discard old sizes and remeasure rows already mounted.
            rowVirtualizer.measure();
            rowVirtualizer.getVirtualItems();
            containerRef.current?.querySelectorAll<HTMLDivElement>(":scope > [data-index]").forEach((row) => {
                rowVirtualizer.resizeItem(rowVirtualizer.indexFromElement(row), row.offsetHeight);
            });
            if (scrollElement && scrollElement.scrollTop > 0) {
                scrollElement.scrollTo({ top: 0, behavior: glide ? "smooth" : "instant" });
            } else {
                rowVirtualizer.shouldAdjustScrollPositionOnItemSizeChange = undefined;
            }
            return;
        }
        // At the top, aligning the first cue would scroll away the list padding.
        if (!scrollElement || scrollElement.scrollTop <= 0) return;
        const time = topCueTimeRef.current;
        if (time === null) return;
        const position = items.findIndex((_item, at) => (spanOfRef.current(at)?.end ?? 0) > time);
        if (position >= 0) rowVirtualizer.scrollToIndex(position, { align: "start" });
    }, [appliedLineCount, currentSubtitleDocumentFilename, reformatGeneration, items, rowVirtualizer]);

    // A press outside the list lets go of the caption, unless it lands on
    // something that works on it.
    const selectRef = useRef(onSelectedIndexChange);
    selectRef.current = onSelectedIndexChange;
    useEffect(() => {
        if (selectedIndex === null) return;
        const handlePressOutside = (event: MouseEvent) => {
            const target = event.target as Element;
            if (containerRef.current?.contains(target) || target.closest?.(KEEPS_SELECTION)) return;
            selectRef.current(null);
        };
        document.addEventListener("mousedown", handlePressOutside);
        return () => document.removeEventListener("mousedown", handlePressOutside);
    }, [selectedIndex]);

    // Choosing a caption can bring rows in that aren't rendered yet, so
    // scrolling and focus wait for the render that has them.
    const requestRef = useRef<({ index: number; scroll: boolean } & RevealOptions) | null>(null);
    const [, setRequestCount] = useState(0);
    useLayoutEffect(() => {
        const pending = requestRef.current;
        if (!pending) return;
        requestRef.current = null;
        if (pending.scroll && selectedRow >= 0) rowVirtualizer.scrollToIndex(selectedRow, { align: "auto" });
        if (pending.focus === false) return;
        const target = containerRef.current?.querySelector<HTMLElement>(
            `[data-caption="${pending.index}"] ${CAPTION_TEXT_SELECTOR}`,
        );
        target?.focus({ preventScroll: true });
        if (pending.caret !== undefined && target instanceof HTMLTextAreaElement) {
            target.setSelectionRange(pending.caret, pending.caret);
        }
    });

    const request = (next: NonNullable<typeof requestRef.current>) => {
        requestRef.current = next;
        // Nothing else asks for a render when the caption was already chosen.
        setRequestCount((count) => count + 1);
    };

    const openText = (index: number, openedAt: Point | null) => {
        openedTextRef.current = latestSubtitles()[index]?.text ?? "";
        setEditing({ index, openedAt });
    };

    const reveal = (index: number, { caret, focus = true }: RevealOptions = {}) => {
        if (caret !== undefined) openText(index, null);
        else setEditing(null);
        onSelectedIndexChange(index);
        request({ index, caret, focus, scroll: true });
    };
    const edit = (index: number, openedAt: Point | null) => {
        if (isEditing && index === selectedIndex) {
            request({ index, scroll: false });
            return;
        }
        openText(index, openedAt);
        onSelectedIndexChange(index);
    };

    const endOf = (index: number) => (latestSubtitles()[index]?.text ?? "").length;
    /** Where the result of an edit is, with its text open when the edited one's was. */
    const follow = (index: number | null, caret?: number) => {
        if (index === null) return;
        reveal(index, isEditing ? { caret: caret ?? endOf(index) } : {});
    };

    const history = (direction: "undo" | "redo", focus = true) => {
        const step = (direction === "undo" ? undo : redo)(selectedIndex);
        if (!step) return;
        const count = latestSubtitles().length;
        const index = step.focus === null ? null : Math.min(step.focus, count - 1);
        if (index === null || index < 0) {
            if (selectedIndex !== null && selectedIndex >= count) onSelectedIndexChange(null);
            return;
        }
        reveal(index, { focus, ...(isEditing && focus ? { caret: endOf(index) } : {}) });
    };

    const split = (index: number) => {
        const field = containerRef.current?.querySelector<HTMLTextAreaElement>(`[data-caption="${index}"] textarea`);
        const result = edits.split(index, field ? field.selectionStart : null);
        if ("error" in result) {
            toast.info(t("subtitles.split.notPossible"), { description: t(`subtitles.split.${result.error}`) });
            return;
        }
        follow(result.selected, 0);
    };

    const merge = (index: number) => {
        const result = edits.merge(index);
        if (result) follow(result.selected, result.caret);
    };

    const moveWord = (index: number, direction: "previous" | "next"): boolean => {
        const selected = edits.moveWord(index, direction);
        follow(selected);
        return selected !== null;
    };

    const goToFlagged = (from: number | null, direction: 1 | -1) => {
        const index = nextFlagged(latestSubtitles(), from, direction);
        if (index !== null) reveal(index);
    };

    const markReviewed = (index: number) => {
        edits.markReviewed(index);
        const next = nextFlagged(latestSubtitles(), index);
        if (next !== null) reveal(next);
    };

    const togglePlay = (index: number) => {
        const caption = latestSubtitles()[index];
        if (caption) player.toggle(captionId(index), Number(caption.start), Number(caption.end));
    };

    const editSpeaker = (speakerIndex: number) => {
        setSpeakerMenuId(null);
        revealSpeaker(speakerIndex);
        // On a narrow window the speaker's settings are in the hidden pane.
        if (useWorkspaceStore.getState().isNarrow) useWorkspaceStore.getState().setNarrowPane("left");
    };

    useImperativeHandle(ref, () => ({ reveal, history }));

    const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
        const target = event.target as HTMLElement;
        // Popups of a row are in the page body, but their events still bubble here.
        if (!containerRef.current?.contains(target) || event.nativeEvent.isComposing) return;
        const field = target instanceof HTMLTextAreaElement;
        const onText = field || target.hasAttribute("data-caption-text");
        const index = Number(target.closest<HTMLElement>("[data-caption]")?.dataset.caption ?? NaN);
        const { key, shiftKey, altKey } = event;
        const modifier = (event.metaKey || event.ctrlKey) && !altKey;
        const handled = () => {
            event.preventDefault();
            event.stopPropagation();
        };

        if (modifier && key.toLowerCase() === "z") {
            handled();
            history(shiftKey ? "redo" : "undo");
            return;
        }
        if (event.ctrlKey && !altKey && key.toLowerCase() === "y") {
            handled();
            history("redo");
            return;
        }
        if (!onText || Number.isNaN(index)) return;

        if (modifier && !shiftKey) {
            if (key === "Enter") {
                handled();
                split(index);
            } else if (key.toLowerCase() === "j") {
                handled();
                merge(index);
            } else if (key === "ArrowUp" || key === "ArrowDown") {
                if (moveWord(index, key === "ArrowUp" ? "previous" : "next")) handled();
            }
            return;
        }
        if (altKey && !modifier) {
            if (key === "ArrowUp" || key === "ArrowDown") {
                handled();
                goToFlagged(index, key === "ArrowUp" ? -1 : 1);
            } else if (key === "Enter") {
                handled();
                markReviewed(index);
            }
            return;
        }
        if (field) {
            if (key === "Escape") {
                edits.setText(index, openedTextRef.current);
                handled();
                reveal(index);
            } else if (key === "Enter" && !shiftKey) {
                handled();
                reveal(index);
            }
            return;
        }

        const captions = items.flatMap((item) => (item.type === "caption" ? [item.index] : []));
        const at = captions.indexOf(index);
        const goTo = (position: number) => {
            handled();
            const next = captions[Math.min(Math.max(position, 0), captions.length - 1)];
            if (next !== undefined) reveal(next);
        };
        switch (key) {
            case "ArrowDown": return goTo(at + 1);
            case "ArrowUp": return goTo(at - 1);
            case "PageDown": return goTo(at + PAGE_ROWS);
            case "PageUp": return goTo(at - PAGE_ROWS);
            case "Home": return goTo(0);
            case "End": return goTo(captions.length - 1);
            case "F2":
                handled();
                return reveal(index, { caret: endOf(index) });
            case " ":
                handled();
                if (player.canPlay) togglePlay(index);
                return;
            case "Delete":
            case "Backspace":
                handled();
                return follow(edits.remove(index));
        }
    };

    // Rows get one stable actions object each; it forwards to this render's handlers.
    const latest = { edit, reveal, history, split, merge, moveWord, markReviewed, togglePlay, editSpeaker, follow, edits, player, onJumpToTime, onTranscribeAgain };
    const latestRef = useRef(latest);
    latestRef.current = latest;
    const rowActions = useMemo<RowActions>(() => ({
        edit: (index, at) => latestRef.current.edit(index, at),
        setText: (index, text) => latestRef.current.edits.setText(index, text),
        history: (direction) => latestRef.current.history(direction),
        jump: (seconds) => latestRef.current.onJumpToTime?.(seconds),
        togglePlay: (index) => latestRef.current.togglePlay(index),
        split: (index) => latestRef.current.split(index),
        merge: (index) => latestRef.current.merge(index),
        moveWord: (index, direction) => void latestRef.current.moveWord(index, direction),
        insertAfter: (index) => {
            const { edits, follow } = latestRef.current;
            follow(edits.insertAfter(index));
        },
        remove: (index) => {
            const { edits, follow } = latestRef.current;
            follow(edits.remove(index));
        },
        retime: (index, start, end) => latestRef.current.edits.retime(index, start, end),
        timingOpenChange: (id, open) => setTimingSubtitleId(open ? id : null),
        markReviewed: (index) => latestRef.current.markReviewed(index),
        transcribeAgain: (index) => latestRef.current.onTranscribeAgain?.({ index }),
        speakerOpenChange: (id, open) => setSpeakerMenuId(open ? id : null),
        assignSpeaker: (index, speakerIndex) => {
            latestRef.current.edits.assignSpeaker(index, speakerIndex);
            selectSpeaker(speakerIndex);
        },
        editSpeaker: (speakerIndex) => latestRef.current.editSpeaker(speakerIndex),
    }), [selectSpeaker]);
    const gapActions = useMemo<GapActions>(() => ({
        togglePlay: (span) => latestRef.current.player.toggle(gapId(span), span.start, span.end),
        addCaption: (span) => {
            const { edits, reveal } = latestRef.current;
            const index = edits.insertOver(span);
            if (index !== null) reveal(index, { caret: 0 });
        },
        transcribeAgain: (span) => latestRef.current.onTranscribeAgain?.({ span }),
        dismiss: (span) => latestRef.current.edits.dismissSpan(span),
        jump: (seconds) => latestRef.current.onJumpToTime?.(seconds),
    }), []);

    // Use the same time format for every row so the time column stays aligned.
    const showHours = useMemo(
        () => [...subtitles, ...gaps].some((cue) => Number(cue.start) >= 3600),
        [gaps, subtitles],
    );
    // speaker_id can be either 0-based ("0", "1", ...) or 1-based ("1", "2", ...).
    // Detect base once per transcript so Speaker 1 doesn't get mislabeled as Speaker 2.
    const speakerIdBase = useMemo(() => speakerIdBaseOf(subtitles), [subtitles]);

    if (!hasRows) {
        return <p role="status" className="p-4 text-center text-sm text-muted-foreground">{emptyText}</p>;
    }

    const rows = rowVirtualizer.getVirtualItems();
    const firstShown = rows.map((row) => items[row.index]).find((item) => item?.type === "caption");
    const tabStop = selectedIndex ?? (firstShown?.type === "caption" ? firstShown.index : null);

    return (
        <div
            ref={containerRef}
            role="list"
            aria-label={t("subtitles.listLabel")}
            className="relative"
            style={{ height: rowVirtualizer.getTotalSize() }}
            onKeyDown={handleKeyDown}
        >
            {rows.map((row) => {
                const item = items[row.index];
                if (!item) return null;
                if (item.type === "gap") {
                    const span = gaps[item.span];
                    return (
                        <GapRow
                            key={row.key}
                            span={span}
                            virtualIndex={row.index}
                            rowCount={items.length}
                            start={row.start}
                            showHours={showHours}
                            canPlay={player.canPlay}
                            isPlaying={player.playing === gapId(span)}
                            canTranscribeAgain={onTranscribeAgain !== undefined}
                            actions={gapActions}
                            measureRef={rowVirtualizer.measureElement}
                        />
                    );
                }
                const { index } = item;
                const subtitle = subtitles[index];
                const isSelected = selectedIndex === index;
                const speakerIndex = speakerIndexOf(subtitle.speaker_id, speakers.length, speakerIdBase);
                const rowSpeaker = subtitle.speaker_id ? speakers[speakerIndex] : undefined;
                // Unnamed speakers read as "Speaker N", as in the Speakers tab.
                const speakerName = rowSpeaker
                    ? rowSpeaker.name || t("subtitles.speakerLabel", { number: speakerIndex + 1 })
                    : t("subtitles.unknownSpeaker");

                return (
                    <SubtitleRow
                        key={row.key}
                        subtitle={subtitle}
                        index={index}
                        virtualIndex={row.index}
                        rowCount={items.length}
                        start={row.start}
                        isSelected={isSelected}
                        isEditing={isSelected && isEditing}
                        isTabStop={tabStop === index}
                        openedAt={isSelected && isEditing ? editing.openedAt : null}
                        showHours={showHours}
                        speakers={speakers}
                        speaker={rowSpeaker}
                        speakerIndex={speakerIndex}
                        speakerName={speakerName}
                        isSpeakerOpen={speakerMenuId === subtitle.id}
                        isTimingOpen={timingSubtitleId === subtitle.id}
                        isFirst={index === 0}
                        isLast={index === subtitles.length - 1}
                        search={search}
                        speedLimit={speedLimit}
                        main={main}
                        canPlay={player.canPlay}
                        isPlaying={player.playing === captionId(index)}
                        canTranscribeAgain={onTranscribeAgain !== undefined}
                        actions={rowActions}
                        measureRef={rowVirtualizer.measureElement}
                    />
                );
            })}
        </div>
    );
}
