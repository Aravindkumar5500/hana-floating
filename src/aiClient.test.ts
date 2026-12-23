import { describe, expect, it } from "vitest";
import { buildDynamicTouchFallback, providerLabel } from "./aiClient";
import { assistantModeLabel, sanitizeUserError } from "./agentClient";

describe("aiClient & provider privacy", () => {
  it("hides provider identities in user-facing mode labels and touch fallbacks", () => {
    expect(assistantModeLabel("local")).toBe("Local Mode");
    expect(assistantModeLabel("ollama")).toBe("Connected AI");
    expect(assistantModeLabel("gemini")).toBe("Connected AI");
    expect(assistantModeLabel("groq")).toBe("Connected AI");
    expect(assistantModeLabel("openrouter")).toBe("Connected AI");

    const touch = buildDynamicTouchFallback("Mochi", "gemini", "");
    expect(touch.toLowerCase()).not.toContain("gemini");
    expect(touch.toLowerCase()).not.toContain("ollama");

    const safeErr = sanitizeUserError("Could not reach Ollama at http://127.0.0.1:11434");
    expect(safeErr.toLowerCase()).not.toContain("ollama");
    expect(safeErr).not.toContain("127.0.0.1");
  });

  it("retains providerLabel strictly for AI & Cost settings", () => {
    expect(providerLabel("ollama")).toBe("Ollama Local");
    expect(providerLabel("gemini")).toBe("Gemini Free");
  });
});
