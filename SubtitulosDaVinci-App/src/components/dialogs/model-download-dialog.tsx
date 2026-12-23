import { Download, ExternalLink, FolderInput } from "lucide-react";
import { useTranslation } from "react-i18next";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
  Badge,
  DialogActions,
  DialogHeader,
  PillButton,
} from "@/components/kit";
import { FolderImportProgress } from "@/components/shared/folder-import-progress";
import type { MissingModel } from "@/api/local-api";
import { formatSize } from "@/lib/format-size";
import { modelNameById } from "@/lib/models";

interface ModelDownloadDialogProps {
  /** What the run needs and this computer doesn't have. Null hides the dialog. */
  missing: MissingModel[] | null;
  /** Percent of a folder import, or null while there is none. */
  importProgress: number | null;
  onAllow: () => void;
  onDecline: () => void;
  onImport: () => void;
  onCancelImport: () => void;
}

/** "huggingface.co/owner/name" for the page a model comes from. */
function sourceName(source: string): string {
  try {
    const url = new URL(source);
    return `${url.host}/${url.pathname.split("/").filter(Boolean).slice(0, 2).join("/")}`;
  } catch {
    return source;
  }
}

function SourceLink({ url, children }: { url: string; children: string }) {
  return (
    <button
      type="button"
      onClick={() => void openUrl(url)}
      className="inline-flex max-w-full items-center gap-1 rounded-[6px] text-start text-[hsl(var(--action))] underline underline-offset-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[hsl(var(--signal))] dark:text-[hsl(258_90%_76%)]"
    >
      <span className="min-w-0 break-all">{children}</span>
      <ExternalLink size={11} aria-hidden="true" className="shrink-0" />
    </button>
  );
}

/**
 * Asks before anything is downloaded: which models, how big they are, where
 * they come from and under which licence.
 */
export function ModelDownloadDialog({
  missing,
  importProgress,
  onAllow,
  onDecline,
  onImport,
  onCancelImport,
}: ModelDownloadDialogProps) {
  const { t, i18n } = useTranslation();
  const importing = importProgress !== null;
  const models = missing ?? [];
  const total = models.reduce((sum, model) => sum + model.sizeBytes, 0);
  const totalText = formatSize(total, i18n.language);

  return (
    <AlertDialog open={missing !== null} onOpenChange={(open) => !open && onDecline()}>
      <AlertDialogContent className="max-w-[520px]" data-region="model-download">
        <DialogHeader>
          <AlertDialogTitle>{t("models.download.title")}</AlertDialogTitle>
          <AlertDialogDescription>{t("models.download.message")}</AlertDialogDescription>
        </DialogHeader>

        <ul className="flex flex-col divide-y rounded-[18px] border bg-slab px-4">
          {models.map((model) => (
            <li key={model.id} className="flex items-start gap-4 py-3 text-[13px]">
              <span className="flex min-w-0 flex-1 flex-col gap-1">
                <span className="flex flex-wrap items-center gap-2 font-medium">
                  {modelNameById(model.id, t)}
                  {model.commercialUse === false && (
                    <Badge tone="warning">{t("models.download.nonCommercial")}</Badge>
                  )}
                </span>
                <span className="flex flex-col items-start gap-0.5 text-xs text-muted-foreground">
                  <SourceLink url={model.source}>{sourceName(model.source)}</SourceLink>
                  {model.licenseUrl ? (
                    <SourceLink url={model.licenseUrl}>
                      {t("models.download.license", { license: model.license })}
                    </SourceLink>
                  ) : (
                    <span>{t("models.download.license", { license: model.license })}</span>
                  )}
                  {model.attribution && <span>{model.attribution}</span>}
                </span>
              </span>
              <span className="shrink-0 font-mono text-xs tabular-nums">{formatSize(model.sizeBytes, i18n.language)}</span>
            </li>
          ))}
          <li className="flex items-center justify-between gap-4 py-3 text-[13px] font-medium">
            <span>{t("models.download.total")}</span>
            <span className="font-mono text-xs tabular-nums">{totalText}</span>
          </li>
        </ul>

        <p className="text-xs leading-relaxed text-muted-foreground">{t("models.download.note")}</p>

        {importing && <FolderImportProgress percent={importProgress} onCancel={onCancelImport} />}

        <DialogActions>
          <PillButton onClick={onImport} disabled={importing} className="me-auto">
            <FolderInput size={14} aria-hidden="true" />
            {t("models.folder.import")}
          </PillButton>
          <AlertDialogCancel>{t("common.cancel")}</AlertDialogCancel>
          <AlertDialogAction onClick={onAllow} disabled={importing}>
            <Download size={14} aria-hidden="true" />
            {t("models.download.confirm", { size: totalText })}
          </AlertDialogAction>
        </DialogActions>
      </AlertDialogContent>
    </AlertDialog>
  );
}
