import type { Model, Settings } from '../types';
import { CANARY_TRANSLATE_LANGUAGES } from './languages.ts';

// Trained without the translation task: asked to translate, it transcribes.
const TRANSCRIBE_ONLY = ['large-v3-turbo'];

/**
 * The languages a model can translate this audio into by itself, on this
 * computer. Whisper translates into English. Canary translates between any two
 * of its languages, and needs to be told which one is spoken.
 */
export function translationTargets(
    model: Pick<Model, 'value' | 'engine' | 'languageSupport' | 'baseModel'> | undefined,
    source: string,
): string[] {
    if (!model) return [];
    if (model.engine === 'whisper') {
        const translates =
            model.languageSupport.kind === 'multilingual' && !TRANSCRIBE_ONLY.includes(model.baseModel ?? model.value);
        return translates && source !== 'en' ? ['en'] : [];
    }
    if (model.engine === 'canary' && CANARY_TRANSLATE_LANGUAGES.includes(source)) {
        return CANARY_TRANSLATE_LANGUAGES.filter(language => language !== source);
    }
    return [];
}

/**
 * What a run does about translation. The switch stays as the user left it when
 * they pick a model that can't translate, and then has no effect.
 */
export function willTranslate(
    settings: Pick<Settings, 'translate' | 'targetLanguage' | 'language'>,
    model: Pick<Model, 'value' | 'engine' | 'languageSupport' | 'baseModel'> | undefined,
): boolean {
    return settings.translate && translationTargets(model, settings.language).includes(settings.targetLanguage);
}
