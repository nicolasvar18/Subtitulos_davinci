import * as React from "react";
import { cn } from "@/lib/utils";

export interface Point {
  x: number;
  y: number;
}

interface CaptionTextEditorProps {
  value: string;
  "aria-label": string;
  "aria-describedby"?: string;
  /** Where the click that opened it landed, so the text cursor starts there. Null starts at the end. */
  openedAt: Point | null;
  onChange: (text: string) => void;
  onHistory: (direction: "undo" | "redo") => void;
}

/** Shared by the field and the copy of its text underneath, which must wrap alike. */
export const CAPTION_TEXT_CLASS = "whitespace-pre-wrap break-words text-start leading-relaxed text-foreground";

/** How many characters of `root` come before a point on screen. */
function offsetAt(root: HTMLElement, { x, y }: Point): number | null {
  const position = document.caretPositionFromPoint?.(x, y);
  const range = position ? null : document.caretRangeFromPoint?.(x, y);
  const node = position?.offsetNode ?? range?.startContainer;
  const offset = position?.offset ?? range?.startOffset;
  if (!node || offset === undefined || !root.contains(node)) return null;
  const before = document.createRange();
  before.selectNodeContents(root);
  before.setEnd(node, offset);
  return before.toString().length;
}

/**
 * A caption's text as a field that looks like the text it replaces. A copy of
 * the text gives the field its height, which not every webview can do alone.
 */
export function CaptionTextEditor({ value, openedAt, onChange, onHistory, ...aria }: CaptionTextEditorProps) {
  const fieldRef = React.useRef<HTMLTextAreaElement>(null);
  const copyRef = React.useRef<HTMLDivElement>(null);
  const openedAtRef = React.useRef(openedAt);
  const historyRef = React.useRef(onHistory);
  historyRef.current = onHistory;

  React.useLayoutEffect(() => {
    const field = fieldRef.current;
    const copy = copyRef.current;
    if (!field || !copy) return;
    let offset = field.value.length;
    if (openedAtRef.current) {
      field.style.pointerEvents = "none";
      offset = offsetAt(copy, openedAtRef.current) ?? offset;
      field.style.pointerEvents = "";
    }
    field.focus({ preventScroll: true });
    field.setSelectionRange(offset, offset);

    // The Edit menu's own Undo only knows about typing in this field.
    const onBeforeInput = (event: InputEvent) => {
      if (event.inputType !== "historyUndo" && event.inputType !== "historyRedo") return;
      event.preventDefault();
      historyRef.current(event.inputType === "historyUndo" ? "undo" : "redo");
    };
    field.addEventListener("beforeinput", onBeforeInput);
    return () => field.removeEventListener("beforeinput", onBeforeInput);
  }, []);

  return (
    <div className="relative">
      <div ref={copyRef} aria-hidden="true" className={cn(CAPTION_TEXT_CLASS, "opacity-0")}>
        {`${value} `}
      </div>
      <textarea
        ref={fieldRef}
        rows={1}
        value={value}
        autoCapitalize="off"
        autoCorrect="off"
        spellCheck={false}
        dir="auto"
        onChange={(event) => onChange(event.target.value)}
        onClick={(event) => event.stopPropagation()}
        className={cn(
          CAPTION_TEXT_CLASS,
          "absolute inset-0 m-0 block size-full resize-none overflow-hidden rounded-[6px] border-0 bg-transparent p-0",
          "outline outline-[1.5px] outline-offset-4 outline-[hsl(var(--signal))]",
        )}
        {...aria}
      />
    </div>
  );
}
