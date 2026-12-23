import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

import {
  completeProactiveReminder,
  createProactiveReminder,
  deleteProactiveReminder,
  dismissProactiveNotification,
  getProactiveSummary,
  listProactiveReminders,
  snoozeProactiveReminder,
} from "./proactive";

describe("proactive client", () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it("returns empty safe fallbacks in browser mode", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window = {};
    expect(await listProactiveReminders()).toEqual([]);
    expect(await dismissProactiveNotification("pnot_1")).toBe(false);
    expect(await getProactiveSummary()).toBeNull();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("forwards reminder lifecycle commands to Rust backend", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window = {
      __TAURI_INTERNALS__: {},
    };
    invokeMock.mockResolvedValue({ id: "rem_1" });

    await createProactiveReminder({
      title: "Standup",
      description: "Daily check-in",
      scheduledAtMs: 1700000060000,
      timezone: "UTC",
    });
    expect(invokeMock).toHaveBeenCalledWith("create_proactive_reminder", {
      title: "Standup",
      description: "Daily check-in",
      scheduledAtMs: 1700000060000,
      timezone: "UTC",
    });

    await snoozeProactiveReminder("rem_1", 15);
    expect(invokeMock).toHaveBeenCalledWith("snooze_proactive_reminder", { id: "rem_1", minutes: 15 });

    await completeProactiveReminder("rem_1");
    expect(invokeMock).toHaveBeenCalledWith("complete_proactive_reminder", { id: "rem_1" });

    await deleteProactiveReminder("rem_1");
    expect(invokeMock).toHaveBeenCalledWith("delete_proactive_reminder", { id: "rem_1" });
  });
});
