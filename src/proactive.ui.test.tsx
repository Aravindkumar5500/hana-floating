/** @vitest-environment jsdom */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    label: "main",
    setSize: vi.fn(() => Promise.resolve()),
    setPosition: vi.fn(() => Promise.resolve()),
    outerPosition: vi.fn(() => Promise.resolve({ x: 40, y: 40 })),
    scaleFactor: vi.fn(() => Promise.resolve(1)),
    onMoved: vi.fn(() => Promise.resolve(() => {})),
  }),
}));

vi.mock("./PetCanvas", () => ({
  default: () => <div data-testid="pet-canvas-mock" />,
}));

vi.mock("./aiClient", () => ({
  checkOllamaStatus: vi.fn(() => Promise.resolve({ running: false, models: [] })),
  buildDynamicTouchFallback: vi.fn(() => ""),
  generateDynamicTouchGreeting: vi.fn(() => Promise.resolve(null)),
}));

import TodayAlertsView from "./TodayAlertsView";
import App from "./App";
import type { ProactiveReminder } from "./proactive";

const baseReminder = (status: ProactiveReminder["status"]): ProactiveReminder => ({
  id: `rem_${status}`,
  title: `Reminder ${status}`,
  description: "Check notes",
  scheduledAtMs: Date.now() + 60_000,
  timezone: "UTC",
  status,
  notifiedAtMs: null,
  snoozedUntilMs: null,
  createdAtMs: Date.now() - 60_000,
  updatedAtMs: Date.now() - 60_000,
  completedAtMs: status === "completed" ? Date.now() : null,
});

describe("Proactive Snooze UI", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
  });

  afterEach(() => {
    cleanup();
  });

  it("shows Snooze 10 min for Pending, Due, and Snoozed reminders only, and prevents duplicate clicks while pending", async () => {
    let resolveSnooze!: () => void;
    const onSnoozeReminder = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSnooze = resolve;
        }),
    );

    render(
      <TodayAlertsView
        notifications={[]}
        meetings={[]}
        tasks={[]}
        proactiveReminders={[
          baseReminder("pending"),
          baseReminder("due"),
          baseReminder("snoozed"),
          baseReminder("completed"),
          baseReminder("cancelled"),
        ]}
        onCompleteReminder={vi.fn(async () => {})}
        onSnoozeReminder={onSnoozeReminder}
        onAddMeeting={vi.fn()}
        onToggleMeeting={vi.fn()}
        onDeleteMeeting={vi.fn()}
        onAddTask={vi.fn()}
        onToggleTask={vi.fn()}
        onDeleteTask={vi.fn()}
        onDismissNotification={vi.fn()}
        onClearNotifications={vi.fn()}
        onSendTestAlert={vi.fn()}
      />,
    );

    const snoozeButtons = screen.getAllByRole("button", { name: "Snooze 10 min" });
    expect(snoozeButtons).toHaveLength(3);

    fireEvent.click(snoozeButtons[0]);
    fireEvent.click(snoozeButtons[0]);
    expect(onSnoozeReminder).toHaveBeenCalledTimes(1);
    expect(onSnoozeReminder).toHaveBeenCalledWith("rem_due", 10);
    expect((snoozeButtons[0] as HTMLButtonElement).disabled).toBe(true);

    resolveSnooze();
    await waitFor(() => {
      expect((snoozeButtons[0] as HTMLButtonElement).disabled).toBe(false);
    });
  });

  it("renders Snooze 10 min, Mark Complete, and Dismiss on floating pet reminder notifications and invokes Rust commands", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window.__TAURI_INTERNALS__ = {};
    let activeNotifs = [
      {
        id: "pnot_1",
        reminderId: "rem_due_1",
        kind: "reminder",
        title: "Standup",
        body: "Join sync call",
        scheduledAtMs: Date.now(),
        createdAtMs: Date.now(),
        dismissed: false,
      },
    ];

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "list_proactive_notifications") return Promise.resolve(activeNotifs);
      if (cmd === "get_runtime_state") return Promise.resolve({ monitoringPaused: false });
      if (cmd === "check_ollama") return Promise.resolve({ running: false, models: [] });
      if (cmd === "snooze_proactive_reminder") {
        activeNotifs = [];
        return Promise.resolve({ id: "rem_due_1", status: "snoozed" });
      }
      if (cmd === "complete_proactive_reminder") {
        activeNotifs = [];
        return Promise.resolve({ id: "rem_due_1", status: "completed" });
      }
      if (cmd === "dismiss_proactive_notification") {
        activeNotifs = [];
        return Promise.resolve(true);
      }
      return Promise.resolve(null);
    });

    render(<App />);

    const snoozeBtn = await screen.findByRole("button", { name: "Snooze 10 min" });
    expect(screen.getByRole("button", { name: "Mark Complete" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Dismiss" })).toBeTruthy();

    fireEvent.click(snoozeBtn);

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("snooze_proactive_reminder", {
        id: "rem_due_1",
        minutes: 10,
      });
    });

    await waitFor(() => {
      expect(screen.queryByRole("alert")).toBeNull();
    });
  });

  it("invokes complete_proactive_reminder and dismiss_proactive_notification separately on floating pet notifications", async () => {
    (globalThis as unknown as { window: Record<string, unknown> }).window.__TAURI_INTERNALS__ = {};
    let activeNotifs = [
      {
        id: "pnot_2",
        reminderId: "rem_due_2",
        kind: "reminder",
        title: "Submit report",
        body: "Weekly summary",
        scheduledAtMs: Date.now(),
        createdAtMs: Date.now(),
        dismissed: false,
      },
    ];

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "list_proactive_notifications") return Promise.resolve(activeNotifs);
      if (cmd === "get_runtime_state") return Promise.resolve({ monitoringPaused: false });
      if (cmd === "check_ollama") return Promise.resolve({ running: false, models: [] });
      if (cmd === "complete_proactive_reminder") {
        activeNotifs = [];
        return Promise.resolve({ id: "rem_due_2", status: "completed" });
      }
      if (cmd === "dismiss_proactive_notification") {
        activeNotifs = [];
        return Promise.resolve(true);
      }
      return Promise.resolve(null);
    });

    render(<App />);
    const completeBtn = await screen.findByRole("button", { name: "Mark Complete" });
    fireEvent.click(completeBtn);

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith("complete_proactive_reminder", {
        id: "rem_due_2",
      });
    });
    expect(invokeMock).not.toHaveBeenCalledWith("dismiss_proactive_notification", expect.anything());
  });
});
