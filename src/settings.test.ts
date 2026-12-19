import { describe, expect, it } from "vitest";
import {
  DEFAULT_SETTINGS,
  applyMigrationCleanupToCurrent,
  migrateLegacyByokKeys,
  normalizeSettings,
  shouldReduceMotion,
} from "./settings";

describe("local preferences", () => {
  it("uses clean defaults", () => expect(normalizeSettings(null)).toEqual(DEFAULT_SETTINGS));
  it("clamps size and rejects invalid preferences", () => expect(normalizeSettings({ scale: 180, motion: "fast" as never, launchAtLogin: true })).toMatchObject({ scale: 120, motion: "system", launchAtLogin: true, position: null }));
  it("preserves position and supported motion", () => expect(normalizeSettings({ scale: 90, motion: "reduced", launchAtLogin: false, position: { x: -20, y: 50 } })).toMatchObject({ scale: 90, motion: "reduced", position: { x: -20, y: 50 } }));
  it("honors reduced motion and system preference", () => { expect(shouldReduceMotion("reduced", false)).toBe(true); expect(shouldReduceMotion("full", true)).toBe(false); expect(shouldReduceMotion("system", true)).toBe(true); });
  it("rejects SSRF-style Ollama URLs", () => {
    expect(normalizeSettings({ ollamaUrl: "http://localhost.evil.com:11434" }).ollamaUrl).toBe("http://127.0.0.1:11434");
    expect(normalizeSettings({ ollamaUrl: "http://127.0.0.1@evil.com:11434" }).ollamaUrl).toBe("http://127.0.0.1:11434");
    expect(normalizeSettings({ ollamaUrl: "http://localhost:11434/" }).ollamaUrl).toBe("http://localhost:11434");
  });

  it("never includes legacy byokKeys in normalized settings", () => {
    const normalized = normalizeSettings({
      aiProvider: "gemini",
      byokKeys: { gemini: "secret-should-be-stripped" },
    } as never);
    expect("byokKeys" in normalized).toBe(false);
    expect(JSON.stringify(normalized)).not.toContain("secret-should-be-stripped");
  });

  it("migrates confirmed keys and preserves failed keys", async () => {
    const raw = {
      aiProvider: "gemini",
      byokKeys: {
        gemini: "legacy-gem",
        groq: "legacy-groq",
        openrouter: "legacy-or",
      },
    };
    const res = await migrateLegacyByokKeys(raw, async () => ({
      migrated: ["groq"],
      skippedExisting: ["gemini"],
      conflicts: [],
      failed: ["openrouter"],
    }));
    expect(res.changed).toBe(true);
    expect(res.remainingFailed).toEqual(["openrouter"]);
    expect(res.conflicts).toEqual([]);
    expect(res.cleaned.aiProvider).toBe("gemini");
    expect(res.cleaned.byokKeys).toEqual({ openrouter: "legacy-or" });
  });

  it("does not discard conflicting legacy key when existing credential differs", async () => {
    const raw = { byokKeys: { gemini: "legacy-gem" } };
    const res = await migrateLegacyByokKeys(raw, async () => ({
      migrated: [],
      skippedExisting: [],
      conflicts: ["gemini"],
      failed: [],
    }));
    expect(res.changed).toBe(false);
    expect(res.conflicts).toEqual(["gemini"]);
    expect(res.remainingFailed).toEqual([]);
    expect(res.cleaned.byokKeys).toEqual({ gemini: "legacy-gem" });
  });

  it("does not discard legacy key when migration reports storage failure", async () => {
    const raw = { byokKeys: { groq: "legacy-groq" } };
    const res = await migrateLegacyByokKeys(raw, async () => ({
      migrated: [],
      skippedExisting: [],
      conflicts: [],
      failed: ["groq"],
    }));
    expect(res.changed).toBe(false);
    expect(res.remainingFailed).toEqual(["groq"]);
    expect(res.cleaned.byokKeys).toEqual({ groq: "legacy-groq" });
  });

  it("removes byokKeys completely when all keys migrate or already exist", async () => {
    const raw = { aiProvider: "groq", byokKeys: { groq: "legacy-groq" } };
    const res = await migrateLegacyByokKeys(raw, async () => ({
      migrated: ["groq"],
      skippedExisting: [],
      conflicts: [],
      failed: [],
    }));
    expect(res.changed).toBe(true);
    expect(res.remainingFailed).toEqual([]);
    expect(res.conflicts).toEqual([]);
    expect("byokKeys" in res.cleaned).toBe(false);

    // Repeating on already-cleaned settings is a no-op.
    const repeat = await migrateLegacyByokKeys(res.cleaned, async () => {
      throw new Error("should not be called");
    });
    expect(repeat.changed).toBe(false);
    expect(repeat.remainingFailed).toEqual([]);
    expect(repeat.conflicts).toEqual([]);
  });

  it("preserves all legacy keys if migration throws", async () => {
    const raw = { aiProvider: "gemini", byokKeys: { gemini: "keep-me" } };
    const res = await migrateLegacyByokKeys(raw, async () => {
      throw new Error("Credential Manager unavailable");
    });
    expect(res.changed).toBe(false);
    expect(res.remainingFailed).toEqual(["gemini"]);
    expect(res.conflicts).toEqual([]);
    expect(res.cleaned.byokKeys).toEqual({ gemini: "keep-me" });
  });

  it("cleanup preserves concurrent preference edits and modified legacy keys", () => {
    const currentRaw = {
      aiProvider: "ollama",
      scale: 120,
      byokKeys: {
        gemini: "legacy-gem",
        groq: "updated-groq",
      },
    };
    const { next, changed } = applyMigrationCleanupToCurrent(
      currentRaw,
      { gemini: "legacy-gem", groq: "old-groq" },
      new Set(["gemini", "groq"]),
    );
    expect(changed).toBe(true);
    expect(next.aiProvider).toBe("ollama");
    expect(next.scale).toBe(120);
    expect(next.byokKeys).toEqual({ groq: "updated-groq" });
  });
});
