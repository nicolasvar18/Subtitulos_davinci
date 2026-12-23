import React, { createContext, useContext, useState, useCallback, useEffect, useRef } from 'react';
import type { DetectedLanguage, ReviewSpan, Subtitle, Speaker, Settings, TranscriptionRunInfo } from '@/types';
import { useResolve } from '@/contexts/ResolveContext';
import { useAdobe } from '@/contexts/AdobeContext';
import { useIntegration, type Integration } from '@/contexts/IntegrationContext';
import { open, save } from '@tauri-apps/plugin-dialog';
import { invoke } from '@tauri-apps/api/core';
import { readTextFile, writeTextFile } from '@tauri-apps/plugin-fs';
import { downloadDir, basename } from '@tauri-apps/api/path';
import { toast } from "@ui-sdk/react/toast";
import i18n from '@/i18n';
import {
  generateSubtitleDocumentFilename,
  resolveSubtitleDocumentFilename,
  readSubtitleDocument,
  saveSubtitleDocument,
  updateSubtitleDocument,
  type SubtitleDocumentPatch,
  type TranscriptSourceType,
} from '@/lib/file-utils';
import { reformatSubtitles as rustReformatSubtitles } from '@/api/formatting-api';
import { parseSrt } from '@/lib/srt-utils';
import {
  buildSubtitleExportContent,
  subtitleExportDialogOptions,
  type SubtitleExportFormat,
} from '@/lib/export-file';
import {
  canExportSubtitles,
  subtitleDocumentSourceName,
  subtitleExportBaseName,
  subtitleExportWritePath,
  writeJsonTranscriptExport,
} from '@/lib/subtitle-export';
import { loadFontForLanguage } from '@/lib/font-loader';
import { preserveSubtitleEdits } from '@/lib/subtitle-edits';
import { carryReviewed } from '@/lib/asr-review';
import { emptyHistory, recordEdit, redoEdit, undoEdit } from '@/lib/edit-history';
import { createDocumentSaver, type DocumentSaver } from '@/lib/document-saver';
import { languagesOf, replaceSection, type SectionRange } from '@/lib/section-update';
import type { RetranscribeResult } from '@/api/local-api';
import {
  pickFormatSettings,
  readStoredFormatSettings,
  type FormatSettings,
} from '@/lib/format-settings';
import { toFormattingOptions } from '@/lib/format-options';

function getTranscriptSourceType(
  audioInputMode: "file" | "timeline",
  integration: Integration | undefined
): TranscriptSourceType {
  if (integration === "standalone") return "standalone";
  if (audioInputMode === "file") return "standalone";
  switch (integration) {
    case "premiere":
      return "premiere";
    case "aftereffects":
      return "aftereffects";
    case "davinci":
      return "resolve";
    default:
      return "unknown";
  }
}

