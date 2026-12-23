use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::agent::{AgentContext, AgentGoalSummary, AgentIntent, IntentRouter};
use crate::llm::{CancelSignal, LlmChatMessage, LlmClient, LlmProviderId, LlmRequest};
use crate::persistence::MemoryStore;

pub const GOAL_SCHEMA_VERSION: u32 = 1;
const MAX_GOALS: usize = 100;
const MAX_PLAN_STEPS: usize = 8;

pub fn goal_store_file(is_e2e: bool) -> &'static str {
    if is_e2e {
        "goals.e2e.json"
    } else {
        "goals.json"
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn random_goal_id(prefix: &str) -> String {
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
pub enum GoalStatus {
    Draft,
    Planned,
    Ready,
    Running,
    Paused,
    WaitingForApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GoalStepStatus {
    Pending,
    Running,
    WaitingForApproval,
    Completed,
    Failed,
    Rejected,
    Cancelled,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GoalStepKind {
    Informational,
    ToolAction,
    MemoryWrite,
    ReminderCreate,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GoalStep {
    pub id: String,
    pub index: usize,
    pub title: String,
    pub kind: GoalStepKind,
    pub tool_name: Option<String>,
    pub tool_args: Value,
    pub expected_outcome: String,
    pub requires_approval: bool,
    pub status: GoalStepStatus,
    pub output: Option<String>,
    pub error: Option<String>,
    pub retry_count: u32,
    pub max_retries: u32,
    pub started_at_ms: Option<u64>,
    pub completed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GoalRecord {
    pub id: String,
    pub objective: String,
    pub steps: Vec<GoalStep>,
    pub current_step_index: usize,
    pub status: GoalStatus,
    pub active_run_id: Option<String>,
    pub last_error: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
    pub completed_at_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalEnvelope {
    pub schema_version: u32,
    pub goals: Vec<GoalRecord>,
}

impl Default for GoalEnvelope {
    fn default() -> Self {
        Self {
            schema_version: GOAL_SCHEMA_VERSION,
            goals: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct GoalStore {
    inner: Mutex<GoalEnvelope>,
    io_lock: Mutex<()>,
}

impl GoalStore {
    pub fn io_lock(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.io_lock
            .lock()
            .map_err(|_| "Goal persistence lock unavailable.".to_string())
    }

    pub fn export_envelope(&self) -> GoalEnvelope {
        self.inner.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn restore_envelope(&self, envelope: GoalEnvelope) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = envelope;
        }
    }

    pub fn load_from_value(&self, raw: Option<Value>) {
        let env = Self::recover_envelope(raw);
        self.restore_envelope(env);
    }

    /// Recover persisted goals non-destructively and convert interrupted Running goals
    /// into safe Paused / WaitingForApproval states without re-running non-idempotent actions.
    pub fn recover_envelope(raw: Option<Value>) -> GoalEnvelope {
        let Some(val) = raw else {
            return GoalEnvelope::default();
        };
        let raw_goals: Vec<Value> = if let Some(arr) = val.get("goals").and_then(Value::as_array) {
            arr.clone()
        } else if let Some(arr) = val.as_array() {
            arr.clone()
        } else {
            return GoalEnvelope::default();
        };

        let mut recovered = Vec::new();
        for item in raw_goals {
            if let Ok(mut goal) = serde_json::from_value::<GoalRecord>(item) {
                if goal.id.trim().is_empty() || goal.objective.trim().is_empty() {
                    continue;
                }
                goal.active_run_id = None;
                if goal.status == GoalStatus::Running {
                    goal.status = GoalStatus::Paused;
                    goal.last_error = Some(
                        "Goal was interrupted by application restart. Review before resuming."
                            .into(),
                    );
                }
                for step in &mut goal.steps {
                    if step.status == GoalStepStatus::Running {
                        if matches!(
                            step.kind,
                            GoalStepKind::ToolAction
                                | GoalStepKind::MemoryWrite
                                | GoalStepKind::ReminderCreate
                        ) {
                            step.status = GoalStepStatus::WaitingForApproval;
                            step.requires_approval = true;
                            step.error = Some(
                                "Step interrupted mid-execution; confirm before retrying.".into(),
                            );
                        } else {
                            step.status = GoalStepStatus::Pending;
                        }
                    }
                }
                recovered.push(goal);
            }
        }
        recovered.truncate(MAX_GOALS);
        GoalEnvelope {
            schema_version: GOAL_SCHEMA_VERSION,
            goals: recovered,
        }
    }

    pub fn create_goal(&self, objective: String, current_ms: u64) -> Result<GoalRecord, String> {
        let clean = objective.trim().to_string();
        if clean.is_empty() {
            return Err("Goal objective cannot be empty.".into());
        }
        let rec = GoalRecord {
            id: random_goal_id("goal"),
            objective: clean,
            steps: Vec::new(),
            current_step_index: 0,
            status: GoalStatus::Draft,
            active_run_id: None,
            last_error: None,
            created_at_ms: current_ms,
            updated_at_ms: current_ms,
            completed_at_ms: None,
        };
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        guard.goals.insert(0, rec.clone());
        if guard.goals.len() > MAX_GOALS {
            guard.goals.truncate(MAX_GOALS);
        }
        Ok(rec)
    }

    pub fn set_planned(
        &self,
        goal_id: &str,
        steps: Vec<GoalStep>,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        if steps.is_empty() {
            return Err("Planned goal must contain at least one step.".into());
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if goal.status != GoalStatus::Draft && goal.status != GoalStatus::Planned {
            return Err("Only Draft or Planned goals can be re-planned.".into());
        }
        goal.steps = steps;
        goal.current_step_index = 0;
        goal.status = GoalStatus::Planned;
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn mark_ready(&self, goal_id: &str, current_ms: u64) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if goal.steps.is_empty() {
            return Err("Goal has no steps to run.".into());
        }
        if !matches!(
            goal.status,
            GoalStatus::Planned | GoalStatus::Paused | GoalStatus::Ready
        ) {
            return Err("Goal is not in a readyable state.".into());
        }
        goal.status = GoalStatus::Ready;
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn get_goal(&self, goal_id: &str) -> Option<GoalRecord> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.goals.iter().find(|r| r.id == goal_id.trim()).cloned())
    }

    pub fn list_goals(&self, status_filter: Option<GoalStatus>) -> Vec<GoalRecord> {
        let Ok(guard) = self.inner.lock() else {
            return Vec::new();
        };
        let mut out: Vec<GoalRecord> = guard
            .goals
            .iter()
            .filter(|g| status_filter.map_or(true, |s| g.status == s))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            b.updated_at_ms
                .cmp(&a.updated_at_ms)
                .then_with(|| a.id.cmp(&b.id))
        });
        out
    }

    pub fn to_agent_goal_summaries(&self) -> Vec<AgentGoalSummary> {
        self.list_goals(None)
            .into_iter()
            .filter(|g| {
                !matches!(
                    g.status,
                    GoalStatus::Completed | GoalStatus::Cancelled | GoalStatus::Failed
                )
            })
            .map(|g| {
                let pending_steps = g
                    .steps
                    .iter()
                    .filter(|s| {
                        matches!(
                            s.status,
                            GoalStepStatus::Pending
                                | GoalStepStatus::Running
                                | GoalStepStatus::WaitingForApproval
                        )
                    })
                    .count();
                AgentGoalSummary {
                    id: g.id,
                    title: g.objective,
                    status: format!("{:?}", g.status).to_ascii_lowercase(),
                    pending_steps,
                }
            })
            .collect()
    }

    pub fn begin_goal_run(
        &self,
        goal_id: &str,
        run_id: &str,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if goal.status == GoalStatus::Running || goal.active_run_id.is_some() {
            return Err("Goal is already running.".into());
        }
        if matches!(
            goal.status,
            GoalStatus::Completed | GoalStatus::Cancelled | GoalStatus::Failed
        ) {
            return Err("Goal is already in a terminal state.".into());
        }
        if goal.steps.is_empty() {
            return Err("Goal has no planned steps.".into());
        }
        goal.status = GoalStatus::Running;
        goal.active_run_id = Some(run_id.to_string());
        goal.last_error = None;
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn update_step_for_run(
        &self,
        goal_id: &str,
        run_id: &str,
        step_index: usize,
        step_status: GoalStepStatus,
        output: Option<String>,
        error: Option<String>,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if goal.active_run_id.as_deref() != Some(run_id) {
            return Err("Stale run ID cannot modify goal state.".into());
        }
        let step = goal
            .steps
            .get_mut(step_index)
            .ok_or_else(|| "Step index out of bounds.".to_string())?;
        step.status = step_status;
        if step_status == GoalStepStatus::Running && step.started_at_ms.is_none() {
            step.started_at_ms = Some(current_ms);
        }
        if matches!(
            step_status,
            GoalStepStatus::Completed
                | GoalStepStatus::Failed
                | GoalStepStatus::Rejected
                | GoalStepStatus::Cancelled
        ) {
            step.completed_at_ms = Some(current_ms);
        }
        if output.is_some() {
            step.output = output;
        }
        step.error = error.clone();
        goal.current_step_index = step_index;
        goal.updated_at_ms = current_ms;

        match step_status {
            GoalStepStatus::WaitingForApproval => {
                goal.status = GoalStatus::WaitingForApproval;
                goal.active_run_id = None;
            }
            GoalStepStatus::Failed => {
                goal.status = GoalStatus::Failed;
                goal.last_error = error;
                goal.active_run_id = None;
            }
            GoalStepStatus::Rejected | GoalStepStatus::Cancelled => {
                goal.status = GoalStatus::Cancelled;
                goal.last_error = error;
                goal.active_run_id = None;
            }
            GoalStepStatus::Completed => {
                if step_index + 1 < goal.steps.len() {
                    goal.current_step_index = step_index + 1;
                }
            }
            GoalStepStatus::Pending | GoalStepStatus::Running => {}
        }
        Ok(goal.clone())
    }

    pub fn finish_goal_run(
        &self,
        goal_id: &str,
        run_id: &str,
        status: GoalStatus,
        error: Option<String>,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if goal.active_run_id.as_deref() != Some(run_id) {
            return Err("Stale run ID cannot finalize goal.".into());
        }
        goal.active_run_id = None;
        goal.status = status;
        goal.last_error = error;
        goal.updated_at_ms = current_ms;
        if status == GoalStatus::Completed {
            goal.completed_at_ms = Some(current_ms);
        }
        Ok(goal.clone())
    }

    pub fn pause_goal(&self, goal_id: &str, current_ms: u64) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if matches!(
            goal.status,
            GoalStatus::Completed | GoalStatus::Cancelled | GoalStatus::Failed
        ) {
            return Err("Terminal goals cannot be paused.".into());
        }
        goal.status = GoalStatus::Paused;
        goal.active_run_id = None;
        goal.updated_at_ms = current_ms;
        for step in &mut goal.steps {
            if step.status == GoalStepStatus::Running {
                if matches!(
                    step.kind,
                    GoalStepKind::ToolAction
                        | GoalStepKind::MemoryWrite
                        | GoalStepKind::ReminderCreate
                ) {
                    step.status = GoalStepStatus::WaitingForApproval;
                    step.requires_approval = true;
                    step.error = Some("Step paused mid-execution; confirm before retrying.".into());
                } else {
                    step.status = GoalStepStatus::Pending;
                }
            }
        }
        Ok(goal.clone())
    }

    pub fn cancel_goal(&self, goal_id: &str, current_ms: u64) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        if matches!(goal.status, GoalStatus::Completed | GoalStatus::Cancelled) {
            return Ok(goal.clone());
        }
        goal.status = GoalStatus::Cancelled;
        goal.active_run_id = None;
        goal.last_error = Some("Cancelled by user.".into());
        goal.updated_at_ms = current_ms;
        for step in &mut goal.steps {
            if matches!(
                step.status,
                GoalStepStatus::Pending | GoalStepStatus::Running | GoalStepStatus::WaitingForApproval
            ) {
                step.status = GoalStepStatus::Cancelled;
                step.completed_at_ms = Some(current_ms);
            }
        }
        Ok(goal.clone())
    }

    pub fn approve_step(
        &self,
        goal_id: &str,
        step_id: &str,
        output: String,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        let idx = goal
            .steps
            .iter()
            .position(|s| s.id == step_id.trim())
            .ok_or_else(|| "Step not found.".to_string())?;
        if goal.steps[idx].status != GoalStepStatus::WaitingForApproval {
            return Err("Step is not waiting for approval.".into());
        }
        goal.steps[idx].status = GoalStepStatus::Completed;
        goal.steps[idx].output = Some(output);
        goal.steps[idx].error = None;
        goal.steps[idx].completed_at_ms = Some(current_ms);
        goal.last_error = None;
        goal.updated_at_ms = current_ms;
        if idx + 1 < goal.steps.len() {
            goal.current_step_index = idx + 1;
            goal.status = GoalStatus::Ready;
        } else {
            goal.status = GoalStatus::Completed;
            goal.completed_at_ms = Some(current_ms);
        }
        Ok(goal.clone())
    }

    pub fn reject_step(
        &self,
        goal_id: &str,
        step_id: &str,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        let idx = goal
            .steps
            .iter()
            .position(|s| s.id == step_id.trim())
            .ok_or_else(|| "Step not found.".to_string())?;
        if goal.steps[idx].status != GoalStepStatus::WaitingForApproval {
            return Err("Step is not waiting for approval.".into());
        }
        goal.steps[idx].status = GoalStepStatus::Rejected;
        goal.steps[idx].error = Some("Rejected by user.".into());
        goal.steps[idx].completed_at_ms = Some(current_ms);
        goal.status = GoalStatus::Cancelled;
        goal.active_run_id = None;
        goal.last_error = Some("Step rejected by user.".into());
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn fail_waiting_step(
        &self,
        goal_id: &str,
        step_id: &str,
        error: String,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        let idx = goal
            .steps
            .iter()
            .position(|s| s.id == step_id.trim())
            .ok_or_else(|| "Step not found.".to_string())?;
        if goal.steps[idx].status != GoalStepStatus::WaitingForApproval {
            return Err("Step is not waiting for approval.".into());
        }
        goal.steps[idx].status = GoalStepStatus::Failed;
        goal.steps[idx].error = Some(error.clone());
        goal.steps[idx].completed_at_ms = Some(current_ms);
        goal.status = GoalStatus::Failed;
        goal.active_run_id = None;
        goal.last_error = Some(error);
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn cancel_waiting_step(
        &self,
        goal_id: &str,
        step_id: &str,
        error: String,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        let idx = goal
            .steps
            .iter()
            .position(|s| s.id == step_id.trim())
            .ok_or_else(|| "Step not found.".to_string())?;
        if goal.steps[idx].status != GoalStepStatus::WaitingForApproval {
            return Err("Step is not waiting for approval.".into());
        }
        goal.steps[idx].status = GoalStepStatus::Cancelled;
        goal.steps[idx].error = Some(error.clone());
        goal.steps[idx].completed_at_ms = Some(current_ms);
        goal.status = GoalStatus::Cancelled;
        goal.active_run_id = None;
        goal.last_error = Some(error);
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn prepare_retry_step(
        &self,
        goal_id: &str,
        step_id: &str,
        current_ms: u64,
    ) -> Result<GoalRecord, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        let goal = guard
            .goals
            .iter_mut()
            .find(|g| g.id == goal_id.trim())
            .ok_or_else(|| "Goal not found.".to_string())?;
        let idx = goal
            .steps
            .iter()
            .position(|s| s.id == step_id.trim())
            .ok_or_else(|| "Step not found.".to_string())?;
        if goal.steps[idx].status != GoalStepStatus::Failed {
            return Err("Only failed steps can be retried.".into());
        }
        if goal.steps[idx].retry_count >= goal.steps[idx].max_retries {
            return Err("Maximum retry limit reached for this step.".into());
        }
        goal.steps[idx].retry_count += 1;
        goal.steps[idx].error = None;
        goal.steps[idx].completed_at_ms = None;
        goal.steps[idx].status = if goal.steps[idx].requires_approval {
            GoalStepStatus::WaitingForApproval
        } else {
            GoalStepStatus::Pending
        };
        goal.current_step_index = idx;
        goal.last_error = None;
        goal.status = if goal.steps[idx].requires_approval {
            GoalStatus::WaitingForApproval
        } else {
            GoalStatus::Ready
        };
        goal.updated_at_ms = current_ms;
        Ok(goal.clone())
    }

    pub fn delete_goal(&self, goal_id: &str) -> Result<bool, String> {
        let trimmed = goal_id.trim();
        if trimmed.is_empty() {
            return Err("Goal ID is required.".into());
        }
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "Goal store unavailable.".to_string())?;
        if guard
            .goals
            .iter()
            .any(|g| g.id == trimmed && g.status == GoalStatus::Running)
        {
            return Err("Cancel a running goal before deleting it.".into());
        }
        let before = guard.goals.len();
        guard.goals.retain(|g| g.id != trimmed);
        Ok(guard.goals.len() != before)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedPlanStep {
    pub title: String,
    pub kind: String,
    pub tool_name: Option<String>,
    pub tool_args: Option<Value>,
    pub expected_outcome: Option<String>,
}

pub struct Planner;

impl Planner {
    pub fn validate_plan_proposals(
        proposals: Vec<ProposedPlanStep>,
        available_tools: &HashSet<String>,
        tool_requires_approval: &dyn Fn(&str) -> Result<bool, String>,
    ) -> Result<Vec<GoalStep>, String> {
        if proposals.is_empty() {
            return Err("Plan must contain at least one step.".into());
        }
        if proposals.len() > MAX_PLAN_STEPS {
            return Err(format!("Plan exceeds maximum of {MAX_PLAN_STEPS} steps."));
        }

        let mut steps = Vec::with_capacity(proposals.len());
        for (index, item) in proposals.into_iter().enumerate() {
            let title = item.title.trim().to_string();
            if title.is_empty() {
                return Err(format!("Step {} has an empty title.", index + 1));
            }
            let lower_kind = item.kind.trim().to_ascii_lowercase();
            let (kind, tool_name, requires_approval) = match lower_kind.as_str() {
                "informational" | "search_memory" | "search_workspace" | "summarize" => {
                    let logical_name = if lower_kind == "informational" {
                        item.tool_name
                            .as_deref()
                            .unwrap_or("summarize")
                            .trim()
                            .to_string()
                    } else {
                        lower_kind
                    };
                    (GoalStepKind::Informational, Some(logical_name), false)
                }
                "tool_action" | "tool" => {
                    let tname = item
                        .tool_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| format!("Step {} tool_action requires toolName.", index + 1))?
                        .to_string();
                    if !available_tools.contains(&tname) {
                        return Err(format!("Step {} references unavailable tool '{tname}'.", index + 1));
                    }
                    let req_approval = tool_requires_approval(&tname)?;
                    (GoalStepKind::ToolAction, Some(tname), req_approval)
                }
                "memory_write" => (GoalStepKind::MemoryWrite, Some("memory_write".into()), true),
                "reminder_create" => (
                    GoalStepKind::ReminderCreate,
                    Some("reminder_create".into()),
                    true,
                ),
                other => return Err(format!("Unsupported plan step kind: {other}")),
            };

            steps.push(GoalStep {
                id: random_goal_id("step"),
                index,
                title: title.chars().take(120).collect(),
                kind,
                tool_name,
                tool_args: item.tool_args.unwrap_or_else(|| json!({})),
                expected_outcome: item
                    .expected_outcome
                    .unwrap_or_else(|| "Complete step safely".into())
                    .chars()
                    .take(160)
                    .collect(),
                requires_approval,
                status: GoalStepStatus::Pending,
                output: None,
                error: None,
                retry_count: 0,
                max_retries: if kind == GoalStepKind::Informational { 2 } else { 1 },
                started_at_ms: None,
                completed_at_ms: None,
            });
        }
        Ok(steps)
    }

    pub fn build_deterministic_plan(
        objective: &str,
        has_workspace: bool,
        available_tools: &HashSet<String>,
        tool_requires_approval: &dyn Fn(&str) -> Result<bool, String>,
    ) -> Result<Vec<GoalStep>, String> {
        let mut proposals = Vec::new();
        let intent = IntentRouter::classify(objective);

        if let AgentIntent::Reminder { minutes, message } = intent {
            proposals.push(ProposedPlanStep {
                title: format!("Schedule reminder in {minutes} min: {message}"),
                kind: "reminder_create".into(),
                tool_name: Some("reminder_create".into()),
                tool_args: Some(json!({ "minutes": minutes, "message": message })),
                expected_outcome: Some("Create persistent reminder".into()),
            });
            return Self::validate_plan_proposals(proposals, available_tools, tool_requires_approval);
        }

        let lower = objective.to_ascii_lowercase();
        if has_workspace
            && (lower.contains("file")
                || lower.contains("folder")
                || lower.contains("workspace")
                || lower.contains("readme")
                || lower.contains("code"))
        {
            proposals.push(ProposedPlanStep {
                title: "Search selected workspace files".into(),
                kind: "search_workspace".into(),
                tool_name: Some("search_workspace".into()),
                tool_args: Some(json!({ "query": objective })),
                expected_outcome: Some("Collect relevant file matches".into()),
            });
        }

        proposals.push(ProposedPlanStep {
            title: "Retrieve relevant memory records".into(),
            kind: "search_memory".into(),
            tool_name: Some("search_memory".into()),
            tool_args: Some(json!({ "query": objective })),
            expected_outcome: Some("Gather relevant stored context".into()),
        });

        proposals.push(ProposedPlanStep {
            title: "Synthesize findings into action plan".into(),
            kind: "summarize".into(),
            tool_name: Some("summarize".into()),
            tool_args: Some(json!({ "objective": objective })),
            expected_outcome: Some("Produce concise grounded summary".into()),
        });

        if lower.contains("save") || lower.contains("remember") || lower.contains("note") {
            proposals.push(ProposedPlanStep {
                title: "Save goal summary to memory".into(),
                kind: "memory_write".into(),
                tool_name: Some("memory_write".into()),
                tool_args: Some(json!({ "objective": objective })),
                expected_outcome: Some("Persist summary after approval".into()),
            });
        }

        Self::validate_plan_proposals(proposals, available_tools, tool_requires_approval)
    }

    pub async fn plan_with_llm(
        llm_client: &LlmClient,
        provider: LlmProviderId,
        model: String,
        base_url: Option<String>,
        api_key: Option<String>,
        objective: &str,
        ctx: &AgentContext,
        has_workspace: bool,
        available_tools: &HashSet<String>,
        tool_requires_approval: &(dyn Fn(&str) -> Result<bool, String> + Sync),
        cancel_signal: &CancelSignal,
    ) -> Result<Vec<GoalStep>, String> {
        let fallback = Self::build_deterministic_plan(
            objective,
            has_workspace,
            available_tools,
            tool_requires_approval,
        )?;
        if matches!(IntentRouter::classify(objective), AgentIntent::Reminder { .. }) {
            return Ok(fallback);
        }

        let mut tool_names: Vec<String> = available_tools.iter().cloned().collect();
        tool_names.sort();
        let mem_hint = if ctx.relevant_memories.is_empty() {
            "none".to_string()
        } else {
            ctx.relevant_memories
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>()
                .join(" | ")
        };

        let sys = format!(
            "You are Hana's structured planner. Return ONLY a JSON array of 2-5 steps: \
             [{{\"title\":\"...\",\"kind\":\"search_memory|search_workspace|summarize|tool_action|memory_write\",\"toolName\":\"optional\",\"toolArgs\":{{}},\"expectedOutcome\":\"...\"}}]. \
             Available tools for tool_action: {}. Only claim facts after execution.",
            tool_names.join(", ")
        );
        let req = LlmRequest {
            provider,
            model,
            base_url,
            api_key,
            system_prompt: sys,
            messages: vec![LlmChatMessage::text(
                "user",
                format!("Objective: {objective}\nWorkspace available: {has_workspace}\nRelevant memory: {mem_hint}"),
            )],
            tools: Vec::new(),
            stream: true,
        };

        let resp = match llm_client.execute_streaming(&req, cancel_signal, |_| {}).await {
            Ok(r) => r,
            Err(_) => return Ok(fallback),
        };
        let Some(start) = resp.reply.find('[') else {
            return Ok(fallback);
        };
        let Some(end) = resp.reply.rfind(']') else {
            return Ok(fallback);
        };
        if end <= start {
            return Ok(fallback);
        }
        let Ok(proposals) = serde_json::from_str::<Vec<ProposedPlanStep>>(&resp.reply[start..=end]) else {
            return Ok(fallback);
        };
        match Self::validate_plan_proposals(proposals, available_tools, tool_requires_approval) {
            Ok(valid) => Ok(valid),
            Err(_) => Ok(fallback),
        }
    }
}

struct ActiveGoalRun {
    run_id: String,
    cancel_signal: Arc<CancelSignal>,
}

#[derive(Default)]
pub struct GoalRunner {
    active_runs: Mutex<HashMap<String, ActiveGoalRun>>,
}

impl GoalRunner {
    pub fn register_run(&self, goal_id: &str, run_id: &str) -> Result<Arc<CancelSignal>, String> {
        let mut guard = self
            .active_runs
            .lock()
            .map_err(|_| "Goal runner unavailable.".to_string())?;
        if guard.contains_key(goal_id) {
            return Err("Goal already has an active run.".into());
        }
        let signal = Arc::new(CancelSignal::new());
        guard.insert(
            goal_id.to_string(),
            ActiveGoalRun {
                run_id: run_id.to_string(),
                cancel_signal: Arc::clone(&signal),
            },
        );
        Ok(signal)
    }

    pub fn cancel_goal_run(&self, goal_id: &str) -> Option<String> {
        let entry = self
            .active_runs
            .lock()
            .ok()
            .and_then(|mut g| g.remove(goal_id));
        if let Some(active) = entry {
            active.cancel_signal.cancel();
            Some(active.run_id)
        } else {
            None
        }
    }

    pub fn finish_run(&self, goal_id: &str, run_id: &str) {
        if let Ok(mut guard) = self.active_runs.lock() {
            if guard
                .get(goal_id)
                .is_some_and(|active| active.run_id == run_id)
            {
                guard.remove(goal_id);
            }
        }
    }

    pub fn cancel_all(&self) -> Vec<(String, String)> {
        let entries: Vec<(String, ActiveGoalRun)> = self
            .active_runs
            .lock()
            .map(|mut g| g.drain().collect())
            .unwrap_or_default();
        let mut cancelled = Vec::with_capacity(entries.len());
        for (goal_id, active) in entries {
            active.cancel_signal.cancel();
            cancelled.push((goal_id, active.run_id));
        }
        cancelled
    }

    pub fn is_active(&self, goal_id: &str, run_id: &str) -> bool {
        self.active_runs
            .lock()
            .ok()
            .and_then(|g| g.get(goal_id).map(|a| a.run_id == run_id))
            .unwrap_or(false)
    }
}

pub fn run_informational_memory_step(memory: &MemoryStore, query: &str) -> String {
    let hits = memory.search_relevant(query, 5);
    if hits.is_empty() {
        "No matching memory records found.".into()
    } else {
        hits.into_iter()
            .map(|m| format!("- {}", m.content))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::MemoryKind;

    fn test_tools() -> HashSet<String> {
        ["list_running_apps", "get_system_stats", "open_windows_app", "close_windows_app"]
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    fn test_requires_approval(tool: &str) -> Result<bool, String> {
        match tool {
            "list_running_apps" | "get_system_stats" => Ok(false),
            "open_windows_app" | "close_windows_app" => Ok(true),
            other => Err(format!("Unknown tool: {other}")),
        }
    }

    #[test]
    fn goal_store_crud_and_deterministic_ordering() {
        let store = GoalStore::default();
        assert!(store.create_goal("   ".into(), 100).is_err());

        let g1 = store.create_goal("First goal".into(), 100).unwrap();
        let g2 = store.create_goal("Second goal".into(), 100).unwrap();
        assert_eq!(g1.status, GoalStatus::Draft);

        let steps = Planner::build_deterministic_plan(
            "Organize notes and save summary",
            false,
            &test_tools(),
            &test_requires_approval,
        )
        .unwrap();
        let planned = store.set_planned(&g1.id, steps, 105).unwrap();
        assert_eq!(planned.status, GoalStatus::Planned);
        assert!(planned.steps.iter().any(|s| s.kind == GoalStepKind::MemoryWrite && s.requires_approval));

        let ready = store.mark_ready(&g1.id, 110).unwrap();
        assert_eq!(ready.status, GoalStatus::Ready);

        let all = store.list_goals(None);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, g1.id);
        assert_eq!(all[1].id, g2.id);
    }

    #[test]
    fn goal_store_recovers_interrupted_non_idempotent_steps_safely() {
        let raw = json!({
            "schemaVersion": 1,
            "goals": [
                {
                    "id": "goal_1",
                    "objective": "Close Notepad",
                    "currentStepIndex": 0,
                    "status": "running",
                    "activeRunId": "grun_old",
                    "lastError": null,
                    "createdAtMs": 10,
                    "updatedAtMs": 20,
                    "completedAtMs": null,
                    "steps": [{
                        "id": "step_1",
                        "index": 0,
                        "title": "Close Notepad",
                        "kind": "tool_action",
                        "toolName": "close_windows_app",
                        "toolArgs": { "appKey": "Notepad" },
                        "expectedOutcome": "Closed",
                        "requiresApproval": true,
                        "status": "running",
                        "output": null,
                        "error": null,
                        "retryCount": 0,
                        "maxRetries": 1,
                        "startedAtMs": 15,
                        "completedAtMs": null
                    }]
                },
                { "id": "", "objective": "" }
            ]
        });
        let env = GoalStore::recover_envelope(Some(raw));
        assert_eq!(env.goals.len(), 1);
        assert_eq!(env.goals[0].status, GoalStatus::Paused);
        assert!(env.goals[0].active_run_id.is_none());
        assert_eq!(env.goals[0].steps[0].status, GoalStepStatus::WaitingForApproval);
        assert!(env.goals[0].steps[0].requires_approval);
    }

    #[test]
    fn planner_rejects_malformed_or_unknown_tool_plans_and_forces_approval() {
        let tools = test_tools();
        assert!(Planner::validate_plan_proposals(vec![], &tools, &test_requires_approval).is_err());

        let unknown = vec![ProposedPlanStep {
            title: "Run arbitrary shell".into(),
            kind: "tool_action".into(),
            tool_name: Some("powershell_exec".into()),
            tool_args: None,
            expected_outcome: None,
        }];
        assert!(Planner::validate_plan_proposals(unknown, &tools, &test_requires_approval).is_err());

        let high_risk = vec![ProposedPlanStep {
            title: "Close Notepad".into(),
            kind: "tool_action".into(),
            tool_name: Some("close_windows_app".into()),
            tool_args: Some(json!({ "appKey": "Notepad" })),
            expected_outcome: None,
        }];
        let validated = Planner::validate_plan_proposals(high_risk, &tools, &test_requires_approval).unwrap();
        assert!(validated[0].requires_approval);
    }

    #[test]
    fn goal_runner_enforces_single_run_stale_isolation_retry_and_cancellation() {
        let store = GoalStore::default();
        let runner = GoalRunner::default();
        let goal = store.create_goal("Check memory".into(), 100).unwrap();
        let steps = Planner::build_deterministic_plan(
            "Check memory",
            false,
            &test_tools(),
            &test_requires_approval,
        )
        .unwrap();
        store.set_planned(&goal.id, steps, 101).unwrap();
        store.mark_ready(&goal.id, 102).unwrap();

        let sig1 = runner.register_run(&goal.id, "run_1").unwrap();
        assert!(runner.register_run(&goal.id, "run_2").is_err());
        store.begin_goal_run(&goal.id, "run_1", 103).unwrap();
        assert!(store.begin_goal_run(&goal.id, "run_2", 104).is_err());

        // Stale run_id cannot mutate goal state.
        assert!(store
            .update_step_for_run(&goal.id, "run_stale", 0, GoalStepStatus::Completed, Some("x".into()), None, 105)
            .is_err());

        // Step failure and retry limit.
        let failed = store
            .update_step_for_run(&goal.id, "run_1", 0, GoalStepStatus::Failed, None, Some("boom".into()), 106)
            .unwrap();
        runner.finish_run(&goal.id, "run_1");
        assert_eq!(failed.status, GoalStatus::Failed);
        assert!(!sig1.is_cancelled());

        let step_id = failed.steps[0].id.clone();
        let retried = store.prepare_retry_step(&goal.id, &step_id, 107).unwrap();
        assert_eq!(retried.status, GoalStatus::Ready);
        assert_eq!(retried.steps[0].retry_count, 1);

        // Second run + cancellation.
        let sig2 = runner.register_run(&goal.id, "run_2").unwrap();
        store.begin_goal_run(&goal.id, "run_2", 108).unwrap();
        let cancelled_id = runner.cancel_goal_run(&goal.id).unwrap();
        assert_eq!(cancelled_id, "run_2");
        assert!(sig2.is_cancelled());
        let cancelled_goal = store.cancel_goal(&goal.id, 109).unwrap();
        assert_eq!(cancelled_goal.status, GoalStatus::Cancelled);
    }

    #[test]
    fn goal_memory_step_uses_memory_store() {
        let mem = MemoryStore::default();
        mem.upsert_record(None, MemoryKind::Fact, "Hana uses Rust GoalStore".into())
            .unwrap();
        let out = run_informational_memory_step(&mem, "GoalStore");
        assert!(out.contains("GoalStore"));
    }

    #[test]
    fn goal_pause_resets_running_informational_and_non_idempotent_steps_for_safe_resume() {
        let store = GoalStore::default();
        let goal = store.create_goal("Mixed steps".into(), 100).unwrap();
        let steps = Planner::validate_plan_proposals(
            vec![
                ProposedPlanStep {
                    title: "Read memory".into(),
                    kind: "search_memory".into(),
                    tool_name: Some("search_memory".into()),
                    tool_args: None,
                    expected_outcome: None,
                },
                ProposedPlanStep {
                    title: "Close Notepad".into(),
                    kind: "tool_action".into(),
                    tool_name: Some("close_windows_app".into()),
                    tool_args: Some(json!({ "appKey": "Notepad" })),
                    expected_outcome: None,
                },
            ],
            &test_tools(),
            &test_requires_approval,
        )
        .unwrap();
        store.set_planned(&goal.id, steps, 101).unwrap();
        store.mark_ready(&goal.id, 102).unwrap();

        // Pause while informational step 0 is Running -> resets to Pending.
        store.begin_goal_run(&goal.id, "r1", 103).unwrap();
        store
            .update_step_for_run(&goal.id, "r1", 0, GoalStepStatus::Running, None, None, 104)
            .unwrap();
        let paused_info = store.pause_goal(&goal.id, 105).unwrap();
        assert_eq!(paused_info.status, GoalStatus::Paused);
        assert_eq!(paused_info.steps[0].status, GoalStepStatus::Pending);

        // Resume and complete step 0, then pause while non-idempotent step 1 is Running -> WaitingForApproval.
        store.mark_ready(&goal.id, 106).unwrap();
        store.begin_goal_run(&goal.id, "r2", 107).unwrap();
        store
            .update_step_for_run(&goal.id, "r2", 0, GoalStepStatus::Completed, Some("ok".into()), None, 108)
            .unwrap();
        store
            .update_step_for_run(&goal.id, "r2", 1, GoalStepStatus::Running, None, None, 109)
            .unwrap();
        let paused_action = store.pause_goal(&goal.id, 110).unwrap();
        assert_eq!(paused_action.status, GoalStatus::Paused);
        assert_eq!(paused_action.steps[0].status, GoalStepStatus::Completed);
        assert_eq!(paused_action.steps[1].status, GoalStepStatus::WaitingForApproval);
        assert!(paused_action.steps[1].requires_approval);
    }
}
