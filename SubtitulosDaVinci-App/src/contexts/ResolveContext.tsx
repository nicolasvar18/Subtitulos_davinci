import React, { createContext, useContext, useState, useRef, useEffect, useCallback } from 'react';
import { toast } from "@ui-sdk/react/toast";
import { Template, TimelineInfo } from '@/types';
import {
  cancelExport,
  cancelExportStart,
  deleteExportedAudio,
  exportAudio,
  exportStatusOf,
  getExportProgress,
  getTimelineInfo,
  getTemplates,
  jumpToTime,
} from '@/api/resolve-api';
import { insertTextPlus, type InsertReport } from '@/api/insert-api';
import i18n from '@/i18n';
import { errorCodeOf, isHeld, isNothingOpen, isOffline } from '@/lib/error-codes';
import { useConnectionStore } from '@/stores/connection-store';
import { useIntegration } from '@/contexts/IntegrationContext';
import { useSettingsStore } from '@/stores/settings-store';
import { validateExportedAudioFile } from '@/lib/file-utils';
import { exportTimeline, type TimelineAudio } from '@/lib/timeline-export';

/** The script puts the project back after every export. Say so when Resolve didn't let it. */
function warnIfNotRestored(
  result: { restored?: boolean; notRestored?: string[]; lostFileName?: string } | null | undefined,
) {
  if (result?.restored !== false) return;
  const { notRestored = [], lostFileName } = result;
  console.warn("Not put back after the export:", notRestored, lostFileName);
  const messages = lostFileName ? [i18n.t("errorDialog.notRestored.fileName", { name: lostFileName })] : [];
  if (notRestored.length || !lostFileName) messages.unshift(i18n.t("errorDialog.notRestored.message"));
  toast.warning(i18n.t("errorDialog.notRestored.title"), {
    id: "not-restored",
    description: messages.join(" "),
    // The name has to be written again, so it stays until somebody closes it.
    duration: lostFileName ? Infinity : undefined,
  });
}

interface ResolveContextType {
  timelineInfo: TimelineInfo;
  templates: Template[];
  templatesLoading: boolean;
  templatesLoaded: boolean;
  isExporting: boolean;
  exportProgress: number;
  /** Look at the timeline again. Resolves with what is open now, or null with nothing open. */
  refresh: () => Promise<TimelineInfo | null>;
  /** Loads the project's Fusion title templates; `force` bypasses the cache. */
  refreshTemplates: (options?: { force?: boolean }) => Promise<Template[]>;
  /** Add one Text+ title per caption on a new video track of this timeline, which has to be the open one. */
  pushToTimeline: (filename: string, timelineId: string, selectedTemplate: string, presetSettings?: Record<string, unknown>) => Promise<InsertReport>;
  /** Render these tracks of the timeline on screen. Null when it was cancelled. */
  exportTimelineAudio: (inputTracks: string[], isCancelled: () => boolean) => Promise<TimelineAudio | null>;
  jumpToTime: (seconds: number) => Promise<void>;
}


const EMPTY_TIMELINE_INFO: TimelineInfo = {
  name: "",
  timelineId: "",
  inputTracks: [],
  outputTracks: [],
  projectName: "",
  projectId: "",
};

/**
 * Templates live in the Resolve project's media pool, so a cached list is only
 * valid for the project it was read from. Keying the cache this way is what
 * stops a template added mid session (or a project switch) from being invisible
 * until the app restarts.
 *
 * The key is the project's unique id where Resolve reports one: two distinct
 * projects can carry the same display name, and keying on the name alone would
 * serve one project's templates to the other. The name is only a fallback for
 * hosts that report no id.
 */
const templatesCacheKey = (info: TimelineInfo) =>
  info.projectId ? `id:${info.projectId}` : `name:${info.projectName || ""}`;

const ResolveContext = createContext<ResolveContextType | null>(null);

