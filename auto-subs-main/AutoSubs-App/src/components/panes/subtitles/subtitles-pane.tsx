import * as React from "react";
import { FileUp, History, MoreHorizontal, Plus } from "lucide-react";
import {
  IconButton,
  Menu,
  MenuContent,
  MenuItem,
  MenuTrigger,
  PillButton,
  Tooltip,
} from "@/components/kit";
import { RetranscribeDialog } from "@/components/dialogs/retranscribe-dialog";
import { LanguageHint, ReviewBar, RunWarnings } from "@/components/panes/subtitles/review-bar";
import { SubtitleList, type SubtitleListHandle } from "@/components/panes/subtitles/subtitle-list";
import type { TranscribeAgainTarget } from "@/components/panes/subtitles/subtitle-row";
import { SubtitleSearch } from "@/components/panes/subtitles/subtitle-search";
import { type ExportFormat } from "@/components/shared/export-popover";
import { OutputPane } from "@/components/panes/output/output-pane";
import { SpeakerFilterBar } from "@/components/panes/subtitles/speaker-filter-bar";
import { TranscriptHistoryPopover } from "@/components/shared/transcript-history-popover";
import { useSubtitleDocument } from "@/contexts/SubtitleDocumentContext";
import { useResolve } from "@/contexts/ResolveContext";
import { useAdobe } from "@/contexts/AdobeContext";
import { useIntegration } from "@/contexts/IntegrationContext";
import { useSettingsStore } from "@/stores/settings-store";
import { useOutputPanelStore } from "@/stores/output-panel-store";
import { useWorkspaceStore } from "@/stores/workspace-store";
import { useAudioPreview } from "@/contexts/AudioPreviewContext";
import { useTranslation } from "react-i18next";
import { PaneHeader } from "@/components/shared/pane-header";
import { cn } from "@/lib/utils";
import { useTranscriptionRun } from "@/contexts/TranscriptionRunContext";
import { useCaptionEdits } from "@/hooks/use-caption-edits";
import { useCaptionPlayer } from "@/hooks/use-caption-player";
import { nextFlagged } from "@/lib/asr-review";
import { filterCaptions } from "@/lib/caption-filter";
import { type SubtitleDocumentListItem } from "@/lib/file-utils";
import type { TextSearchOptions } from "@/lib/text-search";
import { toast } from "@ui-sdk/react/toast";

interface SubtitlesPaneProps {
  /**
   * Set when this transcript was opened from a list (a batch), so the header
   * leads back to it. History and Import then fold into an overflow menu to
   * leave the file name room.
   */
  back?: { label: string; count?: number; onClick: () => void };
  transcriptDocuments: SubtitleDocumentListItem[];
  isLoadingTranscriptDocuments: boolean;
  onTranscriptDocumentsRefresh: () => Promise<void>;
}

