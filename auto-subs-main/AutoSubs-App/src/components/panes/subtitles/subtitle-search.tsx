import * as React from "react";
import { CornerDownRight, Repeat2, Search, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { IconButton, Input, PillButton } from "@/components/kit";
import type { TextSearchOptions } from "@/lib/text-search";

interface SubtitleSearchProps {
  query: string;
  onQueryChange: (query: string) => void;
  options: TextSearchOptions;
  onOptionsChange: (options: TextSearchOptions) => void;
  /** Captions in the transcript, and those that match. */
  total: number;
  matchCount: number;
  onReplaceAll: (replacement: string) => void;
  inputRef: React.RefObject<HTMLInputElement | null>;
}

/** Finds captions and replaces what was found. */
export function SubtitleSearch({
  query,
  onQueryChange,
  options,
  onOptionsChange,
  total,
  matchCount,
  onReplaceAll,
  inputRef,
}: SubtitleSearchProps) {
  const { t } = useTranslation();
  const [showReplace, setShowReplace] = React.useState(false);
  const [replacement, setReplacement] = React.useState("");
  const hasQuery = Boolean(query.trim());
  const canReplace = hasQuery && matchCount > 0;

  return (
    <div data-region="subtitles-search" className="flex shrink-0 flex-col gap-1.5 border-b px-3.5 pb-3 pt-1">
      <Input
        ref={inputRef}
        size="lg"
        start={<Search className="size-4" />}
        end={
          <>
            {query && (
              <IconButton
                size="sm"
                variant="bare"
                label={t("subtitles.search.clear")}
                className="text-muted-foreground hover:text-foreground"
                onClick={() => {
                  onQueryChange("");
                  inputRef.current?.focus();
                }}
              >
                <X className="size-4" />
              </IconButton>
            )}
            <IconButton
              size="sm"
              variant={showReplace ? "action" : "bare"}
              label={t("subtitles.search.replaceAll")}
              aria-expanded={showReplace}
              onClick={() => {
                setShowReplace(!showReplace);
                // Replacing "papa" must not touch "papá" unless the user says so.
                onOptionsChange({ ...options, ignoreAccents: showReplace });
              }}
            >
              <Repeat2 className="size-4" />
            </IconButton>
          </>
        }
        placeholder={t("subtitles.searchPlaceholderCount", { count: total })}
        aria-label={t("subtitles.searchAria")}
        value={query}
        onChange={(event) => onQueryChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== "Escape" || !query) return;
          event.stopPropagation();
          onQueryChange("");
        }}
      />
      {(hasQuery || options.caseSensitive || options.wholeWord) && (
        <div className="flex flex-wrap items-center justify-between gap-x-2 gap-y-1 px-1">
          <span role="status" className="shrink-0 whitespace-nowrap text-xs tabular-nums text-muted-foreground">
            {hasQuery ? t("subtitles.status.matches", { count: matchCount }) : ""}
          </span>
          <div className="ml-auto flex items-center gap-1">
            <IconButton
              size="sm"
              variant={options.caseSensitive ? "action" : "bare"}
              label={t("subtitles.search.caseMatch")}
              aria-pressed={Boolean(options.caseSensitive)}
              className="text-xs"
              onClick={() => onOptionsChange({ ...options, caseSensitive: !options.caseSensitive })}
            >
              Aa
            </IconButton>
            <IconButton
              size="sm"
              variant={options.ignoreAccents ? "bare" : "action"}
              label={t("subtitles.search.accentMatch")}
              aria-pressed={!options.ignoreAccents}
              className="text-xs"
              onClick={() => onOptionsChange({ ...options, ignoreAccents: !options.ignoreAccents })}
            >
              á
            </IconButton>
            <IconButton
              size="sm"
              variant={options.wholeWord ? "action" : "bare"}
              label={t("subtitles.search.wholeWord")}
              aria-pressed={Boolean(options.wholeWord)}
              className="text-xs"
              onClick={() => onOptionsChange({ ...options, wholeWord: !options.wholeWord })}
            >
              W
            </IconButton>
          </div>
        </div>
      )}
      {showReplace && (
        <Input
          size="lg"
          // What to find is there already, so what to put instead is next.
          autoFocus={hasQuery}
          start={<CornerDownRight className="size-4" />}
          end={
            <PillButton variant="ink" disabled={!canReplace} onClick={() => onReplaceAll(replacement)} className="px-4">
              {t("subtitles.search.replaceAll")}
            </PillButton>
          }
          placeholder={t("subtitles.search.replaceWithPlaceholder")}
          aria-label={t("subtitles.search.replaceWithPlaceholder")}
          value={replacement}
          onChange={(event) => setReplacement(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && canReplace && !event.nativeEvent.isComposing) onReplaceAll(replacement);
          }}
        />
      )}
    </div>
  );
}
