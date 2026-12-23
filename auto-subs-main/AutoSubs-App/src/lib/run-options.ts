import type {
    EnsureModelsRequest,
    EnsureModelsResponse,
    FrameRate,
    Model,
    Settings,
    TranscriptionOptions,
    TranscriptionRunInfo,
} from '../types';
import { buildVocabularyPrompt } from './key-terms.ts';
import { toLanguageOptions } from './language-options.ts';
import { toLayoutOptions } from './layout-options.ts';
import { willTranslate } from './translation.ts';

/** The automatic model picks an engine per section, so only it gets a language mode. */
const isAutomatic = (model: Pick<Model, 'value'>) => model.value === 'auto';

const speakerLimit = (settings: Settings): number | null =>
    typeof settings.maxSpeakers === 'number' && Number.isFinite(settings.maxSpeakers)
        ? Math.floor(settings.maxSpeakers) || null
        : null;

/** Aligned words are the spoken ones, which a translation no longer is. */
export const usesForcedAlignment = (settings: Settings, model: Model): boolean =>
    settings.enableForcedAlignment && !willTranslate(settings, model);

/** What has to be on this computer before a run with these settings. */
export function toEnsureModelsRequest(settings: Settings, model: Model): EnsureModelsRequest {
    return {
        model: model.value,
        enableVad: settings.enableVad,
        enableDiarize: settings.enableDiarize,
        enableForcedAlignment: usesForcedAlignment(settings, model),
        maxSpeakers: speakerLimit(settings),
        diarizeBackend: settings.diarizeBackend,
        asrModelPath: model.importedPath,
    };
}

export function toTranscriptionOptions(
    settings: Settings,
    model: Model,
    audio: { path: string; offset: number; frameRate?: Pick<FrameRate, 'num' | 'den'> },
    modelPaths: EnsureModelsResponse,
    censoredWords: string[],
): TranscriptionOptions {
    const { textDensity, ...layout } = toLayoutOptions(settings);
    return {
        audioPath: audio.path,
        offset: Math.round(audio.offset * 1000) / 1000,
        model: model.value,
        ...toLanguageOptions(settings, isAutomatic(model)),
        translate: willTranslate(settings, model),
        targetLanguage: settings.targetLanguage,
        enableDtw: settings.enableDTW,
        enableVad: settings.enableVad,
        enableForcedAlignment: usesForcedAlignment(settings, model),
        enableGpu: settings.enableGpu,
        enableDiarize: settings.enableDiarize,
        maxSpeakers: speakerLimit(settings),
        diarizeBackend: settings.diarizeBackend,
        density: textDensity,
        ...layout,
        ...(audio.frameRate ? { frameRate: { num: audio.frameRate.num, den: audio.frameRate.den } } : {}),
        textCase: settings.textCase,
        removePunctuation: settings.removePunctuation,
        censoredWords,
        censorStyle: settings.censorStyle,
        customPrompt: buildVocabularyPrompt(settings.keyTerms, settings.customPrompt),
        asrModelPath: modelPaths.asrModelPath,
        vadModelPath: modelPaths.vadModelPath,
        diarizeSegmentPath: modelPaths.diarizeSegmentPath,
        diarizeEmbeddingPath: modelPaths.diarizeEmbeddingPath,
        diarizeSortformerPath: modelPaths.diarizeSortformerPath,
        alignerModelDir: modelPaths.alignerDir,
    };
}

/** What to keep with a transcript about the run that made it. */
export function toRunInfo(options: TranscriptionOptions, sessionAudio: string | undefined): TranscriptionRunInfo {
    return {
        ...(sessionAudio ? { audioPath: sessionAudio } : {}),
        offset: options.offset,
        model: options.model,
        language: options.lang,
        ...(options.languageMode ? { languageMode: options.languageMode } : {}),
        ...(options.allowedLanguages?.length ? { allowedLanguages: options.allowedLanguages } : {}),
        ...(options.frameRate ? { frameRate: options.frameRate } : {}),
    };
}
