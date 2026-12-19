import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, normalizeSettings, readSettings, shouldReduceMotion, writeSettings } from "./settings";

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
});

