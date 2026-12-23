import * as React from "react"
import { invoke } from "@tauri-apps/api/core"
import { getVersion } from "@tauri-apps/api/app"
import { writeText } from "@tauri-apps/plugin-clipboard-manager"
import { arch, platform, version } from "@tauri-apps/plugin-os"
import { AlertCircle, Check, Copy, FolderOpen } from "lucide-react"
import { useTranslation } from "react-i18next"

import { PillButton, AlertDialog, AlertDialogAction, AlertDialogContent, AlertDialogDescription, DialogActions, DialogHeader, AlertDialogTitle } from "@/components/kit"
import { buildDiagnostic } from "@/lib/diagnostic"
import { withImportedModels } from "@/lib/models"
import { useConnectionStore } from "@/stores/connection-store"
import { useSettingsStore } from "@/stores/settings-store"

interface ErrorReportDialogProps {
  open: boolean
  onClose: () => void
  title: string
  message: string
  detail?: string
  code?: string | null
  reportable?: boolean
}

function resolveFact(): string | undefined {
  const { resolve, resolveVersion, isStudio } = useConnectionStore.getState()
  const edition = isStudio === null ? "" : isStudio ? "Studio" : "Free"
  return [resolveVersion, edition, `(${resolve})`].filter(Boolean).join(" ")
}

function selectedModelId(): string | undefined {
  const { importedModels, model } = useSettingsStore.getState()
  const selected = withImportedModels(importedModels)[model]
  // The name of an imported model is the user's own.
  return selected?.importedPath ? "imported" : selected?.value
}

/** Everything that helps to find a problem, without file paths. */
async function collectDiagnostic(error: { title: string; message: string; detail?: string; code?: string | null }) {
  const [appVersion, logs] = await Promise.all([
    getVersion().catch(() => undefined),
    invoke<string>("get_backend_logs").catch((reason) => `Could not read the log: ${reason}`),
  ])
  return buildDiagnostic({
    ...error,
    appVersion,
    os: `${platform()} ${version()} ${arch()}`,
    resolve: resolveFact(),
    model: selectedModelId(),
    logs,
    time: new Date().toISOString(),
  })
}

/**
 * Says what happened and what to do about it. The technical text is folded
 * away, and the diagnostic is copied for the user to paste where they ask for
 * help: nothing is sent anywhere.
 */
export function ErrorReportDialog({
  open,
  onClose,
  title,
  message,
  detail,
  code,
  reportable = true,
}: ErrorReportDialogProps) {
  const { t } = useTranslation()
  const [copied, setCopied] = React.useState<"no" | "yes" | "failed">("no")
  const [logsFailed, setLogsFailed] = React.useState(false)
  const [prevOpen, setPrevOpen] = React.useState(open)
  if (open !== prevOpen) {
    setPrevOpen(open)
    if (open) {
      setCopied("no")
      setLogsFailed(false)
    }
  }

  const copyDiagnostic = async () => {
    try {
      await writeText(await collectDiagnostic({ title, message, detail, code }))
      setCopied("yes")
    } catch (error) {
      console.error("Copying the diagnostic failed:", error)
      setCopied("failed")
    }
  }

  const openLogs = async () => {
    try {
      await invoke("open_log_dir")
    } catch (error) {
      console.error("Opening the logs folder failed:", error)
      setLogsFailed(true)
    }
  }

  const status = logsFailed
    ? t("errorDialog.logsFailed")
    : copied === "yes"
      ? t("errorDialog.copiedHint")
      : copied === "failed"
        ? t("errorDialog.copyFailed")
        : ""

  return (
    <AlertDialog open={open} onOpenChange={(o) => !o && onClose()}>
      <AlertDialogContent className="error-report-dialog">
        <DialogHeader>
          <AlertDialogTitle className="flex items-center gap-2">
            <AlertCircle className="size-6 shrink-0 text-red-500" aria-hidden="true" />
            {title}
          </AlertDialogTitle>
          <AlertDialogDescription className="error-report-dialog__message">
            {message}
            {reportable && !code && <span>{t("errorDialog.unknownHint")}</span>}
          </AlertDialogDescription>
        </DialogHeader>

        {detail && (
          <details className="error-report-dialog__details">
            <summary>{t("errorDialog.details")}</summary>
            <code tabIndex={0}>{detail}</code>
          </details>
        )}

        {reportable && (
          <p role="status" className="min-h-4 text-xs text-muted-foreground">{status}</p>
        )}

        <DialogActions>
          {reportable && (
            <>
              <PillButton variant="outline" onClick={() => void openLogs()} className="me-auto">
                <FolderOpen className="size-4" aria-hidden="true" />
                {t("errorDialog.openLogs")}
              </PillButton>
              <PillButton variant="outline" onClick={() => void copyDiagnostic()}>
                {copied === "yes" ? <Check className="size-4" aria-hidden="true" /> : <Copy className="size-4" aria-hidden="true" />}
                {copied === "yes" ? t("errorDialog.copied") : t("errorDialog.copyDiagnostic")}
              </PillButton>
            </>
          )}
          <AlertDialogAction>{t("common.close")}</AlertDialogAction>
        </DialogActions>
      </AlertDialogContent>
    </AlertDialog>
  )
}
