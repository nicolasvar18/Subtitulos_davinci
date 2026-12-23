/**
 * Failure codes of the Resolve script and of the commands that work with
 * models. Each has an `errors.<code>` entry in the locales: a title (what
 * happened) and a message (what to do about it).
 */
export const ERROR_CODES = [
    'no_project',
    'no_timeline',
    'no_audio_track',
    'track_toggle_failed',
    'render_failed',
    'render_stalled',
    'render_busy',
    'render_cancelled',
    'export_interrupted',
    'tracks_left_off',
    'locked_timeline',
    'template_missing',
    'insert_mismatch',
    'insert_failed',
    'insert_cancelled',
    'timeline_changed',
    'style_not_open',
    'native_waiting',
    'bridge_timeout',
    'bridge_protocol',
    'bridge_failed',
    'script_not_running',
    'models_missing',
    'no_network',
    'download_stalled',
    'http_error',
    'disk_full',
    'bad_hash',
    'unknown_model',
    'not_a_folder',
    'io_error',
    'audio_missing',
    'bad_range',
] as const;
export type ErrorCode = (typeof ERROR_CODES)[number];

const isErrorCode = (value: unknown): value is ErrorCode => (ERROR_CODES as readonly unknown[]).includes(value);

// The code as a whole word: at the start of a message, or in brackets or JSON.
const CODE_IN_TEXT = new RegExp(`(?:^|[^A-Za-z0-9_])(${ERROR_CODES.join('|')})(?![A-Za-z0-9_])`);

/** The text of anything that can be thrown. Tauri commands reject with plain strings. */
export function errorText(error: unknown): string {
    if (typeof error === 'string') return error;
    if (error && typeof error === 'object' && typeof (error as { message?: unknown }).message === 'string') {
        return (error as { message: string }).message;
    }
    return error == null ? '' : String(error);
}

/** The known code of a failure, from its `code` field or from a plain message. */
export function errorCodeOf(error: unknown): ErrorCode | null {
    const code = error && typeof error === 'object' ? (error as { code?: unknown }).code : undefined;
    if (isErrorCode(code)) return code;
    // The script in Resolve is of another version, so it doesn't know what it was asked.
    if (code === 'unknown_function') return 'bridge_protocol';
    return (CODE_IN_TEXT.exec(errorText(error))?.[1] as ErrorCode | undefined) ?? null;
}

/** The sentence of a `code: sentence` message, or the whole message. */
export function errorSentence(error: unknown): string {
    const text = errorText(error).trim();
    const at = text.indexOf(':');
    const prefix = text.slice(0, Math.max(0, at));
    return isErrorCode(prefix) || prefix === 'cancelled' ? text.slice(at + 1).trim() : text;
}

/** The user stopped it, which is not a failure to report. */
export function isCancellation(error: unknown): boolean {
    const code = errorCodeOf(error);
    if (code === 'render_cancelled' || code === 'insert_cancelled') return true;
    return /cancell?ed/i.test(errorText(error));
}

/** The script is there, but Resolve keeps it waiting: a timeline plays or a window is open. */
export function isHeld(error: unknown): boolean {
    return errorCodeOf(error) === 'bridge_timeout';
}

/** Failures that only mean no answer: Resolve is closed or held, or its script isn't running yet. */
export function isOffline(error: unknown): boolean {
    const code = errorCodeOf(error);
    if (code) return code === 'script_not_running' || code === 'bridge_timeout';
    return /Connection refused|tcp connect error|DaVinci Resolve is not running|SubtitulosDaVinci bridge is unavailable|did not respond within/i.test(
        errorText(error),
    );
}

/** The project or timeline is missing, but Resolve answered. */
export function isNothingOpen(error: unknown): boolean {
    const code = errorCodeOf(error);
    if (code) return code === 'no_project' || code === 'no_timeline';
    return /No timeline detected/i.test(errorText(error));
}
