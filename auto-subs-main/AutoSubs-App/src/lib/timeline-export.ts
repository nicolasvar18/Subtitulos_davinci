import { isCancellation } from './error-codes.ts';

/** Audio rendered from a timeline, and the seconds between the start of that timeline and its own. */
export interface TimelineAudio {
    path: string;
    offset: number;
}

export type ExportStatus =
    | { state: 'running'; percent: number }
    | ({ state: 'done' } & TimelineAudio)
    | { state: 'cancelled' }
    | { state: 'failed'; error: unknown };

/** What the editor can be asked for. */
export interface TimelineExporter {
    start: () => Promise<unknown>;
    /** Give up a start that hasn't been answered yet. False when the editor doesn't have it. */
    cancelStart: () => Promise<boolean>;
    status: () => Promise<ExportStatus>;
    /** Stop the render and put the project back. */
    cancel: () => Promise<unknown>;
    /** Wait until the file is complete. Resolves with the path to read it from. */
    check: (path: string) => Promise<string>;
    discard: (path: string) => Promise<unknown>;
}

const POLL_MS = 500;
const CANCEL_CHECK_MS = 100;
const RETRY_MS = 3000;
/** Resolve holds its own scripts up while it renders, so some questions get no answer. */
const MAX_UNANSWERED = 10;
const CANCEL_TRIES = 3;

/**
 * Render the timeline and wait for the file. Null when it was cancelled, which
 * works at any moment: the render is stopped and what it wrote is deleted.
 */
export async function exportTimeline(
    editor: TimelineExporter,
    {
        isCancelled,
        onProgress,
        sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms)),
    }: {
        isCancelled: () => boolean;
        onProgress: (percent: number) => void;
        sleep?: (ms: number) => Promise<unknown>;
    },
): Promise<TimelineAudio | null> {
    /** Sleep, but not through a cancel. */
    const pause = async (ms: number) => {
        for (let left = ms; left > 0 && !isCancelled(); left -= CANCEL_CHECK_MS) await sleep(CANCEL_CHECK_MS);
    };
    const stop = async (): Promise<null> => {
        for (let tries = 1; ; tries++) {
            try {
                await editor.cancel();
                return null;
            } catch (error) {
                if (tries === CANCEL_TRIES) throw error;
                await sleep(RETRY_MS);
            }
        }
    };

    if (isCancelled()) return null;
    let isStarting = true;
    const starting = editor.start().finally(() => {
        isStarting = false;
    });
    // The first thing to settle decides, and starting can take a while.
    void (async () => {
        while (isStarting) {
            if (isCancelled() && (await editor.cancelStart().catch(() => false))) return;
            await sleep(CANCEL_CHECK_MS);
        }
    })();
    try {
        await starting;
    } catch (error) {
        if (isCancelled() && isCancellation(error)) return null;
        throw error;
    }

    let unanswered = 0;
    for (;;) {
        if (isCancelled()) return stop();
        let status: ExportStatus;
        try {
            status = await editor.status();
            unanswered = 0;
        } catch (error) {
            console.warn(`No answer about the export (${++unanswered}/${MAX_UNANSWERED}):`, error);
            if (unanswered >= MAX_UNANSWERED) throw error;
            await pause(RETRY_MS);
            continue;
        }
        if (status.state === 'cancelled') return null;
        if (status.state === 'failed') {
            if (isCancelled()) return null;
            throw status.error;
        }
        if (status.state === 'running') {
            onProgress(status.percent);
            await pause(POLL_MS);
            continue;
        }
        try {
            const path = isCancelled() ? status.path : await editor.check(status.path);
            if (!isCancelled()) return { path, offset: status.offset };
            await editor.discard(path).catch((error) => console.warn('Could not delete the exported audio:', error));
            return null;
        } catch (error) {
            if (isCancelled()) return null;
            throw error;
        }
    }
}
