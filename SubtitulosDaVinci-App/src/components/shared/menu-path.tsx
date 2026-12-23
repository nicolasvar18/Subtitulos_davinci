import * as React from "react";
import { ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";

/** The way through another program's menus, with the names it shows. */
export function MenuPath({ steps, className }: { steps: string[]; className?: string }) {
  return (
    <span className={cn("flex flex-wrap items-center gap-x-1 gap-y-0.5 font-medium text-foreground", className)}>
      {steps.map((step, index) => (
        <React.Fragment key={step}>
          {index > 0 && (
            <>
              <ChevronRight aria-hidden="true" className="size-3.5 shrink-0 text-muted-foreground rtl:rotate-180" />
              <span className="sr-only">, </span>
            </>
          )}
          <span>{step}</span>
        </React.Fragment>
      ))}
    </span>
  );
}

/**
 * A path through Resolve's menus. Resolve has its own language, so the English
 * names are always at hand too. Pass both lists; they are the same where the
 * app has no checked names for its language.
 */
function ResolveMenuPath({ steps, english, className }: { steps: string[]; english: string[]; className?: string }) {
  const { t, i18n } = useTranslation();
  const isEnglish = steps[0] === english[0];
  return (
    <span className={cn("flex flex-col gap-1", className)}>
      <MenuPath steps={steps} />
      {i18n.language !== "en" && (
        <span className="text-xs text-muted-foreground">
          {isEnglish ? t("resolveMenu.namesInEnglish") : t("resolveMenu.inEnglish", { path: english.join(" > ") })}
        </span>
      )}
    </span>
  );
}

/** Where Resolve keeps the script that connects it to the app. */
export function ScriptMenuPath({ className }: { className?: string }) {
  const { t } = useTranslation();
  return (
    <ResolveMenuPath
      steps={[t("resolveMenu.workspace"), t("resolveMenu.scripts"), "SubtitulosDaVinci"]}
      english={["Workspace", "Scripts", "SubtitulosDaVinci"]}
      className={className}
    />
  );
}

/** What to choose in the menu of the subtitle clip to put it on the timeline. */
export function InsertSubtitlesMenuPath({ className }: { className?: string }) {
  const { t } = useTranslation();
  return (
    <ResolveMenuPath
      steps={[t("resolveMenu.insertSelected"), t("resolveMenu.usingTimecode")]}
      english={["Insert Selected Subtitles to...", "Timeline Using Timecode"]}
      className={className}
    />
  );
}
