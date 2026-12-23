import { useTranslation } from "react-i18next";
import { PillButton, Progress } from "@/components/kit";
import { cn } from "@/lib/utils";

/** Copying models out of a folder: how far it is, and a way to stop it. */
export function FolderImportProgress({ percent, onCancel, className }: {
  percent: number;
  onCancel: () => void;
  className?: string;
}) {
  const { t } = useTranslation();
  const label = t("models.folder.importing");
  return (
    <div className={cn("flex items-center gap-3 text-xs", className)}>
      <span className="shrink-0 text-muted-foreground">{label}</span>
      <Progress value={percent} aria-label={label} className="min-w-0 flex-1" />
      <span className="w-9 shrink-0 text-end font-mono tabular-nums text-muted-foreground">
        {t("modelStatus.downloadProgress", { progress: Math.round(percent) })}
      </span>
      <PillButton size="sm" variant="ghost" onClick={onCancel}>{t("common.cancel")}</PillButton>
    </div>
  );
}
