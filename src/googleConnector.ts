import { invoke } from "@tauri-apps/api/core";
import { executeGuardedTool } from "./executionSafety";
import {
  pushNotification,
  readMeetings,
  readNotifications,
  writeMeetings,
  type ScheduleMeeting,
} from "./notifications";

export type GoogleStatus = {
  connected: boolean;
  clientId: string | null;
  message: string | null;
};

export type GoogleEmailSummary = {
  id: string;
  from: string;
  subject: string;
  date: string;
  snippet: string;
};

export type GoogleCalendarEvent = {
  id: string;
  title: string;
  timeHhmm: string;
  dateIso: string;
};

export type GoogleSyncResult = {
  emails: GoogleEmailSummary[];
  events: GoogleCalendarEvent[];
};

const SEEN_MAIL_KEY = "terminal-buddy.seen-gmail-ids.v1";

function loadSeenMailIds(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(SEEN_MAIL_KEY) ?? "[]"));
  } catch {
    return new Set();
  }
}

function saveSeenMailIds(ids: Set<string>): void {
  try {
    localStorage.setItem(SEEN_MAIL_KEY, JSON.stringify([...ids].slice(-150)));
  } catch {
    // ignore quota errors
  }
}

export async function getGoogleStatus(): Promise<GoogleStatus> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return { connected: false, clientId: null, message: "Desktop app required for OAuth loopback." };
  }
  return invoke<GoogleStatus>("google_status");
}

export async function connectGoogleReadOnly(clientId: string, clientSecret?: string): Promise<GoogleStatus> {
  return invoke<GoogleStatus>("google_connect", {
    clientId: clientId.trim(),
    clientSecret: clientSecret?.trim() || null,
  });
}

export async function disconnectGoogle(): Promise<void> {
  await invoke("google_disconnect");
}

export async function syncGoogleIntoPetAlerts(): Promise<{ newEmails: number; newEvents: number }> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return { newEmails: 0, newEvents: 0 };
  }
  const raw = await executeGuardedTool("google_sync_readonly", {});
  const result = JSON.parse(raw) as GoogleSyncResult;
  const seen = loadSeenMailIds();
  const existingNotifs = await readNotifications();
  const existingMeetings = await readMeetings();

  let newEmails = 0;
  for (const email of result.emails) {
    if (seen.has(email.id)) continue;
    if (existingNotifs.some((n) => n.kind === "mail" && n.title === (email.subject || "(No subject)"))) {
      seen.add(email.id);
      continue;
    }
    await pushNotification({
      kind: "mail",
      title: email.subject || "(No subject)",
      body: `${email.from}${email.snippet ? ` — ${email.snippet}` : ""}`,
      targetTab: "inbox",
    });
    seen.add(email.id);
    newEmails++;
  }
  saveSeenMailIds(seen);

  let newEvents = 0;
  const mergedMeetings: ScheduleMeeting[] = [...existingMeetings];
  for (const ev of result.events) {
    const exists = mergedMeetings.some(
      (m) => m.title === ev.title && m.dateISO === ev.dateIso && m.timeHHMM === ev.timeHhmm,
    );
    if (exists) continue;
    mergedMeetings.push({
      id: ev.id || crypto.randomUUID(),
      title: ev.title,
      timeHHMM: ev.timeHhmm,
      dateISO: ev.dateIso,
      notifiedSoon: false,
      notifiedStart: false,
      done: false,
    });
    newEvents++;
  }
  if (newEvents > 0) {
    await writeMeetings(mergedMeetings);
  }

  return { newEmails, newEvents };
}
