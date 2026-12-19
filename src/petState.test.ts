import { describe, expect, it } from "vitest";
import { transition, petStateToClip, REQUIRED_CLIPS } from "./petState";

describe("pet state contract", () => {
  it("loads into startup and idle", () => {
    expect(transition("loading", "LOADED")).toBe("startup");
    expect(transition("startup", "TIMEOUT")).toBe("idle");
  });

  it("supports wave, thinking, speaking, and drag/land transitions", () => {
    expect(transition("idle", "GREET")).toBe("wave");
    expect(transition("idle", "THINK_START")).toBe("thinking");
    expect(transition("thinking", "SPEAK_START")).toBe("speaking");
    expect(transition("speaking", "TIMEOUT")).toBe("idle");
    expect(transition("thinking", "STOP_ACTION")).toBe("idle");
    expect(transition("idle", "DRAG_START")).toBe("dragging");
    expect(transition("dragging", "DRAG_END")).toBe("land");
    expect(transition("land", "TIMEOUT")).toBe("idle");
  });

  it("ignores greet/think/speak while dragging", () => {
    expect(transition("dragging", "GREET")).toBe("dragging");
    expect(transition("dragging", "THINK_START")).toBe("dragging");
    expect(transition("dragging", "SPEAK_START")).toBe("dragging");
  });

  it("falls back on load or WebGL failure and stays sticky on drag/greet", () => {
    expect(transition("loading", "LOAD_FAILED")).toBe("fallback");
    expect(transition("fallback", "GREET")).toBe("fallback");
    expect(transition("fallback", "DRAG_START")).toBe("fallback");
    expect(transition("fallback", "DRAG_END")).toBe("fallback");
  });

  it("maps active states to required GLB clip names", () => {
    expect(petStateToClip("thinking")).toBe("Thinking");
    expect(petStateToClip("speaking")).toBe("Speaking");
    expect(REQUIRED_CLIPS).toContain("Thinking");
    expect(REQUIRED_CLIPS).toContain("Speaking");
    expect(REQUIRED_CLIPS).toHaveLength(8);
  });
});
