import * as React from "react";
import {
  AlertTriangle,
  Check,
  Download,
  Loader,
  Pencil,
  RefreshCw,
  Send,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useShallow } from "zustand/react/shallow";
import { toast } from "@ui-sdk/react/toast";

import { PillButton } from "@/components/kit";
import { OutputSheet } from "@/components/panes/output/output-sheet";
import { FusionPresetEditor } from "@/components/panes/output/fusion-preset-editor";
import { useCaptionPresets } from "@/components/panes/output/use-caption-presets";
import { useResolveTemplates } from "@/components/panes/output/use-resolve-templates";
import { InsertProgressBar, InsertResult } from "@/components/panes/output/insert-result";
import { useInsertCaptions } from "@/components/panes/output/use-insert-captions";
import { NativeInsertDialog } from "@/components/dialogs/native-insert-dialog";
import { OtherTimelineDialog } from "@/components/dialogs/other-timeline-dialog";
import { applyStylesToTimeline } from "@/api/resolve-api";
import { useIntegration } from "@/contexts/IntegrationContext";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { errorLine } from "@/lib/explain-error";
import { useSettingsStore } from "@/stores/settings-store";
import {
  OUTPUT_SHEET_ANIMATION_MS,
  useOutputPanelStore,
} from "@/stores/output-panel-store";
import { ExportPopover, type ExportFormat } from "@/components/shared/export-popover";
import {
  describeCaptionStyle,
  isStyleAvailable,
  resolveCaptionStyle,
} from "@/lib/caption-style";
import type { CaptionPreset, Speaker } from "@/types";
import { cn } from "@/lib/utils";
import { EditorPicker } from "@/components/shared/editor-picker";
import { createPortal } from "react-dom";
import { useWorkspaceStore } from "@/stores/workspace-store";

/** Resolve keeps 8 to 9 MB and a thread for each animated title until another project is opened. */
const HEAVY_TITLES = 500;

interface OutputPaneProps {
  isConnected: boolean;
  onExport: (format: ExportFormat) => Promise<void>;
  /**
   * The transcript region. It is passed in rather than rendered as a sibling
   * so the sheet can sit on top of it as a real overlay, which keeps the
   * transcript mounted and stops the two fighting over the same flex space.
   */
  children?: React.ReactNode;
}

/**
 * Bottom-anchored output configuration. Renders as two pieces: the sheet
 * (only while expanded), and the always-visible summary bar plus primary
 * action.
 *
 * The summary bar is the whole reason this works: it states what pressing the
 * button will do, so the button can commit immediately instead of opening a
 * confirmation step.
 */
