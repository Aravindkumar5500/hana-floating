import { invoke } from "@tauri-apps/api/core";
import { createExecutionId } from "./executionSafety";

export type AppConnectionState = "connected" | "disconnected" | "error";
export type AppHealthStatus = "healthy" | "degraded" | "unavailable";

export type ConnectedAppRecord = {
  id: string;
  displayName: string;
  description: string;
  state: AppConnectionState;
  health: AppHealthStatus;
  scopes: string[];
  tools: string[];
  credentialRef: string;
  accountHint: string | null;
  message: string | null;
};

export async function listConnectedApps(): Promise<ConnectedAppRecord[]> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return [
      {
        id: "google",
        displayName: "Google (Read-Only)",
        description: "Read-only unread Gmail metadata and next-24h Calendar events via local PKCE OAuth.",
        state: "disconnected",
        health: "unavailable",
        scopes: ["gmail.readonly", "calendar.readonly"],
        tools: ["google_sync_readonly", "google_connect", "google_disconnect"],
        credentialRef: "keyring:dev.hana.terminalbuddy.google/oauth-readonly-token",
        accountHint: null,
        message: "Desktop app required for connected apps.",
      },
    ];
  }
  return invoke<ConnectedAppRecord[]>("list_connected_apps");
}

export async function getConnectedAppHealth(appId: string): Promise<ConnectedAppRecord> {
  return invoke<ConnectedAppRecord>("get_connected_app_health", { appId });
}

export async function disconnectConnectedApp(appId: string): Promise<string> {
  return invoke<string>("disconnect_connected_app", {
    appId,
    executionId: createExecutionId(),
    approvalId: null,
  });
}
