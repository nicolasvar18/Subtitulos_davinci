export interface TextSearchOptions {
    caseSensitive?: boolean;
    wholeWord?: boolean;
}

export interface TextRange {
    start: number;
    end: number;
}

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

const WORD_CHARACTER = /[\p{L}\p{M}\p{N}_]/u;
// Written without spaces, so a neighbour in these scripts doesn't extend a word.
const UNSPACED_SCRIPT =
    /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}\p{Script=Myanmar}]/u;

const extendsWord = (character: string) => WORD_CHARACTER.test(character) && !UNSPACED_SCRIPT.test(character);

const firstCharacter = (text: string) => String.fromCodePoint(text.codePointAt(0) ?? 32);
const lastCharacter = (text: string) => Array.from(text.slice(-2)).pop() ?? ' ';

/**
 * Text in its composed form, so "é" matches however it was typed, with the
 * original position of every composed character.
 */
function compose(text: string): { value: string; positions: number[] | null } {
    if (text.normalize('NFC') === text) return { value: text, positions: null };
    let value = '';
    const positions: number[] = [];
    let at = 0;
    for (const part of text.match(/\P{M}\p{M}*|\p{M}+/gu) ?? []) {
        const composed = part.normalize('NFC');
        value += composed;
        for (let index = 0; index < composed.length; index++) positions.push(at + Math.min(index, part.length - 1));
        at += part.length;
    }
    positions.push(at);
    return { value, positions };
}

/**
 * Where `query` appears in `text`. The list filter, the highlight and Replace
 * all use this, so what is shown is what is replaced.
 */
export function findMatches(text: string, query: string, options: TextSearchOptions = {}): TextRange[] {
    const wanted = query.trim().normalize('NFC');
    if (!wanted || !text) return [];
    const { value, positions } = compose(text);
    const pattern = new RegExp(escapeRegExp(wanted), options.caseSensitive ? 'gu' : 'giu');
    const checkStart = options.wholeWord && extendsWord(firstCharacter(wanted));
    const checkEnd = options.wholeWord && extendsWord(lastCharacter(wanted));

    const ranges: TextRange[] = [];
    for (let match = pattern.exec(value); match; match = pattern.exec(value)) {
        const start = match.index;
        const end = start + match[0].length;
        const inWord =
            (checkStart && start > 0 && extendsWord(lastCharacter(value.slice(0, start)))) ||
            (checkEnd && end < value.length && extendsWord(firstCharacter(value.slice(end))));
        if (inWord) {
            // Look again one character on: "a a" can still start inside "aa a".
            pattern.lastIndex = start + firstCharacter(match[0]).length;
            continue;
        }
        ranges.push(positions ? { start: positions[start], end: positions[end] } : { start, end });
    }
    return ranges;
}

/** Replace every match with `replacement`, taken literally. */
export function replaceMatches(
    text: string,
    query: string,
    replacement: string,
    options: TextSearchOptions = {},
): { text: string; count: number } {
    const ranges = findMatches(text, query, options);
    if (!ranges.length) return { text, count: 0 };
    let result = '';
    let at = 0;
    for (const range of ranges) {
        result += text.slice(at, range.start) + replacement;
        at = range.end;
    }
    return { text: result + text.slice(at), count: ranges.length };
}
