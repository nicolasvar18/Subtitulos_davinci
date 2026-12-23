import { SupportedUiLanguage } from '@/i18n';
import { Integration } from '@/contexts/IntegrationContext';

// Error message interface
export interface ErrorMsg {
    title: string;
    desc: string;
}

// Resolve Interfaces
export interface AudioInfo {
    path: string;
    markIn: number;
    markOut: number;
    offset: number;
}

export interface Template {
    value: string;
    label: string;
}
export interface Track {
    value: string;
    label: string;
}

/** A rational frame rate, like 24000/1001. */
export interface FrameRate {
    num: number;
    den: number;
    dropFrame: boolean;
}

export interface TimelineInfo {
    name: string;
    timelineId: string;
    inputTracks: Track[];
    outputTracks: Track[];
    projectName: string;
    /** Resolve's unique project id. Empty on hosts that do not report one. */
    projectId?: string;
    /** Exact rate, like 24000/1001. Only the Resolve script reports the fields below. */
    frameRate?: FrameRate;
    startFrame?: number;
    endFrame?: number;
    startTimecode?: string;
    markIn?: number;
    markOut?: number;
    subtitleTracks?: number;
    resolveVersion?: string;
    isStudio?: boolean;
}

// Subtitle Interfaces
export interface Word {
    word: string;
    start: number;
    end: number;
    line_number: number;
    probability?: number;
}
export type AdobeIntegration = 'premiere' | 'aftereffects';
export interface Subtitle {
    id: number;
    start: number;
    end: number;
    text: string;
    words: Array<Word>;
    speaker_id?: string;
    /** How the text was recognised. Only the automatic model reports it. */
    asr?: SegmentAsr;
}

/**
 * Which engine wrote a caption, in which language, how sure it was, and what to
 * check. `reason` and `review` are stable codes listed in
 * docs/local-subtitles-design.md; the interface translates them.
 */
export interface SegmentAsr {
    engine: string;
    language: string;
    language_confidence?: number;
    confidence?: number;
    reason: string;
    review?: string[];
}

/** A language heard in the audio, how sure the detection is, and for how long. */
export interface DetectedLanguage {
    language: string;
    confidence: number;
    seconds: number;
}

/** Speech that no engine could write. The app shows it, never fills it in. */
export interface ReviewSpan {
    start: number;
    end: number;
    reason: string;
}

/** What a transcription used, stored with its transcript. */
export interface TranscriptionRunInfo {
    /** 16 kHz mono WAV of what was transcribed. It is deleted when the session ends. */
    audioPath?: string;
    /** Seconds between the start of that audio and the transcript's times. */
    offset: number;
    model: string;
    language: string;
    languageMode?: "single" | "multi";
    allowedLanguages?: string[];
    /** Rate of the timeline the captions are for, so their gaps stay whole frames. */
    frameRate?: Pick<FrameRate, "num" | "den">;
}

/**
 * Which pipeline stage last touched a segment. Mirrors the Rust `SegmentStage`.
 * The same segment index can be emitted twice per run, so this distinguishes
 * new text from refined word timings.
 */
export type SegmentStage = 'transcribe' | 'translate' | 'align';

/**
 * A segment in the live preview, before formatting has run. Unlike `Subtitle`
 * these are not display-ready: they carry no id, may be far longer than the
 * user's configured line length, and may still be untranslated.
 */
export type DraftSubtitle = Omit<Subtitle, 'id'> & {
    id?: number;
    stage?: SegmentStage;
};

export interface Sample {
    start: number;
    end: number;
}
export interface Speaker {
    name: string;
    style: "Fill" | "Outline" | "None";
    color: string; // hex
    sample: Sample;
    track?: string;
}

// Model Interface
export interface Model {
    value: string
    label: string
    description: string
    size: string
    /** Peak memory at load. A hard constraint: below this, the model won't run. */
    ramMb: number
    image: string
    details: string
    badge: string
    engine: string
    /** What an imported model was made from. */
    baseModel?: string
    languageSupport:
    | { kind: "multilingual" }
    | { kind: "single_language"; language: string }
    | { kind: "restricted"; languages: string[]; autoDetect?: boolean }
    accuracy: number | null // 1-5, or null when not rated
    speed: number | null // 1-5, or null when not rated
    /**
     * Languages this model is a proven strong choice for, which promote it
     * within its accuracy tier. Resolved from the manifest — absent there means
     * "every language it supports"; empty here means "fallback only".
     */
    bestFor: string[]
    isDownloaded: boolean
    /** i18n key for an extra line shown under the model in Manage Models. */
    note?: string
    /** Downloaded but not used with the current settings; safe to delete. */
    unused?: boolean
    repositoryUrl?: string
    /** i18n keys for the license summary and attribution lines in Manage Models. */
    licenseText?: {
        summary: string
        attribution: string
    }
    license?: {
        spdx: string
        url: string
        attribution: string
        commercialUse: boolean
    }
    /**
     * Set only for a Whisper file the user imported: where it is saved. Its
     * `label` is then the user's name for it rather than an i18n key.
     */
    importedPath?: string
}

