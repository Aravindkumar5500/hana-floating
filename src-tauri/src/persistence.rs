use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MEMORY_SCHEMA_VERSION: u32 = 1;
pub const AUDIT_SCHEMA_VERSION: u32 = 1;
pub const MAX_AUDIT_RECORDS: usize = 500;
const MAX_MEMORY_CONTENT_CHARS: usize = 2000;

pub fn memory_store_file(is_e2e: bool) -> &'static str {
    if is_e2e {
        "memory.e2e.json"
    } else {
        "memory.json"
    }
}

pub fn audit_store_file(is_e2e: bool) -> &'static str {
    if is_e2e {
        "audit-log.e2e.json"
    } else {
        "audit-log.json"
    }
}

fn now_ms() -> u64 {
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

pub fn sanitize_audit_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_chars)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryKind {
    Fact,
    Preference,
    ProjectContext,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRecord {
    pub id: String,
    pub kind: MemoryKind,
    pub content: String,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEnvelope {
    pub schema_version: u32,
    pub records: Vec<MemoryRecord>,
}

impl Default for MemoryEnvelope {
    fn default() -> Self {
        Self {
            schema_version: MEMORY_SCHEMA_VERSION,
            records: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct MemoryStore {
    inner: Mutex<MemoryEnvelope>,
    io_lock: Mutex<()>,
}

impl MemoryStore {
    pub fn io_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.io_lock
            .lock()
            .map_err(|_| "Memory persistence lock unavailable.".to_string())
    }

    pub fn restore_envelope(&self, envelope: MemoryEnvelope) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = envelope;
        }
    }
    pub fn load_from_value(&self, raw: Option<Value>) {
        let envelope = Self::recover_envelope(raw);
        if let Ok(mut guard) = self.inner.lock() {
            *guard = envelope;
        }
    }

    pub fn recover_envelope(raw: Option<Value>) -> MemoryEnvelope {
        let Some(val) = raw else {
            return MemoryEnvelope::default();
        };
        // Handle both versioned envelope and legacy unversioned array non-destructively.
        let raw_records: Vec<Value> = if let Some(arr) = val.get("records").and_then(Value::as_array) {
            arr.clone()
        } else if let Some(arr) = val.as_array() {
            arr.clone()
        } else {
            return MemoryEnvelope::default();
        };

        let mut recovered = Vec::new();
        for item in raw_records {
            if let Ok(rec) = serde_json::from_value::<MemoryRecord>(item) {
                if !rec.id.trim().is_empty() && !rec.content.trim().is_empty() {
                    recovered.push(rec);
                }
            }
        }
        MemoryEnvelope {
            schema_version: MEMORY_SCHEMA_VERSION,
            records: recovered,
        }
    }

    pub fn export_envelope(&self) -> MemoryEnvelope {
        self.inner
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn list_records(&self) -> Vec<MemoryRecord> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let mut out = guard.records.clone();
        out.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    /// Deterministic read-only keyword/relevance and recency retrieval.
    pub fn search_relevant(&self, query: &str, limit: usize) -> Vec<MemoryRecord> {
        if limit == 0 {
            return Vec::new();
        }
        let records = self.list_records();
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return records.into_iter().take(limit).collect();
        }

        let query_lower = trimmed.to_ascii_lowercase();
        let mut tokens: Vec<String> = query_lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| t.len() >= 2)
            .map(str::to_string)
            .collect();
        tokens.sort();
        tokens.dedup();

        if tokens.is_empty() {
            tokens.push(query_lower.clone());
        }

        let mut scored: Vec<(usize, MemoryRecord)> = records
            .into_iter()
            .filter_map(|rec| {
                let content_lower = rec.content.to_ascii_lowercase();
                let mut score = 0usize;
                if content_lower.contains(&query_lower) {
                    score += 100;
                }
                let words: Vec<&str> = content_lower
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| !w.is_empty())
                    .collect();
                for tok in &tokens {
                    if words.iter().any(|w| w == tok) {
                        score += 15;
                    } else if content_lower.contains(tok.as_str()) {
                        score += 8;
                    }
                }
                if score > 0 {
                    Some((score, rec))
                } else {
                    None
                }
            })
            .collect();

        scored.sort_by(|(sa, ra), (sb, rb)| {
            sb.cmp(sa)
                .then_with(|| rb.updated_at_ms.cmp(&ra.updated_at_ms))
                .then_with(|| ra.id.cmp(&rb.id))
        });
        scored.into_iter().take(limit).map(|(_, rec)| rec).collect()
    }

    pub fn upsert_record(
        &self,
        id: Option<String>,
        kind: MemoryKind,
        content: String,
    ) -> Result<MemoryRecord, String> {
        let clean_content: String = content
            .trim()
            .chars()
            .take(MAX_MEMORY_CONTENT_CHARS)
            .collect();
        if clean_content.is_empty() {
            return Err("Memory content cannot be empty.".into());
        }
        let ts = now_ms();
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Memory store is unavailable.".to_string())?;
        if let Some(existing_id) = id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(rec) = guard.records.iter_mut().find(|r| r.id == existing_id) {
                rec.kind = kind;
                rec.content = clean_content;
                rec.updated_at_ms = ts;
                return Ok(rec.clone());
            }
        }
        let record = MemoryRecord {
            id: id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| random_hex_id("mem")),
            kind,
            content: clean_content,
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        guard.records.push(record.clone());
        Ok(record)
    }

    pub fn delete_record(&self, id: &str) -> Result<bool, String> {
        let trimmed = id.trim();
        if trimmed.is_empty() {
            return Err("Memory record ID is required.".into());
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Memory store is unavailable.".to_string())?;
        let before = guard.records.len();
        guard.records.retain(|r| r.id != trimmed);
        Ok(guard.records.len() != before)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditRecord {
    pub id: String,
    pub timestamp_ms: u64,
    pub execution_id: String,
    pub event_type: String,
    pub tool_name: String,
    pub target: String,
    pub decision: String,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEnvelope {
    pub schema_version: u32,
    pub records: Vec<AuditRecord>,
}

impl Default for AuditEnvelope {
    fn default() -> Self {
        Self {
            schema_version: AUDIT_SCHEMA_VERSION,
            records: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct AuditStore {
    inner: Mutex<AuditEnvelope>,
    io_lock: Mutex<()>,
}

impl AuditStore {
    pub fn io_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.io_lock
            .lock()
            .map_err(|_| "Audit persistence lock unavailable.".to_string())
    }
    pub fn load_from_value(&self, raw: Option<Value>) {
        let envelope = Self::recover_envelope(raw);
        if let Ok(mut guard) = self.inner.lock() {
            *guard = envelope;
        }
    }

    pub fn recover_envelope(raw: Option<Value>) -> AuditEnvelope {
        let Some(val) = raw else {
            return AuditEnvelope::default();
        };
        let Some(arr) = val.get("records").and_then(Value::as_array) else {
            return AuditEnvelope::default();
        };
        let mut recovered = Vec::new();
        for item in arr {
            if let Ok(rec) = serde_json::from_value::<AuditRecord>(item.clone()) {
                if !rec.id.trim().is_empty() && !rec.tool_name.trim().is_empty() {
                    recovered.push(rec);
                }
            }
        }
        if recovered.len() > MAX_AUDIT_RECORDS {
            let drain_count = recovered.len() - MAX_AUDIT_RECORDS;
            recovered.drain(0..drain_count);
        }
        AuditEnvelope {
            schema_version: AUDIT_SCHEMA_VERSION,
            records: recovered,
        }
    }

    pub fn export_envelope(&self) -> AuditEnvelope {
        self.inner
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn record_event(
        &self,
        execution_id: &str,
        event_type: &str,
        tool_name: &str,
        target: &str,
        decision: &str,
        outcome: Option<&str>,
    ) {
        let entry = AuditRecord {
            id: random_hex_id("aud"),
            timestamp_ms: now_ms(),
            execution_id: sanitize_audit_text(execution_id, 64),
            event_type: sanitize_audit_text(event_type, 48),
            tool_name: sanitize_audit_text(tool_name, 80),
            target: sanitize_audit_text(target, 120),
            decision: sanitize_audit_text(decision, 48),
            outcome: outcome.map(|o| sanitize_audit_text(o, 200)),
        };
        if let Ok(mut guard) = self.inner.lock() {
            guard.records.push(entry);
            if guard.records.len() > MAX_AUDIT_RECORDS {
                let excess = guard.records.len() - MAX_AUDIT_RECORDS;
                guard.records.drain(0..excess);
            }
        }
    }

    pub fn list_records(&self, limit: usize) -> Vec<AuditRecord> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let cap = limit.clamp(1, MAX_AUDIT_RECORDS);
        guard.records.iter().rev().take(cap).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn memory_store_crud_and_validation() {
        let store = MemoryStore::default();
        assert!(store.upsert_record(None, MemoryKind::Fact, "   ".into()).is_err());

        let created = store
            .upsert_record(None, MemoryKind::Preference, "Prefers concise summaries".into())
            .unwrap();
        assert_eq!(created.kind, MemoryKind::Preference);
        assert_eq!(store.list_records().len(), 1);

        let updated = store
            .upsert_record(
                Some(created.id.clone()),
                MemoryKind::Fact,
                "Uses Windows 11".into(),
            )
            .unwrap();
        assert_eq!(updated.id, created.id);
        assert_eq!(updated.created_at_ms, created.created_at_ms);
        assert!(updated.updated_at_ms >= created.updated_at_ms);

        assert!(store.delete_record(&created.id).unwrap());
        assert!(!store.delete_record(&created.id).unwrap());
        assert!(store.list_records().is_empty());

        // Rollback via restore_envelope restores prior state cleanly.
        let rec = store.upsert_record(None, MemoryKind::Fact, "Saved".into()).unwrap();
        let snapshot = store.export_envelope();
        store.delete_record(&rec.id).unwrap();
        assert!(store.list_records().is_empty());
        store.restore_envelope(snapshot);
        assert_eq!(store.list_records().len(), 1);
    }

    #[test]
    fn memory_store_search_relevant_ranks_and_bounds_without_mutating() {
        let store = MemoryStore::default();
        let r1 = store
            .upsert_record(
                Some("mem_a".into()),
                MemoryKind::ProjectContext,
                "Hana uses Tauri 2 and Rust for desktop automation".into(),
            )
            .unwrap();
        let r2 = store
            .upsert_record(
                Some("mem_b".into()),
                MemoryKind::Preference,
                "User prefers dark theme and concise replies".into(),
            )
            .unwrap();
        let r3 = store
            .upsert_record(
                Some("mem_c".into()),
                MemoryKind::Fact,
                "Rust backend owns PolicyEngine and ExecutionManager".into(),
            )
            .unwrap();

        // Keyword relevance ranks matching records first, even if non-matching is newer.
        let rust_hits = store.search_relevant("Rust PolicyEngine", 5);
        assert_eq!(rust_hits.len(), 2);
        assert_eq!(rust_hits[0].id, r3.id);
        assert_eq!(rust_hits[1].id, r1.id);

        // Result limit is respected.
        let limited = store.search_relevant("Rust", 1);
        assert_eq!(limited.len(), 1);
        assert_eq!(store.search_relevant("Rust", 0).len(), 0);

        // Empty query returns bounded recent records deterministically (including same-ms tie-break by id ASC).
        let empty_hits = store.search_relevant("   ", 2);
        assert_eq!(empty_hits.len(), 2);

        // Same-timestamp deterministic tie-breaking by id ASC.
        let same_ts_store = MemoryStore::recover_envelope(Some(json!([
            { "id": "mem_z", "kind": "fact", "content": "Zeta", "createdAtMs": 500, "updatedAtMs": 500 },
            { "id": "mem_a", "kind": "fact", "content": "Alpha", "createdAtMs": 500, "updatedAtMs": 500 }
        ])));
        let tie_store = MemoryStore::default();
        tie_store.restore_envelope(same_ts_store);
        let ordered = tie_store.list_records();
        assert_eq!(ordered[0].id, "mem_a");
        assert_eq!(ordered[1].id, "mem_z");

        // Retrieval never mutates stored records.
        assert_eq!(store.list_records().len(), 3);
        let ids: Vec<String> = store.list_records().into_iter().map(|r| r.id).collect();
        assert!(ids.contains(&r1.id) && ids.contains(&r2.id) && ids.contains(&r3.id));
    }

    #[test]
    fn memory_store_recovers_non_destructively_from_legacy_and_corrupt_records() {
        let legacy = json!([
            {
                "id": "mem_1",
                "kind": "fact",
                "content": "Works on Hana",
                "createdAtMs": 100,
                "updatedAtMs": 100
            },
            {
                "id": "corrupt_missing_content"
            }
        ]);
        let recovered = MemoryStore::recover_envelope(Some(legacy));
        assert_eq!(recovered.schema_version, MEMORY_SCHEMA_VERSION);
        assert_eq!(recovered.records.len(), 1);
        assert_eq!(recovered.records[0].id, "mem_1");
    }

    #[test]
    fn audit_store_records_sanitizes_and_bounds_entries() {
        let store = AuditStore::default();
        store.record_event(
            "exec_1",
            "tool_allowed",
            "open_windows_app",
            "Notepad\nFAKE_LINE",
            "allow",
            Some("ok\r\nline"),
        );
        let list = store.list_records(10);
        assert_eq!(list.len(), 1);
        assert!(!list[0].target.contains('\n'));
        assert!(!list[0].outcome.as_deref().unwrap().contains('\r'));

        for i in 0..(MAX_AUDIT_RECORDS + 25) {
            store.record_event(&format!("exec_{i}"), "tick", "tool", "target", "allow", None);
        }
        assert_eq!(store.export_envelope().records.len(), MAX_AUDIT_RECORDS);
    }

    #[test]
    fn audit_store_recovers_from_corrupt_envelope() {
        let raw = json!({
            "schemaVersion": 1,
            "records": [
                {
                    "id": "aud_1",
                    "timestampMs": 500,
                    "executionId": "exec_1",
                    "eventType": "approval_resolved",
                    "toolName": "close_windows_app",
                    "target": "Notepad",
                    "decision": "approved",
                    "outcome": null
                },
                { "bad": true }
            ]
        });
        let env = AuditStore::recover_envelope(Some(raw));
        assert_eq!(env.records.len(), 1);
        assert_eq!(env.records[0].id, "aud_1");
    }
}
