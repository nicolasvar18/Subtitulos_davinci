import * as React from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { toast } from "@ui-sdk/react/toast";
import { useTranslation } from "react-i18next";
import { cancelModelsImport, importModelsFolder, missingModels, type MissingModel } from "@/api/local-api";
import { ModelDownloadDialog } from "@/components/dialogs/model-download-dialog";
import { useErrorDialog } from "@/contexts/ErrorDialogContext";
import { useModels } from "@/contexts/ModelsContext";
import { isCancellation } from "@/lib/error-codes";
import { explainError } from "@/lib/explain-error";
import { modelNameById } from "@/lib/models";
import type { EnsureModelsRequest } from "@/types";

interface ModelDownloadContextValue {
  /**
   * Ask the user before a run downloads what it needs. Returns the request to
   * send to `ensure_models`, or null when they don't want the download.
   */
  requestModels: (request: EnsureModelsRequest) => Promise<EnsureModelsRequest | null>;
  /** Let the user pick a folder with models and install the ones in it. */
  importFromFolder: () => Promise<void>;
  /** Models already copied stay. */
  cancelImport: () => Promise<void>;
  /** Percent of the folder done, or null while nothing is being imported. */
  importProgress: number | null;
}

const ModelDownloadContext = React.createContext<ModelDownloadContextValue | null>(null);

interface Pending {
  request: EnsureModelsRequest;
  missing: MissingModel[];
  answer: (request: EnsureModelsRequest | null) => void;
}

export function ModelDownloadProvider({ children }: { children: React.ReactNode }) {
  const { t } = useTranslation();
  const { showError } = useErrorDialog();
  const { checkDownloadedModels } = useModels();
  const [pending, setPending] = React.useState<Pending | null>(null);
  const [importProgress, setImportProgress] = React.useState<number | null>(null);
  const pendingRef = React.useRef(pending);
  pendingRef.current = pending;

  const requestModels = React.useCallback(async (request: EnsureModelsRequest) => {
    const missing = await missingModels(request);
    if (missing.length === 0) return { ...request, allowDownload: false };
    return new Promise<EnsureModelsRequest | null>((answer) => setPending({ request, missing, answer }));
  }, []);

  const answer = React.useCallback((request: EnsureModelsRequest | null) => {
    pendingRef.current?.answer(request);
    pendingRef.current = null;
    setPending(null);
  }, []);

  const importFromFolder = React.useCallback(async () => {
    const folder = await open({ directory: true, multiple: false, title: t("models.folder.import") });
    if (typeof folder !== "string") return;
    setImportProgress(0);
    try {
      const { imported, alreadyInstalled = [], skipped } = await importModelsFolder(folder, (percent) =>
        setImportProgress(Math.min(100, Math.max(0, percent))),
      );
      await checkDownloadedModels();
      const names = (ids: string[]) => ids.map((id) => modelNameById(id, t)).join(", ");
      const problems = skipped.map(({ file, reason }) => `${file}: ${t(`models.folder.reasons.${reason}`)}`);
      if (imported.length > 0) {
        toast.success(t("models.folder.imported", { count: imported.length }), {
          description: [names(imported), ...problems].join("\n"),
          duration: problems.length ? Infinity : undefined,
        });
      } else if (alreadyInstalled.length > 0) {
        toast.info(t("models.folder.alreadyInstalled"), { description: names(alreadyInstalled) });
      } else {
        showError({
          title: t("models.folder.nothingFound.title"),
          message: t("models.folder.nothingFound.message"),
          detail: problems.join("\n") || undefined,
          reportable: false,
        });
      }

      // The run that asked can start as soon as nothing is missing.
      const waiting = pendingRef.current;
      if (waiting) {
        const missing = await missingModels(waiting.request);
        if (missing.length === 0) answer({ ...waiting.request, allowDownload: false });
        else setPending({ ...waiting, missing });
      }
    } catch (error) {
      await checkDownloadedModels();
      if (isCancellation(error)) return;
      console.error("Importing models failed:", error);
      showError(explainError(error, t, t("models.folder.failed")));
    } finally {
      setImportProgress(null);
    }
  }, [answer, checkDownloadedModels, showError, t]);

  const cancelImport = React.useCallback(async () => {
    try {
      await cancelModelsImport();
    } catch (error) {
      console.error("Stopping the import failed:", error);
    }
  }, []);

  const value = React.useMemo(
    () => ({ requestModels, importFromFolder, cancelImport, importProgress }),
    [requestModels, importFromFolder, cancelImport, importProgress],
  );

  return (
    <ModelDownloadContext.Provider value={value}>
      {children}
      <ModelDownloadDialog
        missing={pending?.missing ?? null}
        importProgress={importProgress}
        onCancelImport={() => void cancelImport()}
        onAllow={() => pending && answer({ ...pending.request, allowDownload: true })}
        onDecline={() => answer(null)}
        onImport={() => void importFromFolder()}
      />
    </ModelDownloadContext.Provider>
  );
}

export function useModelDownloads(): ModelDownloadContextValue {
  const value = React.useContext(ModelDownloadContext);
  if (!value) throw new Error("useModelDownloads must be used within a ModelDownloadProvider");
  return value;
}
