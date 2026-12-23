import * as React from "react";
import {
    ArrowDown,
    ArrowUp,
    AudioLines,
    Check,
    Combine,
    MoreHorizontal,
    Pencil,
    Play,
    Plus,
    SquareSplitHorizontal,
    Square,
    Trash2,
    X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import {
    IconButton,
    Menu,
    MenuContent,
    MenuGroup,
    MenuGroupLabel,
    MenuItem,
    MenuRadioGroup,
    MenuRadioItem,
    MenuSeparator,
    MenuTrigger,
    Tooltip,
} from "@/components/kit";
import { CaptionNotes, hasNotes } from "@/components/panes/subtitles/caption-notes";
import { CAPTION_TEXT_CLASS, CaptionTextEditor, type Point } from "@/components/panes/subtitles/caption-text-editor";
import { CaptionTimingEditor } from "@/components/panes/subtitles/caption-timing-editor";
import { SpeakerSwatch } from "@/components/shared/speaker-editor";
import { isFlagged } from "@/lib/asr-review";
import type { RetimeError } from "@/lib/caption-timing";
import type { Recognition } from "@/lib/recognition";
import { KEYS, withKeys } from "@/lib/shortcuts";
import { findMatches, type TextSearchOptions } from "@/lib/text-search";
import { cn } from "@/lib/utils";
import type { WordMoveDirection } from "@/lib/word-move";
import type { ReviewSpan, Speaker, Subtitle } from "@/types";

const parseSeconds = (seconds: number | string): number => {
    const parsed = typeof seconds === "string" ? parseFloat(seconds) : seconds;
    return Number.isFinite(parsed) ? Math.max(0, parsed) : 0;
};

export function formatTimecode(seconds: number | string, showHours: boolean): string {
    const sec = parseSeconds(seconds);
    const secs = Math.floor(sec % 60).toString().padStart(2, "0");
    if (!showHours) return `${Math.floor(sec / 60)}:${secs}`;
    const hours = Math.floor(sec / 3600);
    const minutes = Math.floor((sec % 3600) / 60);
    return `${hours.toString().padStart(2, "0")}:${minutes.toString().padStart(2, "0")}:${secs}`;
}

/** The text of a caption inside its row, open as a field or not. */
export const CAPTION_TEXT_SELECTOR = ":is(textarea, [data-caption-text])";

/** The search as one object, so rows only render again when it changes. */
export interface RowSearch {
    query: string;
    options: TextSearchOptions;
}

function highlightText(text: string, search: RowSearch | null): React.ReactNode {
    const matches = search ? findMatches(text, search.query, search.options) : [];
    if (!matches.length) return text;
    const parts: React.ReactNode[] = [];
    let at = 0;
    for (const { start, end } of matches) {
        parts.push(text.slice(at, start));
        parts.push(<mark key={start} className="bg-yellow-200 text-inherit dark:bg-yellow-900">{text.slice(start, end)}</mark>);
        at = end;
    }
    parts.push(text.slice(at));
    return parts;
}

/**
 * What a row can ask the list to do. The object never changes identity, so
 * rows stay memoised; each call reads the list's latest state.
 */
export interface RowActions {
    /** Choose the caption and open its text, with the text cursor at `at`. */
    edit: (index: number, at: Point | null) => void;
    setText: (index: number, text: string) => void;
    history: (direction: "undo" | "redo") => void;
    jump: (seconds: number) => void;
    togglePlay: (index: number) => void;
    split: (index: number) => void;
    merge: (index: number) => void;
    moveWord: (index: number, direction: WordMoveDirection) => void;
    insertAfter: (index: number) => void;
    remove: (index: number) => void;
    retime: (index: number, start: number, end: number) => RetimeError | null;
    timingOpenChange: (subtitleId: number, open: boolean) => void;
    markReviewed: (index: number) => void;
    transcribeAgain: (index: number) => void;
    speakerOpenChange: (subtitleId: number, open: boolean) => void;
    assignSpeaker: (index: number, speakerIndex: number) => void;
    /** Open this speaker's settings in the left pane. */
    editSpeaker: (speakerIndex: number) => void;
}

interface SubtitleRowProps {
    subtitle: Subtitle;
    index: number;
    virtualIndex: number;
    rowCount: number;
    start: number;
    isSelected: boolean;
    isEditing: boolean;
    /** The one row the Tab key stops at. */
    isTabStop: boolean;
    openedAt: Point | null;
    showHours: boolean;
    /** The transcript's speakers; when there are any, every row keeps a speaker column. */
    speakers: Speaker[];
    speaker: Speaker | undefined;
    speakerIndex: number;
    speakerName: string;
    isSpeakerOpen: boolean;
    isTimingOpen: boolean;
    isFirst: boolean;
    isLast: boolean;
    search: RowSearch | null;
    speedLimit: number;
    main: Recognition | null;
    canPlay: boolean;
    isPlaying: boolean;
    canTranscribeAgain: boolean;
    actions: RowActions;
    measureRef: (element: HTMLDivElement | null) => void;
}

const stop = (e: React.SyntheticEvent) => e.stopPropagation();
// Keeps the text cursor where it is when a row button is pressed.
const keepFocus = (e: React.MouseEvent) => e.preventDefault();

/** A button in the pill that floats on the edge of a row. */
function PillAction({ label, disabled, onPress, children }: {
    label: string;
    disabled?: boolean;
    onPress: () => void;
    children: React.ReactNode;
}) {
    return (
        <IconButton
            size="xs"
            variant="bare"
            label={label}
            disabled={disabled}
            onMouseDown={keepFocus}
            onClick={(e) => {
                e.stopPropagation();
                onPress();
            }}
        >
            {children}
        </IconButton>
    );
}

export const SubtitleRow = React.memo(function SubtitleRow({
    subtitle,
    index,
    virtualIndex,
    rowCount,
    start,
    isSelected,
    isEditing,
    isTabStop,
    openedAt,
    showHours,
    speakers,
    speaker,
    speakerIndex,
    speakerName,
    isSpeakerOpen,
    isTimingOpen,
    isFirst,
    isLast,
    search,
    speedLimit,
    main,
    canPlay,
    isPlaying,
    canTranscribeAgain,
    actions,
    measureRef,
}: SubtitleRowProps) {
    const { t } = useTranslation();
    const [hovered, setHovered] = React.useState(false);
    const [menuOpen, setMenuOpen] = React.useState(false);
    const menuButtonRef = React.useRef<HTMLButtonElement>(null);
    /** Set by an action that chooses where the focus goes, so the menu leaves it there. */
    const menuActionRef = React.useRef(false);
    const notesId = React.useId();
    // The buttons and their popups mount only on the rows that show them, so
    // scrolling renders plain text. They float on the row's edge rather than
    // taking a column, so the text keeps the full width and never reflows when
    // they appear.
    const showActions = hovered || isSelected || isTimingOpen || menuOpen || isPlaying;
    const showNotes = hasNotes({ subtitle, speedLimit, main });
    const describedBy = showNotes ? notesId : undefined;
    const tabIndex = isTabStop ? 0 : -1;
    const fromMenu = (action: (index: number) => void) => () => {
        menuActionRef.current = true;
        action(index);
    };

    const speakerButton = (
        <IconButton
            size="xs"
            variant="bare"
            tabIndex={tabIndex}
            tooltip={isSpeakerOpen ? false : speakerName}
            label={`${t("subtitles.changeSpeaker")}: ${speakerName}`}
            onClick={(e) => {
                e.stopPropagation();
                if (!isSpeakerOpen) actions.speakerOpenChange(subtitle.id, true);
            }}
        >
            <span
                className="size-2.5 rounded-full border"
                style={{
                    backgroundColor: speaker?.style === "None" ? "transparent" : speaker?.color,
                    borderColor: speaker?.color || "currentColor",
                }}
            />
        </IconButton>
    );

    // Position without a transform so the action pill can stack above neighboring rows.
    return (
        <div
            role="listitem"
            aria-posinset={virtualIndex + 1}
            aria-setsize={rowCount}
            aria-current={isSelected || undefined}
            data-index={virtualIndex}
            data-caption={index}
            ref={measureRef}
            style={{ top: start }}
            className={cn(
                "absolute inset-x-2 flex items-baseline gap-2 rounded-[14px] px-3 py-3 text-sm leading-tight hover:bg-accent/60",
                isSelected && "bg-accent hover:bg-accent",
            )}
            onClick={(e) => actions.edit(index, { x: e.clientX, y: e.clientY })}
            onPointerEnter={() => setHovered(true)}
            onPointerLeave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHovered(false);
            }}
        >
            <div className="flex shrink-0 items-baseline gap-2">
                {subtitle.speaker_id && speakers.length > 0 ? (
                    // The menu mounts only once opened, so scrolling renders a plain button.
                    isSpeakerOpen ? (
                        <Menu open onOpenChange={(open) => actions.speakerOpenChange(subtitle.id, open)}>
                            <MenuTrigger render={speakerButton} />
                            {/* Row popups render into the page body. Left inside the row, WebKit can
                                lay them out as part of it, which pushed the caption text aside. */}
                            <MenuContent align="start" className="min-w-52" container={document.body} onClick={stop}>
                                <MenuGroup>
                                    <MenuGroupLabel>{t("subtitles.changeSpeaker")}</MenuGroupLabel>
                                    <MenuRadioGroup
                                        value={String(speakerIndex)}
                                        onValueChange={(value) => {
                                            actions.assignSpeaker(index, Number(value));
                                            actions.speakerOpenChange(subtitle.id, false);
                                        }}
                                    >
                                        {speakers.map((option, optionIndex) => (
                                            <MenuRadioItem key={optionIndex} value={String(optionIndex)}>
                                                <SpeakerSwatch speaker={option} />
                                                <span className="truncate">
                                                    {option.name || t("subtitles.speakerLabel", { number: optionIndex + 1 })}
                                                </span>
                                            </MenuRadioItem>
                                        ))}
                                    </MenuRadioGroup>
                                </MenuGroup>
                                {speaker && (
                                    <>
                                        <MenuSeparator />
                                        <MenuItem onSelect={() => actions.editSpeaker(speakerIndex)}>
                                            <Pencil className="size-4" />
                                            <span className="truncate">{t("workspace.speakers.edit", { name: speakerName })}</span>
                                        </MenuItem>
                                    </>
                                )}
                            </MenuContent>
                        </Menu>
                    ) : speakerButton
                ) : speakers.length > 0 ? <span className="size-6" /> : null}
                <Tooltip label={t("subtitles.jumpToTimeline")}>
                    <button
                        type="button"
                        tabIndex={tabIndex}
                        className={cn(
                            "h-5 rounded-[4px] text-left font-mono text-xs tabular-nums text-muted-foreground hover:text-foreground focus-visible:outline focus-visible:outline-2 focus-visible:outline-[hsl(var(--signal))]",
                            showHours ? "w-[8ch]" : "w-[5ch]",
                        )}
                        onClick={(e) => {
                            e.stopPropagation();
                            actions.jump(subtitle.start);
                        }}
                    >
                        {formatTimecode(subtitle.start, showHours)}
                    </button>
                </Tooltip>
            </div>

            <div className="min-w-0 flex-1">
                {isEditing ? (
                    <CaptionTextEditor
                        value={subtitle.text ?? ""}
                        openedAt={openedAt}
                        aria-label={t("subtitles.captionText", { number: index + 1 })}
                        aria-describedby={describedBy}
                        onChange={(text) => actions.setText(index, text)}
                        onHistory={actions.history}
                    />
                ) : (
                    <button
                        type="button"
                        data-caption-text=""
                        tabIndex={tabIndex}
                        aria-describedby={describedBy}
                        dir="auto"
                        className={cn(
                            CAPTION_TEXT_CLASS,
                            "block w-full rounded-[6px] outline-offset-4 focus-visible:outline focus-visible:outline-2 focus-visible:outline-[hsl(var(--signal))]",
                        )}
                        onClick={(e) => {
                            e.stopPropagation();
                            // From the keyboard there is no point to put the cursor at.
                            actions.edit(index, e.detail > 0 ? { x: e.clientX, y: e.clientY } : null);
                        }}
                    >
                        {subtitle.text?.trim()
                            ? highlightText(subtitle.text, search)
                            : <span className="italic text-muted-foreground">{t("subtitles.emptyCaption")}</span>}
                    </button>
                )}
                {showNotes && <CaptionNotes id={notesId} subtitle={subtitle} speedLimit={speedLimit} main={main} />}
            </div>

            {showActions && (
                <div className="absolute bottom-0 right-3 z-10 flex translate-y-1/2 items-center rounded-full border bg-[hsl(var(--slab-raised))] p-0.5 text-muted-foreground shadow-sm">
                    {isFlagged(subtitle) && (
                        <PillAction
                            label={withKeys(t("subtitles.review.markReviewed"), KEYS.alt, "↵")}
                            onPress={() => actions.markReviewed(index)}
                        >
                            <Check className="size-4" />
                        </PillAction>
                    )}
                    {canPlay && (
                        <PillAction
                            label={isPlaying ? t("subtitles.play.stop") : t("subtitles.play.start")}
                            onPress={() => actions.togglePlay(index)}
                        >
                            {isPlaying ? <Square className="size-3.5 fill-current" /> : <Play className="size-3.5 fill-current" />}
                        </PillAction>
                    )}
                    <PillAction
                        label={t("subtitles.wordMove.toPrevious", { shortcut: `${KEYS.modifier} + ↑` })}
                        disabled={isFirst}
                        onPress={() => actions.moveWord(index, "previous")}
                    >
                        <ArrowUp className="size-4" />
                    </PillAction>
                    <PillAction
                        label={t("subtitles.wordMove.toNext", { shortcut: `${KEYS.modifier} + ↓` })}
                        disabled={isLast}
                        onPress={() => actions.moveWord(index, "next")}
                    >
                        <ArrowDown className="size-4" />
                    </PillAction>
                    <PillAction
                        label={withKeys(t("subtitles.captionActions.split"), KEYS.modifier, "↵")}
                        onPress={() => actions.split(index)}
                    >
                        <SquareSplitHorizontal className="size-3.5" />
                    </PillAction>
                    <CaptionTimingEditor
                        start={subtitle.start}
                        end={subtitle.end}
                        onSave={(from, to) => actions.retime(index, from, to)}
                        onOpenChange={(open) => actions.timingOpenChange(subtitle.id, open)}
                    />
                    <Menu
                        onOpenChange={(open) => {
                            if (open) menuActionRef.current = false;
                            setMenuOpen(open);
                        }}
                    >
                        <MenuTrigger
                            render={
                                <IconButton ref={menuButtonRef} size="xs" variant="bare" label={t("workspace.moreActions")} onMouseDown={keepFocus} onClick={stop}>
                                    <MoreHorizontal className="size-4" />
                                </IconButton>
                            }
                        />
                        <MenuContent
                            align="end"
                            container={document.body}
                            onClick={stop}
                            // An action has already put the focus on the caption it leads to.
                            finalFocus={() => (menuActionRef.current ? null : menuButtonRef.current)}
                        >
                            <MenuItem onSelect={fromMenu(actions.insertAfter)}>
                                <Plus className="size-4" />
                                {t("subtitles.captionActions.addAfter")}
                            </MenuItem>
                            <MenuItem disabled={isLast} onSelect={fromMenu(actions.merge)}>
                                <Combine className="size-4" />
                                {withKeys(t("subtitles.captionActions.merge"), KEYS.modifier, "J")}
                            </MenuItem>
                            {canTranscribeAgain && (
                                <MenuItem onSelect={fromMenu(actions.transcribeAgain)}>
                                    <AudioLines className="size-4" />
                                    {t("subtitles.captionActions.transcribeAgain")}
                                </MenuItem>
                            )}
                            <MenuItem disabled={isFirst && isLast} onSelect={fromMenu(actions.remove)} className="text-destructive">
                                <Trash2 className="size-4" />
                                {t("subtitles.captionActions.deleteCaption")}
                            </MenuItem>
                        </MenuContent>
                    </Menu>
                </div>
            )}
        </div>
    );
});

