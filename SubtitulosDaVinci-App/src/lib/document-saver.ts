/**
 * Writes the changes to a transcript soon after they are made. Typing makes one
 * change per key, and each write reads and writes the whole file.
 */
export interface DocumentSaver<Patch extends object> {
    /** Save this soon, together with what already waits for the same file. */
    schedule: (filename: string, patch: Patch) => void;
    /**
     * Write everything that waits, now. Resolves when it is on disk, also what
     * an earlier flush is still writing. False when something could not be
     * written; that waits for the next try.
     */
    flush: () => Promise<boolean>;
    /** Forget what waits for a file that is gone. */
    drop: (filename: string) => void;
}

export function createDocumentSaver<Patch extends object>({
    write,
    delayMs,
    onSaved,
    onFailed,
}: {
    write: (filename: string, patch: Patch) => Promise<void>;
    delayMs: number;
    onSaved: () => void;
    onFailed: (error: unknown) => void;
}): DocumentSaver<Patch> {
    const waiting = new Map<string, Patch>();
    const failed = new Map<string, Patch>();
    let writing: Promise<boolean> | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;

    const writeAll = async (): Promise<boolean> => {
        let problem: unknown;
        for (;;) {
            const [next] = waiting;
            if (!next) break;
            const [filename, newer] = next;
            // Newer changes go on top of the ones that failed a moment ago.
            const patch = { ...failed.get(filename), ...newer };
            waiting.delete(filename);
            // Not written until it is, unless it is dropped meanwhile.
            failed.set(filename, patch);
            try {
                await write(filename, patch);
                failed.delete(filename);
            } catch (error) {
                problem = error;
            }
        }
        if (failed.size === 0) {
            onSaved();
            return true;
        }
        for (const [filename, patch] of failed) waiting.set(filename, patch);
        failed.clear();
        onFailed(problem);
        return false;
    };

    const flush = async (): Promise<boolean> => {
        clearTimeout(timer);
        while (writing || waiting.size > 0) {
            writing ??= writeAll().finally(() => {
                writing = null;
            });
            if (!(await writing)) return false;
        }
        return true;
    };

    return {
        flush,
        schedule: (filename, patch) => {
            waiting.set(filename, { ...waiting.get(filename), ...patch });
            clearTimeout(timer);
            timer = setTimeout(() => void flush(), delayMs);
        },
        drop: (filename) => {
            waiting.delete(filename);
            failed.delete(filename);
        },
    };
}
