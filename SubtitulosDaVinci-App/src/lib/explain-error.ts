import { errorCodeOf, errorSentence, type ErrorCode } from './error-codes.ts';

export interface ExplainedError {
    /** What happened. */
    title: string;
    /** What to do about it, or the error's own sentence when it has no known code. */
    message: string;
    /** The original text, for the details section and the diagnostic. */
    detail?: string;
    code: ErrorCode | null;
}

/**
 * Turn anything that was thrown into what the user should read. A known code
 * gets its translated explanation. Everything else keeps its own words under a
 * title that says what the app was doing.
 */
export function explainError(
    error: unknown,
    t: (key: string) => string,
    fallbackTitle: string,
): ExplainedError {
    const code = errorCodeOf(error);
    const sentence = errorSentence(error);
    const raw = error && typeof error === 'object' ? (error as { detail?: unknown }).detail : undefined;
    const extra = typeof raw === 'string' && raw.trim() && raw.trim() !== sentence ? raw.trim() : '';
    if (code) {
        const detail = [sentence === code ? '' : sentence, extra].filter(Boolean).join('\n');
        return {
            title: t(`errors.${code}.title`),
            message: t(`errors.${code}.message`),
            ...(detail ? { detail } : {}),
            code,
        };
    }
    return {
        title: fallbackTitle,
        message: sentence || fallbackTitle,
        ...(extra ? { detail: extra } : {}),
        code: null,
    };
}

/** The same in one line, for places without room for a dialog. */
export function errorLine(error: unknown, t: (key: string) => string, fallbackTitle: string): string {
    const { title, message } = explainError(error, t, fallbackTitle);
    return message === title || !title ? message : `${title}. ${message}`;
}
