import * as React from "react"
import { Loader2, X } from "lucide-react"
import { useTranslation } from "react-i18next"
import { Progress as SdkProgress, ProgressIndicator, ProgressTrack } from "@ui-sdk/react/progress"
import { Toast, ToastAction, ToastClose, ToastDescription, ToastRegion, ToastTitle } from "@ui-sdk/react/toast"
import { cn } from "@/lib/utils"

/* ---------- Spinner ---------- */

function Spinner({ size = 16, className, label }: { size?: number; className?: string; label?: string }) {
  const { t } = useTranslation()
  return <Loader2 role="status" aria-label={label ?? t("common.loading")} size={size} className={cn("k-spinner", className)} />
}

/* ---------- Progress ---------- */

interface ProgressProps {
  /** 0 to `max`. Null shows an indeterminate bar. */
  value?: number | null
  max?: number
  className?: string
  "aria-label"?: string
}

/** A thin bar filling in the signal blue. */
function Progress({ value, max = 100, className, "aria-label": ariaLabel }: ProgressProps) {
  return (
    <SdkProgress value={value ?? null} max={max} aria-label={ariaLabel} className={cn("k-progress", className)}>
      <ProgressTrack className="k-progress-track">
        <ProgressIndicator className="k-progress-fill" />
      </ProgressTrack>
    </SdkProgress>
  )
}

/* ---------- Badge ---------- */

interface BadgeProps extends React.HTMLAttributes<HTMLSpanElement> {
  tone?: "default" | "ink" | "signal" | "warning" | "destructive"
}

/** A small mono tag for states like "Installed" or "New". */
function Badge({ tone = "default", className, ...props }: BadgeProps) {
  return <span data-tone={tone === "default" ? undefined : tone} className={cn("k-badge", className)} {...props} />
}

/* ---------- Notice ---------- */

interface NoticeProps extends React.HTMLAttributes<HTMLDivElement> {
  icon?: React.ReactNode
  tone?: "default" | "warning" | "destructive"
}

/** An inline message inside a panel or dialog, with an optional icon. */
function Notice({ icon, tone = "default", className, children, ...props }: NoticeProps) {
  return (
    <div
      role={tone === "destructive" ? "alert" : "status"}
      data-tone={tone === "default" ? undefined : tone}
      className={cn("k-notice", className)}
      {...props}
    >
      {icon && (
        <span className="k-notice-icon" aria-hidden="true">
          {icon}
        </span>
      )}
      <div className="min-w-0 flex-1">{children}</div>
    </div>
  )
}

/* ---------- Toaster ---------- */

/** Shows `toast()` calls from `@ui-sdk/react/toast`. Render it once, at the root. */
function Toaster() {
  const { t } = useTranslation()
  return (
    <ToastRegion side="bottom" align="end" aria-label={t("common.notifications")} className="k-toasts">
      {(item) => (
        <Toast>
          <ToastTitle />
          <ToastDescription />
          <ToastAction className="k-btn" data-variant="outline" data-size="sm" />
          {item.duration === Infinity && (
            <ToastClose aria-label={t("common.close")} data-variant="bare" data-size="xs" className="k-icon-btn">
              <X size={12} aria-hidden="true" />
            </ToastClose>
          )}
        </Toast>
      )}
    </ToastRegion>
  )
}

export { Spinner, Progress, Badge, Notice, Toaster }
