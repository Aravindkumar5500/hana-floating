/** @vitest-environment jsdom */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DEFAULT_SETTINGS,
  getByokKeyStatus,
  getLastByokMigrationStatus,
  readSettings,
  removeByokKey,
  writeSettings,
} from "./settings";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

const tauriWindow = window as unknown as { __TAURI_INTERNALS__?: Record<string, unknown> };

afterEach(() => {
  localStorage.clear();
  delete tauriWindow.__TAURI_INTERNALS__;
  invokeMock.mockReset();
});

describe("browser preference persistence", () => {
  it("writes and restores the local preference object without byokKeys", async () => {
    const value = { ...DEFAULT_SETTINGS, scale: 115, motion: "reduced" as const, position: { x: 40, y: 90 } };
    await writeSettings({ ...value, byokKeys: { gemini: "must-not-persist" } } as never);
    const raw = localStorage.getItem("terminal-buddy.preferences.v1") ?? "";
    expect(raw).not.toContain("must-not-persist");
    expect(raw).not.toContain("byokKeys");
    await expect(readSettings()).resolves.toEqual(value);
  });

  it("reports secure storage as unavailable in browser mode", async () => {
    const status = await getByokKeyStatus();
    expect(status.gemini.available).toBe(false);
    expect(status.gemini.configured).toBe(false);
    expect(status.gemini.error).toMatch(/unavailable/i);
  });

  it("preserves legacy localStorage byokKeys (no silent discard) and reports migration status", async () => {
    localStorage.setItem(
      "terminal-buddy.preferences.v1",
      JSON.stringify({ aiProvider: "gemini", byokKeys: { gemini: "legacy-browser-key" }, scale: 100 }),
    );

    const loaded = await readSettings();
    expect(loaded.aiProvider).toBe("gemini");
    // Legacy secret is not exposed in normalized settings shape.
    expect("byokKeys" in (loaded as unknown as Record<string, unknown>)).toBe(false);

    const status = getLastByokMigrationStatus();
    expect(status.browserLegacyPresent).toBe(true);
    expect(status.storageUnavailable).toBe(true);
    expect(status.pendingProviders).toContain("gemini");

    // Raw storage still contains the legacy key (not silently discarded).
    const raw = localStorage.getItem("terminal-buddy.preferences.v1") ?? "";
    expect(raw).toContain("legacy-browser-key");

    // A normal settings write must not discard the unresolved legacy key.
    await writeSettings({ ...loaded, scale: 105 });
    const rawAfterWrite = localStorage.getItem("terminal-buddy.preferences.v1") ?? "";
    expect(rawAfterWrite).toContain("legacy-browser-key");

    // Explicit dismissal removes only the targeted legacy key.
    await removeByokKey("gemini");
    const rawAfterDismiss = localStorage.getItem("terminal-buddy.preferences.v1") ?? "";
    expect(rawAfterDismiss).not.toContain("legacy-browser-key");
  });
});

describe("desktop BYOK status parsing", () => {
  beforeEach(() => {
    tauriWindow.__TAURI_INTERNALS__ = {};
  });

  it("treats missing provider status as unavailable, not available", async () => {
    invokeMock.mockResolvedValue({ gemini: { configured: false, available: true } });
    const status = await getByokKeyStatus();
    expect(status.gemini).toEqual({ configured: false, available: true });
    for (const provider of ["groq", "openrouter"] as const) {
      expect(status[provider].available).toBe(false);
      expect(status[provider].configured).toBe(false);
      expect(status[provider].error).toMatch(/unavailable/i);
    }
  });

  it("treats malformed provider status fields as unavailable", async () => {
    invokeMock.mockResolvedValue({
      gemini: { configured: true },
      groq: { configured: true, available: "yes" },
      openrouter: null,
    });
    const status = await getByokKeyStatus();
    for (const provider of ["gemini", "groq", "openrouter"] as const) {
      expect(status[provider].available).toBe(false);
      expect(status[provider].configured).toBe(false);
      expect(status[provider].error).toMatch(/unavailable/i);
    }
  });
});