/** What to transcribe again: a caption, or speech without text. */
export type TranscribeAgainTarget = { index: number } | { span: ReviewSpan };

/** What can be done with a stretch of speech that has no text. */
export interface GapActions {
    togglePlay: (span: ReviewSpan) => void;
    addCaption: (span: ReviewSpan) => void;
    transcribeAgain: (span: ReviewSpan) => void;
    dismiss: (span: ReviewSpan) => void;
    jump: (seconds: number) => void;
}

interface GapRowProps {
    span: ReviewSpan;
    virtualIndex: number;
    rowCount: number;
    start: number;
    showHours: boolean;
    canPlay: boolean;
    isPlaying: boolean;
    canTranscribeAgain: boolean;
    actions: GapActions;
    measureRef: (element: HTMLDivElement | null) => void;
}

/** Someone speaks here and nothing was written. */
export const GapRow = React.memo(function GapRow({
    span,
    virtualIndex,
    rowCount,
    start,
    showHours,
    canPlay,
    isPlaying,
    canTranscribeAgain,
    actions,
    measureRef,
}: GapRowProps) {
    const { t } = useTranslation();
    return (
        <div
            role="listitem"
            aria-posinset={virtualIndex + 1}
            aria-setsize={rowCount}
            data-index={virtualIndex}
            data-gap=""
            ref={measureRef}
            style={{ top: start }}
            className="absolute inset-x-2 flex items-center gap-2 px-3 py-1.5 text-sm"
        >
            <Tooltip label={t("subtitles.jumpToTimeline")}>
                <button
                    type="button"
                    onClick={() => actions.jump(span.start)}
                    className={cn(
                        "h-5 shrink-0 rounded-[4px] text-left font-mono text-xs tabular-nums text-muted-foreground hover:text-foreground focus-visible:outline focus-visible:outline-2 focus-visible:outline-[hsl(var(--signal))]",
                        showHours ? "w-[8ch]" : "w-[5ch]",
                    )}
                >
                    {formatTimecode(span.start, showHours)}
                </button>
            </Tooltip>
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2 gap-y-1 rounded-[14px] border border-dashed border-[hsl(var(--warning)/0.5)] py-1 pe-1 ps-3">
                <span className="min-w-0 flex-1 text-xs text-[hsl(var(--warning))]">
                    {t("subtitles.review.noText", { seconds: Math.max(1, Math.round(span.end - span.start)) })}
                </span>
                <span className="flex shrink-0 items-center text-muted-foreground">
                    {canPlay && (
                        <PillAction label={isPlaying ? t("subtitles.play.stop") : t("subtitles.play.start")} onPress={() => actions.togglePlay(span)}>
                            {isPlaying ? <Square className="size-3.5 fill-current" /> : <Play className="size-3.5 fill-current" />}
                        </PillAction>
                    )}
                    <PillAction label={t("subtitles.review.addCaption")} onPress={() => actions.addCaption(span)}>
                        <Plus className="size-4" />
                    </PillAction>
                    {canTranscribeAgain && (
                        <PillAction label={t("subtitles.captionActions.transcribeAgain")} onPress={() => actions.transcribeAgain(span)}>
                            <AudioLines className="size-4" />
                        </PillAction>
                    )}
                    <PillAction label={t("subtitles.review.dismiss")} onPress={() => actions.dismiss(span)}>
                        <X className="size-4" />
                    </PillAction>
                </span>
            </div>
        </div>
    );
});
