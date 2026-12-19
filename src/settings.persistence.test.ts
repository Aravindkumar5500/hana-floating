/** @vitest-environment jsdom */
import { afterEach, describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, readSettings, writeSettings } from "./settings";

afterEach(() => localStorage.clear());

describe("browser preference persistence", () => {
  it("writes and restores the local preference object", async () => {
    const value = { ...DEFAULT_SETTINGS, scale: 115, motion: "reduced" as const, position: { x: 40, y: 90 } };
    await writeSettings(value);
    await expect(readSettings()).resolves.toEqual(value);
  });
});
