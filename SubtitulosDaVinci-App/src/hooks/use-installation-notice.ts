import * as React from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "@ui-sdk/react/toast";
import i18n from "@/i18n";

/** Says when the app was opened from a place it can't stay in, such as its disk image. */
export function useInstallationNotice() {
  React.useEffect(() => {
    invoke<"move_to_applications" | null>("installation_notice")
      .then((notice) => {
        if (notice !== "move_to_applications") return;
        toast.warning(i18n.t("installation.move.title"), {
          id: "installation",
          description: i18n.t("installation.move.message"),
          duration: Infinity,
        });
      })
      .catch((error) => console.error("Reading where the app is failed:", error));
  }, []);
}
