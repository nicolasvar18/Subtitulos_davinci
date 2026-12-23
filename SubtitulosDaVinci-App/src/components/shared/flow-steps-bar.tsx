import { Check, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Dot } from "@/components/kit";
import { useActiveEditor } from "@/components/shared/editor-picker";
import { useTranscriptionRun } from "@/contexts/TranscriptionRunContext";
import { useInserted } from "@/hooks/use-inserted";
import { flowSteps, type FlowStep } from "@/lib/flow-steps";
import { cn } from "@/lib/utils";
import { useInsertStore } from "@/stores/insert-store";
import { useOutputPanelStore } from "@/stores/output-panel-store";
import { useWorkspaceStore } from "@/stores/workspace-store";

/** The way from an open timeline to subtitles on it, and where the user is. */
export function FlowStepsBar() {
  const { audioInputMode } = useTranscriptionRun();
  const { active } = useActiveEditor();
  const view = useWorkspaceStore((s) => s.rightView);
  const outputOpen = useOutputPanelStore((s) => s.expanded && !s.closing);
  const isInserting = useInsertStore((s) => s.running !== null || s.ticket !== null);
  const { inserted } = useInserted();
  return (
    <FlowStepsBarView
      steps={flowSteps({
        mode: audioInputMode,
        connected: Boolean(active?.connected),
        view,
        preparing: outputOpen || isInserting,
        inserted: inserted && !isInserting,
      })}
    />
  );
}

/** The bar itself, fed plain data so the dev gallery can show it. */
export function FlowStepsBarView({ steps }: { steps: FlowStep[] }) {
  const { t } = useTranslation();
  return (
    <ol
      data-region="app-flow"
      aria-label={t("workspace.flow.label")}
      className="flex h-9 shrink-0 select-none items-center justify-center gap-1.5 border-t bg-background px-3 text-xs"
    >
      {steps.map(({ id, state }, index) => (
        <li
          key={id}
          aria-current={state === "current" ? "step" : undefined}
          className={cn(
            "flex min-w-0 items-center gap-1.5",
            state === "current" ? "font-medium text-foreground" : "text-muted-foreground",
          )}
        >
          {index > 0 && <ChevronRight aria-hidden="true" className="size-3 shrink-0 opacity-60 rtl:rotate-180" />}
          <span aria-hidden="true" className="flex size-3.5 shrink-0 items-center justify-center">
            {state === "done" ? (
              <Check className="size-3.5" />
            ) : (
              <Dot tone={state === "current" ? "signal" : "hollow"} />
            )}
          </span>
          {/* Only the current step keeps its name where five don't fit. */}
          <span className={cn("truncate", state !== "current" && "max-[460px]:sr-only")}>{t(`workspace.flow.${id}`)}</span>
          {state === "done" && <span className="sr-only">({t("workspace.flow.done")})</span>}
        </li>
      ))}
    </ol>
  );
}
