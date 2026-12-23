import type { FrameRate } from '../types';

/**
 * The timecode of a timeline frame, as Resolve shows it. Drop frame skips
 * labels, never frames: two a minute at 29.97 and four at 59.94, except in
 * every tenth minute.
 */
export function frameTimecode(frame: number, rate: FrameRate): string {
    const nominal = Math.max(1, Math.round(rate.num / rate.den));
    let label = Math.max(0, Math.round(frame));
    if (rate.dropFrame) {
        const drop = Math.round(nominal / 15);
        const perMinute = nominal * 60 - drop;
        const perTenMinutes = nominal * 600 - drop * 9;
        const tens = Math.floor(label / perTenMinutes);
        const rest = label % perTenMinutes;
        label += drop * 9 * tens;
        if (rest >= nominal * 60) label += drop * (1 + Math.floor((rest - nominal * 60) / perMinute));
    }
    const seconds = Math.floor(label / nominal);
    const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60, label % nominal];
    const text = parts.map((part) => String(part).padStart(2, '0'));
    return `${text.slice(0, 3).join(':')}${rate.dropFrame ? ';' : ':'}${text[3]}`;
}
