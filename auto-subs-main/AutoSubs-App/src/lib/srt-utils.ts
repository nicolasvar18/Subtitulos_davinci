import type { Speaker, Subtitle } from "../types";
import { speakerCueColor, speakerIdBase, srtCueSpeakerLabel } from "./speaker-label.ts";

export interface GenerateSrtOptions {
    /** When true, prefix each cue that has an identified speaker. Defaults to plain text. */
    includeSpeakerLabels?: boolean;
    /** When true, wrap each cue in `<font color>` with its speaker's colour. */
    colorBySpeaker?: boolean;
    speakers?: Speaker[];
}

export type GenerateVttOptions = Pick<GenerateSrtOptions, 'includeSpeakerLabels' | 'speakers'>;

const toMs = (seconds: number) => Math.floor(seconds * 1000 + 0.5);

/** `HH:MM:SS,mmm`, with the mark each format uses before the milliseconds. */
function clock(ms: number, mark: ',' | '.'): string {
    const total = Math.max(0, ms);
    const pad = (value: number, size = 2) => String(value).padStart(size, '0');
    const hours = Math.floor(total / 3_600_000);
    const minutes = Math.floor(total / 60_000) % 60;
    const seconds = Math.floor(total / 1000) % 60;
    return `${pad(hours)}:${pad(minutes)}:${pad(seconds)}${mark}${pad(total % 1000, 3)}`;
}

/** A time as SRT writes it, rounded to the nearest millisecond. */
export function formatTimecode(seconds: number): string {
    return clock(Number.isFinite(seconds) ? toMs(seconds) : 0, ',');
}

interface FileCue {
    startMs: number;
    endMs: number;
    text: string;
}

/**
 * The cues a subtitle file holds. The Rust writer (`export.rs`) follows the
 * same rules and is tested against the same `scripts/fixtures/subtitle-export.json`:
 * times start at zero and are rounded, cues keep their own times (ones that
 * touch still touch, short ones stay short) and only an overlap is cut, empty
 * cues are left out, and no blank line is kept, since it would end a cue early.
 */
function fileCues(subtitles: Subtitle[], options: GenerateSrtOptions = {}): FileCue[] {
    if (!Array.isArray(subtitles)) {
        throw new Error('Subtitles must be an array');
    }

    const speakers = options.speakers ?? [];
    const idBase = speakerIdBase(subtitles.filter(cue => cue && typeof cue === 'object'));
    const cues = subtitles.flatMap(cue => {
        const start = Number(cue?.start);
        const end = Math.max(start, Number(cue?.end));
        let text = String(cue?.text ?? '')
            .split(/\r\n|\r|\n/)
            .map(line => line.trimEnd())
            .filter(Boolean)
            .join('\n')
            .trimStart();
        if (!Number.isFinite(start) || !Number.isFinite(end) || !text) return [];

        const label = options.includeSpeakerLabels ? srtCueSpeakerLabel(cue.speaker_id, speakers, idBase) : null;
        if (label) text = `${label}: ${text}`;
        const color = options.colorBySpeaker ? speakerCueColor(cue.speaker_id, speakers, idBase) : null;
        if (color) text = `<font color="${color}">${text}</font>`;
        return [{ start, end, text }];
    });

    // A file can't hold a time before zero, so a set that starts there moves
    // as a whole and keeps its spacing.
    const zero = cues.reduce((earliest, cue) => Math.min(earliest, cue.start), 0);
    const written = cues.map(cue => ({
        startMs: toMs(cue.start - zero),
        endMs: toMs(cue.end - zero),
        text: cue.text,
    }));
    written.forEach((cue, index) => {
        const next = written[index + 1];
        if (next && next.startMs > cue.startMs) cue.endMs = Math.min(cue.endMs, next.startMs);
    });
    return written;
}

/** An SRT file. Lines end in LF. */
export function generateSrt(subtitles: Subtitle[], options?: GenerateSrtOptions): string {
    return fileCues(subtitles, options)
        .map((cue, index) => `${index + 1}\n${clock(cue.startMs, ',')} --> ${clock(cue.endMs, ',')}\n${cue.text}\n`)
        .join('\n');
}

/** A WebVTT file. Its text is escaped, so markup in a caption shows as typed. */
export function generateVtt(subtitles: Subtitle[], options?: GenerateVttOptions): string {
    const escape = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    return [
        'WEBVTT\n',
        ...fileCues(subtitles, { includeSpeakerLabels: options?.includeSpeakerLabels, speakers: options?.speakers })
            .map(cue => `${clock(cue.startMs, '.')} --> ${clock(cue.endMs, '.')}\n${escape(cue.text)}\n`),
    ].join('\n');
}

const LINE_ENDING = /\r\n|\r|\n/;
// Programs write it in many ways: a point before the milliseconds, one digit for
// the hours or none at all, and the place on screen after it.
const CLOCK = String.raw`(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:[,.](\d{1,3}))?`;
const TIMES = new RegExp(String.raw`^\s*${CLOCK}\s*-->\s*${CLOCK}(?:\s.*)?$`);
/** What the app can't show: styles, and the place on screen as ASS writes it. */
const MARKUP = /<\/?(?:b|i|u|s|font)(?:\s[^<>]*)?>|\{\\[^{}]*\}/gi;

const toSeconds = ([hours, minutes, seconds, fraction]: Array<string | undefined>) =>
    Number(hours ?? 0) * 3600 + Number(minutes) * 60 + Number(seconds) + Number((fraction ?? '0').padEnd(3, '0')) / 1000;

/**
 * The captions of an SRT file, in the order they are shown. Goes by the lines
 * with times, so neither a missing blank line nor one inside a caption loses
 * any text. Empty when there is no caption in it.
 */
export function parseSrt(srtData: string) {
    const lines = srtData.replace(/^\uFEFF/, '').split(LINE_ENDING);
    const heads = lines.flatMap((line, at) => {
        const match = TIMES.exec(line);
        return match ? [{ at, start: toSeconds(match.slice(1, 5)), end: toSeconds(match.slice(5, 9)) }] : [];
    });
    const isNumber = (line: string | undefined) => /^\s*\d+\s*$/.test(line ?? '');
    // Files can come without the number above the times. Then a number there is text.
    const isNumbered = heads.length > 0 && isNumber(lines[heads[0].at - 1]);

    return heads
        .map(({ at, start, end }, index) => {
            const next = heads[index + 1]?.at ?? lines.length;
            const text = lines
                .slice(at + 1, isNumbered && isNumber(lines[next - 1]) && next - 1 > at ? next - 1 : next)
                .map((line) => line.replace(MARKUP, '').trim())
                .filter(Boolean)
                .join('\n');
            return { start, end: Math.max(start, end), text };
        })
        .filter(({ text }) => text)
        .sort((a, b) => a.start - b.start)
        .map((cue, index) => ({ id: String(index), ...cue }));
}

/** What programs of before Unicode wrote in, by the language of the interface. */
const LEGACY_ENCODINGS: Record<string, string> = { ja: 'shift_jis', ko: 'euc-kr', ru: 'windows-1251', zh: 'gb18030' };

/** The text of a file whose encoding nobody wrote down. */
export function decodeText(bytes: Uint8Array, language = 'en'): string {
    if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder('utf-16le').decode(bytes);
    if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder('utf-16be').decode(bytes);
    try {
        // Text in another encoding is hardly ever valid UTF-8.
        return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    } catch {
        return new TextDecoder(LEGACY_ENCODINGS[language.split(/[-_]/)[0]] ?? 'windows-1252').decode(bytes);
    }
}