export function OutputPane({ isConnected, onExport, children }: OutputPaneProps) {
  const { t } = useTranslation();
  const { selectedIntegration } = useIntegration();

  // Caption styles are a Resolve feature. Gating on the chosen integration
  // rather than on a live connection means Resolve users keep the section when
  // Resolve happens to be closed, and Adobe users never see a control they
  // cannot use.
  const isResolve = selectedIntegration === "davinci";
  const isStandalone = selectedIntegration === "standalone";

  // Standalone has no editor to send to: it is always "disconnected" for
  // output purposes, which hides the send button and the summary row while
  // leaving file export available.
  const editorConnected = isConnected && !isStandalone;

  const { subtitles, speakers, updateSpeakers, currentSubtitleDocumentFilename } =
    useSubtitleDocument();

  const { captionStyle, insertMode } = useSettingsStore(
    useShallow((s) => ({
      captionStyle: s.captionStyle,
      insertMode: s.insertMode,
    })),
  );
  const isTextPlus = isResolve && insertMode === "textplus";
  const insertion = useInsertCaptions();
  const insertButtonRef = React.useRef<HTMLButtonElement>(null);

  const {
    expanded,
    closing,
    focusSection,
    open,
    requestClose,
    finishClose,
    toggle,
    clearFocusSection,
  } = useOutputPanelStore(
    useShallow((s) => ({
      expanded: s.expanded,
      closing: s.closing,
      focusSection: s.focusSection,
      open: s.open,
      requestClose: s.requestClose,
      finishClose: s.finishClose,
      toggle: s.toggle,
      clearFocusSection: s.clearFocusSection,
    })),
  );

  // Beside the subtitles in the left pane when there is room, else over them.
  const leftPortal = useWorkspaceStore((s) => s.leftPortal);
  const isNarrow = useWorkspaceStore((s) => s.isNarrow);
  const sheetTarget = isNarrow ? null : leftPortal;

  const presets = useCaptionPresets();
  const templates = useResolveTemplates(expanded && isTextPlus);

  // `null` is a valid value here (create from macro defaults), so the session
  // is a tagged state rather than a nullable preset.
  const [editing, setEditing] = React.useState<
    { preset: CaptionPreset | null } | null
  >(null);
  const [isApplyingStyles, setIsApplyingStyles] = React.useState(false);

  // Tear the sheet down only after its exit animation has run. `expanded`
  // stays true throughout, which is what keeps the transcript from popping in
  // behind the sheet mid-slide.
  React.useEffect(() => {
    if (!closing) return;
    const timer = setTimeout(finishClose, OUTPUT_SHEET_ANIMATION_MS);
    return () => clearTimeout(timer);
  }, [closing, finishClose]);

  // The button that closes the sheet goes away with the focus on it.
  const summaryRef = React.useRef<HTMLButtonElement>(null);
  const wasExpanded = React.useRef(false);
  React.useEffect(() => {
    if (wasExpanded.current && !expanded && document.activeElement === document.body) summaryRef.current?.focus();
    wasExpanded.current = expanded;
  }, [expanded]);

  // An edit session puts a clip on the user's timeline, so it must not outlive
  // the surface that owns it: collapsing the sheet or losing the editor both
  // end it. The editor itself handles telling Resolve.
  React.useEffect(() => {
    if (!expanded || !editorConnected) setEditing(null);
  }, [expanded, editorConnected]);

  // ── Derived state ───────────────────────────────────────────────────────
  const hasSubtitles = subtitles.length > 0;

  const styleLabel = describeCaptionStyle(
    captionStyle,
    presets.getPreset,
    t("captions.style.unavailable"),
  );

  const styleIsAvailable = isStyleAvailable(
    captionStyle,
    presets.presets,
    templates.templates,
    templates.loaded,
  );

  const needsStyleChoice = isTextPlus && !styleIsAvailable;

  const summaryParts: string[] = [];
  if (!isResolve && !isStandalone) {
    summaryParts.push(
      selectedIntegration === "aftereffects" ? "After Effects" : "Premiere Pro",
    );
  } else {
    summaryParts.push(t(`captions.mode.${insertMode}.name`));
    if (isTextPlus) summaryParts.push(styleLabel);
  }
  if (speakers.length > 1) {
    summaryParts.push(t("captions.speakerCount", { count: speakers.length }));
  }

  // ── Actions ─────────────────────────────────────────────────────────────
  function handleToggle() {
    if (expanded) setEditing(null);
    toggle();
  }

  function handlePrimaryAction() {
    // The only case where the button navigates instead of committing: it
    // cannot do its job until this is resolved, and the label says so.
    if (needsStyleChoice) {
      open("style");
      return;
    }

    requestClose();
    void insertion.insert(insertMode, resolveCaptionStyle(captionStyle, presets.getPreset));
  }

  async function handleApplyStyles() {
    if (!currentSubtitleDocumentFilename) return;

    const { presetSettings } = resolveCaptionStyle(captionStyle, presets.getPreset);

    setIsApplyingStyles(true);
    try {
      const result = await applyStylesToTimeline(
        currentSubtitleDocumentFilename,
        undefined,
        presetSettings,
      );

      if (result.matched === 0) {
        toast.warning(t("captions.batchStyle.noMatches"));
      } else if (result.failed > 0) {
        toast.warning(
          t("captions.batchStyle.partial", {
            updated: result.updated,
            failed: result.failed,
          }),
        );
      } else {
        toast.success(t("captions.batchStyle.success", { count: result.updated }));
      }
    } catch (err) {
      console.error("Failed to update timeline styles:", err);
      toast.error(t("captions.batchStyle.failed"), { description: errorLine(err, t, "") || undefined });
    } finally {
      setIsApplyingStyles(false);
    }
  }

  function handleSpeakerChange(index: number, updated: Speaker) {
    const next = [...speakers];
    next[index] = updated;
    updateSpeakers(next);
  }

  // ── Primary action label ────────────────────────────────────────────────
  const isInserting = insertion.running !== null;
  const actionDisabled = isInserting || !hasSubtitles;

  let actionLabel: React.ReactNode;
  if (isInserting) {
    actionLabel = (
      <>
        <Loader className="size-4 animate-spin will-change-transform" />
        {t("captions.send.adding")}
      </>
    );
  } else if (!hasSubtitles) {
    actionLabel = t("captions.noSubtitles");
  } else if (needsStyleChoice) {
    actionLabel = t("captions.chooseStyle");
  } else if (insertion.inserted) {
    // Sending is cheap to repeat and cheap to undo, so confirm what happened
    // and stay ready rather than locking the button.
    actionLabel = (
      <>
        <Check className="size-4" />
        <span className="min-w-0 truncate">{t("captions.sentAgain")}</span>
      </>
    );
  } else {
    actionLabel = (
      <>
        <Send className="size-4" />
        <span className="min-w-0 truncate">{t("subtitles.addToTimeline")}</span>
      </>
    );
  }

  const sheet = editing ? (
    <div data-region="output-preset-editor" className="absolute inset-0 z-10 overflow-y-auto bg-background px-4 py-3">
      <FusionPresetEditor preset={editing.preset} onDone={() => setEditing(null)} />
    </div>
  ) : (
    <OutputSheet
      closing={closing}
      isConnected={editorConnected}
      isResolve={isResolve}
      focusSection={focusSection}
      onFocusHandled={clearFocusSection}
      // In the left pane, the pane's own header leads back.
      onBack={sheetTarget ? undefined : handleToggle}
      speakers={speakers}
      onSpeakerChange={handleSpeakerChange}
      captionStyle={captionStyle}
      presets={presets}
      templates={templates}
      onEditPreset={(preset) => setEditing({ preset })}
    />
  );

  return (
    <>
      <div data-region="output-content" className="relative flex min-h-0 flex-1 flex-col">
        {children}
        {expanded && !sheetTarget && sheet}
      </div>
      {expanded && sheetTarget && createPortal(sheet, sheetTarget)}

      {/* Summary + primary action. Hidden while the preset editor owns the
          screen so its own Cancel/Save buttons are the only way out. */}
      {!editing && (
        <div
          data-region="output-actions"
          // A rule above the actions, matching the one under the search
          // field, so the list ends at an edge rather than being cut off.
          className="shrink-0 border-t pt-1.5"
        >
          {/* Nothing is being added while the app still asks about the timeline. */}
          {insertion.running?.canCancel && !insertion.question && (
            <div className="px-3.5 pb-1 pt-2">
              <InsertProgressBar
                progress={insertion.running.progress}
                isCancelling={insertion.running.isCancelling}
                onCancel={() => {
                  // This button goes away when the insert has stopped.
                  insertButtonRef.current?.focus();
                  void insertion.cancel();
                }}
              />
            </div>
          )}
          {insertion.report && (
            <div className="px-3.5 pt-2">
              <InsertResult
                report={insertion.report}
                frameRate={insertion.frameRate}
                onDismiss={() => {
                  insertButtonRef.current?.focus();
                  insertion.dismissReport();
                }}
              />
            </div>
          )}
          {/* Without an editor there is nothing to summarise; the row is only
              kept so an expanded sheet still has a way to collapse. */}
          {editorConnected && (!expanded || closing) && (
            <div data-region="output-summary" className="px-3.5 pt-2">
              <button
                ref={summaryRef}
                type="button"
                onClick={handleToggle}
                aria-expanded={expanded}
                className={cn(
                  "flex w-full items-center gap-2 rounded-full border px-4 py-2.5 text-xs transition-colors",
                  needsStyleChoice
                    ? "border-amber-500/50 bg-amber-500/10 hover:bg-amber-500/15"
                    : "border-border bg-slab hover:bg-accent",
                )}
              >
                {needsStyleChoice && (
                  <AlertTriangle className="size-3.5 shrink-0 text-amber-600 dark:text-amber-500" />
                )}
                <span
                  className={cn(
                    "min-w-0 flex-1 truncate text-left",
                    needsStyleChoice
                      ? "text-amber-700 dark:text-amber-400"
                      : "text-muted-foreground",
                  )}
                >
                  {summaryParts.join(" · ")}
                </span>
                <span className="shrink-0 text-muted-foreground">
                  <Pencil className="size-3.5" />
                </span>
              </button>
            </div>
          )}

          {editorConnected && isTextPlus && !isInserting && !insertion.inserted && subtitles.length >= HEAVY_TITLES && (
            <p className="px-5 pt-2 text-xs text-muted-foreground">
              {t("captions.mode.heavy", { titles: subtitles.length })}
            </p>
          )}

          <div className="flex flex-wrap justify-end gap-2 px-3.5 pb-3.5 pt-2">
            {editorConnected && isTextPlus && expanded && !closing && (
              <PillButton
                variant="outline"
                size="lg"
                className="min-w-44 flex-[1_1_11rem]"
                disabled={
                  isApplyingStyles || !hasSubtitles || !currentSubtitleDocumentFilename
                }
                onClick={handleApplyStyles}
              >
                {isApplyingStyles ? (
                  <Loader className="size-4 animate-spin will-change-transform" />
                ) : (
                  <RefreshCw className="size-4" />
                )}
                {isApplyingStyles
                  ? t("captions.batchStyle.updating")
                  : t("captions.batchStyle.applyAll")}
              </PillButton>
            )}
            {/* Send and export are one unit: the wrap boundary falls before
                this group, so the export icon can never end up alone on its
                own line. */}
            <div className="flex min-w-0 flex-[1_1_12rem] justify-end gap-2">
              {/* The editor these subtitles go to. Disconnected it says so, and
                  picking another editor here is how to send somewhere else. */}
              <EditorPicker className={editorConnected ? undefined : "flex-1"} />
              {editorConnected && (
                <PillButton
                  ref={insertButtonRef}
                  variant="action"
                  size="lg"
                  className="min-w-36 flex-1"
                  disabled={actionDisabled}
                  // The keyboard stays here, next to Cancel, while they go in.
                  focusableWhenDisabled={isInserting}
                  onClick={handlePrimaryAction}
                >
                  {actionLabel}
                </PillButton>
              )}
              <ExportPopover
                onExport={onExport}
                hasSubtitles={hasSubtitles}
                triggerTooltip={editorConnected ? t("importExport.exportTab") : undefined}
                trigger={
                  editorConnected ? (
                    // Plain buttons with the kit's classes: the popover's
                    // trigger merges its props into this element.
                    <button
                      type="button"
                      className="k-icon-btn size-12"
                      aria-label={t("importExport.exportTab")}
                    >
                      <Download size={16} aria-hidden="true" />
                    </button>
                  ) : (
                    <button type="button" className="k-btn shrink-0" data-variant="action" data-size="lg">
                      <Download size={16} aria-hidden="true" />
                      {t("importExport.exportTab")}
                    </button>
                  )
                }
              />
            </div>
          </div>
        </div>
      )}

      <OtherTimelineDialog question={insertion.question} />
      <NativeInsertDialog
        ticket={insertion.ticket}
        frameRate={insertion.frameRate}
        onDone={insertion.finishNative}
        onCancel={insertion.cancelNative}
      />
    </>
  );
}