/** A Whisper model file the user imported, used where it is saved. */
export interface ImportedModel {
    /** `custom:<uuid>`, so it can't collide with a catalogue id. */
    id: string
    name: string
    path: string
    /** From the file header: false means English only. */
    multilingual: boolean
    /** The Whisper model it was made from, also from the header, when it is one we know. */
    baseModel?: string
}

// Settings Interface
export type CensorStyle = "middle" | "whole";
export type AutoLanguageMode = "single" | "multi" | "list";
export type InsertMode = "textplus" | "native";

/** The layout and timing behind the Custom preset. */
export type CustomFormat = Pick<
    Settings,
    | "formatStyle"
    | "textDensity"
    | "maxLinesPerSubtitle"
    | "customMaxCharsPerLine"
    | "customMaxWordsPerLine"
    | "customDensityUnit"
    | "customTiming"
    | "readingSpeed"
    | "minCueDuration"
    | "maxCueDuration"
    | "minCueGap"
>;

export interface Settings {
    // Mode
    audioInputMode: "file" | "timeline",
    preferredEditorIntegration: Integration;


    // UI settings
    uiLanguage: SupportedUiLanguage;
    onboardingCompleted: boolean;
    showEnglishOnlyModels: boolean;
    subtitlePanelWidth: number;

    // Processing settings
    // Index into the built-in models followed by importedModels. Loading
    // rebases it from importedModelsBase, the built-in count when it was saved.
    model: number;
    importedModels: ImportedModel[];
    importedModelsBase: number;
    language: string,
    // What the automatic model does while language is "auto": one language for
    // the whole audio, one per section, or only the allowed ones.
    languageMode: AutoLanguageMode,
    allowedLanguages: string[],
    translate: boolean,
    targetLanguage: string,
    enableDiarize: boolean,
    maxSpeakers: number | null,
    diarizeBackend: DiarizeBackend,
    enableDTW: boolean,
    enableForcedAlignment: boolean,
    enableGpu: boolean,
    enableVad: boolean,

    // Text settings
    textDensity: "auto" | "less" | "standard" | "more" | "single" | "custom",
    maxLinesPerSubtitle: number,
    splitOnPunctuation: boolean,
    textCase: "none" | "uppercase" | "lowercase" | "titlecase";
    removePunctuation: boolean,
    enableCensor: boolean,
    censoredWords: Array<string>,
    censorStyle: CensorStyle,
    activeCensorLists: Array<string>,  // IDs of CensorWordLists toggled on
    exportRange?: "entire" | "inout",
    customPrompt: string,
    keyTerms: string[],
    customMaxCharsPerLine: number,
    customMaxWordsPerLine: number,
    customDensityUnit: "chars" | "words",
    // Display timing: reading speed in characters per second (0 = off), and
    // on-screen duration and the gap between subtitles in seconds.
    readingSpeed: number,
    minCueDuration: number,
    maxCueDuration: number,
    minCueGap: number,
    // The caption style the layout and timing come from, which the formatter
    // resolves for the text's script. Line length follows it while textDensity
    // is "auto", and timing while customTiming is off; the line count is the
    // user's. "custom" (no style) is only in formats stored before styles.
    formatStyle: FormatStyleId | "custom",
    customTiming: boolean,
    // The user's own preset: saved when they adjust one, and applied again by
    // picking Custom.
    customFormat: CustomFormat | null,
    // Caption preview text the user typed, per transcription language.
    sampleTexts: Record<string, string>,

    // Adobe integrations
    selectedInputTracksByApp: Record<Integration, string[]>;

    // How captions go into Resolve: a Text+ title each, or one subtitle track.
    insertMode: InsertMode;

    // Caption style: which of the two kinds of caption to send, and which one.
    captionStyle: CaptionStyle;
}

/**
 * The single answer to "what will pressing Send put on the timeline".
 *
 * `autosubs` is the bundled Fusion macro, styled by a preset the app stores.
 * `resolve` is any Text+ or Fusion title already in the project's media pool,
 * styled in Resolve. These were once three separate settings that had to be
 * written in lockstep; the union makes an inconsistent pair unrepresentable.
 */
export type CaptionStyle =
    | { source: "autosubs"; presetId: string }
    | { source: "resolve"; templateName: string };

