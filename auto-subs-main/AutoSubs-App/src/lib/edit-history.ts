/** One step back or forward: the state to put back and the caption it was about. */
export interface HistoryStep<S> {
    state: S;
    focus: number | null;
}

interface PastStep<S> extends HistoryStep<S> {
    /** Consecutive edits with the same key and little time between them undo together. */
    key?: string;
    at: number;
}

export interface EditHistory<S> {
    past: PastStep<S>[];
    future: HistoryStep<S>[];
}

export const HISTORY_LIMIT = 200;
/** A pause this long while typing starts a new undo step. */
export const TYPING_PAUSE_MS = 1000;

export const emptyHistory = <S>(): EditHistory<S> => ({ past: [], future: [] });

/** Record `before`, the state an edit is about to replace. */
export function recordEdit<S>(
    history: EditHistory<S>,
    before: S,
    { key, focus, now }: { key?: string; focus: number | null; now: number },
): EditHistory<S> {
    const last = history.past[history.past.length - 1];
    if (key && last?.key === key && history.future.length === 0 && now - last.at <= TYPING_PAUSE_MS) {
        return { past: [...history.past.slice(0, -1), { ...last, at: now }], future: [] };
    }
    return { past: [...history.past, { state: before, focus, key, at: now }].slice(-HISTORY_LIMIT), future: [] };
}

export function undoEdit<S>(
    history: EditHistory<S>,
    current: HistoryStep<S>,
): { history: EditHistory<S>; step: HistoryStep<S> } | null {
    const step = history.past[history.past.length - 1];
    if (!step) return null;
    // The caption an edit was about is worth selecting again on the way forward too.
    const forward = { state: current.state, focus: current.focus ?? step.focus };
    return {
        history: { past: history.past.slice(0, -1), future: [forward, ...history.future] },
        step: { state: step.state, focus: step.focus },
    };
}

export function redoEdit<S>(
    history: EditHistory<S>,
    current: HistoryStep<S>,
): { history: EditHistory<S>; step: HistoryStep<S> } | null {
    const [step, ...future] = history.future;
    if (!step) return null;
    return {
        history: { past: [...history.past, { ...current, at: 0 }], future },
        step,
    };
}
