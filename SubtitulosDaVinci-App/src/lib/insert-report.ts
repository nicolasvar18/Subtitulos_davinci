import type { FrameRate } from '../types';
import { frameTimecode } from './frame-timecode.ts';

interface Mismatch {
    index: number;
    wantStart: number;
    wantDuration: number;
    gotStart?: number;
    gotDuration?: number;
}

type Translate = (key: string, values?: Record<string, unknown>) => string;

const LINES_SHOWN = 5;

/** What is wrong with one caption, in words. Without a frame rate it counts frames. */
export function describeMismatch(mismatch: Mismatch, rate: FrameRate | undefined, t: Translate): string {
    const at = (frame: number) => (rate ? frameTimecode(frame, rate) : String(frame));
    const number = mismatch.index;
    if (mismatch.gotStart === undefined) {
        return t('captions.result.missing', { number, at: at(mismatch.wantStart) });
    }
    if (mismatch.gotStart !== mismatch.wantStart) {
        return t('captions.result.moved', { number, want: at(mismatch.wantStart), got: at(mismatch.gotStart) });
    }
    return t('captions.result.resized', { number, want: mismatch.wantDuration, got: mismatch.gotDuration ?? 0 });
}

/** The first few problems, and how many more there are. */
export function describeMismatches(mismatches: Mismatch[], rate: FrameRate | undefined, t: Translate): string[] {
    const lines = mismatches.slice(0, LINES_SHOWN).map((mismatch) => describeMismatch(mismatch, rate, t));
    const rest = mismatches.length - lines.length;
    return rest > 0 ? [...lines, t('captions.result.more', { count: rest })] : lines;
}
