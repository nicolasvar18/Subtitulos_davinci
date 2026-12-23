import * as React from "react";
import { CircleHelp, Settings as SettingsIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { IconButton } from "@/components/kit";
import { HelpDialog } from "@/components/dialogs/help-dialog";
import { RemoveAppDialog } from "@/components/dialogs/remove-app-dialog";
import { SettingsDialog } from "@/components/dialogs/settings-dialog";

export function SettingsActions() {
  const { t } = useTranslation();
  const [isRemoving, setIsRemoving] = React.useState(false);

  return (
    <>
      <HelpDialog trigger={
        <IconButton label={t("settings.help")}>
          <CircleHelp className="size-4" aria-hidden="true" />
        </IconButton>
      } />
      <SettingsDialog
        trigger={
          <IconButton label={t("settings.title")}>
            <SettingsIcon className="size-4" aria-hidden="true" />
          </IconButton>
        }
        onRemove={() => setIsRemoving(true)}
      />
      <RemoveAppDialog open={isRemoving} onOpenChange={setIsRemoving} />
    </>
  );
}
