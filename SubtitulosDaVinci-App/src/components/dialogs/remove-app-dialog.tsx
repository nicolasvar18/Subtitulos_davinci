import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import { CircleAlert, Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Dialog,
  DialogActions,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  Notice,
  PillButton,
  Row,
  Slab,
  Switch,
} from "@/components/kit";

type Step =
  | { name: "ask"; error?: string }
  | { name: "removing" }
  /** With what is still on the computer, one line for each. */
  | { name: "removed"; left: string[] };

interface RemoveAppDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

/** Takes away what the app put outside of itself, where no uninstaller does it. */
export function RemoveAppDialog({ open, onOpenChange }: RemoveAppDialogProps) {
  const { t } = useTranslation();
  const [documents, setDocuments] = React.useState(false);
  const [step, setStep] = React.useState<Step>({ name: "ask" });

  const remove = async () => {
    setStep({ name: "removing" });
    try {
      setStep({ name: "removed", left: await invoke<string[]>("remove_from_computer", { documents }) });
    } catch (error) {
      console.error("Removing the app failed:", error);
      setStep({ name: "ask", error: String(error) });
    }
  };

  return (
    <Dialog
      open={open}
      closeOnOutsidePress={false}
      // Once its files are gone, the only way on is to close the app.
      onOpenChange={(next) => step.name === "ask" && onOpenChange(next)}
    >
      <DialogContent closeButton={false} className="max-w-[440px]" data-region="remove-app">
        <DialogHeader>
          <DialogTitle>{t(step.name === "removed" ? "settings.remove.doneTitle" : "settings.remove.title")}</DialogTitle>
          <DialogDescription>
            {t(step.name === "removed" ? "settings.remove.done" : "settings.remove.description")}
          </DialogDescription>
        </DialogHeader>

        {step.name === "ask" && (
          <>
            <Slab className="rounded-2xl p-1 [&_.k-label]:font-sans [&_.k-label]:text-sm [&_.k-label]:normal-case [&_.k-label]:tracking-normal">
              <Row
                label={t("settings.remove.documents")}
                trailing={
                  <Switch
                    aria-label={t("settings.remove.documents")}
                    checked={documents}
                    onCheckedChange={setDocuments}
                  />
                }
              />
            </Slab>
            {step.error && (
              <Notice tone="destructive" icon={<CircleAlert />}>
                {t("settings.remove.failed")}: {step.error}
              </Notice>
            )}
          </>
        )}
        {step.name === "removing" && (
          <p role="status" className="flex items-center gap-2.5 text-[13px] text-muted-foreground">
            <Loader2 size={14} aria-hidden="true" className="k-spinner" />
            {t("settings.remove.running")}
          </p>
        )}
        {step.name === "removed" && step.left.length > 0 && (
          <Notice tone="warning" icon={<CircleAlert />}>
            {t("settings.remove.left")}
            <ul className="mt-1 select-text break-words">
              {step.left.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          </Notice>
        )}

        <DialogActions>
          {step.name === "ask" && (
            <>
              <PillButton onClick={() => onOpenChange(false)}>{t("common.cancel")}</PillButton>
              <PillButton variant="destructive" onClick={() => void remove()}>
                {t("settings.remove.confirm")}
              </PillButton>
            </>
          )}
          {step.name === "removed" && (
            <PillButton autoFocus variant="action" onClick={() => void invoke("finish_removal", { documents })}>
              {t("settings.remove.close")}
            </PillButton>
          )}
        </DialogActions>
      </DialogContent>
    </Dialog>
  );
}