// Caption preset for the custom AutoSubs animated caption macro.
// `macroSettings` is an opaque table round-tripped through the Fusion macro's
// built-in GetInputValues / SetInputValues helpers.
export interface CaptionPreset {
    id: string;            // "builtin:<slug>" for shipped presets, uuid for user presets
    name: string;
    description?: string;
    builtIn: boolean;
    version: number;       // schema version (starts at 1)
    createdAt: string;
    updatedAt: string;
    macroSettings: Record<string, unknown>;
    /**
     * Filename of this preset's preview thumbnail, relative to the app data
     * `caption-previews/` directory. Absent until a preview has been captured,
     * in which case the picker shows a placeholder.
     */
    previewImage?: string;
    previewUpdatedAt?: string;
}

// A named list of censored words that can be toggled on/off as a group.
// Built-in lists are shipped with the app; user lists are persisted to settings.
export interface CensorWordList {
    id: string;            // "builtin:<slug>" for shipped lists, uuid for user-created
    name: string;
    description?: string;
    builtIn: boolean;
    words: string[];
}

export interface TranscriptionOptions {
    audioPath: string,
    offset: number,
    model: string,
    lang: string,
    // Only the automatic model reads these two.
    languageMode?: "single" | "multi",
    allowedLanguages?: string[],
    translate: boolean,
    targetLanguage: string,
    enableDtw: boolean,
    enableForcedAlignment: boolean,
    enableGpu: boolean,
    enableVad: boolean,
    enableDiarize: boolean,
    maxSpeakers: number | null,
    diarizeBackend: DiarizeBackend,
    density?: "less" | "standard" | "more" | "single" | "custom",
    maxLines: number,
    customMaxCharsPerLine?: number | undefined,
    customMaxWordsPerLine?: number | undefined,
    // Display timing; see CueTimingOptions.
    maxCharsPerSecond?: number,
    minCueDuration?: number,
    maxCueDuration?: number,
    minCueGap?: number,
    captionStyle?: FormatStyleId,
    /** Rate of the timeline the captions are for. Missing for a file. */
    frameRate?: Pick<FrameRate, "num" | "den">,
    // Content formatting applied in the Rust backend.
    textCase: "none" | "uppercase" | "lowercase" | "titlecase",
    removePunctuation: boolean,
    censoredWords: string[],
    censorStyle: CensorStyle,
    customPrompt?: string,
    // Pre-resolved model paths from ensure_models.
    asrModelPath?: string,
    vadModelPath?: string,
    diarizeSegmentPath?: string,
    diarizeEmbeddingPath?: string,
    diarizeSortformerPath?: string,
    alignerModelDir?: string,
}

// Field names match the Rust structs' `#[serde(rename_all = "camelCase")]`.
export interface EnsureModelsRequest {
    model: string,
    enableVad: boolean,
    enableDiarize: boolean,
    enableForcedAlignment: boolean,
    // Together these decide which diarization model is prepared (more than 8
    // speakers always needs the lighter one).
    maxSpeakers: number | null,
    diarizeBackend: DiarizeBackend,
    // An imported model's file, used in place of a download.
    asrModelPath?: string,
    // Only after the user agreed to it. Without it, a missing model is an error.
    allowDownload?: boolean,
}

/** "sortformer" is the default speaker model; "pyannote" the lighter one. */
export type DiarizeBackend = "sortformer" | "pyannote";

export interface EnsureModelsResponse {
    asrModelPath: string,
    vadModelPath?: string,
    diarizeSegmentPath?: string,
    diarizeEmbeddingPath?: string,
    diarizeSortformerPath?: string,
    alignerDir?: string,
}

// A caption style the formatter knows; see `src/lib/format-presets.ts`.
export type FormatStyleId = "standard" | "youtube" | "social" | "broadcast" | "film";

// Display timing the formatter schedules subtitles with. Seconds, except reading speed in characters per second (0 = off).
export interface CueTimingOptions {
    maxCharsPerSecond?: number,
    minCueDuration?: number,
    maxCueDuration?: number,
    minCueGap?: number,
    /** A style replaces the line count, line limit and timing with its values for the text's script. */
    captionStyle?: FormatStyleId,
}

// Formatting options for reformatting subtitles without re-transcribing
export interface FormattingOptions extends CueTimingOptions {
    maxLines?: number,
    textDensity?: "less" | "standard" | "more" | "single" | "custom",
    customMaxCharsPerLine?: number,
    customMaxWordsPerLine?: number,
    language?: string,
    mediaEnd?: number,
    // Content formatting (applied by Rust backend after structural line wrapping).
    textCase?: "none" | "uppercase" | "lowercase" | "titlecase",
    removePunctuation?: boolean,
    censoredWords?: string[],
    censorStyle?: CensorStyle,
}

// Segment format expected by the backend reformat command
export interface BackendSegment {
    start: number,
    end: number,
    text: string,
    speaker_id?: string,
    words?: Array<{
        word: string,
        start: number,
        end: number,
        probability?: number,
    }>,
    asr?: SegmentAsr,
}
