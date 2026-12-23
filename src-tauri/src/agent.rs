use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

use crate::llm::CancelSignal;
use crate::persistence::{MemoryRecord, MemoryStore};
use crate::proactive::{ProactiveContextSummary, ProactiveRuntime, ReminderRecord, ReminderStatus, ReminderStore};

const MAX_CONVERSATION_TURNS: usize = 80;
const MAX_RECENT_RUNS: usize = 32;

fn random_agent_id(prefix: &str) -> String {
    let mut bytes = [0u8; 8];
    let _ = getrandom::getrandom(&mut bytes);
    let mut out = String::with_capacity(prefix.len() + 17);
    out.push_str(prefix);
    out.push('_');
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentMessageRole {
    User,
    Assistant,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentMessage {
    pub id: String,
    pub role: AgentMessageRole,
    pub content: String,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentGoalSummary {
    pub id: String,
    pub title: String,
    pub status: String,
    pub pending_steps: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentRunStatus {
    Idle,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgentStreamKind {
    Status,
    Delta,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentStreamEvent {
    pub run_id: String,
    pub kind: AgentStreamKind,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentTurnOutput {
    pub run_id: String,
    pub intent: AgentIntent,
    pub reply: String,
    pub status: AgentRunStatus,
    pub mode_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatusView {
    pub active_run: Option<AgentRunSnapshot>,
    pub recent_runs: Vec<AgentRunSnapshot>,
    pub recent_messages: Vec<AgentMessage>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunSnapshot {
    pub run_id: String,
    pub status: AgentRunStatus,
    pub intent_kind: String,
    pub started_at_ms: u64,
    pub updated_at_ms: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AppIntentAction {
    Open,
    Close,
    ListRunning,
    SystemStats,
    OpenFileManager,
    OpenTaskManager,
    CloseTaskManager,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentIntent {
    Note { title: String, body: String },
    Checklist { items: Vec<String> },
    FileSearch { query: String },
    Application { action: AppIntentAction, target: String },
    Reminder { minutes: u64, message: String },
    Goal { goal: String },
    ConversationFallback { prompt: String },
}

impl AgentIntent {
    pub fn kind_name(&self) -> &'static str {
        match self {
            AgentIntent::Note { .. } => "note",
            AgentIntent::Checklist { .. } => "checklist",
            AgentIntent::FileSearch { .. } => "file_search",
            AgentIntent::Application { .. } => "application",
            AgentIntent::Reminder { .. } => "reminder",
            AgentIntent::Goal { .. } => "goal",
            AgentIntent::ConversationFallback { .. } => "conversation_fallback",
        }
    }
}

pub struct IntentRouter;

impl IntentRouter {
    /// Deterministic intent classification with strict precedence to avoid conflicts.
    pub fn classify(raw: &str) -> AgentIntent {
        let text = raw.trim();
        if text.is_empty() {
            return AgentIntent::ConversationFallback {
                prompt: String::new(),
            };
        }
        let lower = text.to_ascii_lowercase();

        // 1. Explicit Goal / Muse workflow prefix.
        if let Some(goal) = Self::parse_goal_intent(text, &lower) {
            return AgentIntent::Goal { goal };
        }

        // 2. Explicit Reminder (must precede Note so "remember/remind me in 10 min" is a reminder).
        if let Some((minutes, message)) = Self::parse_reminder_intent(text, &lower) {
            return AgentIntent::Reminder { minutes, message };
        }

        // 3. Explicit Application / OS Control intents (must precede FileSearch so "open file manager" isn't a file search).
        if let Some((action, target)) = Self::parse_application_intent(text, &lower) {
            return AgentIntent::Application { action, target };
        }

        // 4. Checklist / To-do list intents.
        if let Some(items) = Self::parse_checklist_intent(text, &lower) {
            return AgentIntent::Checklist { items };
        }

        // 5. Note intents.
        if let Some((title, body)) = Self::parse_note_intent(text, &lower) {
            return AgentIntent::Note { title, body };
        }

        // 6. Workspace File Search intents.
        if let Some(query) = Self::parse_file_search_intent(text, &lower) {
            return AgentIntent::FileSearch { query };
        }

        // 7. LLM-backed conversation fallback.
        AgentIntent::ConversationFallback {
            prompt: text.to_string(),
        }
    }

    fn parse_goal_intent(text: &str, lower: &str) -> Option<String> {
        let trimmed_lower = lower.trim();
        for prefix in ["goal:", "goal-", "muse:", "muse-", "new goal:", "set goal:", "set a goal:", "create goal:", "create a goal:", "add goal:", "add a goal:"] {
            if let Some(rest_lower) = trimmed_lower.strip_prefix(prefix) {
                let rest = text[prefix.len()..].trim();
                let _ = rest_lower;
                return Some(rest.to_string());
            }
        }

        if matches!(
            trimmed_lower,
            "goal" | "muse" | "set goal" | "set a goal" | "create goal" | "create a goal" | "new goal" | "add goal" | "add a goal" | "i set goal" | "i want to set a goal"
        ) {
            return Some(String::new());
        }

        if trimmed_lower.ends_with('?')
            || trimmed_lower.starts_with("what ")
            || trimmed_lower.starts_with("how ")
            || trimmed_lower.starts_with("why ")
            || trimmed_lower.starts_with("show ")
            || trimmed_lower.starts_with("list ")
        {
            return None;
        }

        for marker in [
            "i want to set a goal",
            "i want to set goal",
            "i set a goal",
            "i set goal",
            "set a new goal",
            "set new goal",
            "set a goal",
            "set goal",
            "create a new goal",
            "create new goal",
            "create a goal",
            "create goal",
            "add a new goal",
            "add a goal",
            "add goal",
            "make a goal",
            "start a goal",
            "my goal is",
        ] {
            if let Some(rest_lower) = trimmed_lower.strip_prefix(marker) {
                let mut rest = text[marker.len()..].trim();
                for sep in [":", "-", "for ", "to ", "about ", "on "] {
                    if let Some(stripped) = rest.to_ascii_lowercase().strip_prefix(sep) {
                        let _ = stripped;
                        rest = rest[sep.len()..].trim();
                        break;
                    }
                }
                return Some(rest.to_string());
            }
        }
        None
    }

    fn parse_reminder_intent(text: &str, lower: &str) -> Option<(u64, String)> {
        // Match "remind me in <N> <unit> [to <message>]"
        let idx = lower.find("remind me")?;
        let after = &lower[idx + "remind me".len()..];
        let orig_after = &text[idx + "remind me".len()..];
        let after_trim = after.trim_start();
        let orig_trim = orig_after.trim_start();

        let (num_slice, orig_num_slice) = if let Some(rest) = after_trim.strip_prefix("in ") {
            let trimmed_orig = orig_trim[3..].trim_start();
            (rest.trim_start(), trimmed_orig)
        } else {
            (after_trim, orig_trim)
        };

        let digits_len = num_slice.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits_len == 0 {
            return None;
        }
        let amount: u64 = num_slice[..digits_len].parse().ok()?;
        if amount == 0 {
            return None;
        }
        let unit_and_msg = num_slice[digits_len..].trim_start();
        let orig_unit_and_msg = orig_num_slice[digits_len..].trim_start();

        let (mult, consumed) = if unit_and_msg.starts_with("hours") {
            (60u64, "hours".len())
        } else if unit_and_msg.starts_with("hour") {
            (60u64, "hour".len())
        } else if unit_and_msg.starts_with("hrs") {
            (60u64, "hrs".len())
        } else if unit_and_msg.starts_with("hr") {
            (60u64, "hr".len())
        } else if unit_and_msg.starts_with('h') && !unit_and_msg[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            (60u64, 1)
        } else if unit_and_msg.starts_with("minutes") {
            (1u64, "minutes".len())
        } else if unit_and_msg.starts_with("minute") {
            (1u64, "minute".len())
        } else if unit_and_msg.starts_with("mins") {
            (1u64, "mins".len())
        } else if unit_and_msg.starts_with("min") {
            (1u64, "min".len())
        } else if unit_and_msg.starts_with('m') && !unit_and_msg[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            (1u64, 1)
        } else {
            return None;
        };

        let mut msg = orig_unit_and_msg[consumed..].trim();
        if let Some(stripped) = msg.strip_prefix("to ").or_else(|| msg.strip_prefix("TO ")) {
            msg = stripped.trim();
        }
        let clean_msg = if msg.is_empty() {
            "Reminder".to_string()
        } else {
            msg.to_string()
        };
        Some((amount.saturating_mul(mult), clean_msg))
    }

    fn parse_application_intent(text: &str, lower: &str) -> Option<(AppIntentAction, String)> {
        if lower == "list running apps" || lower == "running apps" || lower == "what apps are open" {
            return Some((AppIntentAction::ListRunning, String::new()));
        }
        if lower == "check cpu"
            || lower == "system stats"
            || lower == "check system stats"
            || lower == "cpu usage"
        {
            return Some((AppIntentAction::SystemStats, String::new()));
        }
        if lower == "open file manager" || lower == "open file explorer" || lower == "open explorer" {
            return Some((AppIntentAction::OpenFileManager, "File Explorer".into()));
        }
        if lower == "open task manager" {
            return Some((AppIntentAction::OpenTaskManager, "Task Manager".into()));
        }
        if lower == "close task manager" {
            return Some((AppIntentAction::CloseTaskManager, "Task Manager".into()));
        }

        for prefix in ["open app ", "launch app ", "start app "] {
            if lower.starts_with(prefix) {
                let target = text[prefix.len()..].trim();
                if !target.is_empty() && target.len() <= 60 {
                    return Some((AppIntentAction::Open, target.to_string()));
                }
            }
        }
        for prefix in ["open ", "launch "] {
            if let Some(rest_lower) = lower.strip_prefix(prefix) {
                if text.ends_with('?')
                    || rest_lower.starts_with("file ")
                    || rest_lower == "note"
                    || rest_lower.starts_with("note ")
                    || rest_lower.starts_with("notes")
                    || rest_lower.starts_with("pet gallery")
                    || Self::is_conversational_phrase(rest_lower)
                {
                    return None;
                }
                let target = text[prefix.len()..].trim();
                if !target.is_empty() && target.len() <= 60 {
                    return Some((AppIntentAction::Open, target.to_string()));
                }
            }
        }
        for prefix in ["close app ", "quit app "] {
            if lower.starts_with(prefix) {
                let target = text[prefix.len()..].trim();
                if !target.is_empty() && target.len() <= 60 {
                    return Some((AppIntentAction::Close, target.to_string()));
                }
            }
        }
        if let Some(rest_lower) = lower.strip_prefix("close ") {
            if !text.ends_with('?') && !Self::is_conversational_phrase(rest_lower) {
                let target = text["close ".len()..].trim();
                if !target.is_empty() && target.len() <= 60 {
                    return Some((AppIntentAction::Close, target.to_string()));
                }
            }
        }
        None
    }

    fn is_conversational_phrase(rest_lower: &str) -> bool {
        let words: Vec<&str> = rest_lower.split_whitespace().collect();
        if words.is_empty() || words.len() > 4 {
            return true;
        }
        let first = words[0];
        if matches!(
            first,
            "source" | "question" | "questions" | "alternatives" | "enough" | "a" | "an" | "why" | "how" | "what" | "when" | "where" | "who"
        ) {
            return true;
        }
        words
            .iter()
            .any(|w| matches!(*w, "about" | "alternatives" | "between" | "enough" | "because"))
    }

    fn parse_checklist_intent(text: &str, lower: &str) -> Option<Vec<String>> {
        let keywords = [
            "checklist",
            "to-do list",
            "todo list",
            "to do list",
            "task list",
        ];
        let verbs = ["make ", "create ", "build ", "write "];
        if !verbs.iter().any(|v| lower.starts_with(v)) {
            return None;
        }
        let matched_kw = keywords.iter().find(|kw| lower.contains(*kw))?;
        let idx = lower.find(matched_kw)? + matched_kw.len();
        let after = text[idx..].trim_start_matches(|c: char| c == ':' || c == '-' || c.is_whitespace());
        let items = after
            .split([',', ';', '\n'])
            .map(|s| s.trim().trim_start_matches(['-', '*', '•', ' ']).trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        Some(items)
    }

    fn parse_note_intent(text: &str, lower: &str) -> Option<(String, String)> {
        let is_remember_question = lower.starts_with("remember ")
            && (text.ends_with('?')
                || lower.starts_with("remember when ")
                || lower.starts_with("remember why ")
                || lower.starts_with("remember how ")
                || lower.starts_with("remember what ")
                || lower.starts_with("remember where ")
                || lower.starts_with("remember who ")
                || lower.starts_with("remember if ")
                || lower.starts_with("remember whether "));
        let is_note = !is_remember_question
            && (lower.starts_with("note:")
                || lower.starts_with("note ")
                || lower.starts_with("remember:")
                || lower.starts_with("remember ")
                || ((lower.starts_with("save ")
                    || lower.starts_with("add ")
                    || lower.starts_with("create ")
                    || lower.starts_with("write ")
                    || lower.starts_with("jot "))
                    && (lower.contains(" note") || lower.contains(" memo"))));
        if !is_note {
            return None;
        }
        // Strip leading command phrases cleanly.
        let mut rest = text;
        for pat in [
            "save a note",
            "add a note",
            "create a note",
            "write a note",
            "jot a note",
            "save note",
            "add note",
            "create note",
            "write note",
            "remember that",
            "remember",
            "note",
        ] {
            if rest.to_ascii_lowercase().starts_with(pat) {
                rest = rest[pat.len()..].trim_start_matches([':', '-', '—', ' ']);
                break;
            }
        }
        let rest = rest.trim();
        if rest.is_empty() {
            return None;
        }
        if let Some((t, b)) = rest.split_once('—') {
            return Some((
                t.trim().chars().take(48).collect(),
                b.trim().to_string(),
            ));
        }
        if let Some((t, b)) = rest.split_once(':') {
            if t.trim().len() <= 48 && !b.trim().is_empty() {
                return Some((t.trim().to_string(), b.trim().to_string()));
            }
        }
        let title: String = rest.lines().next().unwrap_or("Quick note").chars().take(48).collect();
        Some((title.trim().to_string(), rest.to_string()))
    }

    fn parse_file_search_intent(text: &str, lower: &str) -> Option<String> {
        for prefix in [
            "search files for ",
            "search for ",
            "find file ",
            "find ",
            "locate ",
            "look for ",
            "open file ",
        ] {
            if lower.starts_with(prefix) {
                let rest = text[prefix.len()..].trim();
                let rest_lower = rest.to_ascii_lowercase();
                if rest.is_empty() || rest_lower.contains("note") {
                    return None;
                }
                let cleaned = rest
                    .trim_end_matches(" in files")
                    .trim_end_matches(" in workspace")
                    .trim();
                if !cleaned.is_empty() {
                    return Some(cleaned.to_string());
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContextLimits {
    pub max_conversation_turns: usize,
    pub max_memory_records: usize,
    pub max_goal_summaries: usize,
    pub max_upcoming_reminders: usize,
    pub max_total_chars: usize,
}

impl Default for ContextLimits {
    fn default() -> Self {
        Self {
            max_conversation_turns: 8,
            max_memory_records: 5,
            max_goal_summaries: 3,
            max_upcoming_reminders: 5,
            max_total_chars: 6000,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentContext {
    pub recent_turns: Vec<AgentMessage>,
    pub relevant_memories: Vec<MemoryRecord>,
    pub active_goals: Vec<AgentGoalSummary>,
    pub proactive_summary: Option<ProactiveContextSummary>,
    pub upcoming_reminders: Vec<ReminderRecord>,
    pub estimated_chars: usize,
    pub truncated: bool,
}

pub struct ContextBuilder;

impl ContextBuilder {
    /// Assemble bounded, strictly read-only context from conversation, memory, goals, and proactive reminders.
    pub fn build(
        conversation: &[AgentMessage],
        memory: &MemoryStore,
        goals: &[AgentGoalSummary],
        proactive: &ProactiveRuntime,
        reminders: &ReminderStore,
        monitoring_paused: bool,
        now_ms: u64,
        query: &str,
        limits: ContextLimits,
    ) -> AgentContext {
        let mut recent_turns: Vec<AgentMessage> = if limits.max_conversation_turns == 0 {
            Vec::new()
        } else {
            let start = conversation.len().saturating_sub(limits.max_conversation_turns);
            conversation[start..].to_vec()
        };

        let mut relevant_memories = memory.search_relevant(query, limits.max_memory_records);

        let mut active_goals: Vec<AgentGoalSummary> = goals
            .iter()
            .filter(|g| g.status != "done" && g.status != "cancelled")
            .take(limits.max_goal_summaries)
            .cloned()
            .collect();

        let mut proactive_summary = Some(proactive.context_summary(reminders, memory, monitoring_paused, now_ms));

        let mut upcoming_reminders: Vec<ReminderRecord> = reminders
            .list_reminders()
            .into_iter()
            .filter(|r| {
                matches!(
                    r.status,
                    ReminderStatus::Pending | ReminderStatus::Due | ReminderStatus::Snoozed
                )
            })
            .collect();
        upcoming_reminders.sort_by(|a, b| {
            a.scheduled_at_ms
                .cmp(&b.scheduled_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        upcoming_reminders.truncate(limits.max_upcoming_reminders);

        let mut truncated = conversation.len() > recent_turns.len()
            || goals.iter().filter(|g| g.status != "done" && g.status != "cancelled").count() > active_goals.len();

        let calc_chars = |turns: &[AgentMessage],
                          mems: &[MemoryRecord],
                          gs: &[AgentGoalSummary],
                          rems: &[ReminderRecord],
                          summary: &Option<ProactiveContextSummary>| -> usize {
            let mut total = 0usize;
            for t in turns {
                total += t.content.chars().count();
            }
            for m in mems {
                total += m.content.chars().count();
            }
            for g in gs {
                total += g.title.chars().count();
            }
            for r in rems {
                total += r.title.chars().count() + r.description.chars().count();
            }
            if let Some(s) = summary {
                if let Some(sug) = &s.suggestion {
                    total += sug.chars().count();
                }
            }
            total
        };

        let mut estimated_chars = calc_chars(
            &recent_turns,
            &relevant_memories,
            &active_goals,
            &upcoming_reminders,
            &proactive_summary,
        );

        while estimated_chars > limits.max_total_chars {
            truncated = true;
            if recent_turns.len() > 1 {
                recent_turns.remove(0);
            } else if !upcoming_reminders.is_empty() {
                upcoming_reminders.pop();
            } else if !active_goals.is_empty() {
                active_goals.pop();
            } else if !relevant_memories.is_empty() {
                relevant_memories.pop();
            } else if let Some(last) = recent_turns.first_mut() {
                let overhead_chars = proactive_summary
                    .as_ref()
                    .and_then(|s| s.suggestion.as_ref())
                    .map(|s| s.chars().count())
                    .unwrap_or(0);
                if overhead_chars > limits.max_total_chars {
                    if let Some(summary) = proactive_summary.as_mut() {
                        summary.suggestion = None;
                    }
                    last.content.clear();
                } else {
                    let allowed = limits.max_total_chars.saturating_sub(overhead_chars);
                    let keep = allowed.min(last.content.chars().count());
                    last.content = last.content.chars().take(keep).collect();
                }
                estimated_chars = calc_chars(
                    &recent_turns,
                    &relevant_memories,
                    &active_goals,
                    &upcoming_reminders,
                    &proactive_summary,
                );
                break;
            } else {
                if let Some(summary) = proactive_summary.as_mut() {
                    summary.suggestion = None;
                }
                estimated_chars = 0;
                break;
            }
            estimated_chars = calc_chars(
                &recent_turns,
                &relevant_memories,
                &active_goals,
                &upcoming_reminders,
                &proactive_summary,
            );
        }

        AgentContext {
            recent_turns,
            relevant_memories,
            active_goals,
            proactive_summary,
            upcoming_reminders,
            estimated_chars,
            truncated,
        }
    }
}

struct ActiveAgentRun {
    snapshot: AgentRunSnapshot,
    cancel_signal: Arc<CancelSignal>,
}

#[derive(Default)]
struct AgentRuntimeInner {
    active_run: Option<ActiveAgentRun>,
    recent_runs: Vec<AgentRunSnapshot>,
    conversation: Vec<AgentMessage>,
}

/// Rust-owned AgentRuntime foundation managing active run lifecycle and bounded conversation state.
#[derive(Default)]
pub struct AgentRuntime {
    inner: Mutex<AgentRuntimeInner>,
}

impl AgentRuntime {
    pub fn begin_run(&self, intent_kind: &str, now_ms: u64) -> Result<AgentRunSnapshot, String> {
        self.begin_run_with_id(None, intent_kind, now_ms)
    }

    pub fn begin_run_with_id(
        &self,
        run_id: Option<String>,
        intent_kind: &str,
        now_ms: u64,
    ) -> Result<AgentRunSnapshot, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Agent runtime is unavailable.".to_string())?;
        if let Some(active) = &guard.active_run {
            if active.snapshot.status == AgentRunStatus::Running {
                return Err("An agent run is already in progress.".into());
            }
        }
        let resolved_id = run_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| random_agent_id("run"));
        if guard.recent_runs.iter().any(|r| r.run_id == resolved_id) {
            return Err("Duplicate agent run ID.".into());
        }
        let snap = AgentRunSnapshot {
            run_id: resolved_id,
            status: AgentRunStatus::Running,
            intent_kind: intent_kind.to_string(),
            started_at_ms: now_ms,
            updated_at_ms: now_ms,
            error: None,
        };
        guard.active_run = Some(ActiveAgentRun {
            snapshot: snap.clone(),
            cancel_signal: Arc::new(CancelSignal::new()),
        });
        Ok(snap)
    }

    pub fn run_cancel_signal(&self, run_id: &str) -> Option<Arc<CancelSignal>> {
        self.inner.lock().ok().and_then(|g| {
            g.active_run
                .as_ref()
                .filter(|active| active.snapshot.run_id == run_id)
                .map(|active| Arc::clone(&active.cancel_signal))
        })
    }

    pub fn complete_run(&self, run_id: &str, now_ms: u64) -> Result<AgentRunSnapshot, String> {
        self.finish_run(run_id, AgentRunStatus::Completed, None, now_ms)
    }

    pub fn fail_run(&self, run_id: &str, error: String, now_ms: u64) -> Result<AgentRunSnapshot, String> {
        self.finish_run(run_id, AgentRunStatus::Failed, Some(error), now_ms)
    }

    pub fn cancel_run(&self, run_id: &str, now_ms: u64) -> Result<AgentRunSnapshot, String> {
        self.finish_run(
            run_id,
            AgentRunStatus::Cancelled,
            Some("Cancelled by user.".into()),
            now_ms,
        )
    }

    fn finish_run(
        &self,
        run_id: &str,
        status: AgentRunStatus,
        error: Option<String>,
        now_ms: u64,
    ) -> Result<AgentRunSnapshot, String> {
        let (finished, cancel_signal) = {
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| "Agent runtime is unavailable.".to_string())?;
            let Some(mut active) = guard.active_run.take() else {
                return Err("No active agent run found.".into());
            };
            if active.snapshot.run_id != run_id {
                guard.active_run = Some(active);
                return Err("Run ID does not match active agent run.".into());
            }
            active.snapshot.status = status;
            active.snapshot.updated_at_ms = now_ms;
            active.snapshot.error = error;
            guard.recent_runs.insert(0, active.snapshot.clone());
            if guard.recent_runs.len() > MAX_RECENT_RUNS {
                guard.recent_runs.truncate(MAX_RECENT_RUNS);
            }
            (active.snapshot, active.cancel_signal)
        };
        if status == AgentRunStatus::Cancelled {
            cancel_signal.cancel();
        }
        Ok(finished)
    }

    pub fn active_run(&self) -> Option<AgentRunSnapshot> {
        self.inner.lock().ok().and_then(|g| g.active_run.as_ref().map(|a| a.snapshot.clone()))
    }

    pub fn recent_runs(&self, limit: usize) -> Vec<AgentRunSnapshot> {
        self.inner
            .lock()
            .map(|g| g.recent_runs.iter().take(limit).cloned().collect())
            .unwrap_or_default()
    }

    pub fn cancel_all_active(&self, now_ms: u64) -> Option<AgentRunSnapshot> {
        let active_id = self.active_run().map(|r| r.run_id)?;
        self.cancel_run(&active_id, now_ms).ok()
    }

    pub fn status_view(&self) -> AgentStatusView {
        AgentStatusView {
            active_run: self.active_run(),
            recent_runs: self.recent_runs(10),
            recent_messages: self.recent_messages(20),
        }
    }

    pub fn append_message(
        &self,
        role: AgentMessageRole,
        content: String,
        now_ms: u64,
    ) -> Result<AgentMessage, String> {
        let clean = content.trim().to_string();
        if clean.is_empty() {
            return Err("Message content cannot be empty.".into());
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Agent runtime is unavailable.".to_string())?;
        let msg = AgentMessage {
            id: random_agent_id("msg"),
            role,
            content: clean,
            created_at_ms: now_ms,
        };
        guard.conversation.push(msg.clone());
        if guard.conversation.len() > MAX_CONVERSATION_TURNS {
            let overflow = guard.conversation.len() - MAX_CONVERSATION_TURNS;
            guard.conversation.drain(0..overflow);
        }
        Ok(msg)
    }

    pub fn recent_messages(&self, limit: usize) -> Vec<AgentMessage> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let start = guard.conversation.len().saturating_sub(limit);
        guard.conversation[start..].to_vec()
    }

    pub fn prepare_turn(
        &self,
        input: &str,
        memory: &MemoryStore,
        proactive: &ProactiveRuntime,
        reminders: &ReminderStore,
        active_goals: &[AgentGoalSummary],
        monitoring_paused: bool,
        now_ms: u64,
    ) -> (AgentIntent, AgentContext) {
        let intent = IntentRouter::classify(input);
        let turns = self.recent_messages(ContextLimits::default().max_conversation_turns);
        let ctx = ContextBuilder::build(
            &turns,
            memory,
            active_goals,
            proactive,
            reminders,
            monitoring_paused,
            now_ms,
            input,
            ContextLimits::default(),
        );
        (intent, ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::MemoryKind;

    #[test]
    fn intent_router_classifies_all_categories_without_conflict() {
        assert_eq!(
            IntentRouter::classify("save a note: Sprint — finalize Phase 1"),
            AgentIntent::Note {
                title: "Sprint".into(),
                body: "finalize Phase 1".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("make a checklist: design, build, test"),
            AgentIntent::Checklist {
                items: vec!["design".into(), "build".into(), "test".into()],
            }
        );
        assert_eq!(
            IntentRouter::classify("find budget in workspace"),
            AgentIntent::FileSearch {
                query: "budget".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("open file manager"),
            AgentIntent::Application {
                action: AppIntentAction::OpenFileManager,
                target: "File Explorer".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("open Notepad"),
            AgentIntent::Application {
                action: AppIntentAction::Open,
                target: "Notepad".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("remind me in 15 min to review PRs"),
            AgentIntent::Reminder {
                minutes: 15,
                message: "review PRs".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("goal: summarize project status"),
            AgentIntent::Goal {
                goal: "summarize project status".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("i set goal for teating"),
            AgentIntent::Goal {
                goal: "teating".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("create a goal to organize notes"),
            AgentIntent::Goal {
                goal: "organize notes".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("goal:"),
            AgentIntent::Goal {
                goal: String::new(),
            }
        );
        assert_eq!(
            IntentRouter::classify("set a goal"),
            AgentIntent::Goal {
                goal: String::new(),
            }
        );
    }

    #[test]
    fn intent_router_falls_back_cleanly_on_conversation_and_empty_input() {
        assert_eq!(
            IntentRouter::classify("   "),
            AgentIntent::ConversationFallback {
                prompt: String::new(),
            }
        );
        assert_eq!(
            IntentRouter::classify("Why is the sky blue?"),
            AgentIntent::ConversationFallback {
                prompt: "Why is the sky blue?".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("find my notes"),
            AgentIntent::ConversationFallback {
                prompt: "find my notes".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("open source alternatives to Docker"),
            AgentIntent::ConversationFallback {
                prompt: "open source alternatives to Docker".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("remember when we discussed Rust?"),
            AgentIntent::ConversationFallback {
                prompt: "remember when we discussed Rust?".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("close the gap on Q4 goals?"),
            AgentIntent::ConversationFallback {
                prompt: "close the gap on Q4 goals?".into(),
            }
        );
        assert_eq!(
            IntentRouter::classify("what are my goals?"),
            AgentIntent::ConversationFallback {
                prompt: "what are my goals?".into(),
            }
        );
    }

    #[test]
    fn context_builder_enforces_limits_and_remains_read_only() {
        let memory = MemoryStore::default();
        memory
            .upsert_record(Some("m1".into()), MemoryKind::Fact, "Project uses Rust and Tauri".into())
            .unwrap();
        memory
            .upsert_record(Some("m2".into()), MemoryKind::Preference, "Prefers short checklists".into())
            .unwrap();
        memory
            .upsert_record(Some("m3".into()), MemoryKind::Fact, "Rust PolicyEngine guards tools".into())
            .unwrap();

        let reminders = ReminderStore::default();
        let t0 = 1_700_000_000_000u64;
        reminders
            .create_reminder("Standup".into(), "Daily sync".into(), t0 + 120_000, "UTC".into(), t0)
            .unwrap();
        reminders
            .create_reminder("Lunch".into(), "".into(), t0 + 300_000, "UTC".into(), t0)
            .unwrap();
        let proactive = ProactiveRuntime::default();

        let turns = vec![
            AgentMessage {
                id: "1".into(),
                role: AgentMessageRole::User,
                content: "First turn".into(),
                created_at_ms: 1,
            },
            AgentMessage {
                id: "2".into(),
                role: AgentMessageRole::Assistant,
                content: "Second turn".into(),
                created_at_ms: 2,
            },
            AgentMessage {
                id: "3".into(),
                role: AgentMessageRole::User,
                content: "Third turn".into(),
                created_at_ms: 3,
            },
        ];
        let goals = vec![
            AgentGoalSummary {
                id: "g1".into(),
                title: "Active goal".into(),
                status: "running".into(),
                pending_steps: 2,
            },
            AgentGoalSummary {
                id: "g2".into(),
                title: "Done goal".into(),
                status: "done".into(),
                pending_steps: 0,
            },
        ];

        let ctx = ContextBuilder::build(
            &turns,
            &memory,
            &goals,
            &proactive,
            &reminders,
            false,
            t0,
            "Rust PolicyEngine",
            ContextLimits {
                max_conversation_turns: 2,
                max_memory_records: 2,
                max_goal_summaries: 1,
                max_upcoming_reminders: 1,
                max_total_chars: 200,
            },
        );

        assert_eq!(ctx.recent_turns.len(), 2);
        assert_eq!(ctx.recent_turns[0].id, "2");
        assert_eq!(ctx.relevant_memories.len(), 2);
        assert_eq!(ctx.relevant_memories[0].id, "m3");
        assert_eq!(ctx.active_goals.len(), 1);
        assert_eq!(ctx.active_goals[0].id, "g1");
        assert_eq!(ctx.upcoming_reminders.len(), 1);
        assert_eq!(ctx.upcoming_reminders[0].title, "Standup");
        assert!(ctx.estimated_chars <= 200);
        assert!(ctx.truncated);

        // Verify read-only: stores untouched.
        assert_eq!(memory.list_records().len(), 3);
        assert_eq!(reminders.list_reminders().len(), 2);
        assert!(proactive.list_notifications().is_empty());
    }

    #[test]
    fn context_builder_handles_empty_and_tight_char_budget() {
        let memory = MemoryStore::default();
        let reminders = ReminderStore::default();
        let proactive = ProactiveRuntime::default();

        let empty_ctx = ContextBuilder::build(
            &[],
            &memory,
            &[],
            &proactive,
            &reminders,
            true,
            1_700_000_000_000,
            "",
            ContextLimits::default(),
        );
        assert!(empty_ctx.recent_turns.is_empty());
        assert!(empty_ctx.relevant_memories.is_empty());
        assert!(empty_ctx.active_goals.is_empty());
        assert!(empty_ctx.upcoming_reminders.is_empty());
        assert!(empty_ctx.proactive_summary.as_ref().unwrap().monitoring_paused);
        assert!(!empty_ctx.truncated);

        // Tight char budget with proactive suggestion must still honor max_total_chars.
        let t0 = 1_700_000_000_000u64;
        reminders
            .create_reminder("Standup".into(), "Daily sync".into(), t0 - 1_000, "UTC".into(), t0 - 5_000)
            .unwrap();
        let long_turn = vec![AgentMessage {
            id: "t1".into(),
            role: AgentMessageRole::User,
            content: "X".repeat(120),
            created_at_ms: t0,
        }];
        let tight_ctx = ContextBuilder::build(
            &long_turn,
            &memory,
            &[],
            &proactive,
            &reminders,
            false,
            t0,
            "",
            ContextLimits {
                max_conversation_turns: 4,
                max_memory_records: 2,
                max_goal_summaries: 2,
                max_upcoming_reminders: 2,
                max_total_chars: 60,
            },
        );
        assert!(tight_ctx.estimated_chars <= 60);
        assert!(tight_ctx.truncated);
    }

    #[test]
    fn agent_runtime_manages_runs_and_bounded_conversation() {
        let runtime = AgentRuntime::default();
        assert!(runtime.active_run().is_none());

        let run = runtime.begin_run("conversation_fallback", 100).unwrap();
        assert_eq!(run.status, AgentRunStatus::Running);
        assert!(runtime.begin_run("note", 101).is_err());

        let done = runtime.complete_run(&run.run_id, 120).unwrap();
        assert_eq!(done.status, AgentRunStatus::Completed);
        assert!(runtime.begin_run_with_id(Some(run.run_id.clone()), "note", 125).is_err());
        assert!(runtime.active_run().is_none());
        assert_eq!(runtime.recent_runs(5).len(), 1);

        let run2 = runtime.begin_run("goal", 200).unwrap();
        let cancel_signal = runtime.run_cancel_signal(&run2.run_id).unwrap();
        assert!(!cancel_signal.is_cancelled());
        assert!(runtime.run_cancel_signal("run_missing").is_none());
        let cancelled = runtime.cancel_run(&run2.run_id, 210).unwrap();
        assert_eq!(cancelled.status, AgentRunStatus::Cancelled);
        assert!(cancel_signal.is_cancelled());

        let run3 = runtime.begin_run("note", 220).unwrap();
        let failed = runtime.fail_run(&run3.run_id, "Simulated error".into(), 230).unwrap();
        assert_eq!(failed.status, AgentRunStatus::Failed);
        assert_eq!(failed.error.as_deref(), Some("Simulated error"));

        for i in 0..(MAX_CONVERSATION_TURNS + 5) {
            runtime
                .append_message(AgentMessageRole::User, format!("msg {i}"), 300 + i as u64)
                .unwrap();
        }
        assert_eq!(runtime.recent_messages(100).len(), MAX_CONVERSATION_TURNS);

        let memory = MemoryStore::default();
        let proactive = ProactiveRuntime::default();
        let reminders = ReminderStore::default();
        let (intent, ctx) = runtime.prepare_turn(
            "goal: organize notes",
            &memory,
            &proactive,
            &reminders,
            &[],
            false,
            500,
        );
        assert_eq!(intent.kind_name(), "goal");
        assert_eq!(ctx.recent_turns.len(), ContextLimits::default().max_conversation_turns);

        let run4 = runtime.begin_run("conversation_fallback", 600).unwrap();
        let flag4 = runtime.run_cancel_signal(&run4.run_id).unwrap();
        let stopped = runtime.cancel_all_active(610).unwrap();
        assert_eq!(stopped.status, AgentRunStatus::Cancelled);
        assert!(flag4.is_cancelled());
        assert!(runtime.active_run().is_none());
    }
}

pub fn build_agent_system_prompt(ctx: &AgentContext, has_tools: bool) -> String {
    let mut parts = vec![
        "You are Hana, a helpful, concise Windows desktop companion.".to_string(),
    ];
    if has_tools {
        parts.push(
            "Use the provided tools whenever the user asks to open or close an app, read text inside an open window, list running apps, check CPU/RAM, or use a connected tool. Report ONLY real tool output concisely. Never claim you performed an action without calling a tool first."
                .to_string(),
        );
    }
    if !ctx.relevant_memories.is_empty() {
        let mems: Vec<String> = ctx
            .relevant_memories
            .iter()
            .map(|m| format!("- {}", m.content))
            .collect();
        parts.push(format!("Relevant user memory:\n{}", mems.join("\n")));
    }
    if let Some(summary) = &ctx.proactive_summary {
        if let Some(sug) = &summary.suggestion {
            parts.push(format!("Proactive status: {sug}"));
        }
    }
    if !ctx.upcoming_reminders.is_empty() {
        let rems: Vec<String> = ctx
            .upcoming_reminders
            .iter()
            .map(|r| format!("- {}", r.title))
            .collect();
        parts.push(format!("Upcoming reminders:\n{}", rems.join("\n")));
    }
    parts.join("\n\n")
}
