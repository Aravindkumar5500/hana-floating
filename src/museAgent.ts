export type MuseReminder = {
  id: string;
  text: string;
  dueAt: number;
  triggered: boolean;
  done: boolean;
};

const E2E = import.meta.env.VITE_E2E === "1";
const REMINDERS_FILE = E2E ? "muse-reminders.e2e.json" : "muse-reminders.json";

async function readStore<T>(file: string, key: string, fallback: T): Promise<T> {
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

async function writeStore<T>(file: string, key: string, value: T): Promise<void> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(file, { autoSave: true });
      await store.set(key, value);
      await store.save();
      return;
    }
    localStorage.setItem(`terminal-buddy.${key}.v1`, JSON.stringify(value));
  } catch {
    // ignore storage quota errors
  }
}

export const readMuseReminders = () => readStore<MuseReminder[]>(REMINDERS_FILE, "museReminders", []);
export const writeMuseReminders = (reminders: MuseReminder[]) => writeStore(REMINDERS_FILE, "museReminders", reminders);

export function parseReminderMinutes(text: string): { minutes: number; message: string } | null {
  const m = text.match(/\bremind\s+me\s+(?:in\s+)?(\d+)\s*(minutes?|mins?|min|m|hours?|hrs?|hr|h)\s*(?:to|about)?\s*([\s\S]*)$/i);
  if (!m) return null;
  const amount = Math.max(1, Number(m[1]));
  const unit = m[2].toLowerCase();
  const minutes = unit.startsWith("h") ? amount * 60 : amount;
  const message = (m[3] ?? "").trim() || "Reminder";
  return { minutes, message };
}
