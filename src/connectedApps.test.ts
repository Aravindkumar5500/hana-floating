import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import { disconnectConnectedApp, getConnectedAppHealth, listConnectedApps } from "./connectedApps";

describe("connectedApps", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("returns safe browser fallback when not in Tauri", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window = {};
    const apps = await listConnectedApps();
    expect(apps).toHaveLength(1);
    expect(apps[0].id).toBe("google");
    expect(apps[0].state).toBe("disconnected");
    expect(apps[0].health).toBe("unavailable");
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("queries registry and routes disconnect through guarded backend command", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window = {
      __TAURI_INTERNALS__: {},
    };
    invokeMock.mockResolvedValueOnce([
      {
        id: "google",
        displayName: "Google (Read-Only)",
        description: "desc",
        state: "connected",
        health: "healthy",
        scopes: ["gmail.readonly", "calendar.readonly"],
        tools: ["google_sync_readonly"],
        credentialRef: "keyring:dev.hana.terminalbuddy.google/oauth-readonly-token",
        accountHint: "123.apps.googleusercontent.com",
        message: "Connected",
      },
    ]);

    const apps = await listConnectedApps();
    expect(invokeMock).toHaveBeenCalledWith("list_connected_apps");
    expect(apps[0].health).toBe("healthy");

    invokeMock.mockResolvedValueOnce(apps[0]);
    const health = await getConnectedAppHealth("google");
    expect(invokeMock).toHaveBeenCalledWith("get_connected_app_health", { appId: "google" });
    expect(health.state).toBe("connected");

    invokeMock.mockResolvedValueOnce("Disconnected Google read-only access.");
    const res = await disconnectConnectedApp("google");
    expect(res).toContain("Disconnected");
    expect(invokeMock).toHaveBeenCalledWith(
      "disconnect_connected_app",
      expect.objectContaining({
        appId: "google",
        executionId: expect.stringMatching(/^exec_/),
        approvalId: null,
      }),
    );
  });
});
