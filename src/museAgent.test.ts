import { describe, expect, it } from "vitest";
import { parseReminderMinutes } from "./museAgent";

describe("museAgent reminder helper", () => {
  it("parses relative reminder minutes and hours", () => {
    expect(parseReminderMinutes("Remind me in 15 min to review PRs")).toEqual({
      minutes: 15,
      message: "review PRs",
    });
    expect(parseReminderMinutes("remind me in 2 hours to stretch")).toEqual({
      minutes: 120,
      message: "stretch",
    });
    expect(parseReminderMinutes("hello world")).toBeNull();
  });
});
