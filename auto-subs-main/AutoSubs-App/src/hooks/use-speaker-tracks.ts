import { useIntegration } from "@/contexts/IntegrationContext";
import { useConnectionStore } from "@/stores/connection-store";
import { useSettingsStore } from "@/stores/settings-store";

/** Whether speakers can have their own track: only as Text+ titles on an open Resolve timeline. */
export function useSpeakerTracks(): boolean {
  const { selectedIntegration } = useIntegration();
  const isConnected = useConnectionStore((s) => s.resolve === "connected");
  const isTextPlus = useSettingsStore((s) => s.insertMode === "textplus");
  return selectedIntegration === "davinci" && isConnected && isTextPlus;
}
