import { invoke } from "@tauri-apps/api/core";

export type NotificationKind = "mail" | "meeting" | "plan" | "task" | "message" | "reminder";

export type PetNotification = {
  id: string;
  reminderId?: string;
  kind: NotificationKind;
  title: string;
  body: string;
  timeLabel?: string;
  createdAt: number;
  read: boolean;
  dismissed: boolean;
  targetTab: "inbox" | "goals" | "notes" | "files" | "ask";
};

export type ScheduleMeeting = {
  id: string;
  title: string;
  timeHHMM: string; // e.g. "14:30"
  dateISO: string; // e.g. "2026-12-19"
  notifiedSoon: boolean;
  notifiedStart: boolean;
  done: boolean;
};

export type DailyTask = {
  id: string;
  title: string;
  priority: "high" | "normal";
  done: boolean;
  createdAt: number;
};

const E2E = import.meta.env.VITE_E2E === "1";

async function readLocal<T>(file: string, key: string, fallback: T): Promise<T> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(file, { defaults: { [key]: fallback }, autoSave: true });
      return (await store.get<T>(key)) ?? fallback;
    }
    return JSON.parse(localStorage.getItem(`terminal-buddy.${key}.v1`) ?? "null") ?? fallback;
  } catch {
    return fallback;
  }
}

async function writeLocal<T>(file: string, key: string, value: T): Promise<void> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(file, { autoSave: true });
      await store.set(key, value);
      await store.save();
      void invoke("notify_notifications_changed").catch(() => {});
      return;
    }
    localStorage.setItem(`terminal-buddy.${key}.v1`, JSON.stringify(value));
  } catch (error) {
    console.warn(`Could not save ${key}`, error);
  }
}

export const readNotifications = () =>
  readLocal<PetNotification[]>(E2E ? "notifications.e2e.json" : "notifications.json", "notifications", []);
export const writeNotifications = (items: PetNotification[]) =>
  writeLocal(E2E ? "notifications.e2e.json" : "notifications.json", "notifications", items.slice(0, 50));

export const readMeetings = () =>
  readLocal<ScheduleMeeting[]>(E2E ? "meetings.e2e.json" : "meetings.json", "meetings", []);
export const writeMeetings = (items: ScheduleMeeting[]) =>
  writeLocal(E2E ? "meetings.e2e.json" : "meetings.json", "meetings", items.slice(0, 50));

export const readDailyTasks = () =>
  readLocal<DailyTask[]>(E2E ? "daily-tasks.e2e.json" : "daily-tasks.json", "dailyTasks", []);
export const writeDailyTasks = (items: DailyTask[]) =>
  writeLocal(E2E ? "daily-tasks.e2e.json" : "daily-tasks.json", "dailyTasks", items.slice(0, 60));

export function todayISO(): string {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, "0");
  const d = String(now.getDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

export function notificationMeta(kind: NotificationKind): { label: string; icon: string; color: string } {
  switch (kind) {
    case "mail": return { label: "MAIL", icon: "✉", color: "#56b2ff" };
    case "meeting": return { label: "MEETING", icon: "◷", color: "#f6b74b" };
    case "plan": return { label: "PLAN", icon: "◈", color: "#5be7c4" };
    case "task": return { label: "TASK", icon: "!", color: "#ff7e8b" };
    case "reminder": return { label: "REMINDER", icon: "◎", color: "#c49bff" };
    default: return { label: "MESSAGE", icon: "✦", color: "#6ee7e0" };
  }
}

export async function pushNotification(input: Omit<PetNotification, "id" | "createdAt" | "read" | "dismissed">): Promise<PetNotification> {
  const existing = await readNotifications();
  const item: PetNotification = {
    id: crypto.randomUUID(),
    createdAt: Date.now(),
    read: false,
    dismissed: false,
    ...input,
  };
  await writeNotifications([item, ...existing]);
  return item;
}

export function parseMeetingText(raw: string): { title: string; timeHHMM: string } | null {
  const timeMatch = raw.match(/\b(\d{1,2}):(\d{2})\s*(am|pm)?\b/i);
  if (!timeMatch) return null;
  let hour = Number(timeMatch[1]);
  const minute = Number(timeMatch[2]);
  const meridiem = timeMatch[3]?.toLowerCase();
  if (meridiem === "pm" && hour < 12) hour += 12;
  if (meridiem === "am" && hour === 12) hour = 0;
  if (hour < 0 || hour > 23 || minute < 0 || minute > 59) return null;
  const timeHHMM = `${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
  const title = raw
    .replace(/^(?:add|schedule|set|create)\s+(?:a\s+)?meeting\s*[:\-]?\s*/i, "")
    .replace(/\b(?:at\s+)?\d{1,2}:\d{2}\s*(?:am|pm)?\b/i, "")
    .trim();
  return { title: title || "Scheduled meeting", timeHHMM };
}

export function checkDueMeetings(
  meetings: ScheduleMeeting[],
  now = new Date(),
): { updated: ScheduleMeeting[]; alerts: Array<Omit<PetNotification, "id" | "createdAt" | "read" | "dismissed">> } {
  const today = todayISO();
  const nowMinutes = now.getHours() * 60 + now.getMinutes();
  const alerts: Array<Omit<PetNotification, "id" | "createdAt" | "read" | "dismissed">> = [];
  let changed = false;

  const updated = meetings.map((m) => {
    if (m.done || m.dateISO !== today) return m;
    const [hh, mm] = m.timeHHMM.split(":").map(Number);
    if (!Number.isFinite(hh) || !Number.isFinite(mm)) return m;
    const dueMinutes = hh * 60 + mm;
    const diff = dueMinutes - nowMinutes;

    if (diff <= 0 && diff >= -10 && !m.notifiedStart) {
      changed = true;
      alerts.push({
        kind: "meeting",
        title: `Meeting now: ${m.title}`,
        body: `Scheduled for ${m.timeHHMM} today.`,
        timeLabel: m.timeHHMM,
        targetTab: "inbox",
      });
      return { ...m, notifiedSoon: true, notifiedStart: true };
    }
    if (diff > 0 && diff <= 10 && !m.notifiedSoon) {
      changed = true;
      alerts.push({
        kind: "meeting",
        title: `Meeting in ${diff} min`,
        body: `${m.title} starts at ${m.timeHHMM}.`,
        timeLabel: m.timeHHMM,
        targetTab: "inbox",
      });
      return { ...m, notifiedSoon: true };
    }
    return m;
  });

  return { updated: changed ? updated : meetings, alerts };
}
