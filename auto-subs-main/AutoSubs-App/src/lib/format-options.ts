import { getActiveCensorWords } from "@/censor/merge";
import type { FormattingOptions } from "@/types";
import type { FormatSettings } from "./format-settings";
import { toLayoutOptions } from "./layout-options";

/** An exact frame rate: 24000/1001 rather than 23.976. */
export interface TimelineRate {
  num: number;
  den: number;
}

/**
 * What the formatter needs for these settings. With the rate of the timeline
 * the subtitles are for, a style's gap between them is a whole number of
 * frames instead of a time.
 */
export function toFormattingOptions(
  format: FormatSettings,
  context: { language?: string; mediaEnd?: number; frameRate?: TimelineRate },
): FormattingOptions & { frameRate?: TimelineRate } {
  return {
    language: context.language,
    mediaEnd: context.mediaEnd,
    frameRate: context.frameRate && { num: context.frameRate.num, den: context.frameRate.den },
    ...toLayoutOptions(format),
    textCase: format.textCase,
    removePunctuation: format.removePunctuation,
    censoredWords: format.enableCensor ? getActiveCensorWords(format) : [],
    censorStyle: format.censorStyle,
  };
}
