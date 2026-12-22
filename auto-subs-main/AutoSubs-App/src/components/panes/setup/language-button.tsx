import * as React from "react";
import { ArrowRight, ChevronsUpDown } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";
import { PillButton, Popover, PopoverContent, PopoverTrigger } from "@/components/kit";
import { LanguageSelector } from "@/components/panes/setup/language-selector";
import { useLanguageSummary } from "@/hooks/use-language-summary";
import { useWorkspaceStore } from "@/stores/workspace-store";

export function LanguageButton({ className }: { className?: string } = {}) {
  const { t } = useTranslation();
  const { source, target } = useLanguageSummary();
  const isNarrow = useWorkspaceStore((s) => s.isNarrow);
  const [open, setOpen] = React.useState(false);

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger render={<PillButton
          variant="ghost"
          aria-label={`${t("actionBar.language.title")}: ${target ? `${source}, ${t("actionBar.language.translate")}: ${target}` : source}`}
          className={cn("w-full min-w-0 max-w-60 select-none justify-end gap-1.5 pl-3 pr-2 font-normal", className)}
        >
          <span className="flex min-w-0 items-center gap-2 overflow-hidden">
            <span className="min-w-0 truncate">{source}</span>
            {target && (
              <>
                <ArrowRight aria-hidden="true" className="size-4 shrink-0 text-muted-foreground" />
                <span className="min-w-0 truncate">{target}</span>
              </>
            )}
          </span>
          <ChevronsUpDown aria-hidden="true" className="ml-auto size-3.5 shrink-0 text-muted-foreground" />
        </PillButton>} />
      <PopoverContent
        className="w-80 p-0"
        align="end"
        // Beside its row the list gets the whole height of the window.
        side={isNarrow ? "top" : "right"}
        aria-label={t("actionBar.language.title")}
      >
        <LanguageSelector />
      </PopoverContent>
    </Popover>
  );
}
