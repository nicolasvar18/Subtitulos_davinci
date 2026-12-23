/**
 * Text the user can paste into a bug report. It keeps what helps to find a
 * problem and leaves out where their files are and what they are called.
 */

const PRIVATE_PATH = '<path>';

// Where a path starts: a file address, a Windows drive or share, a home
// folder, or a slash that isn't part of a word or a web address.
const PATH_START = /(^|[^\w:/.<\\])(file:\/\/|[A-Za-z]:[\\/]|\\\\|~[\\/]|\/(?=[^\s/]))/gmu;
const QUOTES = '"\'`';

// "clip.wav: No such file" keeps the reason, which is the useful part. A
// slash in it would be more of the path.
const REASON = /^.*(\.[A-Za-z][A-Za-z0-9]{0,4})((?::\d+){0,2}(?::\s|,\s| \(os error)[^\\/]*)$/u;
const EXTENSION = /\.[A-Za-z][A-Za-z0-9]{0,4}$/;

function hidePath(path: string): string {
    const reason = REASON.exec(path);
    if (reason) return `${PRIVATE_PATH}${reason[1]}${reason[2]}`;
    return `${PRIVATE_PATH}${EXTENSION.exec(path.trimEnd())?.[0] ?? ''}`;
}

/**
 * Hide every file path. Folder and project names have spaces, so an unquoted
 * path runs to the end of its line rather than to the first space.
 */
export function redactPaths(text: string): string {
    let result = '';
    let at = 0;
    PATH_START.lastIndex = 0;
    for (let match = PATH_START.exec(text); match; match = PATH_START.exec(text)) {
        const start = match.index + match[1].length;
        const quoted = match[1] !== '' && QUOTES.includes(match[1]);
        const stop = quoted ? text.indexOf(match[1], start) : text.slice(start).search(/["<>|\r\n]/);
        const end = quoted ? (stop < 0 ? text.length : stop) : stop < 0 ? text.length : start + stop;
        result += text.slice(at, start) + hidePath(text.slice(start, end));
        at = end;
        PATH_START.lastIndex = Math.max(end, start + 1);
    }
    return result + text.slice(at);
}

export interface DiagnosticInput {
    title: string;
    message: string;
    detail?: string;
    code?: string | null;
    appVersion?: string;
    os?: string;
    resolve?: string;
    model?: string;
    logs?: string;
    time: string;
}

/** Newest log lines kept. Enough for one run without flooding a report. */
export const DIAGNOSTIC_LOG_LINES = 200;

export function buildDiagnostic(input: DiagnosticInput): string {
    const facts: Array<[string, string | null | undefined]> = [
        ['Error', input.title],
        ['Message', input.message],
        ['Code', input.code],
        ['Detail', input.detail !== input.message ? input.detail : undefined],
        ['Time', input.time],
        ['App', input.appVersion],
        ['System', input.os],
        ['Resolve', input.resolve],
        ['Model', input.model],
    ];
    const lines = facts.filter(([, value]) => value).map(([name, value]) => `${name}: ${value}`);
    const logs = (input.logs ?? '').trimEnd().split(/\r?\n/).filter(Boolean).slice(-DIAGNOSTIC_LOG_LINES);
    if (logs.length) lines.push('', 'Log:', ...logs);
    return redactPaths(lines.join('\n'));
}
