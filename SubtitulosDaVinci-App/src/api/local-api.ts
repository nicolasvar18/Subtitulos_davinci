import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  BackendSegment,
  DetectedLanguage,
  EnsureModelsRequest,
  ReviewSpan,
  Subtitle,
  TranscriptionOptions,
} from "@/types";
import { backendSegmentToSubtitle } from "@/api/formatting-api";

/** A model a run needs and this computer doesn't have yet. */
export interface MissingModel {
  id: string;
  sizeBytes: number;
  /** Web page of the exact version that would be downloaded. */
  source: string;
  license: string;
  licenseUrl?: string;
  attribution?: string;
  /** Null when the licence doesn't settle it. */
  commercialUse?: boolean | null;
}

/** What a run with these options would have to download. Downloads nothing. */
export async function missingModels(options: EnsureModelsRequest): Promise<MissingModel[]> {
  return invoke<MissingModel[]>("missing_models", { options });
}

export interface ImportedModelsResult {
  imported: string[];
  /** Models in the folder that were already on this computer. */
  alreadyInstalled?: string[];
  skipped: Array<{ file: string; reason: string; missing?: string[] }>;
}

/** Take the models found in a folder, for computers without internet. */
export async function importModelsFolder(
  path: string,
  onProgress: (percent: number) => void,
): Promise<ImportedModelsResult> {
  const progress = new Channel<number>();
  progress.onmessage = onProgress;
  return invoke<ImportedModelsResult>("import_models_folder", { path, progress });
}

/** Stop an import. Models that were already copied stay. */
export async function cancelModelsImport(): Promise<void> {
  await invoke("cancel_models_import");
}

/** Remove the audio kept for playback and for transcribing a section again. */
export async function deleteSessionAudio(): Promise<void> {
  await invoke("delete_session_audio");
}

export interface RetranscribeRequest {
  /** The transcript's session audio: 16 kHz mono WAV. */
  audioPath: string;
  /** The section, in the transcript's own times. */
  start: number;
  end: number;
  /** Seconds between the start of the audio and of those times. */
  offset: number;
  options: TranscriptionOptions;
}

export interface RetranscribeResult {
  segments: Subtitle[];
  originalSegments: Subtitle[];
  detectedLanguages: DetectedLanguage[];
  reviewSpans: ReviewSpan[];
  warnings: string[];
}

/** Transcribe one section again, for instance in a corrected language. */
export async function retranscribeRange(request: RetranscribeRequest): Promise<RetranscribeResult> {
  const result = await invoke<{
    segments?: BackendSegment[];
    originalSegments?: BackendSegment[];
    detectedLanguages?: DetectedLanguage[];
    reviewSpans?: ReviewSpan[];
    warnings?: string[];
  }>("retranscribe_range", { ...request });
  return {
    segments: (result.segments ?? []).map(backendSegmentToSubtitle),
    originalSegments: (result.originalSegments ?? []).map(backendSegmentToSubtitle),
    detectedLanguages: result.detectedLanguages ?? [],
    reviewSpans: result.reviewSpans ?? [],
    warnings: result.warnings ?? [],
  };
}
