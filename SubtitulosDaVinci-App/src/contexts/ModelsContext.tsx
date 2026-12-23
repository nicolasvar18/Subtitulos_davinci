import React, { createContext, useContext, useState, useEffect, useMemo, useRef } from 'react';
import { Channel, invoke } from '@tauri-apps/api/core';
import { toast } from "@ui-sdk/react/toast";
import i18n from '@/i18n';
import { Model } from '@/types';
import { modelNameById, models, withImportedModels } from '@/lib/models';
import { isCancellation } from '@/lib/error-codes';
import { explainError } from '@/lib/explain-error';
import { useSettingsStore } from '@/stores/settings-store';

interface ModelsContextType {
  /** Built-in models, then imported ones; the `model` setting indexes this. */
  modelsState: Model[];
  downloadedModelValues: string[];
  setModelsState: (models: Model[]) => void;
  checkDownloadedModels: () => Promise<void>;
  handleDeleteModel: (modelValue: string) => Promise<void>;
  handleDownloadModel: (modelValue: string) => Promise<void>;
  /** Stops the download. What arrived is kept, and downloading again goes on from there. */
  cancelModelDownload: () => Promise<void>;
  downloadingModel: string | null;
  downloadProgress: number;
}

const ModelsContext = createContext<ModelsContextType | null>(null);

export function ModelsProvider({ children }: { children: React.ReactNode }) {
  const [builtInModels, setModelsState] = useState(models);
  const importedModels = useSettingsStore((s) => s.importedModels);
  const modelsState = useMemo(
    () => withImportedModels(importedModels, builtInModels),
    [importedModels, builtInModels],
  );
  const [downloadedModelValues, setDownloadedModelValues] = useState<string[]>([]);
  const [downloadingModel, setDownloadingModel] = useState<string | null>(null);
  const [downloadProgress, setDownloadProgress] = useState(0);
  const downloading = useRef(false);

  async function checkDownloadedModels() {
    // The backend command can fail transiently when invoked during window
    // startup. Retry so the on-device list does not start out empty.
    const maxAttempts = 3;
    for (let attempt = 1; ; attempt++) {
      try {
        const downloadedModels = await invoke("get_downloaded_models") as string[]
        console.log("Downloaded models:", downloadedModels)
        setDownloadedModelValues(downloadedModels)

        const updatedModels = models.map(model => ({
          ...model,
          isDownloaded: downloadedModels.some(downloadedModel =>
            downloadedModel === model.value
          )
        }))
        setModelsState(updatedModels)
        return
      } catch (error) {
        console.error(`Failed to check downloaded models (attempt ${attempt}/${maxAttempts}):`, error)
        if (attempt >= maxAttempts) return
        await new Promise(resolve => setTimeout(resolve, attempt * 1000))
      }
    }
  }

  // Initialize models on mount
  useEffect(() => {
    checkDownloadedModels();
  }, []);

  // Function to delete a model
  const handleDeleteModel = async (modelValue: string) => {
    try {
      const report = await invoke<{ deleted?: string[]; kept?: string[] } | null>('delete_model', { model: modelValue });
      // The automatic model leaves the parts the user also has on their own.
      if (report?.kept?.length) {
        toast.info(i18n.t('models.manage.partsKept.title'), {
          description: i18n.t('models.manage.partsKept.message', {
            models: report.kept.map((id) => modelNameById(id, i18n.t)).join(', '),
          }),
        });
      }
    } catch (error) {
      console.error(`Failed to delete model ${modelValue}:`, error);
      const { title, message } = explainError(error, i18n.t, i18n.t('models.manage.deleteFailed'));
      toast.error(title, { description: message });
    } finally {
      await checkDownloadedModels();
    }
  };

  const handleDownloadModel = async (modelValue: string) => {
    if (downloading.current) return;
    downloading.current = true;
    setDownloadingModel(modelValue);
    setDownloadProgress(0);
    try {
      const progress = new Channel<number>();
      progress.onmessage = (percent) => setDownloadProgress(Math.min(100, Math.max(0, percent)));
      await invoke('download_model', { model: modelValue, progress });
      await checkDownloadedModels();
    } catch (error) {
      if (isCancellation(error)) return;
      console.error(`Failed to download model ${modelValue}:`, error);
      const { title, message } = explainError(error, i18n.t, i18n.t('models.manage.downloadFailed'));
      toast.error(title, {
        description: message,
        duration: Infinity,
        action: { label: i18n.t('common.tryAgain'), onAction: () => void handleDownloadModel(modelValue) },
      });
    } finally {
      downloading.current = false;
      setDownloadingModel(null);
    }
  };

  const cancelModelDownload = async () => {
    if (!downloading.current) return;
    try {
      await invoke('cancel_transcription');
    } catch (error) {
      console.error('Failed to cancel the download:', error);
    }
  };

  return (
    <ModelsContext.Provider value={{
      modelsState,
      downloadedModelValues,
      setModelsState,
      checkDownloadedModels,
      handleDeleteModel,
      handleDownloadModel,
      cancelModelDownload,
      downloadingModel,
      downloadProgress,
    }}>
      {children}
    </ModelsContext.Provider>
  );
}

export const useModels = () => {
  const context = useContext(ModelsContext);
  if (!context) {
    throw new Error('useModels must be used within a ModelsProvider');
  }
  return context;
};
