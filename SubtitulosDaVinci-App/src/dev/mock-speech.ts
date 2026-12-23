import type { BackendSegment, DetectedLanguage, FormattingOptions, ReviewSpan, SegmentAsr } from "@/types";

/** What the fake engine hears: Spanish with a stretch of English and one of Japanese, and things to review. */

const line = (
  start: number,
  end: number,
  speaker: string,
  text: string,
  asr: Partial<SegmentAsr> = {},
): BackendSegment => ({
  start,
  end,
  text,
  speaker_id: speaker,
  words: timedWords(text, start, end),
  asr: { engine: "parakeet", language: "es", language_confidence: 0.98, confidence: 0.94, reason: "supported", ...asr },
});

function timedWords(text: string, start: number, end: number) {
  const words = text.split(" ");
  const total = words.reduce((sum, word) => sum + word.length + 1, 0);
  let at = start;
  return words.map((word, index) => {
    const from = at;
    at += ((end - start) * (word.length + 1)) / total;
    return { word: index === 0 ? word : ` ${word}`, start: from, end: at, probability: 0.95 };
  });
}

export const SPEECH: BackendSegment[] = [
  line(0.8, 3.1, "1", "Hola a todos y bienvenidos al canal."),
  line(3.5, 8.2, "1", "Hoy vamos a ver cómo poner subtítulos en un video sin salir de DaVinci Resolve."),
  line(8.9, 12.4, "1", "Todo ocurre en tu computador, sin subir nada a internet."),
  line(13, 16.3, "1", "Conmigo está Ana, que edita documentales desde hace años."),
  line(16.8, 18.9, "2", "Hola, gracias por la invitación."),
  line(19.4, 25.6, "2", "Antes tardaba casi un día entero en subtitular media hora, y ahora me toma unos minutos."),
  line(26.2, 27.4, "1", "¿Y se nota la diferencia?"),
  line(27.8, 30.6, "2", "Muchísimo, sobre todo cuando alguien habla muy rápido y no se le entiende casi nada.", {
    confidence: 0.81,
    review: ["too_fast", "low_confidence"],
  }),
  line(37.4, 42.1, "1", "In this part the speaker switches to English for a moment.", { language: "en" }),
  line(42.8, 46.2, "1", "And then goes back to Spanish.", {
    language: "en",
    language_confidence: 0.58,
    review: ["language_uncertain"],
  }),
  line(47, 52.3, "2", "次の場面では 日本語の会話が 少しあります。", {
    engine: "whisper-base",
    language: "ja",
    confidence: 0.71,
    reason: "unsupported",
    review: ["low_confidence"],
  }),
  line(53, 58.8, "1", "Fíjate en que cada subtítulo guarda el idioma y el motor que lo escribió."),
  line(59.5, 64.9, "1", "Si algo salió mal, lo corriges aquí mismo o transcribes otra vez ese tramo."),
  line(65.6, 70.4, "1", "Al final eliges si lo quieres como Text+ o como pista nativa."),
  line(71.2, 73.6, "2", "El programa revisa que todo quede en su sitio.", { reason: "parakeet_kept", review: ["wrong_language"] }),
  line(76.6, 80.8, "1", "Eso es todo por hoy, nos vemos en el próximo video."),
];

export const UNWRITTEN: ReviewSpan[] = [
  { start: 31.4, end: 36.8, reason: "no_text" },
  { start: 74.3, end: 75.9, reason: "no_text" },
];

export const HEARD: DetectedLanguage[] = [
  { language: "es", confidence: 0.97, seconds: 47.2 },
  { language: "en", confidence: 0.93, seconds: 8.1 },
  { language: "ja", confidence: 0.88, seconds: 5.3 },
];

/** What a section says when it is transcribed again in another language. */
export function sayAgain(start: number, end: number, language: string): BackendSegment[] {
  const spoken = language === "auto" ? "es" : language;
  const known = ["es", "en", "fr", "pt", "de", "it"].includes(spoken);
  const text =
    spoken === "en" ? "This is the same section, now written in English."
      : spoken === "ja" ? "同じ場面を もう一度 書き起こしました。"
        : "Este es el mismo tramo, transcrito otra vez.";
  return [
    line(start, end, "1", text, {
      engine: known ? "parakeet" : "whisper-base",
      language: spoken,
      language_confidence: undefined,
      reason: language === "auto" ? "supported" : "manual",
    }),
  ];
}

export const DURATION = 82;

const chars = (amount: number) => ({ customDensityUnit: "chars", amount });

/** The values of each caption style for Latin text, as `caption_styles` returns them. */
export const STYLES = {
  standard: { maxLinesPerSubtitle: 2, ...chars(42), readingSpeed: 17, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083 },
  youtube: { maxLinesPerSubtitle: 1, ...chars(42), readingSpeed: 20, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083 },
  social: { maxLinesPerSubtitle: 1, customDensityUnit: "words", amount: 3, readingSpeed: 20, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083 },
  broadcast: { maxLinesPerSubtitle: 2, ...chars(37), readingSpeed: 17, minCueDuration: 1, maxCueDuration: 7, minCueGap: 0.08 },
  film: { maxLinesPerSubtitle: 2, ...chars(42), readingSpeed: 20, minCueDuration: 0.833, maxCueDuration: 7, minCueGap: 0.083 },
};

type LayoutOptions = Pick<FormattingOptions, "maxLines" | "customMaxCharsPerLine" | "customMaxWordsPerLine" | "captionStyle" | "textCase">;

/** Fill lines in order. The real formatter is in Rust; this one only has to make captions of a believable size. */
export function layOut(segments: BackendSegment[], options: LayoutOptions): BackendSegment[] {
  const style = options.captionStyle ? STYLES[options.captionStyle] : undefined;
  // What is sent along with a style replaces the style's own.
  const maxLines = options.maxLines ?? style?.maxLinesPerSubtitle ?? 1;
  const ownLimit = options.customMaxWordsPerLine === undefined && options.customMaxCharsPerLine === undefined;
  const limit = style && ownLimit
    ? { [style.customDensityUnit]: style.amount }
    : { words: options.customMaxWordsPerLine, chars: options.customMaxCharsPerLine };
  const maxWords = limit.words ?? Infinity;
  const maxChars = limit.chars ?? (limit.words ? Infinity : 38);

  return segments.flatMap((segment) => {
    const captions: NonNullable<BackendSegment["words"]>[][] = [];
    for (const word of segment.words ?? []) {
      const lines = captions[captions.length - 1];
      const last = lines?.[lines.length - 1];
      const text = last?.map(({ word }) => word).join("").trim() ?? "";
      if (last && last.length < maxWords && text.length + word.word.length <= maxChars) last.push(word);
      else if (lines && lines.length < maxLines) lines.push([word]);
      else captions.push([[word]]);
    }
    return captions.map((lines): BackendSegment => {
      const words = lines.flat();
      const text = lines.map((words) => words.map(({ word }) => word).join("").trim()).join("\n");
      return {
        ...segment,
        start: words[0].start,
        end: words[words.length - 1].end,
        text: options.textCase === "uppercase" ? text.toUpperCase() : options.textCase === "lowercase" ? text.toLowerCase() : text,
        words,
      };
    });
  });
}
