import { describe, expect, it } from "vitest";
import { buildDeterministicPlan, executeReadStep, parseReminderMinutes } from "./museAgent";
import { DEFAULT_SETTINGS } from "./settings";

describe("Muse autonomous goal engine", () => {
  it("parses reminder durations in minutes and hours", () => {
    expect(parseReminderMinutes("Remind me in 15 min to stretch")).toEqual({
      minutes: 15,
      message: "stretch",
    });
    expect(parseReminderMinutes("remind me in 2 hours about release")).toEqual({
      minutes: 120,
      message: "release",
    });
  });

  it("plans approval-gated write steps after read-only steps", () => {
    const steps = buildDeterministicPlan("Review my notes and save a weekly plan", false);
    expect(steps.some((s) => s.kind === "search_notes" && !s.requiresApproval)).toBe(true);
    expect(steps.some((s) => s.kind === "summarize" && !s.requiresApproval)).toBe(true);
    expect(steps.some((s) => s.kind === "create_note" && s.requiresApproval)).toBe(true);
  });

  it("executes read-only note search autonomously", async () => {
    const steps = buildDeterministicPlan("Review my notes about sprint", false);
    const noteStep = steps.find((s) => s.kind === "search_notes")!;
    const out = await executeReadStep(noteStep, {
      notes: [{ id: "1", title: "Sprint", body: "Ship Muse goals", updatedAt: 1 }],
      previousOutputs: [],
      settings: DEFAULT_SETTINGS,
      hasWorkspace: false,
    });
    expect(out).toContain("Sprint");
    expect(out).toContain("Ship Muse goals");
  });
});
