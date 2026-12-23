import React, { createContext, useContext, useState, useEffect, useRef, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from "@ui-sdk/react/toast";
import { TimelineInfo } from '@/types';
import { requestSequenceInfo, requestAudioExport, requestImportSRT, requestJumpToTime } from '@/api/adobe-api';
import { getAudioExportDir, getSubtitleDocumentPath, loadSubtitleDocumentSubtitles } from '@/lib/file-utils';
import { generateSrt } from '@/lib/srt-utils';
import type { TimelineAudio } from '@/lib/timeline-export';
import { writeTextFile } from '@tauri-apps/plugin-fs';
import { useSettingsStore } from '@/stores/settings-store';
import { useIntegration } from '@/contexts/IntegrationContext';
import i18n from '@/i18n';

interface AdobeContextType {
  timelineInfo: TimelineInfo;
  premiereTimeline: TimelineInfo;
  afterEffectsTimeline: TimelineInfo;
  isConnected: boolean;
  isPremiereConnected: boolean;
  isAfterEffectsConnected: boolean;
  isExporting: boolean;
  exportProgress: number;
  /** Look at the sequence again. Resolves with what is open now, or null without an answer. */
  refresh: () => Promise<TimelineInfo | null>;
  /** Import the captions into the active sequence. Rejects with what the editor said when it can't. */
  pushToTimeline: (filename?: string) => Promise<void>;
  /** Render these tracks of the sequence on screen. Null when it was cancelled. */
  exportTimelineAudio: (inputTracks: string[], isCancelled: () => boolean) => Promise<TimelineAudio | null>;
  jumpToTime: (seconds: number) => Promise<void>;
}

const AdobeContext = createContext<AdobeContextType | null>(null);

const emptyTimeline: TimelineInfo = {
  name: "",
  timelineId: "",
  inputTracks: [],
  outputTracks: [],
  projectName: ""
};

const ANSWER_TIMEOUT_MS = 30_000;
/** The editor answers when the audio is written, which takes minutes for a long sequence. */
const EXPORT_TIMEOUT_MS = 60 * 60_000;

const HOST_NAMES = { premiere: 'Premiere Pro', aftereffects: 'After Effects' };

/** Maps raw API data from either Adobe host into a normalised TimelineInfo shape. */
function toTimelineInfo(data: any): TimelineInfo {
  return {
    name: data.name || data.sequenceName || "Sequence",
    timelineId: data.id || "adobe_seq",
    inputTracks: data.audioTrackInfo?.map((t: any) => ({
      value: t.index.toString(),
      label: t.name || `Audio ${t.index}`
    })) ?? [],
    outputTracks: [],
    projectName: data.projectName || ""
  };
}

export function AdobeProvider({ children }: { children: React.ReactNode }) {
  const exportRange = useSettingsStore((s) => s.exportRange);
  const { selectedIntegration } = useIntegration();

  const [appConnections, setAppConnections] = useState<Record<string, boolean>>({
    premiere: false,
    aftereffects: false
  });

  const [premiereTimeline, setPremiereTimeline] = useState<TimelineInfo>(emptyTimeline);
  const [aeTimeline, setAeTimeline] = useState<TimelineInfo>(emptyTimeline);

  const [isExporting, setIsExporting] = useState(false);
  const [exportProgress, setExportProgress] = useState(0);

  const pendingRequests = useRef<Map<string, (value: any) => void>>(new Map());

  const isPremiereConnected = appConnections.premiere;
  const isAfterEffectsConnected = appConnections.aftereffects;
  const isConnected = selectedIntegration === 'aftereffects' ? isAfterEffectsConnected : isPremiereConnected;
  const timelineInfo = selectedIntegration === 'aftereffects' ? aeTimeline : premiereTimeline;

  // The editor finds nothing to connect with until its extension is in place.
  useEffect(() => {
    if (selectedIntegration !== 'premiere' && selectedIntegration !== 'aftereffects') return;
    const app = HOST_NAMES[selectedIntegration];
    invoke<'ready' | 'installed'>('ensure_adobe_extension')
      .then((state) => {
        if (state !== 'installed') return;
        toast.info(i18n.t("adobe.extension.installed.title"), {
          id: 'adobe-extension',
          description: i18n.t("adobe.extension.installed.message", { app }),
          duration: Infinity,
        });
      })
      .catch((error) => {
        console.error('Installing the Adobe extension failed:', error);
        toast.error(i18n.t("adobe.extension.failed.title"), {
          id: 'adobe-extension',
          description: i18n.t("adobe.extension.failed.message", { app }),
          duration: Infinity,
        });
      });
  }, [selectedIntegration]);

  const refreshApp = useCallback(async (app: 'premiere' | 'aftereffects', connected: boolean): Promise<TimelineInfo | null> => {
    if (!connected) return null;

    try {
      const result = await sendRequestAndWait((sid) => requestSequenceInfo(sid, app));
      const data = typeof result === 'string' ? JSON.parse(result) : result;

      if (data && data.success) {
        const info = toTimelineInfo(data);
        if (app === 'premiere') setPremiereTimeline(info);
        else setAeTimeline(info);
        return info;
      }
    } catch (error) {
      console.error(`Failed to refresh info for ${app}:`, error);
    }
    return null;
    // sendRequestAndWait is a stable function (defined outside useCallback and only reads a ref);
    // it does not need to be in the dep array.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const refresh = useCallback(async () => {
    if (selectedIntegration !== 'premiere' && selectedIntegration !== 'aftereffects') return null;
    return refreshApp(selectedIntegration, isConnected);
  }, [selectedIntegration, isConnected, refreshApp]);

  useEffect(() => {
    const unlistenStatus = listen<{ status: string, app: string }>('adobe-status', (event) => {
      const { status, app } = event.payload;
      const isAppConnected = status === 'connected';
      const targetApp = app as 'premiere' | 'aftereffects';

      setAppConnections(prev => ({
        ...prev,
        [targetApp]: isAppConnected
      }));

      const hostName = HOST_NAMES[targetApp];
      if (isAppConnected) {
        toast.success(i18n.t("adobe.connected", { app: hostName }));
        // Senior pattern: pass status explicitly instead of relying on async state update
        refreshApp(targetApp, true);
      } else {
        toast.error(i18n.t("adobe.disconnected", { app: hostName }));
        if (targetApp === 'premiere') setPremiereTimeline(emptyTimeline);
        else if (targetApp === 'aftereffects') setAeTimeline(emptyTimeline);
      }
    });

    const unlistenMessage = listen<any>('adobe-message', (event) => {
      const msg = event.payload;
      const originApp = msg.integration;
      const sessionId = msg.sessionId || (msg.payload && typeof msg.payload === 'object' ? msg.payload.sessionId : undefined);

      if (sessionId && pendingRequests.current.has(sessionId)) {
        const resolve = pendingRequests.current.get(sessionId);
        if (resolve) {
          resolve(msg.payload);
          pendingRequests.current.delete(sessionId);
        }
      } else if (msg.type === 'sequence_info_response') {
        const result = msg.payload;
        const data = typeof result === 'string' ? JSON.parse(result) : result;
        if (data && data.success) {
          if (originApp === 'premiere') setPremiereTimeline(toTimelineInfo(data));
          else if (originApp === 'aftereffects') setAeTimeline(toTimelineInfo(data));
        }
      }
    });

    return () => {
      unlistenStatus.then(f => f());
      unlistenMessage.then(f => f());
    };
  }, [refreshApp]);

  // Refresh when the user actively switches integration. `isConnected` is intentionally
  // excluded from the dep array: we pass it explicitly as an argument to avoid a stale
  // closure while still preventing a double-fire on every connection event.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (isConnected && (selectedIntegration === 'premiere' || selectedIntegration === 'aftereffects')) {
      refreshApp(selectedIntegration, isConnected);
    }
  }, [selectedIntegration]); // isConnected excluded intentionally — see comment above

  const sendRequestAndWait = (fn: (sessionId: string) => Promise<string>, timeoutMs = ANSWER_TIMEOUT_MS): Promise<any> => {
    return new Promise((resolve, reject) => {
      const sessionId = `session_${Date.now()}_${Math.random().toString(36).substring(2, 9)}`;
      const timeout = setTimeout(() => {
        pendingRequests.current.delete(sessionId);
        reject(new Error(i18n.t("adobe.noAnswer")));
      }, timeoutMs);
      pendingRequests.current.set(sessionId, (val) => {
        clearTimeout(timeout);
        resolve(val);
      });
      fn(sessionId).catch((err) => {
        pendingRequests.current.delete(sessionId);
        clearTimeout(timeout);
        reject(err);
      });
    });
  };

  async function pushToTimeline(filename?: string) {
    if (!filename || !selectedIntegration) return;
    const filePath = await getSubtitleDocumentPath(filename);
    const subtitles = await loadSubtitleDocumentSubtitles(filename);
    const srtPath = filePath.replace(/\.json$/, '.srt');
    await writeTextFile(srtPath, generateSrt(subtitles));

    const result = await sendRequestAndWait((sid) => requestImportSRT(srtPath, sid, selectedIntegration));
    const data = typeof result === 'string' ? JSON.parse(result) : result;
    if (!data?.success) throw new Error(data?.error || i18n.t("adobe.noAnswer"));
    toast.success(i18n.t(data.method === 'createCaptionTrack' ? "adobe.trackCreated" : "adobe.srtImported"));
  }

  async function exportTimelineAudio(inputTracks: string[], isCancelled: () => boolean): Promise<TimelineAudio | null> {
    if (!isConnected || !selectedIntegration) throw new Error(i18n.t("adobe.noAnswer"));

    setIsExporting(true);
    setExportProgress(10);
    let timer: ReturnType<typeof setInterval> | undefined;
    try {
      const exportDir = await getAudioExportDir();
      const tracks = inputTracks.map(Number).filter(n => !isNaN(n));
      const exporting = sendRequestAndWait(
        (sid) => requestAudioExport(exportDir, tracks, exportRange || 'entire', '', sid, selectedIntegration),
        EXPORT_TIMEOUT_MS,
      );
      // The editor can't be stopped, so a cancel only stops waiting for it.
      const cancelled = new Promise<null>((resolve) => {
        timer = setInterval(() => isCancelled() && resolve(null), 100);
      });
      const result = await Promise.race([exporting, cancelled]);
      if (result === null) {
        exporting.catch(() => {});
        return null;
      }
      const data = typeof result === 'string' ? JSON.parse(result) : result;
      if (!data?.success) throw new Error(data?.error || i18n.t("adobe.noAnswer"));
      return { path: data.outputPath, offset: data.timeOffsetSeconds || 0 };
    } finally {
      clearInterval(timer);
      setIsExporting(false);
      setExportProgress(0);
    }
  }

  async function jumpToTime(seconds: number) {
    if (!isConnected || !selectedIntegration) return;
    try {
      // Fire and forget pattern. No need to wait for a WebSocket response.
      await requestJumpToTime(seconds, undefined, selectedIntegration);
    } catch (error) {
      console.error('Failed to dispatch jump_to_time command:', error);
    }
  }

  return (
    <AdobeContext.Provider value={{
      timelineInfo,
      premiereTimeline,
      afterEffectsTimeline: aeTimeline,
      isConnected,
      isPremiereConnected,
      isAfterEffectsConnected,
      isExporting,
      exportProgress,
      refresh,
      pushToTimeline,
      exportTimelineAudio,
      jumpToTime
    }}>
      {children}
    </AdobeContext.Provider>
  );
}

export const useAdobe = () => {
  const context = useContext(AdobeContext);
  if (!context) throw new Error('useAdobe must be used within an AdobeProvider');
  return context;
};