export interface SubtitleDocumentContextType {
  subtitles: Subtitle[];
  speakers: Speaker[];
  currentSubtitleDocumentFilename: string | null;
  /**
   * Human-meaningful name of what was transcribed — the source audio filename
   * in standalone mode, the timeline name otherwise. Null when unknown, in
   * which case callers should fall back to the document filename.
   */
  currentSubtitleDocumentSourceName: string | null;
  /** The timeline the open transcript was made from. Null for a file or an import. */
  sourceTimeline: { id: string; name: string } | null;
  /** Language stored with the open transcript, as passed to reformatting. */
  subtitleLanguage: string | undefined;
  /** Languages heard, most speech first. Empty when the model doesn't report them. */
  detectedLanguages: DetectedLanguage[];
  /** Speech without text. */
  reviewSpans: ReviewSpan[];
  /** Codes of what the run had to do differently. */
  warnings: string[];
  /** What the open transcript was made with, or null when it isn't known. */
  runInfo: TranscriptionRunInfo | null;
  /** Audio to play a caption from, or null once it is gone. */
  playbackAudio: PlaybackAudio | null;
  updateSpeakers: (newSpeakers: Speaker[]) => Promise<void>;
  /** Change the captions in one step that Undo takes back. */
  updateSubtitles: (newSubtitles: Subtitle[], edit?: DocumentEdit) => void;
  /** The same for any part of the transcript that a person can edit. */
  editDocument: (change: Partial<EditableDocument>, edit?: DocumentEdit) => void;
  /** The captions as of the last edit, before the screen shows it. */
  latestSubtitles: () => Subtitle[];
  /** Put a section that was transcribed again in its place. Returns its first caption. */
  applyRetranscription: (range: SectionRange, result: RetranscribeResult) => Promise<number>;
  canUndo: boolean;
  canRedo: boolean;
  /** Take back the last edit. Returns the caption it was about, or null when there was nothing to undo. */
  undo: (focus?: number | null) => { focus: number | null } | null;
  redo: (focus?: number | null) => { focus: number | null } | null;
  /** The last edits could not be written to disk. They are still on screen. */
  saveFailed: boolean;
  /** Write waiting edits now. False when they could not be written. */
  flushPendingSubtitleSave: () => Promise<boolean>;
  processTranscriptionResults: (transcript: any, settings: Settings, fileInput: string | null, timelineId: string, run?: TranscriptionRunInfo) => Promise<string>;
  saveTranscriptionResult: (transcript: any, settings: Settings, fileInput: string | null, timelineId: string, run?: TranscriptionRunInfo) => Promise<SavedTranscription>;
  /**
   * The Format settings the open transcript was made with, or null when it
   * predates them being stored (or was imported from an SRT).
   */
  documentFormatSettings: FormatSettings | null;
  /** Bumped after each reformat, so the list can keep its place. */
  reformatGeneration: number;
  /** Bumped by every manual edit to the open transcript's subtitles or speakers. */
  editGeneration: number;
  /** Re-lay out the open transcript with these settings, keeping manual corrections. */
  /** Pass a filename to reformat a transcript that isn't open (a batch). */
  reformatSubtitles: (format: FormatSettings, filename?: string | null) => Promise<void>;
  /** A transcript's text and format as stored (the open one by default), to restore with Undo. */
  captureDocumentSnapshot: (filename?: string | null) => Promise<SubtitleDocumentSnapshot | null>;
  restoreDocumentSnapshot: (snapshot: SubtitleDocumentSnapshot) => Promise<void>;
  exportSubtitlesAs: (format: SubtitleExportFormat, subtitles?: Subtitle[], speakers?: Speaker[]) => Promise<void>;
  importSubtitles: (settings: Settings, fileInput: string | null, timelineId: string) => Promise<void>;
  loadSubtitles: (audioInputMode: "file" | "timeline", fileInput: string | null, timelineId: string) => Promise<void>;
  openStoredSubtitleDocument: (filename: string, transcript: any) => void;
  closeDeletedSubtitleDocument: (filename: string) => void;
}

/** What a person can change in a transcript, and what Undo puts back. */
export interface EditableDocument {
  subtitles: Subtitle[];
  speakers: Speaker[];
  reviewSpans: ReviewSpan[];
  detectedLanguages: DetectedLanguage[];
  /**
   * The recognised text a reformat starts from, when it differs from what the
   * engine wrote. Only steps that change it carry it.
   */
  source?: Subtitle[] | null;
}

export interface DocumentEdit {
  /** Edits that follow each other with the same key undo together, like typing in one caption. */
  key?: string;
  /** The caption the edit is about, selected again when it is undone. */
  focus?: number | null;
}

export interface PlaybackAudio {
  path: string;
  /** Seconds between the start of the audio and the transcript's times. */
  offset: number;
}

export interface SavedTranscription {
  filename: string;
  sourceName: string | null;
  segments: Subtitle[];
  speakers: Speaker[];
  formatSettings: FormatSettings;
}

export interface SubtitleDocumentSnapshot {
  filename: string;
  segments: Subtitle[];
  editedSegments: Subtitle[] | null;
  formatSettings: FormatSettings | null;
}

/** Exported for the dev gallery, which feeds the subtitle list sample data. */
export const SubtitleDocumentContext = createContext<SubtitleDocumentContextType | null>(null);

const NOTHING: EditableDocument = { subtitles: [], speakers: [], reviewSpans: [], detectedLanguages: [] };
const SAVE_DELAY_MS = 500;
const SAVE_TOAST = "subtitle-save";