export function SubtitlesPane({
  back,
  transcriptDocuments,
  isLoadingTranscriptDocuments,
  onTranscriptDocumentsRefresh,
}: SubtitlesPaneProps) {
  const [searchQuery, setSearchQuery] = React.useState("");
  const [searchOptions, setSearchOptions] = React.useState<TextSearchOptions>({ ignoreAccents: true });
  const [isReviewing, setIsReviewing] = React.useState(false);
  const [selectedIndex, setSelectedIndex] = React.useState<number | null>(null);
  const [transcribeAgain, setTranscribeAgain] = React.useState<TranscribeAgainTarget | null>(null);
  const searchInputRef = React.useRef<HTMLInputElement>(null);
  const listRef = React.useRef<SubtitleListHandle>(null);

  const {
    subtitles,
    latestSubtitles,
    reviewSpans,
    runInfo,
    playbackAudio,
    currentSubtitleDocumentFilename,
    currentSubtitleDocumentSourceName,
    exportSubtitlesAs,
    importSubtitles,
    speakers,
  } = useSubtitleDocument();
  const edits = useCaptionEdits();
  const player = useCaptionPlayer();

  // Another transcript has its own captions to choose and to check.
  const [shownFilename, setShownFilename] = React.useState(currentSubtitleDocumentFilename);
  if (shownFilename !== currentSubtitleDocumentFilename) {
    setShownFilename(currentSubtitleDocumentFilename);
    setSelectedIndex(null);
    setIsReviewing(false);
    setTranscribeAgain(null);
  }

  const {
    timelineInfo: resolveTimeline,
    jumpToTime: resolveJumpToTime,
  } = useResolve();

  const {
    timelineInfo: adobeTimeline,
    jumpToTime: adobeJumpToTime,
  } = useAdobe();

  const { selectedIntegration } = useIntegration();
  const isAdobeActive =
    selectedIntegration === "premiere" ||
    selectedIntegration === "aftereffects";

  // The store keeps `expanded` true through the sheet's exit animation, but
  // the viewer's chrome — title, document actions, header rule — should revert
  // as soon as the close starts, otherwise it reads as lag.
  // Only on a narrow window do the output settings cover the subtitles (with
  // room, they open in the left pane), so only then does this pane's header
  // become theirs.
  const isNarrow = useWorkspaceStore((s) => s.isNarrow);
  const outputActive = useOutputPanelStore((s) => s.expanded && !s.closing) && isNarrow;
  const requestCloseOutputPanel = useOutputPanelStore((s) => s.requestClose);
  const resetOutputPanel = useOutputPanelStore((s) => s.reset);

  const jumpToTime = isAdobeActive ? adobeJumpToTime : resolveJumpToTime;

  const { seekToTime: seekAudioPreview } = useAudioPreview();

  // When a timestamp is clicked, jump the connected timeline AND seek the
  // local audio preview (if one is loaded) to the same position.
  const handleJumpToTime = React.useCallback(
    async (seconds: number) => {
      seekAudioPreview(seconds);
      // Standalone has no timeline to seek.
      if (selectedIntegration === "standalone") return;
      await jumpToTime(seconds);
    },
    [jumpToTime, seekAudioPreview, selectedIntegration],
  );

  const { t } = useTranslation();
  const { startNew, isProcessing } = useTranscriptionRun();
  const [historyOpen, setHistoryOpen] = React.useState(false);
  const sourceName = currentSubtitleDocumentSourceName?.trim() || null;
  const documentTitle = sourceName ?? t("subtitles.title");
  const handleImport = () => {
    void importSubtitles(useSettingsStore.getState(), null, "");
  };
  const hasSubtitles = subtitles.length > 0;

  // Reopening the viewer should always land on the transcript, never on a
  // sheet left expanded from a previous session.
  React.useEffect(() => resetOutputPanel, [resetOutputPanel]);

  // Escape backs out of the output sheet.
  React.useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape" && useOutputPanelStore.getState().expanded) {
        requestCloseOutputPanel();
      }
    };

    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("keydown", handleKeyDown);
    };
  }, [requestCloseOutputPanel]);

  const speakerFilter = useWorkspaceStore((s) => s.speakerFilter);
  const shownSpeaker = speakerFilter !== null && speakers[speakerFilter] ? speakerFilter : null;
  const search = React.useMemo(
    () => (searchQuery.trim() ? { query: searchQuery, options: searchOptions } : null),
    [searchOptions, searchQuery],
  );
  const matching = React.useMemo(
    () =>
      filterCaptions(subtitles, speakers, {
        query: searchQuery,
        search: searchOptions,
        speaker: shownSpeaker,
        review: isReviewing,
      }),
    [isReviewing, searchOptions, searchQuery, shownSpeaker, speakers, subtitles],
  );
  // Speech without text has no words to find and nobody to filter it by.
  const showGaps = (isReviewing || !hasSubtitles) && !search && shownSpeaker === null;
  const gaps = React.useMemo(
    () => (showGaps ? [...reviewSpans].sort((a, b) => a.start - b.start) : undefined),
    [reviewSpans, showGaps],
  );
  const hasContent = hasSubtitles || reviewSpans.length > 0;
  // The backend only reads its own copy of the audio, which goes with the session.
  const canTranscribeAgain = Boolean(runInfo?.audioPath) && playbackAudio?.path === runInfo?.audioPath;

  const stepToFlagged = (direction: 1 | -1) => {
    const index = nextFlagged(latestSubtitles(), selectedIndex, direction);
    if (index !== null) listRef.current?.reveal(index, { focus: false });
  };

  const replaceAll = (replacement: string) => {
    const count = edits.replaceAll(matching, searchQuery, replacement, searchOptions);
    toast.success(t("subtitles.search.replaced", { count }));
  };

  // The keys that work anywhere in the pane. The list answers its own first.
  const keysRef = React.useRef<(event: KeyboardEvent) => void>(() => {});
  keysRef.current = (event) => {
    if (event.defaultPrevented || event.isComposing || event.altKey || !(event.metaKey || event.ctrlKey)) return;
    if (document.querySelector(".k-dialog")) return;
    const key = event.key.toLowerCase();
    if (key === "f" && !event.shiftKey && searchInputRef.current) {
      event.preventDefault();
      searchInputRef.current.focus();
      searchInputRef.current.select();
      return;
    }
    // A text field takes back its own typing.
    if ((event.target as Element | null)?.closest?.("input, textarea, [contenteditable]")) return;
    if (key === "z" || (key === "y" && event.ctrlKey)) {
      event.preventDefault();
      listRef.current?.history(key === "y" || event.shiftKey ? "redo" : "undo");
    }
  };
  React.useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => keysRef.current(event);
    document.addEventListener("keydown", handleKeyDown);
    return () => document.removeEventListener("keydown", handleKeyDown);
  }, []);

  const isIntegrationConnected = isAdobeActive
    ? Boolean(adobeTimeline?.timelineId)
    : Boolean(resolveTimeline?.timelineId);
  const handleExport = React.useCallback(
    async (format: ExportFormat) => {
      await exportSubtitlesAs(format, subtitles, speakers);
    },
    [exportSubtitlesAs, subtitles, speakers],
  );

  return (
    <div data-region="subtitles-pane" className="flex h-full min-h-0 flex-col overflow-hidden">
      <PaneHeader
        side="right"
        region="subtitles-header"
        back={outputActive ? undefined : back}
        // The transcript is named after what was transcribed, so the header
        // says which one is open; the generic title is only a fallback.
        title={outputActive ? t("captions.title") : documentTitle}
        titleTooltip={!outputActive && Boolean(sourceName)}
        actions={
          // Document actions belong to the transcript, so they go away while
          // the output sheet is up and can't be used where they don't apply.
          !outputActive && (
            <>
              {back ? (
                <TranscriptHistoryPopover
                  subtitleDocuments={transcriptDocuments}
                  isLoading={isLoadingTranscriptDocuments}
                  onTranscriptOpen={() => {}}
                  onRefresh={onTranscriptDocumentsRefresh}
                  open={historyOpen}
                  onOpenChange={setHistoryOpen}
                  anchorOnly
                  trigger={
                    <span className="inline-flex">
                      <Menu>
                        <MenuTrigger
                          render={
                            <IconButton variant="bare" label={t("workspace.moreActions")}>
                              <MoreHorizontal className="size-4" />
                            </IconButton>
                          }
                        />
                        <MenuContent
                          align="end"
                          // Focus going back to the button would count as a
                          // click outside the history list and shut it.
                          finalFocus="none"
                        >
                          <MenuItem
                            onSelect={() => window.setTimeout(() => setHistoryOpen(true), 0)}
                          >
                            <History className="size-4" />
                            {t("subtitles.previousSubtitles")}
                          </MenuItem>
                          <MenuItem onSelect={handleImport}>
                            <FileUp className="size-4" />
                            {t("importExport.importTab")}
                          </MenuItem>
                        </MenuContent>
                      </Menu>
                    </span>
                  }
                />
              ) : (
                <>
                  <IconButton label={t("importExport.importTab")} onClick={handleImport}>
                    <FileUp size={15} aria-hidden="true" />
                  </IconButton>
                  <TranscriptHistoryPopover
                    subtitleDocuments={transcriptDocuments}
                    isLoading={isLoadingTranscriptDocuments}
                    onTranscriptOpen={() => {}}
                    onRefresh={onTranscriptDocumentsRefresh}
                    tooltipLabel={t("subtitles.previousSubtitles")}
                    trigger={
                      <IconButton label={t("subtitles.previousSubtitles")} tooltip={false}>
                        <History size={15} aria-hidden="true" />
                      </IconButton>
                    }
                  />
                </>
              )}
              {/* While a batch runs, the way back to it takes this place. */}
              {!isProcessing && (
                <Tooltip label={t("common.startNewTranscription")} side="bottom">
                  <PillButton variant="ink" className="shrink-0" onClick={() => void startNew()}>
                    <Plus size={14} aria-hidden="true" />
                    {t("workspace.new")}
                  </PillButton>
                </Tooltip>
              )}
            </>
          )
        }
      />

      {/* The transcript is handed to OutputPane so the settings sheet can
          overlay it rather than replace it — it stays mounted (keeping scroll
          position) and is already on screen as the sheet animates away. */}
      <OutputPane
        isConnected={isIntegrationConnected}
        onExport={handleExport}
      >
        {hasSubtitles && (
          <SubtitleSearch
            query={searchQuery}
            onQueryChange={setSearchQuery}
            options={searchOptions}
            onOptionsChange={setSearchOptions}
            total={subtitles.length}
            matchCount={matching.length}
            onReplaceAll={replaceAll}
            inputRef={searchInputRef}
          />
        )}

        {hasSubtitles && <SpeakerFilterBar />}

        {hasContent && <RunWarnings />}
        {hasContent && <LanguageHint />}

        {hasContent && (
          <ReviewBar
            isReviewing={isReviewing}
            onReviewingChange={setIsReviewing}
            selectedIndex={selectedIndex}
            onStep={stepToFlagged}
            onMarkAllReviewed={edits.markAllReviewed}
            onHistory={(direction) => listRef.current?.history(direction, false)}
            onTranscribeAgain={canTranscribeAgain ? (index) => setTranscribeAgain({ index }) : undefined}
          />
        )}

        <div
          data-region="subtitles-list"
          className={cn("relative z-0 min-h-0 flex-1", hasContent ? "overflow-y-auto" : "overflow-hidden")}
        >
          {hasContent ? (
            <SubtitleList
              ref={listRef}
              matching={matching}
              gaps={gaps}
              search={search}
              emptyText={isReviewing && !search ? t("subtitles.review.allDone") : t("subtitles.empty.noMatches")}
              edits={edits}
              player={player}
              selectedIndex={selectedIndex}
              onSelectedIndexChange={setSelectedIndex}
              onJumpToTime={(seconds) => void handleJumpToTime(seconds)}
              onTranscribeAgain={canTranscribeAgain ? setTranscribeAgain : undefined}
            />
          ) : (
            <div className="flex h-full min-h-0 flex-col items-center justify-center px-8 text-center">
              <p className="text-sm text-foreground">
                {/* A transcript is open, so an empty one means nobody speaks. */}
                {currentSubtitleDocumentFilename
                  ? t("completion.noSpeechDetected")
                  : t("subtitles.empty.noSubtitlesAvailable")}
              </p>
              <TranscriptHistoryPopover
                subtitleDocuments={transcriptDocuments}
                isLoading={isLoadingTranscriptDocuments}
                onTranscriptOpen={() => {}}
                onRefresh={onTranscriptDocumentsRefresh}
                align="center"
                side="top"
                trigger={
                  <PillButton size="sm" className="mt-4">
                    <History className="size-4" />
                    {t("subtitles.previousSubtitles")}
                  </PillButton>
                }
              />
            </div>
          )}
        </div>
      </OutputPane>

      <RetranscribeDialog
        target={transcribeAgain}
        onClose={() => setTranscribeAgain(null)}
        onDone={(firstIndex) => {
          setTranscribeAgain(null);
          listRef.current?.reveal(firstIndex);
          toast.success(t("subtitles.transcribeAgain.done"));
        }}
      />
    </div>
  );
}