export function ResolveProvider({ children }: { children: React.ReactNode }) {
  const { selectedIntegration } = useIntegration();
  const exportRange = useSettingsStore((s) => s.exportRange);
  const [timelineInfo, setTimelineInfo] = useState<TimelineInfo>(EMPTY_TIMELINE_INFO);
  const [templates, setTemplates] = useState<Template[]>([]);
  const [templatesLoading, setTemplatesLoading] = useState(false);
  /** Project the cached `templates` were read from, or null when unloaded. */
  const [templatesKey, setTemplatesKey] = useState<string | null>(null);

  // Export state
  const [isExporting, setIsExporting] = useState<boolean>(false);
  const [exportProgress, setExportProgress] = useState<number>(0);

  const setConnection = useConnectionStore((s) => s.setResolve);

  const showTimeline = useCallback((info: TimelineInfo) => {
    setTimelineInfo(info);
    setConnection("connected", { version: info.resolveVersion, isStudio: info.isStudio });
  }, [setConnection]);
  const showNoTimeline = useCallback((connection: "offline" | "held" | "nothing_open", error?: unknown) => {
    setTimelineInfo(EMPTY_TIMELINE_INFO);
    // Resolve being closed or its script not running is what the connect card
    // explains anyway. Anything else is worth naming.
    setConnection(connection, { problem: error && !isOffline(error) ? errorCodeOf(error) : null });
  }, [setConnection]);

  const refresh = useCallback(async () => {
    try {
      const info = await getTimelineInfo();
      showTimeline(info);
      return info;
    } catch (error) {
      if (isNothingOpen(error)) showNoTimeline("nothing_open");
      // While connected, one missed answer can be Resolve being busy; the
      // poll below decides when it is gone.
      else if (isOffline(error)) {
        if (useConnectionStore.getState().resolve !== "connected") showNoTimeline(isHeld(error) ? "held" : "offline");
      } else throw error;
      return null;
    }
  }, [showTimeline, showNoTimeline]);

  const currentTemplatesKey = templatesCacheKey(timelineInfo);
  const templatesLoaded = templatesKey !== null && templatesKey === currentTemplatesKey;

  const refreshTemplates = useCallback(
    async ({ force = false }: { force?: boolean } = {}) => {
      if (!force && templatesKey !== null && templatesKey === currentTemplatesKey) {
        return templates;
      }

      setTemplatesLoading(true);
      try {
        const nextTemplates = await getTemplates(force);
        setTemplates(nextTemplates);
        setTemplatesKey(currentTemplatesKey);
        return nextTemplates;
      } finally {
        setTemplatesLoading(false);
      }
    },
    [templates, templatesKey, currentTemplatesKey],
  );

  // Mirror of connection state for the poll scheduler below, so the effect
  // doesn't re-subscribe every time timelineInfo changes.
  const connectedRef = useRef(false);
  useEffect(() => {
    connectedRef.current = timelineInfo.timelineId !== "";
  }, [timelineInfo]);

  useEffect(() => {
    let cancelled = false;

    if (selectedIntegration !== "davinci") {
      setTimelineInfo(EMPTY_TIMELINE_INFO);
      setTemplates([]);
      setTemplatesLoading(false);
      setTemplatesKey(null);
      return;
    }
    setConnection("checking");

    let inFlight = false;
    let pollTimer: number | null = null;
    // Consecutive offline-looking poll failures. A single stalled mailbox
    // ack is normal when Resolve is busy (a slow Lua handler or a congested
    // UI event queue delays the response), so the badge only drops to
    // "Disconnected" after a second failure in a row.
    let offlineStrikes = 0;
    const scheduleNext = (delayOverride?: number) => {
      if (cancelled) return;
      // Two cadences: disconnected polls every 5 s (each offline probe can
      // already take ~2 s in the mailbox ack timeout, so don't go lower);
      // connected polls stay at 60 s since this is a timeline-info refresh,
      // not a liveness check.
      const delay = delayOverride ?? (connectedRef.current ? 60000 : 5000);
      // Only one chain: the startup burst below also lands here, so drop any
      // timer already pending before arming the next one.
      if (pollTimer !== null) window.clearTimeout(pollTimer);
      pollTimer = window.setTimeout(() => {
        void pollTimeline();
      }, delay);
    };

    const pollTimeline = async () => {
      if (cancelled || inFlight) return;
      inFlight = true;
      let held = false;
      try {
        const info = await getTimelineInfo();
        if (!cancelled) {
          offlineStrikes = 0;
          showTimeline(info);
        }
      } catch (error) {
        if (cancelled) return;
        if (isNothingOpen(error)) {
          // The bridge answered; Resolve just has no timeline open.
          offlineStrikes = 0;
          showNoTimeline("nothing_open");
        } else if (isHeld(error)) {
          // It answers again when the timeline stops, so what is known stays.
          offlineStrikes = 0;
          held = true;
          if (!connectedRef.current) showNoTimeline("held");
        } else {
          if (!isOffline(error)) console.error("Reading the timeline failed:", error);
          offlineStrikes++;
          if (!connectedRef.current || offlineStrikes >= 2) showNoTimeline("offline", error);
        }
      } finally {
        inFlight = false;
        // After a first offline-looking failure on a live connection, re-poll
        // soon so the second strike (or a success) settles the badge within
        // a few seconds instead of the usual 60 s cadence. After a clear,
        // force the disconnected cadence since connectedRef lags a render.
        const delay = held || offlineStrikes >= 2
          ? 5000
          : connectedRef.current && offlineStrikes === 1
            ? 3000
            : undefined;
        scheduleNext(delay);
      }
    };

    const startupTimers = [0, 1000, 3000].map((delay) =>
      window.setTimeout(() => {
        void pollTimeline();
      }, delay),
    );
    // Whoever comes back from Resolve may have opened another timeline there.
    const onFocus = () => void pollTimeline();
    window.addEventListener("focus", onFocus);

    return () => {
      cancelled = true;
      window.removeEventListener("focus", onFocus);
      startupTimers.forEach((timer) => window.clearTimeout(timer));
      if (pollTimer !== null) window.clearTimeout(pollTimer);
    };
  }, [selectedIntegration, setConnection, showNoTimeline, showTimeline]);

  async function pushToTimeline(
    filename: string,
    timelineId: string,
    selectedTemplate: string,
    presetSettings?: Record<string, unknown>,
  ): Promise<InsertReport> {
    const report = await insertTextPlus(filename, timelineId, selectedTemplate, presetSettings);
    // The script picks another font when the caption's own can't draw the
    // language, so say why the captions look different.
    const { fontSwap } = report;
    if (fontSwap?.to) {
      toast.info(i18n.t("captions.font.swapped.title", { font: fontSwap.to }), {
        description: i18n.t("captions.font.swapped.message"),
      });
    } else if (fontSwap?.missing) {
      toast.warning(i18n.t("captions.font.missing.title"), {
        description: i18n.t("captions.font.missing.message", { script: fontSwap.script }),
        duration: Infinity,
      });
    }
    return report;
  }

  const exportTimelineAudio = async (inputTracks: string[], isCancelled: () => boolean) => {
    setIsExporting(true);
    setExportProgress(0);
    const { timelineId } = timelineInfo;
    try {
      return await exportTimeline(
        {
          start: () => exportAudio(inputTracks, exportRange || "entire", timelineId),
          cancelStart: cancelExportStart,
          status: async () => {
            const answer = await getExportProgress();
            warnIfNotRestored(answer);
            return exportStatusOf(answer);
          },
          cancel: async () => warnIfNotRestored(await cancelExport()),
          check: validateExportedAudioFile,
          discard: deleteExportedAudio,
        },
        { isCancelled, onProgress: setExportProgress },
      );
    } finally {
      setIsExporting(false);
      setExportProgress(0);
    }
  };

  return (
    <ResolveContext.Provider value={{
      timelineInfo,
      templates,
      templatesLoading,
      templatesLoaded,
      isExporting,
      exportProgress,
      refresh,
      refreshTemplates,
      pushToTimeline,
      exportTimelineAudio,
      jumpToTime,
    }}>

      {children}
    </ResolveContext.Provider>
  );
}

export const useResolve = () => {
  const context = useContext(ResolveContext);
  if (!context) {
    throw new Error('useResolve must be used within a ResolveProvider');
  }
  return context;
};