export function SubtitleDocumentProvider({ children }: { children: React.ReactNode }) {
  const [content, setContent] = useState<EditableDocument>(NOTHING);
  const { subtitles, speakers, reviewSpans, detectedLanguages } = content;
  const [warnings, setWarnings] = useState<string[]>([]);
  const [runInfo, setRunInfo] = useState<TranscriptionRunInfo | null>(null);
  const [playbackAudio, setPlaybackAudio] = useState<PlaybackAudio | null>(null);
  const [currentSubtitleDocumentFilename, setCurrentSubtitleDocumentFilename] = useState<string | null>(null);
  const [currentSubtitleDocumentSourceName, setCurrentSubtitleDocumentSourceName] = useState<string | null>(null);
  const [sourceTimeline, setSourceTimeline] = useState<{ id: string; name: string } | null>(null);
  const [subtitleLanguage, setSubtitleLanguage] = useState<string | undefined>(undefined);
  const [documentFormatSettings, setDocumentFormatSettings] = useState<FormatSettings | null>(null);
  const [reformatGeneration, setReformatGeneration] = useState(0);
  const [editGeneration, setEditGeneration] = useState(0);
  const [saveFailed, setSaveFailed] = useState(false);

  const documentFilenameRef = useRef(currentSubtitleDocumentFilename);

  // The transcript as of the last edit. Edits can follow each other faster
  // than React renders, and an export reads it after its save dialog closes.
  const contentRef = useRef(content);
  const historyRef = useRef(emptyHistory<EditableDocument>());
  const [historySize, setHistorySize] = useState({ past: 0, future: 0 });
  // What is stored as the edited source, for the undo steps that change it.
  const editedSourceRef = useRef<Subtitle[] | null>(null);

  // Counts the changes made by hand, so that work done meanwhile can tell it is out of date.
  const editsRef = useRef(0);
  const { timelineInfo: resolveTimeline } = useResolve();
  const { timelineInfo: adobeTimeline } = useAdobe();
  const { selectedIntegration } = useIntegration();
  const isAdobeActive = selectedIntegration === "premiere" || selectedIntegration === "aftereffects";
  const timelineInfo = isAdobeActive ? adobeTimeline : resolveTimeline;

  const show = useCallback((next: EditableDocument) => {
    contentRef.current = next;
    setContent(next);
  }, []);

  const setHistory = useCallback((next: typeof historyRef.current) => {
    historyRef.current = next;
    setHistorySize({ past: next.past.length, future: next.future.length });
  }, []);

  /** Show this transcript, or nothing. Everything about the one before it goes. */
  const openDocument = useCallback((
    filename: string | null,
    transcript: any,
    // The source audio's name, else the timeline it came from. Never the
    // stored `displayName`, which falls back to the generated file name.
    sourceName: string | null = subtitleDocumentSourceName(transcript),
  ) => {
    const run: TranscriptionRunInfo | null = transcript?.run ?? null;
    documentFilenameRef.current = filename;
    setCurrentSubtitleDocumentFilename(filename);
    setCurrentSubtitleDocumentSourceName(filename ? sourceName : null);
    const timelineId = transcript?.timelineId ?? transcript?.metadata?.timelineId;
    const timelineName = transcript?.timelineName ?? transcript?.metadata?.timelineName;
    setSourceTimeline(timelineId ? { id: timelineId, name: timelineName ?? "" } : null);
    setSubtitleLanguage(transcript?.language);
    show({
      subtitles: transcript?.segments ?? [],
      speakers: transcript?.speakers ?? [],
      reviewSpans: transcript?.reviewSpans ?? [],
      detectedLanguages: transcript?.detectedLanguages ?? [],
    });
    setWarnings(transcript?.warnings ?? []);
    setRunInfo(run);
    setDocumentFormatSettings(readStoredFormatSettings(transcript?.formatSettings));
    editedSourceRef.current = transcript?.editedSegments ?? null;
    setHistory(emptyHistory());
    if (transcript) void loadFontForLanguage(transcript.language);

    // The session's audio goes when the app closes; a file is still where it was.
    const sources: PlaybackAudio[] = [];
    if (run?.audioPath) sources.push({ path: run.audioPath, offset: run.offset });
    const sourceFile = transcript?.metadata?.sourceFilePath ?? transcript?.sourceFilePath;
    if (sourceFile) sources.push({ path: sourceFile, offset: 0 });
    setPlaybackAudio(null);
    void (async () => {
      for (const source of sources) {
        const there = await invoke<boolean>("find_saved_audio", { path: source.path }).catch(() => false);
        if (documentFilenameRef.current !== filename) return;
        if (there) {
          setPlaybackAudio(source);
          return;
        }
      }
    })();
  }, [setHistory, show]);

  // Load subtitles when timelineId or fileInput changes
  const loadSubtitles = useCallback(async (audioInputMode: "file" | "timeline", fileInput: string | null, timelineId: string) => {
    const filename = await resolveSubtitleDocumentFilename(audioInputMode === "file", fileInput, timelineId);
    const transcript = filename ? await readSubtitleDocument(filename) : null;
    openDocument(transcript ? filename : null, transcript);
  }, [openDocument]);

  const saverRef = useRef<DocumentSaver<SubtitleDocumentPatch> | null>(null);
  saverRef.current ??= createDocumentSaver({
    write: updateSubtitleDocument,
    delayMs: SAVE_DELAY_MS,
    onSaved: () => {
      setSaveFailed(false);
      toast.dismiss(SAVE_TOAST);
    },
    onFailed: (error) => {
      console.error('Failed to save the transcript:', error);
      setSaveFailed(true);
      toast.error(i18n.t("subtitles.saveFailed.title"), {
        id: SAVE_TOAST,
        description: i18n.t("subtitles.saveFailed.message"),
        duration: Infinity,
        action: { label: i18n.t("common.tryAgain"), onAction: () => void saverRef.current?.flush() },
      });
    },
  });
  const saver = saverRef.current;
  // Call before anything that reads the file (add to timeline, reformat, export).
  const flushPendingSubtitleSave = saver.flush;

  const scheduleSave = useCallback((patch: SubtitleDocumentPatch) => {
    const filename = documentFilenameRef.current;
    if (filename) saver.schedule(filename, patch);
  }, [saver]);

  // Leaving the window is the last sure moment to save before it closes.
  useEffect(() => {
    const save = () => void flushPendingSubtitleSave();
    window.addEventListener("blur", save);
    window.addEventListener("pagehide", save);
    return () => {
      window.removeEventListener("blur", save);
      window.removeEventListener("pagehide", save);
    };
  }, [flushPendingSubtitleSave]);

  /** Show and save a change, without an undo step of its own. */
  const applyChange = useCallback((change: Partial<EditableDocument>) => {
    const { source, ...rest } = change;
    show({ ...contentRef.current, ...rest });
    if (source !== undefined) editedSourceRef.current = source;
    editsRef.current++;
    setEditGeneration((n) => n + 1);
    scheduleSave({ ...rest, ...(source !== undefined ? { editedSegments: source } : {}) });
  }, [scheduleSave, show]);

  const editDocument = useCallback((change: Partial<EditableDocument>, { key, focus = null }: DocumentEdit = {}) => {
    const before: EditableDocument = {
      ...contentRef.current,
      ...(change.source !== undefined ? { source: editedSourceRef.current } : {}),
    };
    setHistory(recordEdit(historyRef.current, before, { key, focus, now: Date.now() }));
    applyChange(change);
  }, [applyChange, setHistory]);

  const updateSubtitles = useCallback(
    (next: Subtitle[], edit?: DocumentEdit) => editDocument({ subtitles: next }, edit),
    [editDocument],
  );

  const latestSubtitles = useCallback(() => contentRef.current.subtitles, []);

  const step = useCallback((direction: "undo" | "redo", focus: number | null) => {
    const history = historyRef.current;
    const target = direction === "undo" ? history.past[history.past.length - 1] : history.future[0];
    if (!target) return null;
    const current: EditableDocument = {
      ...contentRef.current,
      ...(target.state.source !== undefined ? { source: editedSourceRef.current } : {}),
    };
    const result = (direction === "undo" ? undoEdit : redoEdit)(history, { state: current, focus });
    if (!result) return null;
    setHistory(result.history);
    applyChange(result.step.state);
    return { focus: result.step.focus };
  }, [applyChange, setHistory]);
  const undo = useCallback((focus: number | null = null) => step("undo", focus), [step]);
  const redo = useCallback((focus: number | null = null) => step("redo", focus), [step]);

  const updateSpeakers = useCallback(async (newSpeakers: Speaker[]) => {
    editDocument({ speakers: newSpeakers }, { key: "speakers" });
    await flushPendingSubtitleSave();
  }, [editDocument, flushPendingSubtitleSave]);

  const applyRetranscription = useCallback(async (range: SectionRange, result: RetranscribeResult): Promise<number> => {
    const filename = documentFilenameRef.current;
    if (!filename) throw new Error("No transcript is open");
    const stored = await readSubtitleDocument(filename);
    if (documentFilenameRef.current !== filename) throw new Error("Another transcript was opened");
    const current = contentRef.current;
    const { subtitles, source, reviewSpans, firstIndex } = replaceSection(
      {
        subtitles: current.subtitles,
        source: editedSourceRef.current ?? stored?.originalSegments ?? stored?.segments ?? current.subtitles,
        reviewSpans: current.reviewSpans,
      },
      range,
      result,
      stored?.formatSettings?.minCueGap ?? 0,
    );
    const languages = languagesOf(source);
    editDocument(
      { subtitles, reviewSpans, source, detectedLanguages: languages.length ? languages : current.detectedLanguages },
      { focus: firstIndex },
    );
    if (result.warnings.length) {
      const all = [...new Set([...(stored?.warnings ?? []), ...result.warnings])];
      setWarnings(all);
      scheduleSave({ warnings: all });
    }
    return firstIndex;
  }, [editDocument, scheduleSave]);

  /**
   * Save a finished transcription as a transcript, without opening it. A batch
   * saves each file this way, so a file finishing doesn't take over the screen.
   */
  const saveTranscriptionResult = async (
    transcript: any,
    settings: Settings,
    fileInput: string | null,
    timelineId: string,
    run?: TranscriptionRunInfo,
  ): Promise<SavedTranscription> => {
    const isFile = settings.audioInputMode === "file";
    const filename = generateSubtitleDocumentFilename(
      isFile,
      fileInput,
      timelineId,
      isFile ? undefined : timelineInfo?.name,
    );
    const sourceFileName = isFile && fileInput ? fileInput.split(/[/\\]/).pop() || undefined : undefined;

    // Content formatting (case, punctuation, censoring) is already applied by the
    // Rust backend during transcription, so no post-processing is needed here;
    // only record which Format settings it used.
    const formatSettings = pickFormatSettings(settings);
    const { segments, speakers } = await saveSubtitleDocument(transcript, filename, {
      formatSettings,
      run,
      metadata: {
        sourceType: getTranscriptSourceType(settings.audioInputMode, selectedIntegration),
        displayName: isFile
          ? (sourceFileName?.replace(/\.[^/.\\]+$/, '') || 'transcript')
          : timelineInfo?.name || 'transcript',
        timelineId: isFile ? undefined : timelineId,
        timelineName: isFile ? undefined : timelineInfo?.name,
        sourceFilePath: isFile ? fileInput || undefined : undefined,
        sourceFileName,
      }
    });
    console.log("Transcript saved to:", filename);
    return {
      filename,
      sourceName: isFile ? sourceFileName ?? null : timelineInfo?.name || null,
      segments,
      speakers,
      formatSettings,
    };
  };

  /** Save a finished transcription and open it. */
  const processTranscriptionResults = async (
    transcript: any,
    settings: Settings,
    fileInput: string | null,
    timelineId: string,
    run?: TranscriptionRunInfo,
  ): Promise<string> => {
    const saved = await saveTranscriptionResult(transcript, settings, fileInput, timelineId, run);
    openDocument(
      saved.filename,
      {
        ...transcript,
        segments: saved.segments,
        speakers: saved.speakers,
        formatSettings: saved.formatSettings,
        run,
        ...(settings.audioInputMode === "file"
          ? { sourceFilePath: fileInput }
          : { timelineId, timelineName: saved.sourceName }),
      },
      saved.sourceName,
    );
    console.log("Subtitle list updated with", saved.segments.length, "subtitles");
    return saved.filename;
  };

  /** The transcript as stored, laid out in this format with the corrections made by hand. */
  const layOut = async (filename: string, format: FormatSettings) => {
    const transcript = await readSubtitleDocument(filename);
    if (!transcript) {
      throw new Error("Failed to read transcript");
    }

    const source: Subtitle[] = transcript.editedSegments ?? transcript.originalSegments ?? transcript.segments ?? [];
    // Normalize engine tokens without content formatting so unchanged words
    // keep their original spelling, punctuation and timing. Compare the saved
    // display text with its word tokens to recover manual corrections.
    const normalizedSource = await rustReformatSubtitles(source, {
      language: transcript.language,
      mediaEnd: transcript.mediaEnd,
      textDensity: 'custom',
      customMaxCharsPerLine: 100000, // No limit, so no layout: NO_LINE_LIMIT in formatting.rs.
      maxLines: 1,
      textCase: 'none',
      removePunctuation: false,
      censoredWords: [],
    });
    const editedSource = preserveSubtitleEdits(normalizedSource, transcript.segments ?? [], transcript.language);

    // Single Rust call applies BOTH structural splitting and content formatting
    // (case, punctuation removal, censoring) in one pass. We pass the transcript's
    // stored language (the detected / output language at transcription time) so
    // Rust's language-aware profile selection (CPL, function words, kinsoku, etc.)
    // stays consistent. If missing, Rust falls back to the Latin default.
    // The source still carries every review code, so clear the ones the user
    // had already dealt with.
    const segments = carryReviewed(
      transcript.segments ?? [],
      await rustReformatSubtitles(
        editedSource.segments,
        toFormattingOptions(format, {
          language: transcript.language,
          mediaEnd: transcript.mediaEnd,
          frameRate: transcript.run?.frameRate,
        }),
      ),
    );
    return {
      language: transcript.language as string | undefined,
      segments,
      // Keep the raw transcription intact and persist corrections separately so
      // another reformat (including after reopening the app) retains them.
      editedSegments: editedSource.changed ? editedSource.segments : null,
    };
  };

  // Reformats can be requested faster than they finish; only the newest one
  // may land, or a slow earlier result could overwrite a later one.
  const reformatRequestRef = useRef(0);

  const reformatSubtitles = async (
    format: FormatSettings,
    targetFilename: string | null = documentFilenameRef.current,
  ) => {
    const filename = targetFilename;
    if (!filename) return;
    // Only reformats of the open transcript race each other (live edits);
    // other transcripts (a batch) are reformatted one after another.
    const request = filename === documentFilenameRef.current ? ++reformatRequestRef.current : null;
    for (;;) {
      // It starts from the file, where the last edits have to be.
      if (!(await flushPendingSubtitleSave())) throw new Error(i18n.t("subtitles.saveFailed.message"));
      const edits = editsRef.current;
      const { language, segments, editedSegments } = await layOut(filename, format);

      const isOpen = documentFilenameRef.current === filename;
      // A newer request, or a switch to another transcript, supersedes this one.
      if (request !== null && (request !== reformatRequestRef.current || !isOpen)) return;
      // An edit made meanwhile isn't in it. Start again with that one.
      if (isOpen && edits !== editsRef.current) continue;

      const patch: SubtitleDocumentPatch = {
        subtitles: segments,
        formatSettings: format,
        ...(editedSegments ? { editedSegments } : {}),
      };
      if (!isOpen) {
        await updateSubtitleDocument(filename, patch);
        // Opened while it was written, so the screen can show it as it was before.
        if (documentFilenameRef.current === filename) continue;
        return;
      }
      console.log("Subtitle list updated with", segments.length, "subtitles");
      // Shown before it is written, so that the next edit is made on this one.
      // Format changes have their own Undo, which puts the settings back too.
      if (editedSegments) editedSourceRef.current = editedSegments;
      setHistory(emptyHistory());
      show({ ...contentRef.current, subtitles: segments });
      setSubtitleLanguage(language);
      setDocumentFormatSettings(format);
      setReformatGeneration((n) => n + 1);
      saver.schedule(filename, patch);
      await flushPendingSubtitleSave();
      return;
    }
  };

  const captureDocumentSnapshot = async (
    filename: string | null = documentFilenameRef.current,
  ): Promise<SubtitleDocumentSnapshot | null> => {
    await flushPendingSubtitleSave();
    if (!filename) return null;
    const transcript = await readSubtitleDocument(filename);
    if (!transcript) return null;
    return {
      filename,
      segments: transcript.segments ?? [],
      editedSegments: transcript.editedSegments ?? null,
      formatSettings: readStoredFormatSettings(transcript.formatSettings),
    };
  };

  const restoreDocumentSnapshot = async (snapshot: SubtitleDocumentSnapshot) => {
    // Supersede any reformat still in flight, so it can't land on top.
    reformatRequestRef.current++;
    const { filename, segments, editedSegments, formatSettings } = snapshot;
    if (documentFilenameRef.current === filename) {
      editedSourceRef.current = editedSegments;
      setHistory(emptyHistory());
      show({ ...contentRef.current, subtitles: segments });
      setDocumentFormatSettings(formatSettings);
      setReformatGeneration((n) => n + 1);
    }
    saver.schedule(filename, { subtitles: segments, editedSegments, ...(formatSettings ? { formatSettings } : {}) });
    await flushPendingSubtitleSave();
  };

  async function exportSubtitlesAs(
    format: SubtitleExportFormat,
    subtitlesParam?: Subtitle[],
    speakersParam?: Speaker[]
  ) {
    const subtitlesToExport = subtitlesParam || subtitles;
    const speakersToExport = speakersParam || speakers;
    
    try {
      if (!canExportSubtitles(subtitlesToExport)) {
        throw new Error('No subtitles available to export');
      }

      const startedFilename = currentSubtitleDocumentFilename;
      const startedSubtitles = subtitlesToExport;
      const startedSpeakers = speakersToExport;

      let storageName: string | null = null;
      if (startedFilename) {
        try {
          storageName = await basename(startedFilename);
        } catch (error) {
          console.warn('Failed to extract filename from path, using default:', error);
        }
      }
      const baseName = subtitleExportBaseName(
        currentSubtitleDocumentSourceName,
        storageName,
      );

      const { defaultPath, filters } = subtitleExportDialogOptions(format, baseName);
      const filePath = subtitleExportWritePath(await save({
        defaultPath,
        filters,
      }));

      if (!filePath) {
        console.log('Save was canceled');
        return;
      }

      if (format === 'json') {
        const outcome = await writeJsonTranscriptExport({
          chosenPath: filePath,
          hasSavedDocument: Boolean(startedFilename),
          flush: async () => {
            await flushPendingSubtitleSave();
          },
          readDocument: () => readSubtitleDocument(startedFilename as string),
          write: writeTextFile,
          startedFilename,
          currentFilename: () => documentFilenameRef.current,
          startedSubtitles,
          startedSpeakers,
          liveSubtitles: () => contentRef.current.subtitles,
          liveSpeakers: () => contentRef.current.speakers,
        });
        if (outcome === 'written') {
          console.log('JSON transcript file saved successfully to', filePath);
        }
        return;
      }

      const sameDocument = documentFilenameRef.current === startedFilename;
      const exportSubtitles = sameDocument ? contentRef.current.subtitles : startedSubtitles;
      const exportSpeakers = sameDocument ? contentRef.current.speakers : startedSpeakers;

      const content = buildSubtitleExportContent(format, exportSubtitles, exportSpeakers);
      if (!content || content.trim() === '') {
        console.error(`Generated ${format} data is empty`);
        throw new Error(`Generated ${format} data is empty`);
      }

      await writeTextFile(filePath, content);
      console.log(`${format} file saved successfully to`, filePath);
    } catch (error) {
      console.error(`Failed to save ${format} file`, error);
      toast.error(i18n.t("importExport.exportFailed"));
    }
  }

  async function importSubtitles(settings: Settings, fileInput: string | null, timelineId: string) {
    try {
      const transcriptPath = await open({
        multiple: false,
        directory: false,
        filters: [{
          name: 'SRT Files',
          extensions: ['srt']
        }],
        defaultPath: await downloadDir()
      });

      if (!transcriptPath) {
        console.log('Open was canceled');
        return;
      }

      // read srt file and convert to json using robust parser
      const srtData = await readTextFile(transcriptPath);
      const subtitles = parseSrt(srtData);
      let transcript = { segments: subtitles };

      // Save transcript to file in Transcripts directory
      let filename = generateSubtitleDocumentFilename(
        settings.audioInputMode === "file",
        fileInput,
        timelineId,
        settings.audioInputMode === "file" ? undefined : timelineInfo?.name,
      );
      console.log("Saving transcript to:", filename);
      // No speakers for imported subtitles.
      // Content formatting is skipped here — imported SRTs lack word-level data.
      // Users can apply formatting via the reformat flow after import.
      let { segments } = await saveSubtitleDocument(transcript, filename, {
        metadata: {
          sourceType: getTranscriptSourceType(settings.audioInputMode, selectedIntegration),
          displayName: settings.audioInputMode === "file"
            ? (fileInput?.split(/[/\\]/).pop()?.replace(/\.[^/.\\]+$/, '') || 'transcript')
            : timelineInfo?.name || 'transcript',
          timelineId: settings.audioInputMode === "file" ? undefined : timelineId,
          timelineName: settings.audioInputMode === "file" ? undefined : timelineInfo?.name,
          sourceFilePath: settings.audioInputMode === "file" ? fileInput || undefined : undefined,
          sourceFileName: settings.audioInputMode === "file" && fileInput
            ? fileInput.split(/[/\\]/).pop() || undefined
            : undefined,
        }
      });
      // SRTs carry no word timings to reformat from, no language and no format to record.
      openDocument(
        filename,
        { segments },
        settings.audioInputMode === "file"
          ? fileInput?.split(/[/\\]/).pop() || null
          : timelineInfo?.name || null,
      );
    } catch (error) {
      console.error('Failed to open file', error);
      // Error handling should be done by caller
      throw error;
    }
  }

  const openStoredSubtitleDocument = (filename: string, transcript: any) => openDocument(filename, transcript);

  const closeDeletedSubtitleDocument = (filename: string) => {
    saver.drop(filename);
    if (documentFilenameRef.current === filename) openDocument(null, null);
  };

  return (
    <SubtitleDocumentContext.Provider value={{
      subtitles,
      speakers,
      currentSubtitleDocumentFilename,
      currentSubtitleDocumentSourceName,
      sourceTimeline,
      subtitleLanguage,
      detectedLanguages,
      reviewSpans,
      warnings,
      runInfo,
      playbackAudio,
      updateSpeakers,
      updateSubtitles,
      editDocument,
      latestSubtitles,
      applyRetranscription,
      canUndo: historySize.past > 0,
      canRedo: historySize.future > 0,
      undo,
      redo,
      saveFailed,
      flushPendingSubtitleSave,
      processTranscriptionResults,
      reformatSubtitles,
      saveTranscriptionResult,
      documentFormatSettings,
      reformatGeneration,
      editGeneration,
      captureDocumentSnapshot,
      restoreDocumentSnapshot,
      exportSubtitlesAs,
      importSubtitles,
      loadSubtitles,
      openStoredSubtitleDocument,
      closeDeletedSubtitleDocument,
    }}>
      {children}
    </SubtitleDocumentContext.Provider>
  );
}

// The document context, or null outside its provider (the kit page).
export const useOptionalSubtitleDocument = () => useContext(SubtitleDocumentContext);

export const useSubtitleDocument = () => {
  const context = useContext(SubtitleDocumentContext);
  if (!context) {
    throw new Error('useSubtitleDocument must be used within a SubtitleDocumentProvider');
  }
  return context;
};
