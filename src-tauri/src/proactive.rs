use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Condvar, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::persistence::{sanitize_audit_text, MemoryStore};

pub const REMINDER_SCHEMA_VERSION: u32 = 1;
const MAX_TITLE_CHARS: usize = 160;
const MAX_DESC_CHARS: usize = 1000;
const MAX_TZ_CHARS: usize = 64;
const MAX_NOTIFICATIONS: usize = 50;

pub fn reminder_store_file(is_e2e: bool) -> &'static str {
    if is_e2e {
        "reminders.e2e.json"
    } else {
        "reminders.json"
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn random_hex_id(prefix: &str) -> String {
    let mut bytes = [0u8; 12];
    let _ = getrandom::getrandom(&mut bytes);
    let mut out = String::with_capacity(prefix.len() + 25);
    out.push_str(prefix);
    out.push('_');
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderStatus {
    Pending,
    Due,
    Snoozed,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ReminderRecord {
    pub id: String,
    pub title: String,
    pub description: String,
    pub scheduled_at_ms: u64,
    pub timezone: String,
    pub status: ReminderStatus,
    pub notified_at_ms: Option<u64>,
    pub snoozed_until_ms: Option<u64>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub completed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderEnvelope {
    pub schema_version: u32,
    pub reminders: Vec<ReminderRecord>,
}

impl Default for ReminderEnvelope {
    fn default() -> Self {
        Self {
            schema_version: REMINDER_SCHEMA_VERSION,
            reminders: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProactiveNotification {
    pub id: String,
    pub reminder_id: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub scheduled_at_ms: u64,
    pub created_at_ms: u64,
    pub dismissed: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProactiveContextSummary {
    pub monitoring_paused: bool,
    pub overdue_count: usize,
    pub upcoming_hour_count: usize,
    pub completed_count: usize,
    pub memory_record_count: usize,
    pub suggestion: Option<String>,
}

#[derive(Default)]
pub struct ReminderStore {
    inner: Mutex<ReminderEnvelope>,
    io_lock: Mutex<()>,
}

impl ReminderStore {
    pub fn io_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.io_lock
            .lock()
            .map_err(|_| "Reminder persistence lock unavailable.".to_string())
    }

    pub fn load_from_value(&self, raw: Option<Value>) {
        let env = Self::recover_envelope(raw);
        if let Ok(mut guard) = self.inner.lock() {
            *guard = env;
        }
    }

    pub fn recover_envelope(raw: Option<Value>) -> ReminderEnvelope {
        let Some(val) = raw else {
            return ReminderEnvelope::default();
        };
        let raw_items: Vec<Value> = if let Some(arr) = val.get("reminders").and_then(Value::as_array) {
            arr.clone()
        } else if let Some(arr) = val.as_array() {
            arr.clone()
        } else {
            return ReminderEnvelope::default();
        };
        let mut recovered = Vec::new();
        for item in raw_items {
            if let Ok(rec) = serde_json::from_value::<ReminderRecord>(item) {
                if !rec.id.trim().is_empty() && !rec.title.trim().is_empty() && rec.scheduled_at_ms > 0 {
                    recovered.push(rec);
                }
            }
        }
        ReminderEnvelope {
            schema_version: REMINDER_SCHEMA_VERSION,
            reminders: recovered,
        }
    }

    pub fn export_envelope(&self) -> ReminderEnvelope {
        self.inner
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn restore_envelope(&self, env: ReminderEnvelope) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = env;
        }
    }

    pub fn list_reminders(&self) -> Vec<ReminderRecord> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let mut out = guard.reminders.clone();
        out.sort_by_key(|r| {
            let bucket = match r.status {
                ReminderStatus::Due => 0,
                ReminderStatus::Pending | ReminderStatus::Snoozed => 1,
                ReminderStatus::Completed | ReminderStatus::Cancelled => 2,
            };
            (bucket, r.scheduled_at_ms)
        });
        out
    }

    pub fn create_reminder(
        &self,
        title: String,
        description: String,
        scheduled_at_ms: u64,
        timezone: String,
        current_ms: u64,
    ) -> Result<ReminderRecord, String> {
        let clean_title: String = sanitize_audit_text(&title, MAX_TITLE_CHARS);
        if clean_title.is_empty() {
            return Err("Reminder title cannot be empty.".into());
        }
        if scheduled_at_ms == 0 || scheduled_at_ms + 30_000 < current_ms {
            return Err("Scheduled time must be in the future.".into());
        }
        let clean_desc: String = description.trim().chars().take(MAX_DESC_CHARS).collect();
        let clean_tz: String = sanitize_audit_text(&timezone, MAX_TZ_CHARS);
        let tz = if clean_tz.is_empty() {
            "UTC".to_string()
        } else {
            clean_tz
        };
        let rec = ReminderRecord {
            id: random_hex_id("rem"),
            title: clean_title,
            description: clean_desc,
            scheduled_at_ms,
            timezone: tz,
            status: ReminderStatus::Pending,
            notified_at_ms: None,
            snoozed_until_ms: None,
            created_at_ms: current_ms,
            updated_at_ms: current_ms,
            completed_at_ms: None,
        };
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Reminder store unavailable.".to_string())?;
        guard.reminders.push(rec.clone());
        Ok(rec)
    }

    pub fn update_reminder(
        &self,
        id: &str,
        title: String,
        description: String,
        scheduled_at_ms: u64,
        timezone: String,
        current_ms: u64,
    ) -> Result<ReminderRecord, String> {
        let clean_title = sanitize_audit_text(&title, MAX_TITLE_CHARS);
        if clean_title.is_empty() {
            return Err("Reminder title cannot be empty.".into());
        }
        if scheduled_at_ms == 0 || scheduled_at_ms + 30_000 < current_ms {
            return Err("Scheduled time must be in the future.".into());
        }
        let clean_desc: String = description.trim().chars().take(MAX_DESC_CHARS).collect();
        let clean_tz = sanitize_audit_text(&timezone, MAX_TZ_CHARS);
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Reminder store unavailable.".to_string())?;
        let rec = guard
            .reminders
            .iter_mut()
            .find(|r| r.id == id.trim())
            .ok_or_else(|| "Reminder not found.".to_string())?;
        rec.title = clean_title;
        rec.description = clean_desc;
        rec.scheduled_at_ms = scheduled_at_ms;
        if !clean_tz.is_empty() {
            rec.timezone = clean_tz;
        }
        rec.status = ReminderStatus::Pending;
        rec.notified_at_ms = None;
        rec.snoozed_until_ms = None;
        rec.completed_at_ms = None;
        rec.updated_at_ms = current_ms;
        Ok(rec.clone())
    }

    pub fn complete_reminder(&self, id: &str, current_ms: u64) -> Result<ReminderRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Reminder store unavailable.".to_string())?;
        let rec = guard
            .reminders
            .iter_mut()
            .find(|r| r.id == id.trim())
            .ok_or_else(|| "Reminder not found.".to_string())?;
        rec.status = ReminderStatus::Completed;
        rec.completed_at_ms = Some(current_ms);
        rec.updated_at_ms = current_ms;
        Ok(rec.clone())
    }

    pub fn snooze_reminder(
        &self,
        id: &str,
        minutes: u64,
        current_ms: u64,
    ) -> Result<ReminderRecord, String> {
        if minutes == 0 || minutes > 1440 {
            return Err("Snooze duration must be between 1 and 1440 minutes.".into());
        }
        let next_ms = current_ms.saturating_add(minutes * 60_000);
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Reminder store unavailable.".to_string())?;
        let rec = guard
            .reminders
            .iter_mut()
            .find(|r| r.id == id.trim())
            .ok_or_else(|| "Reminder not found.".to_string())?;
        rec.scheduled_at_ms = next_ms;
        rec.snoozed_until_ms = Some(next_ms);
        rec.notified_at_ms = None;
        rec.status = ReminderStatus::Snoozed;
        rec.completed_at_ms = None;
        rec.updated_at_ms = current_ms;
        Ok(rec.clone())
    }

    pub fn delete_reminder(&self, id: &str) -> Result<bool, String> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("Reminder ID is required.".into());
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Reminder store unavailable.".to_string())?;
        let before = guard.reminders.len();
        guard.reminders.retain(|r| r.id != trimmed);
        Ok(guard.reminders.len() != before)
    }

    pub fn evaluate_due_reminders(&self, current_ms: u64) -> Vec<ReminderRecord> {
        let Ok(mut guard) = self.inner.lock() else {
            return Vec::new();
        };
        let mut newly_due = Vec::new();
        for rec in &mut guard.reminders {
            let eligible = matches!(
                rec.status,
                ReminderStatus::Pending | ReminderStatus::Snoozed | ReminderStatus::Due
            );
            if eligible && rec.scheduled_at_ms <= current_ms && rec.notified_at_ms.is_none() {
                rec.status = ReminderStatus::Due;
                rec.notified_at_ms = Some(current_ms);
                rec.updated_at_ms = current_ms;
                newly_due.push(rec.clone());
            }
        }
        newly_due
    }
}

pub struct ProactiveRuntime {
    notifications: Mutex<Vec<ProactiveNotification>>,
    wakeup: (Mutex<()>, Condvar),
}

impl Default for ProactiveRuntime {
    fn default() -> Self {
        Self {
            notifications: Mutex::new(Vec::new()),
            wakeup: (Mutex::new(()), Condvar::new()),
        }
    }
}

impl ProactiveRuntime {
    pub fn notify_scheduler(&self) {
        let (lock, cvar) = &self.wakeup;
        if let Ok(_guard) = lock.lock() {
            cvar.notify_all();
        }
    }

    pub fn wait_next_tick(&self, timeout: std::time::Duration) {
        let (lock, cvar) = &self.wakeup;
        if let Ok(guard) = lock.lock() {
            let _ = cvar.wait_timeout(guard, timeout);
        }
    }

    pub fn evaluate_tick(
        &self,
        reminders: &ReminderStore,
        paused: bool,
        current_ms: u64,
    ) -> Vec<ProactiveNotification> {
        if paused {
            return Vec::new();
        }
        let due = reminders.evaluate_due_reminders(current_ms);
        if due.is_empty() {
            return Vec::new();
        }
        let mut created = Vec::new();
        if let Ok(mut guard) = self.notifications.lock() {
            for rem in due {
                // Prevent duplicate notification for the same reminder + scheduled timestamp.
                let already_exists = guard.iter().any(|n| {
                    n.reminder_id == rem.id && n.scheduled_at_ms == rem.scheduled_at_ms && !n.dismissed
                });
                if already_exists {
                    continue;
                }
                let notif = ProactiveNotification {
                    id: random_hex_id("pnot"),
                    reminder_id: rem.id.clone(),
                    kind: "reminder".into(),
                    title: rem.title.clone(),
                    body: if rem.description.is_empty() {
                        format!("Scheduled reminder ({})", rem.timezone)
                    } else {
                        rem.description.clone()
                    },
                    scheduled_at_ms: rem.scheduled_at_ms,
                    created_at_ms: current_ms,
                    dismissed: false,
                };
                guard.insert(0, notif.clone());
                created.push(notif);
            }
            if guard.len() > MAX_NOTIFICATIONS {
                guard.truncate(MAX_NOTIFICATIONS);
            }
        }
        created
    }

    pub fn list_notifications(&self) -> Vec<ProactiveNotification> {
        self.notifications
            .lock()
            .map(|g| g.iter().filter(|n| !n.dismissed).cloned().collect())
            .unwrap_or_default()
    }

    pub fn dismiss_notification(&self, notification_id: &str) -> bool {
        if let Ok(mut guard) = self.notifications.lock() {
            if let Some(n) = guard.iter_mut().find(|n| n.id == notification_id.trim()) {
                n.dismissed = true;
                return true;
            }
        }
        false
    }

    pub fn dismiss_for_reminder(&self, reminder_id: &str) {
        if let Ok(mut guard) = self.notifications.lock() {
            for n in guard.iter_mut() {
                if n.reminder_id == reminder_id.trim() {
                    n.dismissed = true;
                }
            }
        }
    }

    pub fn context_summary(
        &self,
        reminders: &ReminderStore,
        memory: &MemoryStore,
        monitoring_paused: bool,
        current_ms: u64,
    ) -> ProactiveContextSummary {
        let all = reminders.list_reminders();
        let overdue_count = all
            .iter()
            .filter(|r| {
                matches!(r.status, ReminderStatus::Due | ReminderStatus::Pending | ReminderStatus::Snoozed)
                    && r.scheduled_at_ms <= current_ms
            })
            .count();
        let upcoming_hour_count = all
            .iter()
            .filter(|r| {
                matches!(r.status, ReminderStatus::Pending | ReminderStatus::Snoozed)
                    && r.scheduled_at_ms > current_ms
                    && r.scheduled_at_ms <= current_ms + 3_600_000
            })
            .count();
        let completed_count = all
            .iter()
            .filter(|r| r.status == ReminderStatus::Completed)
            .count();
        let memory_record_count = memory.list_records().len();

        let suggestion = if monitoring_paused {
            Some("Monitoring is paused; existing reminders are preserved.".into())
        } else if overdue_count > 0 {
            Some(format!(
                "You have {overdue_count} due reminder{}.",
                if overdue_count == 1 { "" } else { "s" }
            ))
        } else if upcoming_hour_count > 0 {
            Some(format!(
                "{upcoming_hour_count} reminder{} coming up within the next hour.",
                if upcoming_hour_count == 1 { "" } else { "s" }
            ))
        } else {
            None
        };

        ProactiveContextSummary {
            monitoring_paused,
            overdue_count,
            upcoming_hour_count,
            completed_count,
            memory_record_count,
            suggestion,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reminder_crud_snooze_complete_and_validation() {
        let store = ReminderStore::default();
        let t0 = 1_700_000_000_000u64;
        assert!(store.create_reminder("".into(), "".into(), t0 + 60_000, "UTC".into(), t0).is_err());
        assert!(store.create_reminder("Past".into(), "".into(), t0 - 60_000, "UTC".into(), t0).is_err());

        let rem = store
            .create_reminder("Standup".into(), "Daily sync".into(), t0 + 60_000, "Asia/Kolkata".into(), t0)
            .unwrap();
        assert_eq!(rem.status, ReminderStatus::Pending);

        let snoozed = store.snooze_reminder(&rem.id, 10, t0 + 60_000).unwrap();
        assert_eq!(snoozed.status, ReminderStatus::Snoozed);
        assert_eq!(snoozed.scheduled_at_ms, t0 + 60_000 + 600_000);
        assert!(snoozed.notified_at_ms.is_none());

        let completed = store.complete_reminder(&rem.id, t0 + 70_000).unwrap();
        assert_eq!(completed.status, ReminderStatus::Completed);
        assert_eq!(completed.completed_at_ms, Some(t0 + 70_000));

        assert!(store.delete_reminder(&rem.id).unwrap());
        assert!(store.list_reminders().is_empty());
    }

    #[test]
    fn proactive_runtime_triggers_once_and_respects_pause() {
        let store = ReminderStore::default();
        let runtime = ProactiveRuntime::default();
        let t0 = 1_700_000_000_000u64;

        let rem = store
            .create_reminder("Review PR".into(), "".into(), t0 + 60_000, "UTC".into(), t0)
            .unwrap();

        // Paused: does not trigger even after due time.
        let paused_notifs = runtime.evaluate_tick(&store, true, t0 + 120_000);
        assert!(paused_notifs.is_empty());
        assert_eq!(store.list_reminders()[0].status, ReminderStatus::Pending);

        // Resumed: triggers once, second tick does not duplicate.
        let first = runtime.evaluate_tick(&store, false, t0 + 120_000);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].reminder_id, rem.id);
        let second = runtime.evaluate_tick(&store, false, t0 + 125_000);
        assert!(second.is_empty());

        // Dismiss notification works cleanly.
        assert!(runtime.dismiss_notification(&first[0].id));
        assert!(runtime.list_notifications().is_empty());
    }

    #[test]
    fn reminder_recovery_preserves_valid_and_skips_corrupt() {
        let raw = json!({
            "schemaVersion": 1,
            "reminders": [
                {
                    "id": "rem_1",
                    "title": "Valid",
                    "description": "",
                    "scheduledAtMs": 1700000060000u64,
                    "timezone": "UTC",
                    "status": "pending",
                    "notifiedAtMs": null,
                    "snoozedUntilMs": null,
                    "createdAtMs": 1700000000000u64,
                    "updatedAtMs": 1700000000000u64,
                    "completedAtMs": null
                },
                { "id": "broken" }
            ]
        });
        let env = ReminderStore::recover_envelope(Some(raw));
        assert_eq!(env.reminders.len(), 1);
        assert_eq!(env.reminders[0].id, "rem_1");
    }
}
