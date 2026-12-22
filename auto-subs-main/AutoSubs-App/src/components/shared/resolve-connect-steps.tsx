import { useTranslation } from "react-i18next";
import { ScriptMenuPath } from "@/components/shared/menu-path";
import { NumberedStep, NumberedSteps } from "@/components/shared/numbered-steps";

/** How to connect DaVinci Resolve, once each time it is opened. */
export function ResolveConnectSteps({ className }: { className?: string }) {
  const { t } = useTranslation();
  return (
    <NumberedSteps className={className}>
      <NumberedStep number={1}>{t("workspace.editor.connect.steps.open")}</NumberedStep>
      <NumberedStep number={2}>
        {t("workspace.editor.connect.steps.menu")}
        <ScriptMenuPath className="mt-1" />
      </NumberedStep>
      <NumberedStep number={3}>{t("workspace.editor.connect.steps.back")}</NumberedStep>
    </NumberedSteps>
  );
}
