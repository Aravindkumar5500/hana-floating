import { invoke } from "@tauri-apps/api/core";

export type ReminderStatus = "pending" | "due" | "snoozed" | "completed" | "cancelled";

export type ProactiveReminder = {
  id: string;
  title: string;
  description: string;
  scheduledAtMs: number;
  timezone: string;
  status: ReminderStatus;
  notifiedAtMs: number | null;
  snoozedUntilMs: number | null;
  createdAtMs: number;
  updatedAtMs: number;
  completedAtMs: number | null;
};

export type ProactiveNotification = {
  id: string;
  reminderId: string;
  kind: string;
  title: string;
  body: string;
  scheduledAtMs: number;
  createdAtMs: number;
  dismissed: boolean;
};

export type ProactiveContextSummary = {
  monitoringPaused: boolean;
  overdueCount: number;
  upcomingHourCount: number;
  completedCount: number;
  memoryRecordCount: number;
  suggestion: string | null;
};

export function localTimezoneName(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch {
    return "UTC";
  }
}

export async function listProactiveReminders(): Promise<ProactiveReminder[]> {
  if (!("__TAURI_INTERNALS__" in window)) return [];
  return invoke<ProactiveReminder[]>("list_proactive_reminders");
}

export async function createProactiveReminder(input: {
  title: string;
  description: string;
  scheduledAtMs: number;
  timezone?: string;
}): Promise<ProactiveReminder> {
  return invoke<ProactiveReminder>("create_proactive_reminder", {
    title: input.title,
    description: input.description,
    scheduledAtMs: input.scheduledAtMs,
    timezone: input.timezone ?? localTimezoneName(),
  });
}

export async function updateProactiveReminder(input: {
  id: string;
  title: string;
  description: string;
  scheduledAtMs: number;
  timezone?: string;
}): Promise<ProactiveReminder> {
  return invoke<ProactiveReminder>("update_proactive_reminder", {
    id: input.id,
    title: input.title,
    description: input.description,
    scheduledAtMs: input.scheduledAtMs,
    timezone: input.timezone ?? localTimezoneName(),
  });
}

export async function completeProactiveReminder(id: string): Promise<ProactiveReminder> {
  return invoke<ProactiveReminder>("complete_proactive_reminder", { id });
}

export async function snoozeProactiveReminder(id: string, minutes = 10): Promise<ProactiveReminder> {
  return invoke<ProactiveReminder>("snooze_proactive_reminder", { id, minutes });
}

export async function deleteProactiveReminder(id: string): Promise<boolean> {
  return invoke<boolean>("delete_proactive_reminder", { id });
}

export async function listProactiveNotifications(): Promise<ProactiveNotification[]> {
  if (!("__TAURI_INTERNALS__" in window)) return [];
  return invoke<ProactiveNotification[]>("list_proactive_notifications");
}

export async function dismissProactiveNotification(id: string): Promise<boolean> {
  if (!("__TAURI_INTERNALS__" in window)) return false;
  return invoke<boolean>("dismiss_proactive_notification", { id });
}

export async function getProactiveSummary(): Promise<ProactiveContextSummary | null> {
  if (!("__TAURI_INTERNALS__" in window)) return null;
  return invoke<ProactiveContextSummary>("get_proactive_summary");
}
