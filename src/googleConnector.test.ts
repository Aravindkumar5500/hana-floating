import { beforeEach, describe, expect, it, vi } from "vitest";

const executeGuardedToolMock = vi.fn();
const pushNotificationMock = vi.fn();
const readMeetingsMock = vi.fn();
const readNotificationsMock = vi.fn();
const writeMeetingsMock = vi.fn();

vi.mock("./executionSafety", () => ({
  executeGuardedTool: (...args: unknown[]) => executeGuardedToolMock(...args),
}));

vi.mock("./notifications", () => ({
  pushNotification: (...args: unknown[]) => pushNotificationMock(...args),
  readMeetings: (...args: unknown[]) => readMeetingsMock(...args),
  readNotifications: (...args: unknown[]) => readNotificationsMock(...args),
  writeMeetings: (...args: unknown[]) => writeMeetingsMock(...args),
}));

import { syncGoogleIntoPetAlerts } from "./googleConnector";

function createMemoryStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() {
      return map.size;
    },
    clear: () => map.clear(),
    getItem: (k: string) => map.get(k) ?? null,
    key: (i: number) => [...map.keys()][i] ?? null,
    removeItem: (k: string) => {
      map.delete(k);
    },
    setItem: (k: string, v: string) => {
      map.set(k, v);
    },
  };
}

describe("googleConnector", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    (globalThis as unknown as { window: Record<string, unknown> }).window = {
      __TAURI_INTERNALS__: {},
    };
    (globalThis as unknown as { localStorage: Storage }).localStorage = createMemoryStorage();
  });

  it("syncs new emails and meetings via executeGuardedTool and deduplicates repeats", async () => {
    executeGuardedToolMock.mockResolvedValue(
      JSON.stringify({
        emails: [
          { id: "m1", from: "alice@example.com", subject: "Sprint Sync", date: "2026-12-20", snippet: "See agenda" },
        ],
        events: [
          { id: "e1", title: "Design Review", timeHhmm: "14:00", dateIso: "2026-12-20" },
        ],
      }),
    );
    readNotificationsMock.mockResolvedValue([]);
    readMeetingsMock.mockResolvedValue([]);
    pushNotificationMock.mockResolvedValue({});
    writeMeetingsMock.mockResolvedValue(undefined);

    const first = await syncGoogleIntoPetAlerts();
    expect(executeGuardedToolMock).toHaveBeenCalledWith("google_sync_readonly", {});
    expect(first).toEqual({ newEmails: 1, newEvents: 1 });
    expect(pushNotificationMock).toHaveBeenCalledTimes(1);
    expect(writeMeetingsMock).toHaveBeenCalledTimes(1);

    // Second sync with same IDs/events does not duplicate notifications or meetings.
    readMeetingsMock.mockResolvedValue([
      {
        id: "e1",
        title: "Design Review",
        timeHHMM: "14:00",
        dateISO: "2026-12-20",
        notifiedSoon: false,
        notifiedStart: false,
        done: false,
      },
    ]);
    const second = await syncGoogleIntoPetAlerts();
    expect(second).toEqual({ newEmails: 0, newEvents: 0 });
    expect(pushNotificationMock).toHaveBeenCalledTimes(1);
    expect(writeMeetingsMock).toHaveBeenCalledTimes(1);
  });
});
