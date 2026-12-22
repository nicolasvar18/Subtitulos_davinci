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

const SRT_TIMESTAMP =
    /^(\d{2,}:\d{2}:\d{2},\d{3})\s*-->\s*(\d{2,}:\d{2}:\d{2},\d{3})$/;

// Normalize Windows (CRLF) and old-Mac (CR) line endings so cue boundaries
// and in-cue line breaks parse the same way on every platform.
export function normalizeSrtLineEndings(srtData: string): string {
    return srtData.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
}

// --- Helper function for robust SRT parsing ---
export function parseSrt(srtData: string) {
    const normalized = normalizeSrtLineEndings(srtData).trim();
    if (!normalized) {
        return [];
    }

    const blocks = normalized.split(/\n{2,}/);
    const segments: { id: string; start: number; end: number; text: string }[] = [];
    let idx = 0;

    for (const block of blocks) {
        const lines = block.split("\n");
        if (lines.length === 0) continue;

        let lineIndex = 0;
        // Cue index is optional; some exporters omit it or put the timestamp first.
        if (/^\d+$/.test(lines[0].trim())) {
            lineIndex = 1;
        }

        const timestampLine = lines[lineIndex]?.trim() ?? "";
        const match = timestampLine.match(SRT_TIMESTAMP);
        if (!match) continue;

        const text = lines
            .slice(lineIndex + 1)
            .map((line) => line.trimEnd())
            .join("\n")
            .trim();
        if (!text) continue;
        segments.push({
            id: idx.toString(),
            start: srtTimeToSeconds(match[1]),
            end: srtTimeToSeconds(match[2]),
            text,
        });
        idx++;
    }

    return segments;
}

function srtTimeToSeconds(time: string) {
    const [h, m, sMs] = time.split(':');
    const [s, ms] = sMs.split(',');
    return (
        parseInt(h) * 3600 +
        parseInt(m) * 60 +
        parseInt(s) +
        parseInt(ms) / 1000
    );
}
