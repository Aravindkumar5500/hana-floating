mod agent;
mod goals;
mod google_oauth;
mod llm;
mod mcp;
mod persistence;
mod proactive;

use goals::{
    goal_store_file, now_ms as goal_now_ms, GoalRecord, GoalRunner, GoalStatus, GoalStepKind,
    GoalStepStatus, GoalStore, Planner,
};

use mcp::{McpManager, McpRiskLevel, McpServerConfig, McpServerView};
use persistence::{
    audit_store_file, memory_store_file, AuditRecord, AuditStore, MemoryKind, MemoryRecord,
    MemoryStore,
};
use proactive::{
    now_ms as proactive_now_ms, reminder_store_file, ProactiveContextSummary,
    ProactiveNotification, ProactiveRuntime, ReminderRecord, ReminderStore,
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalPosition, Manager, WebviewWindow, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};
use tauri_plugin_store::StoreExt;

const PET_WINDOW_W: f64 = 360.0;
const PET_WINDOW_H: f64 = 520.0;

#[derive(Default)]
struct WorkspaceRoot(Mutex<Option<PathBuf>>);

#[derive(Default)]
struct ShortcutStateLabel(Mutex<String>);

#[derive(Default)]
struct OverlayInteractive(Mutex<bool>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowCloseAction {
    Hide,
    AllowClose,
}

fn decide_window_close(window_label: &str, shutting_down: bool) -> WindowCloseAction {
    if shutting_down {
        return WindowCloseAction::AllowClose;
    }
    if window_label == "main" || window_label == "assistant" {
        WindowCloseAction::Hide
    } else {
        WindowCloseAction::AllowClose
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct RuntimeStateSnapshot {
    monitoring_paused: bool,
    shutting_down: bool,
}

struct RuntimeSupervisor {
    monitoring_paused: Arc<AtomicBool>,
    shutting_down: Arc<AtomicBool>,
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    pause_menu_item: Mutex<Option<MenuItem<tauri::Wry>>>,
}

impl Default for RuntimeSupervisor {
    fn default() -> Self {
        Self {
            monitoring_paused: Arc::new(AtomicBool::new(false)),
            shutting_down: Arc::new(AtomicBool::new(false)),
            workers: Mutex::new(Vec::new()),
            pause_menu_item: Mutex::new(None),
        }
    }
}

impl RuntimeSupervisor {
    fn is_monitoring_paused(&self) -> bool {
        self.monitoring_paused.load(Ordering::Acquire)
    }

    fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }

    fn shutdown_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.shutting_down)
    }

    fn snapshot(&self) -> RuntimeStateSnapshot {
        RuntimeStateSnapshot {
            monitoring_paused: self.is_monitoring_paused(),
            shutting_down: self.is_shutting_down(),
        }
    }

    fn set_pause_menu_item(&self, item: MenuItem<tauri::Wry>) {
        if let Ok(mut guard) = self.pause_menu_item.lock() {
            *guard = Some(item);
        }
    }

    fn register_worker(&self, handle: std::thread::JoinHandle<()>) {
        if let Ok(mut guard) = self.workers.lock() {
            guard.push(handle);
        }
    }

    fn set_monitoring_paused(&self, app: Option<&AppHandle>, paused: bool) -> RuntimeStateSnapshot {
        self.monitoring_paused.store(paused, Ordering::Release);
        if let Ok(guard) = self.pause_menu_item.lock() {
            if let Some(item) = guard.as_ref() {
                let _ = item.set_text(if paused {
                    "Resume Monitoring"
                } else {
                    "Pause Monitoring"
                });
            }
        }
        let snap = self.snapshot();
        if let Some(handle) = app {
            let _ = handle.emit("runtime://state", snap.clone());
            if let Some(proactive) = handle.try_state::<ProactiveRuntime>() {
                proactive.notify_scheduler();
            }
        }
        log::info!(target: "terminal_buddy", "runtime_monitoring paused={paused}");
        snap
    }

    fn toggle_monitoring_paused(&self, app: Option<&AppHandle>) -> RuntimeStateSnapshot {
        let next = !self.is_monitoring_paused();
        self.set_monitoring_paused(app, next)
    }

    fn begin_shutdown(&self) -> Vec<std::thread::JoinHandle<()>> {
        self.shutting_down.store(true, Ordering::Release);
        if let Ok(mut guard) = self.workers.lock() {
            std::mem::take(&mut *guard)
        } else {
            Vec::new()
        }
    }
}

#[derive(Serialize)]
struct WorkspaceEntry {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<u64>,
}

#[derive(Serialize)]
struct OllamaStatus {
    running: bool,
    url: String,
    models: Vec<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct AiMessage {
    role: String,
    content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AppConnectionState {
    Connected,
    Disconnected,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum AppHealthStatus {
    Healthy,
    Degraded,
    Unavailable,
}

struct ConnectedAppSpec {
    id: &'static str,
    display_name: &'static str,
    description: &'static str,
    scopes: &'static [&'static str],
    tools: &'static [&'static str],
    credential_ref: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConnectedAppRecord {
    id: String,
    display_name: String,
    description: String,
    state: AppConnectionState,
    health: AppHealthStatus,
    scopes: Vec<String>,
    tools: Vec<String>,
    credential_ref: String,
    account_hint: Option<String>,
    message: Option<String>,
}

const CONNECTED_APPS_REGISTRY: &[ConnectedAppSpec] = &[ConnectedAppSpec {
    id: "google",
    display_name: "Google (Read-Only)",
    description: "Read-only unread Gmail metadata and next-24h Calendar events via local PKCE OAuth.",
    scopes: &["gmail.readonly", "calendar.readonly"],
    tools: &["google_sync_readonly", "google_connect", "google_disconnect"],
    credential_ref: "keyring:dev.hana.terminalbuddy.google/oauth-readonly-token",
}];

struct ConnectedAppsRegistry;

impl ConnectedAppsRegistry {
    fn find_spec(app_id: &str) -> Option<&'static ConnectedAppSpec> {
        let normalized = app_id.trim().to_ascii_lowercase();
        CONNECTED_APPS_REGISTRY
            .iter()
            .find(|spec| spec.id == normalized)
    }

    fn build_record(spec: &ConnectedAppSpec) -> ConnectedAppRecord {
        match spec.id {
            "google" => {
                let status = google_oauth::google_status();
                let (state, health) = if status.connected {
                    (AppConnectionState::Connected, AppHealthStatus::Healthy)
                } else if status
                    .message
                    .as_deref()
                    .map(|m| m.to_ascii_lowercase().contains("error") || m.to_ascii_lowercase().contains("corrupt"))
                    .unwrap_or(false)
                {
                    (AppConnectionState::Error, AppHealthStatus::Degraded)
                } else {
                    (AppConnectionState::Disconnected, AppHealthStatus::Unavailable)
                };
                ConnectedAppRecord {
                    id: spec.id.to_string(),
                    display_name: spec.display_name.to_string(),
                    description: spec.description.to_string(),
                    state,
                    health,
                    scopes: spec.scopes.iter().map(|s| (*s).to_string()).collect(),
                    tools: spec.tools.iter().map(|t| (*t).to_string()).collect(),
                    credential_ref: spec.credential_ref.to_string(),
                    account_hint: status.client_id,
                    message: status.message,
                }
            }
            _ => ConnectedAppRecord {
                id: spec.id.to_string(),
                display_name: spec.display_name.to_string(),
                description: spec.description.to_string(),
                state: AppConnectionState::Disconnected,
                health: AppHealthStatus::Unavailable,
                scopes: spec.scopes.iter().map(|s| (*s).to_string()).collect(),
                tools: spec.tools.iter().map(|t| (*t).to_string()).collect(),
                credential_ref: spec.credential_ref.to_string(),
                account_hint: None,
                message: Some("Not configured".into()),
            },
        }
    }

    fn list_apps(mcp_mgr: Option<&McpManager>) -> Vec<ConnectedAppRecord> {
        let mut apps: Vec<ConnectedAppRecord> = CONNECTED_APPS_REGISTRY
            .iter()
            .map(Self::build_record)
            .collect();
        if let Some(mgr) = mcp_mgr {
            for srv in mgr.list_servers() {
                let (state, health) = match srv.state.as_str() {
                    "connected" => (AppConnectionState::Connected, AppHealthStatus::Healthy),
                    "error" => (AppConnectionState::Error, AppHealthStatus::Degraded),
                    _ => (AppConnectionState::Disconnected, AppHealthStatus::Unavailable),
                };
                apps.push(ConnectedAppRecord {
                    id: format!("mcp:{}", srv.id),
                    display_name: format!("MCP · {}", srv.name),
                    description: format!("Stdio MCP server ({})", srv.command),
                    state,
                    health,
                    scopes: vec!["mcp:stdio".into()],
                    tools: srv
                        .tools
                        .iter()
                        .filter(|t| t.enabled)
                        .map(|t| format!("mcp:{}:{}", srv.id, t.name))
                        .collect(),
                    credential_ref: format!("mcp:{}", srv.id),
                    account_hint: Some(srv.command),
                    message: srv.error.or_else(|| Some(srv.state)),
                });
            }
        }
        apps
    }

    fn get_app(app_id: &str, mcp_mgr: Option<&McpManager>) -> Result<ConnectedAppRecord, String> {
        if let Some(server_id) = app_id.trim().strip_prefix("mcp:") {
            return Self::list_apps(mcp_mgr)
                .into_iter()
                .find(|a| a.id == format!("mcp:{server_id}"))
                .ok_or_else(|| format!("Unknown MCP connected app: {app_id}"));
        }
        let spec = Self::find_spec(app_id)
            .ok_or_else(|| format!("Unknown connected app: {app_id}"))?;
        Ok(Self::build_record(spec))
    }

    fn disconnect_tool_for(app_id: &str) -> Result<String, String> {
        if let Some(server_id) = app_id.trim().strip_prefix("mcp:") {
            let clean = mcp::validate_mcp_server_id(server_id)?;
            return Ok(format!("mcp_disconnect:{clean}"));
        }
        let spec = Self::find_spec(app_id)
            .ok_or_else(|| format!("Unknown connected app: {app_id}"))?;
        match spec.id {
            "google" => Ok("google_disconnect".into()),
            other => Err(format!("Disconnect is not implemented for '{other}'.")),
        }
    }
}

#[tauri::command]
fn list_connected_apps(mcp_mgr: tauri::State<'_, McpManager>) -> Vec<ConnectedAppRecord> {
    ConnectedAppsRegistry::list_apps(Some(&mcp_mgr))
}

#[tauri::command]
fn get_connected_app_health(
    mcp_mgr: tauri::State<'_, McpManager>,
    app_id: String,
) -> Result<ConnectedAppRecord, String> {
    ConnectedAppsRegistry::get_app(&app_id, Some(&mcp_mgr))
}

#[tauri::command]
async fn disconnect_connected_app(
    window: WebviewWindow,
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    mcp_mgr: tauri::State<'_, McpManager>,
    app_id: String,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<String, String> {
    require_assistant_window(window.label())?;
    let tool_name = ConnectedAppsRegistry::disconnect_tool_for(&app_id)?;
    if let Some(server_id) = tool_name.strip_prefix("mcp_disconnect:") {
        let _ = mcp_mgr.disconnect_server(server_id)?;
        return Ok(format!("Disconnected MCP server '{server_id}'."));
    }
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        &tool_name,
        &json!({ "appId": app_id }),
        approval_id.as_deref(),
        true,
    )
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum RiskLevel {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ToolCategory {
    ReadOnly,
    FilesystemRead,
    FilesystemWrite,
    AppControl,
    ProcessControl,
    DesktopRead,
    External,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ToolSource {
    Builtin,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ToolSpec {
    name: &'static str,
    category: ToolCategory,
    risk: RiskLevel,
    source: ToolSource,
    requires_approval: bool,
}

// Centralized registry for built-in tools. Stage 2/3 will route all direct Tauri commands
// and `execute_os_tool` calls through `PolicyEngine` using these specs.
const TOOL_REGISTRY: &[ToolSpec] = &[
    ToolSpec {
        name: "list_running_apps",
        category: ToolCategory::ReadOnly,
        risk: RiskLevel::Low,
        source: ToolSource::Builtin,
        requires_approval: false,
    },
    ToolSpec {
        name: "get_system_stats",
        category: ToolCategory::ReadOnly,
        risk: RiskLevel::Low,
        source: ToolSource::Builtin,
        requires_approval: false,
    },
    ToolSpec {
        name: "list_workspace_files",
        category: ToolCategory::FilesystemRead,
        risk: RiskLevel::Low,
        source: ToolSource::Builtin,
        requires_approval: false,
    },
    ToolSpec {
        name: "search_workspace",
        category: ToolCategory::FilesystemRead,
        risk: RiskLevel::Low,
        source: ToolSource::Builtin,
        requires_approval: false,
    },
    ToolSpec {
        name: "read_workspace_text",
        category: ToolCategory::FilesystemRead,
        risk: RiskLevel::Low,
        source: ToolSource::Builtin,
        requires_approval: false,
    },
    ToolSpec {
        name: "open_file_manager",
        category: ToolCategory::AppControl,
        risk: RiskLevel::Medium,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "open_task_manager",
        category: ToolCategory::AppControl,
        risk: RiskLevel::Medium,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "open_windows_app",
        category: ToolCategory::AppControl,
        risk: RiskLevel::Medium,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "read_window_text",
        category: ToolCategory::DesktopRead,
        risk: RiskLevel::High,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "move_workspace_file",
        category: ToolCategory::FilesystemWrite,
        risk: RiskLevel::High,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "close_task_manager",
        category: ToolCategory::ProcessControl,
        risk: RiskLevel::High,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "close_windows_app",
        category: ToolCategory::ProcessControl,
        risk: RiskLevel::Critical,
        source: ToolSource::Builtin,
        requires_approval: true,
    },
    ToolSpec {
        name: "google_sync_readonly",
        category: ToolCategory::External,
        risk: RiskLevel::Low,
        source: ToolSource::External,
        requires_approval: false,
    },
    ToolSpec {
        name: "google_connect",
        category: ToolCategory::External,
        risk: RiskLevel::Medium,
        source: ToolSource::External,
        requires_approval: true,
    },
    ToolSpec {
        name: "google_disconnect",
        category: ToolCategory::External,
        risk: RiskLevel::High,
        source: ToolSource::External,
        requires_approval: true,
    },
];

fn canonical_tool_name(name: &str) -> &str {
    match name.trim() {
        "open_app" => "open_windows_app",
        "close_app" => "close_windows_app",
        other => other,
    }
}

fn lookup_tool_spec(name: &str) -> Option<&'static ToolSpec> {
    let canonical = canonical_tool_name(name);
    TOOL_REGISTRY.iter().find(|spec| spec.name == canonical)
}

fn is_sensitive_workspace_rel_path(rel: &str) -> bool {
    let normalized = rel.trim().replace('\\', "/");
    if normalized.is_empty() || Path::new(&normalized).is_absolute() {
        return true;
    }
    if Path::new(&normalized)
        .components()
        .any(|c| matches!(c, Component::Prefix(_) | Component::RootDir | Component::ParentDir))
    {
        return true;
    }
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return true;
        }
        let lower = segment.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            ".git" | ".ssh" | ".aws" | ".gnupg" | ".env" | "id_rsa" | "id_ed25519" | "id_ecdsa" | "id_dsa"
        ) {
            return true;
        }
        if lower.starts_with(".env.")
            || lower.starts_with("id_rsa.")
            || lower.starts_with("id_ed25519.")
            || lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.ends_with(".p12")
            || lower.ends_with(".pfx")
            || lower.ends_with(".kdbx")
            || lower.ends_with(".jks")
        {
            return true;
        }
        if lower.contains("credential") || lower.contains("secret") {
            return true;
        }
    }
    false
}

fn is_sensitive_window_title(title: &str) -> bool {
    let lower = title.to_ascii_lowercase();
    [
        "1password",
        "bitwarden",
        "keepass",
        "lastpass",
        "dashlane",
        "windows security",
        "credential",
        "sign in",
        "log in",
        "password",
        "incognito",
        "inprivate",
        ".env",
        "terminal buddy",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern))
}

fn canonicalize_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sorted = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k.clone(), canonicalize_json(v));
            }
            let mut out = serde_json::Map::new();
            for (k, v) in sorted {
                out.insert(k, v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize_json).collect()),
        other => other.clone(),
    }
}

fn canonical_args_json(args: &Value) -> String {
    serde_json::to_string(&canonicalize_json(args)).unwrap_or_else(|_| "null".to_string())
}

fn hash_canonical_args(args: &Value) -> String {
    let canonical = canonical_args_json(args);
    let mut hasher = Sha256::new();
    hasher.update(canonical.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PolicyDecision {
    Allow,
    RequireApproval {
        reason: String,
        risk: RiskLevel,
    },
    Deny(String),
}

struct PolicyEngine;

impl PolicyEngine {
    fn arg_str<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
        for key in keys {
            if let Some(s) = args.get(*key).and_then(Value::as_str) {
                return Some(s);
            }
        }
        None
    }

    fn validate_args(spec: &ToolSpec, args: &Value) -> Result<(), String> {
        match spec.name {
            "open_windows_app" => {
                let raw = Self::arg_str(args, &["appKey", "app_key", "name"]).unwrap_or("");
                if sanitize_query(raw, 60).is_empty() {
                    return Err("Provide a valid app name to open.".into());
                }
                Ok(())
            }
            "close_windows_app" => {
                let raw = Self::arg_str(args, &["appKey", "app_key", "name"]).unwrap_or("");
                let query = sanitize_query(raw, 60);
                if query.len() < 2 {
                    return Err("Provide at least 2 characters for the app name to close.".into());
                }
                let lowered = query.to_ascii_lowercase();
                if matches!(lowered.as_str(), "file manager" | "file explorer" | "explorer")
                    || is_protected_process(&lowered)
                {
                    return Err(format!("“{query}” is a protected process and cannot be closed."));
                }
                Ok(())
            }
            "read_window_text" => {
                let raw = Self::arg_str(args, &["window_title", "windowTitle"]).unwrap_or("");
                let query = sanitize_query(raw, 60);
                if query.len() < 2 {
                    return Err("Specify an explicit target window title (at least 2 characters).".into());
                }
                if is_sensitive_window_title(&query) {
                    return Err("Reading sensitive or credential windows is blocked by policy.".into());
                }
                Ok(())
            }
            "move_workspace_file" => {
                let from = Self::arg_str(args, &["from"]).unwrap_or("").trim();
                let to = Self::arg_str(args, &["to"]).unwrap_or("").trim();
                if is_sensitive_workspace_rel_path(from) || is_sensitive_workspace_rel_path(to) {
                    return Err("Moving or targeting sensitive workspace paths is blocked by policy.".into());
                }
                Ok(())
            }
            "read_workspace_text" => {
                let path = Self::arg_str(args, &["path"]).unwrap_or("").trim();
                if is_sensitive_workspace_rel_path(path) {
                    return Err("Reading sensitive workspace files is blocked by policy.".into());
                }
                Ok(())
            }
            "list_workspace_files" => {
                if let Some(rel) = Self::arg_str(args, &["relative"]) {
                    if !rel.trim().is_empty() && is_sensitive_workspace_rel_path(rel) {
                        return Err("Listing sensitive workspace directories is blocked by policy.".into());
                    }
                }
                Ok(())
            }
            "search_workspace" => {
                let query = Self::arg_str(args, &["query"]).unwrap_or("").trim();
                if query.is_empty() {
                    return Err("Enter a non-empty workspace search query.".into());
                }
                Ok(())
            }
            "google_connect" => {
                let cid = Self::arg_str(args, &["clientId", "client_id"]).unwrap_or("").trim();
                if cid.is_empty() {
                    return Err("Paste your free Google Cloud Desktop OAuth Client ID first.".into());
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn evaluate_with_mcp(
        mcp_mgr: Option<&McpManager>,
        tool_name: &str,
        args: &Value,
        has_valid_grant: bool,
    ) -> PolicyDecision {
        let resolved_name = mcp::parse_ollama_mcp_alias(tool_name)
            .unwrap_or_else(|| canonical_tool_name(tool_name).to_string());
        if let Some((server_id, mcp_tool)) = mcp::parse_mcp_tool_name(&resolved_name) {
            let Some(mgr) = mcp_mgr else {
                return PolicyDecision::Deny("MCP manager unavailable.".into());
            };
            let Some((connected, enabled, mcp_risk)) = mgr.get_tool_policy(&server_id, &mcp_tool) else {
                return PolicyDecision::Deny(format!("Unknown MCP tool '{server_id}:{mcp_tool}'."));
            };
            if !connected {
                return PolicyDecision::Deny(format!("MCP server '{server_id}' is not connected."));
            }
            if !enabled {
                return PolicyDecision::Deny(format!("MCP tool '{mcp_tool}' on '{server_id}' is disabled."));
            }
            let risk = match mcp_risk {
                McpRiskLevel::Medium => RiskLevel::Medium,
                McpRiskLevel::High => RiskLevel::High,
                McpRiskLevel::Critical => RiskLevel::Critical,
            };
            if !has_valid_grant {
                return PolicyDecision::RequireApproval {
                    reason: format!("External MCP tool '{server_id}:{mcp_tool}' requires user approval."),
                    risk,
                };
            }
            return PolicyDecision::Allow;
        }
        Self::evaluate(&resolved_name, args, has_valid_grant)
    }

    fn evaluate(tool_name: &str, args: &Value, has_valid_grant: bool) -> PolicyDecision {
        let Some(spec) = lookup_tool_spec(tool_name) else {
            return PolicyDecision::Deny(format!("Unknown or disallowed tool: {tool_name}"));
        };
        if let Err(err) = Self::validate_args(spec, args) {
            return PolicyDecision::Deny(err);
        }
        if spec.requires_approval && !has_valid_grant {
            return PolicyDecision::RequireApproval {
                reason: format!("Tool '{}' requires explicit user approval.", spec.name),
                risk: spec.risk,
            };
        }
        PolicyDecision::Allow
    }
}

const BYOK_KEYRING_SERVICE: &str = "dev.hana.terminalbuddy.byok";
const BYOK_PROVIDERS: [&str; 3] = ["gemini", "groq", "openrouter"];
// Must match STORE_FILE in src/settings.ts: VITE_E2E=1 builds pair with settings.e2e.json.
fn settings_store_file_for(webdriver_tests: bool, vite_e2e: Option<&str>) -> &'static str {
    if webdriver_tests || vite_e2e == Some("1") {
        "settings.e2e.json"
    } else {
        "settings.json"
    }
}

fn settings_store_file() -> &'static str {
    let runtime_e2e = std::env::var("VITE_E2E").ok();
    let vite_e2e = if option_env!("VITE_E2E") == Some("1") {
        Some("1")
    } else {
        runtime_e2e.as_deref()
    };
    settings_store_file_for(cfg!(feature = "webdriver-tests"), vite_e2e)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum ExecutionState {
    Pending,
    AwaitingApproval,
    Approved,
    Running,
    Completed,
    Denied,
    Cancelled,
    Failed,
    TimedOut,
}

impl ExecutionState {
    fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Denied | Self::Cancelled | Self::Failed | Self::TimedOut
        )
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalRequestEvent {
    approval_id: String,
    execution_id: String,
    tool_name: String,
    target: String,
    safe_args: Value,
    risk: RiskLevel,
    reason: String,
    expires_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionStatusEvent {
    execution_id: String,
    tool_name: String,
    state: ExecutionState,
    message: Option<String>,
}

struct PendingApproval {
    approval_id: String,
    execution_id: String,
    tool_name: String,
    args_hash: String,
    expires_at: Instant,
    waiter: Arc<(Mutex<Option<bool>>, Condvar)>,
}

#[derive(Debug, Clone)]
struct ApprovalGrant {
    approval_id: String,
    execution_id: String,
    tool_name: String,
    args_hash: String,
    expires_at: Instant,
}

struct ExecutionRecord {
    state: ExecutionState,
    cancel_flag: Arc<AtomicBool>,
    deadline: Instant,
}

struct ExecutionStateStore {
    executions: HashMap<String, ExecutionRecord>,
    pending_approvals: HashMap<String, PendingApproval>,
    grants: HashMap<String, ApprovalGrant>,
    per_tool_timeout: Duration,
    per_run_timeout: Duration,
    approval_ttl: Duration,
}

impl Default for ExecutionStateStore {
    fn default() -> Self {
        Self {
            executions: HashMap::new(),
            pending_approvals: HashMap::new(),
            grants: HashMap::new(),
            per_tool_timeout: Duration::from_secs(15),
            per_run_timeout: Duration::from_secs(90),
            approval_ttl: Duration::from_secs(120),
        }
    }
}

#[derive(Default)]
struct ExecutionManager {
    store: Mutex<ExecutionStateStore>,
}

fn next_random_hex_id(prefix: &str) -> String {
    let mut bytes = [0u8; 16];
    let _ = getrandom::getrandom(&mut bytes);
    let mut hex = String::with_capacity(prefix.len() + 33);
    hex.push_str(prefix);
    hex.push('_');
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn epoch_ms_after(duration: Duration) -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .saturating_add(duration)
        .as_millis() as u64
}

fn safe_approval_target(tool_name: &str, args: &Value) -> String {
    match canonical_tool_name(tool_name) {
        "open_windows_app" | "close_windows_app" => PolicyEngine::arg_str(args, &["appKey", "app_key", "name"])
            .unwrap_or("application")
            .trim()
            .chars()
            .take(64)
            .collect(),
        "read_window_text" => PolicyEngine::arg_str(args, &["window_title", "windowTitle"])
            .unwrap_or("desktop window")
            .trim()
            .chars()
            .take(64)
            .collect(),
        "move_workspace_file" => {
            let from = PolicyEngine::arg_str(args, &["from"]).unwrap_or("");
            let to = PolicyEngine::arg_str(args, &["to"]).unwrap_or("");
            format!("{from} -> {to}")
        }
        "open_file_manager" => "Windows File Explorer".into(),
        "open_task_manager" | "close_task_manager" => "Windows Task Manager".into(),
        other => other.to_string(),
    }
}

fn safe_redacted_args(args: &Value) -> Value {
    match args {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if lower.contains("key") && lower.contains("api")
                    || lower.contains("secret")
                    || lower.contains("token")
                    || lower.contains("password")
                {
                    out.insert(k.clone(), Value::String("[REDACTED]".into()));
                } else if let Some(s) = v.as_str() {
                    out.insert(k.clone(), Value::String(s.chars().take(120).collect()));
                } else {
                    out.insert(k.clone(), v.clone());
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

impl ExecutionManager {
    #[cfg(test)]
    fn with_timeouts(per_tool_timeout: Duration, per_run_timeout: Duration, approval_ttl: Duration) -> Self {
        Self {
            store: Mutex::new(ExecutionStateStore {
                per_tool_timeout,
                per_run_timeout,
                approval_ttl,
                ..ExecutionStateStore::default()
            }),
        }
    }

    fn per_tool_timeout(&self) -> Duration {
        self.store
            .lock()
            .map(|s| s.per_tool_timeout)
            .unwrap_or_else(|_| Duration::from_secs(15))
    }

    fn begin_execution(&self, execution_id: &str) -> Result<Arc<AtomicBool>, String> {
        let trimmed = execution_id.trim();
        if trimmed.is_empty() {
            return Err("Execution ID is required.".into());
        }
        let mut store = self
            .store
            .lock()
            .map_err(|_| "Execution manager unavailable.".to_string())?;
        let now = Instant::now();
        store
            .executions
            .retain(|_, rec| !rec.state.is_terminal() || rec.deadline + Duration::from_secs(60) > now);
        if let Some(existing) = store.executions.get(trimmed) {
            if !existing.state.is_terminal() {
                return Err(format!("Duplicate active execution ID: {trimmed}"));
            }
            return Err(format!("Execution ID already used: {trimmed}"));
        }
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let deadline = now + store.per_run_timeout;
        store.executions.insert(
            trimmed.to_string(),
            ExecutionRecord {
                state: ExecutionState::Pending,
                cancel_flag: Arc::clone(&cancel_flag),
                deadline,
            },
        );
        Ok(cancel_flag)
    }

    fn set_state(&self, app: Option<&AppHandle>, execution_id: &str, tool_name: &str, state: ExecutionState, message: Option<String>) {
        if let Ok(mut store) = self.store.lock() {
            if let Some(rec) = store.executions.get_mut(execution_id) {
                rec.state = state;
            }
        }
        if let Some(handle) = app {
            let _ = handle.emit(
                "execution://status",
                ExecutionStatusEvent {
                    execution_id: execution_id.to_string(),
                    tool_name: tool_name.to_string(),
                    state,
                    message,
                },
            );
        }
    }

    fn get_state(&self, execution_id: &str) -> Option<ExecutionState> {
        self.store
            .lock()
            .ok()
            .and_then(|s| s.executions.get(execution_id).map(|r| r.state))
    }

    fn check_active(&self, execution_id: &str) -> Result<(), String> {
        let store = self
            .store
            .lock()
            .map_err(|_| "Execution manager unavailable.".to_string())?;
        let Some(rec) = store.executions.get(execution_id) else {
            return Err("Unknown execution ID.".into());
        };
        if rec.cancel_flag.load(Ordering::Acquire) || rec.state == ExecutionState::Cancelled {
            return Err("Execution was cancelled.".into());
        }
        if Instant::now() >= rec.deadline {
            return Err("Execution timed out.".into());
        }
        Ok(())
    }

    fn cancel_execution(&self, app: Option<&AppHandle>, execution_id: &str) -> Result<(), String> {
        let mut waiters_to_wake = Vec::new();
        {
            let mut store = self
                .store
                .lock()
                .map_err(|_| "Execution manager unavailable.".to_string())?;
            let Some(rec) = store.executions.get_mut(execution_id) else {
                return Err("Execution not found.".into());
            };
            rec.cancel_flag.store(true, Ordering::Release);
            if !rec.state.is_terminal() {
                rec.state = ExecutionState::Cancelled;
            }
            let matching_ids: Vec<String> = store
                .pending_approvals
                .iter()
                .filter(|(_, p)| p.execution_id == execution_id)
                .map(|(k, _)| k.clone())
                .collect();
            for aid in matching_ids {
                if let Some(p) = store.pending_approvals.remove(&aid) {
                    waiters_to_wake.push(p.waiter);
                }
            }
            store.grants.retain(|_, g| g.execution_id != execution_id);
        }
        for waiter in waiters_to_wake {
            let (lock, cvar) = &*waiter;
            if let Ok(mut guard) = lock.lock() {
                *guard = Some(false);
                cvar.notify_all();
            }
        }
        if let Some(handle) = app {
            let _ = handle.emit(
                "execution://status",
                ExecutionStatusEvent {
                    execution_id: execution_id.to_string(),
                    tool_name: "execution".into(),
                    state: ExecutionState::Cancelled,
                    message: Some("Cancelled by user.".into()),
                },
            );
        }
        log::info!(target: "terminal_buddy", "audit execution_cancelled id={execution_id}");
        record_audit_event(
            app,
            execution_id,
            "execution_cancelled",
            "execution",
            execution_id,
            "cancelled",
            Some("Cancelled by user."),
        );
        Ok(())
    }

    fn cancel_all_active(&self, app: Option<&AppHandle>) {
        let active_ids: Vec<String> = self
            .store
            .lock()
            .map(|s| {
                s.executions
                    .iter()
                    .filter(|(_, rec)| !rec.state.is_terminal())
                    .map(|(id, _)| id.clone())
                    .collect()
            })
            .unwrap_or_default();
        for id in active_ids {
            let _ = self.cancel_execution(app, &id);
        }
    }

    fn resolve_approval(&self, approval_id: &str, approved: bool) -> Result<String, String> {
        let (pending, expired) = {
            let mut store = self
                .store
                .lock()
                .map_err(|_| "Execution manager unavailable.".to_string())?;
            let Some(pending) = store.pending_approvals.remove(approval_id) else {
                return Err("Approval request not found, expired, or already resolved.".into());
            };
            let expired = Instant::now() > pending.expires_at;
            if approved && !expired {
                store.grants.insert(
                    pending.approval_id.clone(),
                    ApprovalGrant {
                        approval_id: pending.approval_id.clone(),
                        execution_id: pending.execution_id.clone(),
                        tool_name: pending.tool_name.clone(),
                        args_hash: pending.args_hash.clone(),
                        expires_at: pending.expires_at,
                    },
                );
            }
            (pending, expired)
        };
        {
            let (lock, cvar) = &*pending.waiter;
            if let Ok(mut guard) = lock.lock() {
                *guard = Some(approved && !expired);
                cvar.notify_all();
            }
        }
        if expired {
            return Err("Approval request expired.".into());
        }
        log::info!(
            target: "terminal_buddy",
            "audit approval_resolved id={approval_id} execution={} tool={} approved={approved}",
            pending.execution_id,
            pending.tool_name
        );
        Ok(pending.execution_id)
    }

    #[cfg(test)]
    fn issue_grant_for_test(&self, execution_id: &str, tool_name: &str, args: &Value, ttl: Duration) -> String {
        let approval_id = next_random_hex_id("apr");
        let canonical = canonical_tool_name(tool_name).to_string();
        let args_hash = hash_canonical_args(args);
        let mut store = self.store.lock().unwrap();
        store.grants.insert(
            approval_id.clone(),
            ApprovalGrant {
                approval_id: approval_id.clone(),
                execution_id: execution_id.to_string(),
                tool_name: canonical,
                args_hash,
                expires_at: Instant::now() + ttl,
            },
        );
        approval_id
    }

    fn issue_goal_step_grant(
        &self,
        app: Option<&AppHandle>,
        mcp_mgr: Option<&McpManager>,
        execution_id: &str,
        tool_name: &str,
        args: &Value,
    ) -> Result<Option<String>, String> {
        let canonical = mcp::parse_ollama_mcp_alias(tool_name)
            .unwrap_or_else(|| canonical_tool_name(tool_name).to_string());
        match PolicyEngine::evaluate_with_mcp(mcp_mgr, &canonical, args, false) {
            PolicyDecision::Allow => Ok(None),
            PolicyDecision::Deny(reason) => {
                self.set_state(app, execution_id, &canonical, ExecutionState::Denied, Some(reason.clone()));
                record_audit_event(
                    app,
                    execution_id,
                    "tool_denied",
                    &canonical,
                    &safe_approval_target(&canonical, args),
                    "deny",
                    Some(&reason),
                );
                Err(reason)
            }
            PolicyDecision::RequireApproval { .. } => {
                let approval_id = next_random_hex_id("apr");
                let args_hash = hash_canonical_args(args);
                {
                    let mut store = self
                        .store
                        .lock()
                        .map_err(|_| "Execution manager unavailable.".to_string())?;
                    let expires_at = Instant::now() + store.approval_ttl;
                    store.grants.insert(
                        approval_id.clone(),
                        ApprovalGrant {
                            approval_id: approval_id.clone(),
                            execution_id: execution_id.to_string(),
                            tool_name: canonical.clone(),
                            args_hash,
                            expires_at,
                        },
                    );
                }
                record_audit_event(
                    app,
                    execution_id,
                    "approval_resolved",
                    &canonical,
                    &safe_approval_target(&canonical, args),
                    "approved",
                    None,
                );
                Ok(Some(approval_id))
            }
        }
    }

    fn consume_grant(
        &self,
        approval_id: &str,
        execution_id: &str,
        tool_name: &str,
        args_hash: &str,
    ) -> Result<(), String> {
        let mut store = self
            .store
            .lock()
            .map_err(|_| "Execution manager unavailable.".to_string())?;
        let Some(grant) = store.grants.remove(approval_id) else {
            return Err("Approval grant missing, expired, or already used.".into());
        };
        if Instant::now() > grant.expires_at {
            return Err("Approval grant expired.".into());
        }
        if grant.execution_id != execution_id {
            return Err("Approval grant does not match this execution.".into());
        }
        if grant.tool_name != canonical_tool_name(tool_name) {
            return Err("Approval grant does not match this tool.".into());
        }
        if grant.args_hash != args_hash {
            return Err("Approval grant arguments do not match.".into());
        }
        Ok(())
    }

    async fn authorize_tool_call(
        &self,
        app: Option<&AppHandle>,
        execution_id: &str,
        tool_name: &str,
        args: &Value,
        approval_id: Option<&str>,
    ) -> Result<(), String> {
        self.check_active(execution_id).inspect_err(|err| {
            let state = if err.contains("cancelled") {
                ExecutionState::Cancelled
            } else if err.contains("timed out") {
                ExecutionState::TimedOut
            } else {
                ExecutionState::Denied
            };
            self.set_state(app, execution_id, tool_name, state, Some(err.clone()));
        })?;

        let canonical_name = mcp::parse_ollama_mcp_alias(tool_name)
            .unwrap_or_else(|| canonical_tool_name(tool_name).to_string());
        let mcp_state = app.and_then(|h| h.try_state::<McpManager>());
        match PolicyEngine::evaluate_with_mcp(
            mcp_state.as_deref(),
            &canonical_name,
            args,
            false,
        ) {
            PolicyDecision::Allow => {
                self.set_state(app, execution_id, &canonical_name, ExecutionState::Running, None);
                let target = safe_approval_target(&canonical_name, args);
                record_audit_event(
                    app,
                    execution_id,
                    "tool_allowed",
                    &canonical_name,
                    &target,
                    "allow",
                    None,
                );
                log::info!(
                    target: "terminal_buddy",
                    "audit tool_allowed execution={execution_id} tool={canonical_name} decision=allow"
                );
                Ok(())
            }
            PolicyDecision::Deny(reason) => {
                self.set_state(app, execution_id, &canonical_name, ExecutionState::Denied, Some(reason.clone()));
                let target = safe_approval_target(&canonical_name, args);
                record_audit_event(
                    app,
                    execution_id,
                    "tool_denied",
                    &canonical_name,
                    &target,
                    "deny",
                    Some(&reason),
                );
                log::warn!(
                    target: "terminal_buddy",
                    "audit tool_denied execution={execution_id} tool={canonical_name} reason={reason}"
                );
                Err(reason)
            }
            PolicyDecision::RequireApproval { reason, risk } => {
                let args_hash = hash_canonical_args(args);
                if let Some(aid) = approval_id {
                    self.consume_grant(aid, execution_id, &canonical_name, &args_hash)
                        .inspect_err(|err| {
                            self.set_state(app, execution_id, &canonical_name, ExecutionState::Denied, Some(err.clone()));
                            record_audit_event(
                                app,
                                execution_id,
                                "grant_rejected",
                                &canonical_name,
                                &safe_approval_target(&canonical_name, args),
                                "deny",
                                Some(err),
                            );
                        })?;
                    self.set_state(app, execution_id, &canonical_name, ExecutionState::Running, None);
                    record_audit_event(
                        app,
                        execution_id,
                        "tool_allowed",
                        &canonical_name,
                        &safe_approval_target(&canonical_name, args),
                        "grant_consumed",
                        None,
                    );
                    log::info!(
                        target: "terminal_buddy",
                        "audit tool_allowed execution={execution_id} tool={canonical_name} decision=grant_consumed"
                    );
                    return Ok(());
                }

                let Some(handle) = app else {
                    let msg = format!("Approval required: {reason}");
                    self.set_state(None, execution_id, &canonical_name, ExecutionState::Denied, Some(msg.clone()));
                    return Err(msg);
                };

                let new_approval_id = next_random_hex_id("apr");
                let waiter = Arc::new((Mutex::new(None), Condvar::new()));
                let (expires_at, ttl, cancel_flag, run_deadline) = {
                    let mut store = self
                        .store
                        .lock()
                        .map_err(|_| "Execution manager unavailable.".to_string())?;
                    let ttl = store.approval_ttl;
                    let expires_at = Instant::now() + ttl;
                    let (cancel_flag, run_deadline) = match store.executions.get_mut(execution_id) {
                        Some(rec) => {
                            rec.state = ExecutionState::AwaitingApproval;
                            (Arc::clone(&rec.cancel_flag), rec.deadline)
                        }
                        None => return Err("Unknown execution ID.".into()),
                    };
                    store.pending_approvals.insert(
                        new_approval_id.clone(),
                        PendingApproval {
                            approval_id: new_approval_id.clone(),
                            execution_id: execution_id.to_string(),
                            tool_name: canonical_name.clone(),
                            args_hash: args_hash.clone(),
                            expires_at,
                            waiter: Arc::clone(&waiter),
                        },
                    );
                    (expires_at, ttl, cancel_flag, run_deadline)
                };

                let _ = handle.emit(
                    "execution://status",
                    ExecutionStatusEvent {
                        execution_id: execution_id.to_string(),
                        tool_name: canonical_name.clone(),
                        state: ExecutionState::AwaitingApproval,
                        message: Some(reason.clone()),
                    },
                );
                let _ = handle.emit(
                    "execution://approval-requested",
                    ApprovalRequestEvent {
                        approval_id: new_approval_id.clone(),
                        execution_id: execution_id.to_string(),
                        tool_name: canonical_name.clone(),
                        target: safe_approval_target(&canonical_name, args),
                        safe_args: safe_redacted_args(args),
                        risk,
                        reason,
                        expires_at_ms: epoch_ms_after(ttl),
                    },
                );

                let waiter_clone = Arc::clone(&waiter);
                let cancel_clone = Arc::clone(&cancel_flag);
                let wait_outcome = tauri::async_runtime::spawn_blocking(move || -> Result<&'static str, String> {
                    let (lock, cvar) = &*waiter_clone;
                    let mut guard = lock.lock().map_err(|_| "Approval wait failed.".to_string())?;
                    loop {
                        if let Some(decision) = *guard {
                            return Ok(if decision { "approved" } else { "denied" });
                        }
                        if cancel_clone.load(Ordering::Acquire) {
                            return Ok("cancelled");
                        }
                        let now = Instant::now();
                        if now >= expires_at || now >= run_deadline {
                            return Ok("expired");
                        }
                        let (next_guard, _) = cvar
                            .wait_timeout(guard, Duration::from_millis(120))
                            .map_err(|_| "Approval wait failed.".to_string())?;
                        guard = next_guard;
                    }
                })
                .await
                .map_err(|e| format!("Approval wait aborted: {e}"))??;

                // Clean up pending approval if it timed out or was cancelled.
                if let Ok(mut store) = self.store.lock() {
                    store.pending_approvals.remove(&new_approval_id);
                }

                match wait_outcome {
                    "approved" => {
                        self.consume_grant(&new_approval_id, execution_id, &canonical_name, &args_hash)
                            .inspect_err(|err| {
                                self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::Denied, Some(err.clone()));
                            })?;
                        self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::Approved, None);
                        self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::Running, None);
                        Ok(())
                    }
                    "cancelled" => {
                        self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::Cancelled, Some("Cancelled by user.".into()));
                        Err("Execution was cancelled.".into())
                    }
                    "expired" => {
                        self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::TimedOut, Some("Approval request expired.".into()));
                        Err("Approval request expired.".into())
                    }
                    _ => {
                        self.set_state(Some(handle), execution_id, &canonical_name, ExecutionState::Denied, Some("Action denied by user.".into()));
                        Err(format!("User denied '{canonical_name}'."))
                    }
                }
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AiChatPayload {
    provider: String,
    model: String,
    ollama_url: Option<String>,
    system_prompt: Option<String>,
    messages: Vec<AiMessage>,
    execution_id: Option<String>,
}

#[derive(Serialize, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ByokMigrationResult {
    migrated: Vec<String>,
    skipped_existing: Vec<String>,
    conflicts: Vec<String>,
    failed: Vec<String>,
}

#[derive(Serialize, Default, Debug, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase")]
struct ByokKeyStatusEntry {
    configured: bool,
    available: bool,
}

#[derive(Serialize)]
struct AiChatResponse {
    reply: String,
    provider: String,
    model: String,
}

trait ByokStore {
    fn get(&self, provider: &str) -> Result<Option<String>, String>;
    fn set(&self, provider: &str, secret: &str) -> Result<(), String>;
    fn delete(&self, provider: &str) -> Result<(), String>;
}

trait PreferencesStore {
    fn preferences(&self) -> serde_json::Map<String, serde_json::Value>;
    fn set_preferences(&self, raw: serde_json::Map<String, serde_json::Value>);
    fn save(&self) -> Result<(), String>;
}

impl<R: tauri::Runtime> PreferencesStore for tauri_plugin_store::Store<R> {
    fn preferences(&self) -> serde_json::Map<String, serde_json::Value> {
        self.get("preferences")
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    }

    fn set_preferences(&self, raw: serde_json::Map<String, serde_json::Value>) {
        self.set("preferences", serde_json::Value::Object(raw));
    }

    fn save(&self) -> Result<(), String> {
        tauri_plugin_store::Store::save(self).map_err(|_| "Could not persist settings.".to_string())
    }
}

struct KeyringByokStore;

impl ByokStore for KeyringByokStore {
    fn get(&self, provider: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(BYOK_KEYRING_SERVICE, provider)
            .map_err(|_| "Credential Manager is unavailable".to_string())?;
        match entry.get_password() {
            Ok(secret) => {
                let trimmed = secret.trim().to_string();
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(trimmed))
                }
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Could not read credential from Windows Credential Manager".to_string()),
        }
    }

    fn set(&self, provider: &str, secret: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(BYOK_KEYRING_SERVICE, provider)
            .map_err(|_| "Credential Manager is unavailable".to_string())?;
        entry
            .set_password(secret)
            .map_err(|_| "Could not save credential to Windows Credential Manager".to_string())
    }

    fn delete(&self, provider: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(BYOK_KEYRING_SERVICE, provider)
            .map_err(|_| "Credential Manager is unavailable".to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Could not remove credential from Windows Credential Manager".to_string()),
        }
    }
}

fn validate_byok_provider(provider: &str) -> Result<&'static str, String> {
    match provider.trim().to_ascii_lowercase().as_str() {
        "gemini" => Ok("gemini"),
        "groq" => Ok("groq"),
        "openrouter" => Ok("openrouter"),
        _ => Err("Unsupported API key provider".into()),
    }
}

fn redact_secret(text: &str, secret: &str) -> String {
    if secret.trim().is_empty() {
        return text.to_string();
    }
    text.replace(secret, "[REDACTED]")
}

fn store_byok_key_with<S: ByokStore>(store: &S, provider: &str, api_key: &str) -> Result<(), String> {
    let id = validate_byok_provider(provider)?;
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return Err("Enter a non-empty API key before saving.".into());
    }
    store.set(id, trimmed)
}

fn load_byok_key_with<S: ByokStore>(store: &S, provider: &str) -> Result<Option<String>, String> {
    let id = validate_byok_provider(provider)?;
    store.get(id)
}

fn delete_byok_key_with<S: ByokStore>(store: &S, provider: &str) -> Result<(), String> {
    let id = validate_byok_provider(provider)?;
    store.delete(id)
}

fn migrate_byok_keys_with<S: ByokStore>(
    store: &S,
    keys: std::collections::HashMap<String, String>,
) -> ByokMigrationResult {
    let mut result = ByokMigrationResult::default();
    for (raw_provider, raw_key) in keys {
        let Ok(id) = validate_byok_provider(&raw_provider) else {
            continue;
        };
        let trimmed = raw_key.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Never overwrite an existing credential. Compare internally and require explicit resolution on conflict.
        match store.get(id) {
            Ok(Some(existing)) => {
                if existing == trimmed {
                    // Already present with same value: safe to drop legacy plaintext copy.
                    result.skipped_existing.push(id.to_string());
                } else {
                    result.conflicts.push(id.to_string());
                }
                continue;
            }
            Ok(None) => {}
            Err(_) => {
                result.failed.push(id.to_string());
                continue;
            }
        }
        if store.set(id, trimmed).is_err() {
            result.failed.push(id.to_string());
            continue;
        }
        // Verify storage succeeded before telling the frontend it may remove plaintext.
        match store.get(id) {
            Ok(Some(stored)) if stored == trimmed => result.migrated.push(id.to_string()),
            _ => result.failed.push(id.to_string()),
        }
    }
    result.migrated.sort();
    result.skipped_existing.sort();
    result.conflicts.sort();
    result.failed.sort();
    result
}

fn require_assistant_window(window_label: &str) -> Result<(), String> {
    if window_label == "assistant" {
        Ok(())
    } else {
        Err("This operation is only permitted from the Assistant Workspace window.".into())
    }
}

fn sanitize_log_message(message: &str) -> String {
    message
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(256)
        .collect()
}

#[tauri::command]
fn set_byok_key(
    window: WebviewWindow,
    app: AppHandle,
    provider: String,
    api_key: String,
) -> Result<(), String> {
    require_assistant_window(window.label())?;
    let id = validate_byok_provider(&provider)?;
    store_byok_key_with(&KeyringByokStore, id, &api_key)?;
    // If a pending legacy plaintext copy exists for this provider, remove it now that
    // the user has explicitly saved a new secure credential for the same provider.
    // Failure to clean the legacy copy is non-fatal for the save itself.
    if let Ok(store) = app.store(settings_store_file()) {
        let mut raw = store
            .get("preferences")
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        if remove_legacy_byok_key_from_prefs(&mut raw, id).is_some() {
            store.set("preferences", serde_json::Value::Object(raw));
            let _ = store.save();
        }
    }
    Ok(())
}

#[tauri::command]
fn has_byok_keys() -> Result<std::collections::HashMap<String, ByokKeyStatusEntry>, String> {
    let store = KeyringByokStore;
    let mut status = std::collections::HashMap::new();
    for provider in BYOK_PROVIDERS {
        let entry = match load_byok_key_with(&store, provider) {
            Ok(Some(_)) => ByokKeyStatusEntry {
                configured: true,
                available: true,
            },
            Ok(None) => ByokKeyStatusEntry {
                configured: false,
                available: true,
            },
            Err(_) => ByokKeyStatusEntry {
                configured: false,
                available: false,
            },
        };
        status.insert(provider.to_string(), entry);
    }
    Ok(status)
}

fn remove_legacy_byok_key_from_prefs(raw: &mut serde_json::Map<String, serde_json::Value>, provider: &str) -> Option<String> {
    let Some(mut byok) = raw.get("byokKeys").and_then(|v| v.as_object().cloned()) else {
        return None;
    };
    let removed = byok.remove(provider).and_then(|v| v.as_str().map(|s| s.to_string()));
    if removed.is_some() {
        if byok.is_empty() {
            raw.remove("byokKeys");
        } else {
            raw.insert("byokKeys".to_string(), serde_json::Value::Object(byok));
        }
    }
    removed
}

fn restore_legacy_byok_key_to_prefs(raw: &mut serde_json::Map<String, serde_json::Value>, provider: &str, value: String) {
    let mut byok = raw
        .get("byokKeys")
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    byok.insert(provider.to_string(), serde_json::Value::String(value));
    raw.insert("byokKeys".to_string(), serde_json::Value::Object(byok));
}

fn clear_byok_key_with<P: PreferencesStore, S: ByokStore>(
    prefs: &P,
    keyring: &S,
    id: &str,
) -> Result<(), String> {
    let original = prefs.preferences();
    let mut raw = original.clone();
    let backup_legacy = remove_legacy_byok_key_from_prefs(&mut raw, id);

    // Remove pending legacy plaintext copy FIRST (with backup) so a successful secure-key deletion
    // cannot be followed by legacy re-migration on restart.
    if backup_legacy.is_some() {
        prefs.set_preferences(raw);
        if let Err(err) = prefs.save() {
            prefs.set_preferences(original.clone());
            return Err(format!("Could not persist settings while clearing pending legacy key: {err}"));
        }
    }

    match delete_byok_key_with(keyring, id) {
        Ok(()) => Ok(()),
        Err(err) => {
            // Roll back legacy removal so we don't lose the only remaining copy when deletion fails.
            if let Some(value) = backup_legacy {
                let mut rollback = original;
                restore_legacy_byok_key_to_prefs(&mut rollback, id, value);
                prefs.set_preferences(rollback);
                prefs
                    .save()
                    .map_err(|save_err| format!("{err}; rollback persistence failed while restoring pending legacy key: {save_err}"))?;
            }
            Err(err)
        }
    }
}

#[tauri::command]
fn delete_byok_key(
    window: WebviewWindow,
    app: AppHandle,
    provider: String,
) -> Result<(), String> {
    require_assistant_window(window.label())?;
    let id = validate_byok_provider(&provider)?;
    let store = app
        .store(settings_store_file())
        .map_err(|_| "Could not open settings store.".to_string())?;
    clear_byok_key_with(store.as_ref(), &KeyringByokStore, id)
}

#[tauri::command]
fn dismiss_legacy_byok_key(
    window: WebviewWindow,
    app: AppHandle,
    provider: String,
) -> Result<(), String> {
    require_assistant_window(window.label())?;
    let id = validate_byok_provider(&provider)?;
    let store = app
        .store(settings_store_file())
        .map_err(|_| "Could not open settings store.".to_string())?;
    let mut raw = store
        .get("preferences")
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    if remove_legacy_byok_key_from_prefs(&mut raw, id).is_some() {
        store.set("preferences", serde_json::Value::Object(raw));
        store
            .save()
            .map_err(|_| "Could not persist settings while removing pending legacy key.".to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn migrate_byok_keys(
    keys: std::collections::HashMap<String, String>,
) -> Result<ByokMigrationResult, String> {
    Ok(migrate_byok_keys_with(&KeyringByokStore, keys))
}

fn strip_verbatim_prefix(path: &Path) -> String {
    let raw = path.to_string_lossy().into_owned();
    if let Some(stripped) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{stripped}")
    } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        raw
    }
}

fn validate_ollama_url(raw: Option<&str>) -> Result<String, String> {
    let candidate = raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("http://127.0.0.1:11434");
    let parsed = url::Url::parse(candidate)
        .map_err(|_| "Invalid Ollama URL format".to_string())?;
    if parsed.scheme() != "http" {
        return Err("Ollama URL must use http:// on localhost or 127.0.0.1".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Ollama URL must not contain credentials".into());
    }
    let host = parsed.host_str().unwrap_or("");
    if host != "127.0.0.1" && host != "localhost" {
        return Err("Ollama URL must point strictly to localhost or 127.0.0.1".into());
    }
    let port = parsed.port().unwrap_or(11434);
    Ok(format!("http://{host}:{port}"))
}

fn sanitize_query(raw: &str, max_len: usize) -> String {
    raw.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max_len)
        .collect()
}

fn workspace_root(state: &WorkspaceRoot) -> Result<PathBuf, String> {
    state
        .0
        .lock()
        .map_err(|_| "Workspace is unavailable".to_string())?
        .clone()
        .ok_or_else(|| "Choose a workspace folder first".to_string())
}

fn safe_workspace_path(root: &Path, relative: &str) -> Result<PathBuf, String> {
    if is_sensitive_workspace_rel_path(relative) {
        return Err("Access to sensitive or outside-workspace paths is blocked by policy.".into());
    }
    let candidate = root.join(relative);
    let resolved = candidate
        .canonicalize()
        .map_err(|_| "That path is no longer available".to_string())?;
    if !resolved.starts_with(root) {
        return Err("The path is outside the selected workspace".into());
    }
    let canonical_rel = resolved
        .strip_prefix(root)
        .map_err(|_| "The path is outside the selected workspace".to_string())?;
    let canonical_rel_str = canonical_rel.to_string_lossy().replace('\\', "/");
    if !canonical_rel_str.is_empty() && is_sensitive_workspace_rel_path(&canonical_rel_str) {
        return Err("Access to sensitive workspace paths is blocked by policy.".into());
    }
    Ok(resolved)
}

fn move_workspace_file_inner(root: &Path, from: &str, to: &str) -> Result<(), String> {
    let source = safe_workspace_path(root, from)?;
    if !source.is_file() {
        return Err("Only files can be moved or renamed".into());
    }
    let trimmed_to = to.trim();
    if is_sensitive_workspace_rel_path(trimmed_to) {
        return Err("Destination path is invalid or sensitive".into());
    }
    let destination = root.join(trimmed_to);
    let Some(Component::Normal(file_name)) = destination.components().last() else {
        return Err("Invalid destination file name".into());
    };
    let parent = destination
        .parent()
        .ok_or_else(|| "Invalid destination".to_string())?;
    let resolved_parent = parent.canonicalize().map_err(|_| {
        "The destination folder must already exist in the selected workspace".to_string()
    })?;
    if !resolved_parent.starts_with(root) {
        return Err("The destination is outside the selected workspace".into());
    }
    let target = resolved_parent.join(file_name);
    let target_rel = target
        .strip_prefix(root)
        .map_err(|_| "The destination is outside the selected workspace".to_string())?;
    if is_sensitive_workspace_rel_path(&target_rel.to_string_lossy().replace('\\', "/")) {
        return Err("Moving to a sensitive workspace path is blocked by policy.".into());
    }
    if target.exists() {
        return Err("A file already exists at the destination".into());
    }
    std::fs::rename(source, target).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_assistant(app: AppHandle) -> Result<(), String> {
    open_assistant_tab(app, None)
}

#[tauri::command]
fn open_mini_and_pets(app: AppHandle) -> Result<(), String> {
    open_assistant_tab(app, Some("pets".to_string()))
}

#[tauri::command]
fn open_assistant_with_tab(app: AppHandle, tab: String) -> Result<(), String> {
    open_assistant_tab(app, Some(tab))
}

async fn run_blocking_with_timeout<F, T>(timeout: Duration, f: F) -> Result<T, String>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    tauri::async_runtime::spawn_blocking(move || {
        rx.recv_timeout(timeout)
            .map_err(|_| "Tool execution timed out.".to_string())
    })
    .await
    .map_err(|e| format!("Tool runner aborted: {e}"))?
}

async fn run_authorized_tool(
    app: Option<&AppHandle>,
    exec_mgr: &ExecutionManager,
    workspace: Option<&WorkspaceRoot>,
    execution_id: &str,
    tool_name: &str,
    args: &Value,
    approval_id: Option<&str>,
    owns_execution: bool,
) -> Result<String, String> {
    if owns_execution {
        exec_mgr.begin_execution(execution_id)?;
    }
    let outcome: Result<String, String> = async {
        exec_mgr
            .authorize_tool_call(app, execution_id, tool_name, args, approval_id)
            .await?;
        let timeout = exec_mgr.per_tool_timeout();
        let canonical = canonical_tool_name(tool_name);
        match canonical {
            "open_file_manager" => open_file_manager_inner().map(|_| "Opened File Explorer.".into()),
            "open_task_manager" => open_task_manager_inner().map(|_| "Opened Task Manager.".into()),
            "close_task_manager" => {
                close_task_manager_inner(timeout)
                    .await
                    .map(|_| "Closed Task Manager.".into())
            }
            "open_windows_app" => {
                let app_key = PolicyEngine::arg_str(args, &["appKey", "app_key", "name"])
                    .unwrap_or("")
                    .to_string();
                open_windows_app_inner(app_key, timeout).await
            }
            "close_windows_app" => {
                let app_key = PolicyEngine::arg_str(args, &["appKey", "app_key", "name"])
                    .unwrap_or("")
                    .to_string();
                close_windows_app_inner(app_key, timeout).await
            }
            "read_window_text" => {
                let title = PolicyEngine::arg_str(args, &["window_title", "windowTitle"])
                    .map(str::to_string);
                read_window_text_inner(title, timeout).await
            }
            "list_running_apps" => {
                let list = list_running_apps_inner(timeout).await?;
                Ok(if list.is_empty() {
                    "No visible desktop windows found.".into()
                } else {
                    format!("Open windows: {}", list.join(" | "))
                })
            }
            "get_system_stats" => get_system_stats_inner(timeout).await,
            "move_workspace_file" => {
                let ws = workspace.ok_or_else(|| "Workspace is unavailable".to_string())?;
                let root = workspace_root(ws)?;
                let from = PolicyEngine::arg_str(args, &["from"]).unwrap_or("");
                let to = PolicyEngine::arg_str(args, &["to"]).unwrap_or("");
                move_workspace_file_inner(&root, from, to)?;
                Ok(format!("Moved “{from}” to “{to}”."))
            }
            "google_sync_readonly" => {
                let res = google_oauth::google_sync_readonly().await?;
                serde_json::to_string(&res).map_err(|e| format!("Failed to serialize sync result: {e}"))
            }
            "google_disconnect" => {
                google_oauth::google_disconnect_inner().await?;
                Ok("Disconnected Google read-only access.".into())
            }
            other => {
                let resolved = mcp::parse_ollama_mcp_alias(other)
                    .unwrap_or_else(|| other.to_string());
                if let Some((server_id, mcp_tool)) = mcp::parse_mcp_tool_name(&resolved) {
                    let handle = app
                        .cloned()
                        .ok_or_else(|| "App handle required for MCP tool execution.".to_string())?;
                    let args_clone = args.clone();
                    return run_blocking_with_timeout(timeout, move || {
                        let mgr = handle.state::<McpManager>();
                        mgr.call_tool(&server_id, &mcp_tool, args_clone, timeout)
                    })
                    .await?;
                }
                Err(format!("Unsupported guarded tool: {other}"))
            }
        }
    }
    .await;

    if owns_execution {
        let (final_state, event_type, decision) = match &outcome {
            Ok(_) => (ExecutionState::Completed, "tool_completed", "completed"),
            Err(err) if err.contains("timed out") => (ExecutionState::TimedOut, "tool_timed_out", "timed_out"),
            Err(err) if err.contains("cancelled") => (ExecutionState::Cancelled, "tool_cancelled", "cancelled"),
            Err(err) if err.contains("denied") || err.contains("Approval") || err.contains("blocked") => {
                (ExecutionState::Denied, "tool_denied", "deny")
            }
            Err(_) => (ExecutionState::Failed, "tool_failed", "failed"),
        };
        exec_mgr.set_state(app, execution_id, tool_name, final_state, outcome.as_ref().err().cloned());
        record_audit_event(
            app,
            execution_id,
            event_type,
            &canonical_tool_name(tool_name),
            &safe_approval_target(tool_name, args),
            decision,
            outcome.as_ref().err().map(String::as_str),
        );
    }
    outcome
}

fn open_file_manager_inner() -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("explorer.exe")
            .spawn()
            .map_err(|e| format!("Could not open File Explorer: {e}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        Err("File Manager shortcut is only supported on Windows".into())
    }
}

fn open_task_manager_inner() -> Result<(), String> {
    #[cfg(windows)]
    {
        std::process::Command::new("taskmgr.exe")
            .spawn()
            .map_err(|e| format!("Could not open Task Manager: {e}"))?;
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        Err("Task Manager is only supported on Windows".into())
    }
}

async fn close_task_manager_inner(timeout: Duration) -> Result<(), String> {
    #[cfg(windows)]
    {
        let out = run_blocking_with_timeout(timeout, || {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "$procs = Get-Process -Name Taskmgr -ErrorAction SilentlyContinue; if (-not $procs) { Write-Output 'NOT_RUNNING'; exit 0 }; foreach ($p in $procs) { $pidVal = $p.Id; $live = Get-Process -Id $pidVal -ErrorAction SilentlyContinue; if (-not $live -or $live.ProcessName -ine 'Taskmgr') { continue }; if (-not $live.CloseMainWindow()) { Stop-Process -Id $pidVal -Force -ErrorAction Stop } }; Write-Output 'CLOSED'",
                ])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not check Task Manager: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout);
        if stdout.contains("NOT_RUNNING") {
            return Err("Task Manager is not currently running.".into());
        }
        if out.status.success() {
            return Ok(());
        }
        return Err("Windows blocked closing Task Manager (it may be running with administrator privileges).".into());
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        Err("Task Manager is only supported on Windows".into())
    }
}

#[tauri::command]
async fn open_file_manager(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<(), String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "open_file_manager",
        &json!({}),
        approval_id.as_deref(),
        true,
    )
    .await
    .map(|_| ())
}

#[tauri::command]
async fn open_task_manager(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<(), String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "open_task_manager",
        &json!({}),
        approval_id.as_deref(),
        true,
    )
    .await
    .map(|_| ())
}

#[tauri::command]
async fn close_task_manager(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<(), String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "close_task_manager",
        &json!({}),
        approval_id.as_deref(),
        true,
    )
    .await
    .map(|_| ())
}

fn is_protected_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "system" | "idle" | "smss" | "csrss" | "wininit" | "services" | "lsass" | "lsaiso"
            | "winlogon" | "dwm" | "svchost" | "explorer" | "sihost" | "fontdrvhost"
            | "audiodg" | "conhost" | "ctfmon" | "dllhost" | "runtimebroker" | "searchhost"
            | "shellexperiencehost" | "startmenuexperiencehost" | "taskhostw" | "textinputhost"
            | "wudfhost" | "msedgewebview2" | "ollama" | "terminal-buddy" | "terminal_buddy"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ProcessCandidate {
    pid: u32,
    process_name: String,
    window_title: String,
}

fn validate_close_candidates(query: &str, candidates: &[ProcessCandidate]) -> Result<Vec<ProcessCandidate>, String> {
    if candidates.is_empty() {
        return Err(format!("No running app matched “{query}”."));
    }
    for cand in candidates {
        if is_protected_process(&cand.process_name) {
            return Err(format!(
                "“{}” is a protected system process and will not be closed.",
                cand.process_name
            ));
        }
    }
    let mut distinct_names: Vec<String> = candidates
        .iter()
        .map(|c| c.process_name.to_ascii_lowercase())
        .collect();
    distinct_names.sort();
    distinct_names.dedup();
    if distinct_names.len() > 1 {
        return Err(format!(
            "Ambiguous app name “{query}” matched multiple processes ({}). Please specify the exact app name.",
            distinct_names.join(", ")
        ));
    }
    Ok(candidates.to_vec())
}

async fn open_windows_app_inner(app_key: String, timeout: Duration) -> Result<String, String> {
    #[cfg(windows)]
    {
        let query = sanitize_query(&app_key, 60);
        if query.is_empty() {
            return Err("Provide a valid app name to open.".into());
        }
        let lowered = query.to_ascii_lowercase();
        if lowered == "file manager" || lowered == "file explorer" || lowered == "explorer" {
            std::process::Command::new("explorer.exe")
                .spawn()
                .map_err(|e| format!("Could not open File Explorer: {e}"))?;
            return Ok("Opened File Explorer.".into());
        }
        if lowered == "task manager" || lowered == "taskmgr" {
            std::process::Command::new("taskmgr.exe")
                .spawn()
                .map_err(|e| format!("Could not open Task Manager: {e}"))?;
            return Ok("Opened Task Manager.".into());
        }

        let safe_q = query.replace('\'', "''");
        let output = run_blocking_with_timeout(timeout, move || {
            let script = format!(
                "$q = '{safe_q}'; $apps = Get-StartApps | Where-Object {{ $_.Name -like \"*$q*\" }}; if (-not $apps) {{ Write-Output 'NOT_FOUND'; exit 0 }}; $exact = $apps | Where-Object {{ $_.Name -ieq $q }} | Select-Object -First 1; $pick = if ($exact) {{ $exact }} else {{ $apps | Select-Object -First 1 }}; Start-Process explorer.exe -ArgumentList \"shell:AppsFolder\\$($pick.AppID)\"; Write-Output \"OPENED:$($pick.Name)\""
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not search installed apps: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if let Some(name) = stdout.strip_prefix("OPENED:") {
            return Ok(format!("Opened {name}."));
        }
        if stdout.contains("NOT_FOUND") {
            return Err(format!("Could not find an installed app matching “{query}”."));
        }
        Err(format!("Could not launch “{query}”."))
    }
    #[cfg(not(windows))]
    {
        let _ = (app_key, timeout);
        Err("App launcher is only supported on Windows".into())
    }
}

async fn close_windows_app_inner(app_key: String, timeout: Duration) -> Result<String, String> {
    #[cfg(windows)]
    {
        let query = sanitize_query(&app_key, 60);
        if query.len() < 2 {
            return Err("Provide at least 2 characters for the app name to close.".into());
        }
        let lowered = query.to_ascii_lowercase();
        let search_term = match lowered.as_str() {
            "task manager" | "taskmgr" | "task manger" => "taskmgr".to_string(),
            "camera" => "WindowsCamera".to_string(),
            "calculator" | "calc" => "CalculatorApp".to_string(),
            "terminal" | "windows terminal" => "WindowsTerminal".to_string(),
            "file manager" | "file explorer" | "explorer" => {
                return Err("File Explorer shares the Windows desktop shell process, so I won’t force-close it.".into());
            }
            _ => query.clone(),
        };
        if is_protected_process(&search_term) {
            return Err(format!("“{query}” is a protected system process and will not be closed."));
        }

        let safe_q = search_term.replace('\'', "''");
        let resolve_out = run_blocking_with_timeout(timeout, move || {
            let script = format!(
                "$q = '{safe_q}'; Get-Process | Where-Object {{ $_.ProcessName -ieq $q -or $_.ProcessName -like \"$q*\" -or ($_.MainWindowTitle -ne '' -and $_.MainWindowTitle -like \"*$q*\") }} | ForEach-Object {{ Write-Output \"$($_.Id)|$($_.ProcessName)|$($_.MainWindowTitle)\" }}"
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not inspect running apps: {e}"))?;

        let candidates: Vec<ProcessCandidate> = String::from_utf8_lossy(&resolve_out.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(3, '|');
                let pid = parts.next()?.trim().parse::<u32>().ok()?;
                let process_name = parts.next()?.trim().to_string();
                let window_title = parts.next().unwrap_or("").trim().to_string();
                Some(ProcessCandidate {
                    pid,
                    process_name,
                    window_title,
                })
            })
            .collect();

        let verified = validate_close_candidates(&query, &candidates)?;
        let target_name = verified[0].process_name.clone();
        let pid_list = verified
            .iter()
            .map(|c| c.pid.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let safe_name = target_name.replace('\'', "''");

        let close_out = run_blocking_with_timeout(timeout, move || {
            let script = format!(
                "$expected = '{safe_name}'; $pids = @({pid_list}); $closed = 0; foreach ($pidVal in $pids) {{ $p = Get-Process -Id $pidVal -ErrorAction SilentlyContinue; if (-not $p -or $p.ProcessName -ine $expected) {{ continue }}; if (-not $p.CloseMainWindow()) {{ Stop-Process -Id $pidVal -Force -ErrorAction Stop }}; $closed++ }}; if ($closed -eq 0) {{ Write-Output 'PID_MISMATCH'; exit 0 }}; Write-Output \"CLOSED:$expected\""
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not close {query}: {e}"))?;

        let stdout = String::from_utf8_lossy(&close_out.stdout).trim().to_string();
        if stdout.contains("PID_MISMATCH") {
            return Err(format!("Target process “{target_name}” exited or changed PID before closing."));
        }
        if let Some(names) = stdout.strip_prefix("CLOSED:") {
            return Ok(format!("Closed {names}."));
        }
        Err(format!("Windows blocked closing “{query}” (it may require administrator privileges)."))
    }
    #[cfg(not(windows))]
    {
        let _ = (app_key, timeout);
        Err("App closing is only supported on Windows".into())
    }
}

async fn read_window_text_inner(window_title: Option<String>, timeout: Duration) -> Result<String, String> {
    #[cfg(windows)]
    {
        let query = sanitize_query(window_title.as_deref().unwrap_or(""), 60);
        if query.len() < 2 {
            return Err("Specify an explicit target window title (at least 2 characters).".into());
        }
        if is_sensitive_window_title(&query) {
            return Err("Reading sensitive or credential windows is blocked by policy.".into());
        }
        let safe_q = query.replace('\'', "''");
        let output = run_blocking_with_timeout(timeout, move || {
            let script = format!(
                r#"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$q = '{safe_q}'
$root = [System.Windows.Automation.AutomationElement]::RootElement
$wins = $root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
$target = $null
foreach ($w in $wins) {{
  $name = $w.Current.Name
  if (-not $name -or $name -like '*Terminal Buddy*' -or $name -eq 'Program Manager') {{ continue }}
  if ($name -like "*$q*") {{
    $target = $w
    break
  }}
}}
if (-not $target) {{
  Write-Output 'WINDOW_NOT_FOUND'
  exit 0
}}
$winName = $target.Current.Name
$elems = $target.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
$seen = New-Object 'System.Collections.Generic.HashSet[string]'
$lines = New-Object 'System.Collections.Generic.List[string]'
foreach ($e in $elems) {{
  if ($lines.Count -ge 60) {{ break }}
  $n = $e.Current.Name
  if ($n -and $n.Trim().Length -gt 1 -and $n.Trim().Length -lt 180) {{
    $clean = $n.Trim() -replace '\s+', ' '
    if ($seen.Add($clean)) {{
      $lines.Add($clean)
    }}
  }}
}}
Write-Output ("WINDOW:" + $winName)
$lines -join "`n"
"#
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not read window content: {e}"))?;

        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if text == "WINDOW_NOT_FOUND" || text.is_empty() {
            return Err(format!("No open window matched “{query}”."));
        }
        if let Some(first_line) = text.lines().next().and_then(|l| l.strip_prefix("WINDOW:")) {
            if is_sensitive_window_title(first_line) {
                return Err("Reading sensitive or credential windows is blocked by policy.".into());
            }
        }
        Ok(text.chars().take(2400).collect())
    }
    #[cfg(not(windows))]
    {
        let _ = (window_title, timeout);
        Err("Window reading is only supported on Windows".into())
    }
}

#[tauri::command]
async fn open_windows_app(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    app_key: String,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<String, String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "open_windows_app",
        &json!({ "appKey": app_key }),
        approval_id.as_deref(),
        true,
    )
    .await
}

#[tauri::command]
async fn close_windows_app(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    app_key: String,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<String, String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "close_windows_app",
        &json!({ "appKey": app_key }),
        approval_id.as_deref(),
        true,
    )
    .await
}

#[tauri::command]
async fn read_window_text(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    window_title: Option<String>,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<String, String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        None,
        &eid,
        "read_window_text",
        &json!({ "window_title": window_title }),
        approval_id.as_deref(),
        true,
    )
    .await
}

#[tauri::command]
async fn execute_guarded_tool(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    execution_id: Option<String>,
    tool_name: String,
    args: Value,
    approval_id: Option<String>,
) -> Result<String, String> {
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        Some(&workspace),
        &eid,
        &tool_name,
        &args,
        approval_id.as_deref(),
        true,
    )
    .await
}

#[tauri::command]
fn resolve_execution_approval(
    exec_mgr: tauri::State<'_, ExecutionManager>,
    approval_id: String,
    approved: bool,
) -> Result<String, String> {
    exec_mgr.resolve_approval(&approval_id, approved)
}

#[tauri::command]
fn cancel_execution(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    execution_id: String,
) -> Result<(), String> {
    exec_mgr.cancel_execution(Some(&app), &execution_id)
}

async fn execute_os_tool(
    app: &AppHandle,
    exec_mgr: &ExecutionManager,
    execution_id: &str,
    name: &str,
    args: &Value,
) -> String {
    match run_authorized_tool(
        Some(app),
        exec_mgr,
        None,
        execution_id,
        name,
        args,
        None,
        false,
    )
    .await
    {
        Ok(msg) => msg,
        Err(err) => format!("ERROR: {err}"),
    }
}

fn persist_mcp_configs(app: &AppHandle, mgr: &McpManager) {
    if let Ok(store) = app.store(settings_store_file()) {
        if let Ok(val) = serde_json::to_value(mgr.export_configs()) {
            store.set("mcpServers", val);
            let _ = store.save();
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct BlenderEnvInfo {
    blender_installed: bool,
    blender_path: Option<String>,
    blender_version: Option<String>,
    mcp_command: String,
    mcp_args: Vec<String>,
    addon_installed: bool,
}

fn parse_version_tuple(raw: &str) -> (u32, u32, u32) {
    let mut parts = raw
        .trim()
        .split('.')
        .filter_map(|p| p.trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok());
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn extract_blender_patch_version(blender_dir: &Path, base_version: &str) -> String {
    let readme = blender_dir.join("readme.html");
    if let Ok(mut file) = std::fs::File::open(readme) {
        use std::io::Read;
        let mut buf = [0u8; 4096];
        if let Ok(n) = file.read(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]);
            let needle = format!("Blender {base_version}.");
            if let Some(idx) = text.find(&needle) {
                let rest = &text[idx + "Blender ".len()..];
                let ver: String = rest
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                if !ver.is_empty() {
                    return ver.trim_end_matches('.').to_string();
                }
            }
        }
    }
    base_version.to_string()
}

fn find_executable_in_path(path_env: Option<&str>, names: &[&str]) -> Option<PathBuf> {
    let raw = path_env?;
    for dir in std::env::split_paths(raw) {
        for name in names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn dir_contains_blender_mcp_addon(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name == "blender_mcp.py"
            || name == "blender_mcp"
            || name == "blendermcp"
            || name == "blendermcp.py"
            || name == "mcp_for_blender"
            || name == "mcp_for_blender.py"
            || name.contains("blender_mcp")
            || name.contains("blendermcp")
            || name.contains("mcp_for_blender")
        {
            return true;
        }
    }
    false
}

fn detect_blender_env_with(
    program_files_dirs: &[PathBuf],
    local_app_data: Option<&Path>,
    app_data: Option<&Path>,
    path_env: Option<&str>,
    home_dir: Option<&Path>,
) -> BlenderEnvInfo {
    let mut best_blender: Option<((u32, u32, u32), PathBuf, Option<String>)> = None;

    for pf in program_files_dirs {
        let foundation = pf.join("Blender Foundation");
        let Ok(entries) = std::fs::read_dir(foundation) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let exe = path.join("blender.exe");
            if !exe.is_file() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().into_owned();
            let raw_ver = dir_name
                .strip_prefix("Blender ")
                .or_else(|| dir_name.strip_prefix("blender "))
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let version = raw_ver.map(|v| extract_blender_patch_version(&path, v));
            let tuple = version
                .as_deref()
                .map(parse_version_tuple)
                .unwrap_or((0, 0, 0));
            let replace = best_blender
                .as_ref()
                .map(|(cur, _, _)| tuple > *cur)
                .unwrap_or(true);
            if replace {
                best_blender = Some((tuple, exe, version));
            }
        }
    }

    if best_blender.is_none() {
        let exe_names: &[&str] = if cfg!(windows) {
            &["blender.exe", "blender"]
        } else {
            &["blender"]
        };
        if let Some(exe) = find_executable_in_path(path_env, exe_names) {
            best_blender = Some(((0, 0, 0), exe, None));
        }
    }

    let mcp_names: &[&str] = if cfg!(windows) {
        &["mcp-for-blender.exe", "mcp-for-blender"]
    } else {
        &["mcp-for-blender"]
    };
    let uv_bin_exe = local_app_data
        .map(|d| d.join("uv").join("bin").join(mcp_names[0]))
        .filter(|p| p.is_file());
    let resolved_mcp_exe = uv_bin_exe.or_else(|| find_executable_in_path(path_env, mcp_names));

    let (mcp_command, mcp_args) = if let Some(exe_path) = resolved_mcp_exe {
        (
            strip_verbatim_prefix(&exe_path),
            vec!["--host".to_string(), "127.0.0.1".to_string()],
        )
    } else {
        (
            "uvx".to_string(),
            vec![
                "mcp-for-blender".to_string(),
                "--host".to_string(),
                "127.0.0.1".to_string(),
            ],
        )
    };

    let mut addon_installed = false;
    let mut addon_roots: Vec<PathBuf> = Vec::new();
    if let Some(appdata) = app_data {
        addon_roots.push(appdata.join("Blender Foundation").join("Blender"));
    }
    if let Some(home) = home_dir {
        addon_roots.push(home.join(".config").join("blender"));
        addon_roots.push(home.join("Library").join("Application Support").join("Blender"));
    }
    'outer: for root in addon_roots {
        let Ok(versions) = std::fs::read_dir(root) else {
            continue;
        };
        for ver in versions.flatten() {
            let ver_path = ver.path();
            if !ver_path.is_dir() {
                continue;
            }
            if dir_contains_blender_mcp_addon(&ver_path.join("scripts").join("addons"))
                || dir_contains_blender_mcp_addon(&ver_path.join("extensions").join("user_default"))
            {
                addon_installed = true;
                break 'outer;
            }
        }
    }

    let (blender_installed, blender_path, blender_version) = match best_blender {
        Some((_, exe, ver)) => (true, Some(strip_verbatim_prefix(&exe)), ver),
        None => (false, None, None),
    };

    BlenderEnvInfo {
        blender_installed,
        blender_path,
        blender_version,
        mcp_command,
        mcp_args,
        addon_installed,
    }
}

#[tauri::command]
fn check_blender_env() -> BlenderEnvInfo {
    let mut pf_dirs = Vec::new();
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        pf_dirs.push(PathBuf::from(pf));
    }
    let default_pf = PathBuf::from(r"C:\Program Files");
    if !pf_dirs.iter().any(|p| p == &default_pf) {
        pf_dirs.push(default_pf);
    }
    let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let app_data = std::env::var_os("APPDATA").map(PathBuf::from);
    let path_env = std::env::var("PATH").ok();
    let home_dir = std::env::var_os("HOME").map(PathBuf::from);
    detect_blender_env_with(
        &pf_dirs,
        local_app_data.as_deref(),
        app_data.as_deref(),
        path_env.as_deref(),
        home_dir.as_deref(),
    )
}

#[tauri::command]
fn list_mcp_servers(mcp_mgr: tauri::State<'_, McpManager>) -> Vec<McpServerView> {
    mcp_mgr.list_servers()
}

#[tauri::command]
fn add_mcp_server(
    window: WebviewWindow,
    app: AppHandle,
    mcp_mgr: tauri::State<'_, McpManager>,
    config: McpServerConfig,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    let view = mcp_mgr.upsert_server(config)?;
    persist_mcp_configs(&app, &mcp_mgr);
    Ok(view)
}

#[tauri::command]
fn remove_mcp_server(
    window: WebviewWindow,
    app: AppHandle,
    mcp_mgr: tauri::State<'_, McpManager>,
    server_id: String,
) -> Result<(), String> {
    require_assistant_window(window.label())?;
    mcp_mgr.remove_server(&server_id)?;
    persist_mcp_configs(&app, &mcp_mgr);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    record_audit_event(
        Some(&app),
        &format!("mcp_rm_{ts}"),
        "mcp_lifecycle",
        "mcp:remove_server",
        &server_id,
        "allow",
        Some("removed"),
    );
    Ok(())
}

#[tauri::command]
async fn connect_mcp_server(
    window: WebviewWindow,
    app: AppHandle,
    server_id: String,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    let app_for_audit = app.clone();
    let id_for_audit = server_id.clone();
    let res = run_blocking_with_timeout(Duration::from_secs(12), move || {
        let mgr = app.state::<McpManager>();
        mgr.connect_server(&server_id)
    })
    .await?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    match &res {
        Ok(view) => record_audit_event(
            Some(&app_for_audit),
            &format!("mcp_conn_{ts}"),
            "mcp_lifecycle",
            "mcp:connect_server",
            &view.id,
            "allow",
            Some("connected"),
        ),
        Err(err) => record_audit_event(
            Some(&app_for_audit),
            &format!("mcp_conn_{ts}"),
            "mcp_lifecycle",
            "mcp:connect_server",
            &id_for_audit,
            "deny",
            Some(&redact_secret(err, "")),
        ),
    }
    res
}

#[tauri::command]
fn disconnect_mcp_server(
    window: WebviewWindow,
    app: AppHandle,
    mcp_mgr: tauri::State<'_, McpManager>,
    server_id: String,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    let view = mcp_mgr.disconnect_server(&server_id)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    record_audit_event(
        Some(&app),
        &format!("mcp_disc_{ts}"),
        "mcp_lifecycle",
        "mcp:disconnect_server",
        &view.id,
        "allow",
        Some("disconnected"),
    );
    Ok(view)
}

#[tauri::command]
fn check_mcp_server_health(
    window: WebviewWindow,
    mcp_mgr: tauri::State<'_, McpManager>,
    server_id: String,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    mcp_mgr.check_server_health(&server_id)
}

#[tauri::command]
fn toggle_mcp_tool(
    window: WebviewWindow,
    mcp_mgr: tauri::State<'_, McpManager>,
    server_id: String,
    tool_name: String,
    enabled: bool,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    mcp_mgr.set_tool_enabled(&server_id, &tool_name, enabled)
}

#[tauri::command]
fn set_mcp_tool_risk(
    window: WebviewWindow,
    mcp_mgr: tauri::State<'_, McpManager>,
    server_id: String,
    tool_name: String,
    risk: McpRiskLevel,
) -> Result<McpServerView, String> {
    require_assistant_window(window.label())?;
    mcp_mgr.set_tool_risk(&server_id, &tool_name, risk)
}

#[tauri::command]
async fn ollama_tool_chat(
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    mcp_mgr: tauri::State<'_, McpManager>,
    payload: AiChatPayload,
) -> Result<AiChatResponse, String> {
    let base = validate_ollama_url(payload.ollama_url.as_deref())?;
    let execution_id = payload
        .execution_id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| next_random_hex_id("exec"));
    let _cancel_flag = exec_mgr.begin_execution(&execution_id)?;
    exec_mgr.set_state(Some(&app), &execution_id, "ollama_tool_chat", ExecutionState::Running, None);

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let system = payload.system_prompt.unwrap_or_else(|| {
        "You are Terminal Buddy, a helpful Windows desktop assistant. Use the provided tools whenever the user asks to open/close an app, read text inside an open window (like Settings or Windows Update), list running apps, or check CPU/RAM. NEVER pretend you performed an action or claim what is on screen without calling a tool first. Report only real tool results concisely.".to_string()
    });

    let tools = json!([
        {
            "type": "function",
            "function": {
                "name": "open_app",
                "description": "Open any installed Windows desktop or Store app by name (e.g. Settings, Camera, Chrome, Spotify, File Explorer, Task Manager).",
                "parameters": {
                    "type": "object",
                    "properties": { "name": { "type": "string", "description": "App name to launch" } },
                    "required": ["name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "close_app",
                "description": "Close a running non-system Windows app by name or window title.",
                "parameters": {
                    "type": "object",
                    "properties": { "name": { "type": "string", "description": "Running app name to close" } },
                    "required": ["name"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_running_apps",
                "description": "Read the titles of all currently open desktop application windows.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "read_window_text",
                "description": "Read visible UI text inside an open Windows application window (read-only) to inspect its contents, status, or settings. Requires an explicit window title.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "window_title": { "type": "string", "description": "Target window title (e.g. Settings, Notepad)." }
                    },
                    "required": ["window_title"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "get_system_stats",
                "description": "Read live Windows CPU usage percentage and RAM usage.",
                "parameters": { "type": "object", "properties": {} }
            }
        }
    ]);

    let mut tool_list = tools.as_array().cloned().unwrap_or_default();
    for (server_id, tool) in mcp_mgr.enabled_tools_snapshot() {
        tool_list.push(json!({
            "type": "function",
            "function": {
                "name": format!("mcp__{server_id}__{}", tool.name),
                "description": format!("[MCP:{server_id}] {}", tool.description),
                "parameters": tool.input_schema
            }
        }));
    }
    let tools = Value::Array(tool_list);

    let mut msgs = vec![json!({ "role": "system", "content": system })];
    for m in payload.messages {
        msgs.push(json!({ "role": m.role, "content": m.content }));
    }

    let result: Result<AiChatResponse, String> = async {
        for _round in 0..3 {
            exec_mgr.check_active(&execution_id)?;
            let body = json!({
                "model": payload.model,
                "messages": msgs,
                "tools": tools,
                "stream": false
            });
            let resp = client
                .post(format!("{base}/api/chat"))
                .json(&body)
                .send()
                .await
                .map_err(|_| "Could not reach local Ollama. Start Ollama or switch to Local Mode.".to_string())?;
            exec_mgr.check_active(&execution_id)?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(format!("Ollama returned {status}: {}", text.chars().take(180).collect::<String>()));
            }
            let data: Value = resp.json().await.map_err(|e| format!("Invalid Ollama response: {e}"))?;
            let message = data.get("message").cloned().unwrap_or(Value::Null);
            let tool_calls = message
                .get("tool_calls")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();

            if tool_calls.is_empty() {
                let reply = message
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or("Done.")
                    .trim()
                    .to_string();
                return Ok(AiChatResponse {
                    reply,
                    provider: "ollama".into(),
                    model: payload.model.clone(),
                });
            }

            msgs.push(message);
            for call in tool_calls {
                exec_mgr.check_active(&execution_id)?;
                let fname = call
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let args = call
                    .pointer("/function/arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                log::info!(target: "terminal_buddy", "ollama_tool_call execution={execution_id} name={fname}");
                let result = execute_os_tool(&app, &exec_mgr, &execution_id, fname, &args).await;
                msgs.push(json!({
                    "role": "tool",
                    "name": fname,
                    "content": result
                }));
            }
        }

        Ok(AiChatResponse {
            reply: "Completed tool steps — ask if you want me to check anything else inside an open window.".into(),
            provider: "ollama".into(),
            model: payload.model.clone(),
        })
    }
    .await;

    let final_state = match &result {
        Ok(_) => ExecutionState::Completed,
        Err(err) if err.contains("cancelled") => ExecutionState::Cancelled,
        Err(err) if err.contains("timed out") => ExecutionState::TimedOut,
        Err(_) => ExecutionState::Failed,
    };
    exec_mgr.set_state(
        Some(&app),
        &execution_id,
        "ollama_tool_chat",
        final_state,
        result.as_ref().err().cloned(),
    );
    result
}

async fn list_running_apps_inner(timeout: Duration) -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        let output = run_blocking_with_timeout(timeout, || {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Get-Process | Where-Object { $_.MainWindowTitle -ne '' } | Select-Object -ExpandProperty MainWindowTitle | Sort-Object -Unique | Select-Object -First 20",
                ])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not list running apps: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect())
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        Ok(vec![])
    }
}

#[tauri::command]
async fn list_running_apps(exec_mgr: tauri::State<'_, ExecutionManager>) -> Result<Vec<String>, String> {
    if let PolicyDecision::Deny(err) = PolicyEngine::evaluate("list_running_apps", &json!({}), false) {
        return Err(err);
    }
    list_running_apps_inner(exec_mgr.per_tool_timeout()).await
}

#[tauri::command(rename_all = "camelCase")]
fn start_pet_drag(
    window: WebviewWindow,
    overlay: tauri::State<'_, OverlayInteractive>,
) -> Result<(), String> {
    if let Ok(mut guard) = overlay.0.lock() {
        *guard = true;
    }
    let _ = window.set_ignore_cursor_events(false);
    window.start_dragging().map_err(|e| e.to_string())
}

async fn get_system_stats_inner(timeout: Duration) -> Result<String, String> {
    #[cfg(windows)]
    {
        let output = run_blocking_with_timeout(timeout, || {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "$cpu = (Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average; $os = Get-CimInstance Win32_OperatingSystem; $tot = [math]::Round($os.TotalVisibleMemorySize/1MB,1); $free = [math]::Round($os.FreePhysicalMemory/1MB,1); $used = [math]::Round($tot - $free,1); Write-Output \"CPU: $([math]::Round($cpu))% | RAM: $used / $tot GB ($free GB free)\"",
                ])
                .output()
        })
        .await?
        .map_err(|e| format!("Could not read system stats: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if text.is_empty() {
            Err("Could not read CPU/RAM metrics.".into())
        } else {
            Ok(text)
        }
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        Err("System stats are only supported on Windows".into())
    }
}

#[tauri::command]
async fn get_system_stats(exec_mgr: tauri::State<'_, ExecutionManager>) -> Result<String, String> {
    if let PolicyDecision::Deny(err) = PolicyEngine::evaluate("get_system_stats", &json!({}), false) {
        return Err(err);
    }
    get_system_stats_inner(exec_mgr.per_tool_timeout()).await
}

fn open_assistant_tab(app: AppHandle, tab: Option<String>) -> Result<(), String> {
    let window = app
        .get_webview_window("assistant")
        .ok_or_else(|| "Assistant window is unavailable".to_string())?;
    window.show().map_err(|e| e.to_string())?;
    window.unminimize().ok();
    window.set_focus().map_err(|e| e.to_string())?;
    if let Some(target_tab) = tab {
        let _ = app.emit("assistant://navigate", target_tab);
    }
    if let Some(pet) = app.get_webview_window("main") {
        let _ = pet.hide();
    }
    Ok(())
}

#[tauri::command]
fn assistant_is_visible(app: AppHandle) -> Result<bool, String> {
    app.get_webview_window("assistant")
        .ok_or_else(|| "Assistant window is unavailable".to_string())?
        .is_visible()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_shortcut_label(state: tauri::State<'_, ShortcutStateLabel>) -> String {
    state
        .0
        .lock()
        .map(|s| s.clone())
        .unwrap_or_else(|_| "Alt+Shift+P".to_string())
}

#[tauri::command]
fn set_pet_state(app: AppHandle, state: String) {
    let _ = app.emit("pet://state", state);
}

#[tauri::command]
fn notify_pet_changed(app: AppHandle, pet_id: String) {
    let _ = app.emit("pet://changed", pet_id);
}

#[tauri::command]
fn notify_settings_changed(app: AppHandle) {
    let _ = app.emit("settings://updated", ());
}

#[tauri::command]
fn notify_sentinel_changed(app: AppHandle) {
    let _ = app.emit("sentinel://updated", ());
}

#[tauri::command]
fn notify_notifications_changed(app: AppHandle) {
    let _ = app.emit("notifications://updated", ());
}

#[tauri::command]
fn show_pet_window(app: AppHandle) {
    show_pet(&app);
}

#[tauri::command]
fn authorize_workspace(
    window: WebviewWindow,
    path: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<String, String> {
    require_assistant_window(window.label())?;
    let root = PathBuf::from(path)
        .canonicalize()
        .map_err(|_| "That folder could not be opened".to_string())?;
    if !root.is_dir() {
        return Err("Choose a folder".into());
    }
    let display = strip_verbatim_prefix(&root);
    *state
        .0
        .lock()
        .map_err(|_| "Workspace is unavailable".to_string())? = Some(root);
    Ok(display)
}

#[tauri::command]
fn list_workspace_files(
    window: WebviewWindow,
    relative: Option<String>,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<Vec<WorkspaceEntry>, String> {
    require_assistant_window(window.label())?;
    if let PolicyDecision::Deny(err) = PolicyEngine::evaluate(
        "list_workspace_files",
        &json!({ "relative": relative }),
        false,
    ) {
        return Err(err);
    }
    let root = workspace_root(&state)?;
    let folder = match relative.as_deref().filter(|p| !p.is_empty()) {
        Some(path) => safe_workspace_path(&root, path)?,
        None => root.clone(),
    };
    if !folder.is_dir() {
        return Err("That folder is no longer available".into());
    }
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&folder).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        let kind = item.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        }
        let metadata = item.metadata().map_err(|e| e.to_string())?;
        let path = item.path();
        let rel = path.strip_prefix(&root).map_err(|e| e.to_string())?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        if is_sensitive_workspace_rel_path(&rel_str) {
            continue;
        }
        entries.push(WorkspaceEntry {
            path: rel_str,
            name: item.file_name().to_string_lossy().into_owned(),
            is_dir: kind.is_dir(),
            size: metadata.len(),
            modified: metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs()),
        });
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries.truncate(300);
    Ok(entries)
}

fn is_supported_text(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "txt" | "md" | "markdown" | "json" | "csv" | "log" | "html" | "xml" | "yaml" | "yml"
            | "toml" | "ini" | "rs" | "ts" | "tsx" | "js" | "jsx" | "css" | "py"
    )
}

#[tauri::command]
fn read_workspace_text(
    window: WebviewWindow,
    path: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<String, String> {
    require_assistant_window(window.label())?;
    if let PolicyDecision::Deny(err) =
        PolicyEngine::evaluate("read_workspace_text", &json!({ "path": path }), false)
    {
        return Err(err);
    }
    let root = workspace_root(&state)?;
    let file = safe_workspace_path(&root, &path)?;
    if !file.is_file() || !is_supported_text(&file) {
        return Err("Preview is available for supported text files only".into());
    }
    if std::fs::metadata(&file).map_err(|e| e.to_string())?.len() > 1_000_000 {
        return Err("This file is larger than the 1 MB preview limit".into());
    }
    std::fs::read_to_string(file).map_err(|_| "This file could not be read as UTF-8 text".into())
}

#[tauri::command]
fn search_workspace(
    window: WebviewWindow,
    query: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<Vec<WorkspaceEntry>, String> {
    require_assistant_window(window.label())?;
    let root = workspace_root(&state)?;
    search_workspace_inner(&root, &query)
}

fn search_workspace_inner(root: &Path, query: &str) -> Result<Vec<WorkspaceEntry>, String> {
    if let PolicyDecision::Deny(err) =
        PolicyEngine::evaluate("search_workspace", &json!({ "query": query }), false)
    {
        return Err(err);
    }
    let term = query.trim().to_lowercase();
    if term.is_empty() {
        return Err("Enter a search term".into());
    }
    let mut pending = vec![(root.to_path_buf(), 0usize)];
    let mut found = Vec::new();
    let mut visited = 0usize;
    while let Some((folder, depth)) = pending.pop() {
        if depth > 6 {
            continue;
        }
        let Ok(items) = std::fs::read_dir(folder) else {
            continue;
        };
        for item in items.flatten() {
            visited += 1;
            if visited > 5000 || found.len() >= 100 {
                break;
            }
            let Ok(kind) = item.file_type() else {
                continue;
            };
            if kind.is_symlink() {
                continue;
            }
            let path = item.path();
            let Ok(rel) = path.strip_prefix(&root) else {
                continue;
            };
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            if is_sensitive_workspace_rel_path(&rel_str) {
                continue;
            }
            if kind.is_dir() {
                pending.push((path.clone(), depth + 1));
                continue;
            }
            let name_match = item.file_name().to_string_lossy().to_lowercase().contains(&term);
            let content_match = if !name_match && is_supported_text(&path) {
                std::fs::metadata(&path)
                    .map(|m| m.len() <= 500_000)
                    .unwrap_or(false)
                    && std::fs::read_to_string(&path)
                        .map(|text| text.to_lowercase().contains(&term))
                        .unwrap_or(false)
            } else {
                false
            };
            if name_match || content_match {
                let Ok(metadata) = item.metadata() else {
                    continue;
                };
                found.push(WorkspaceEntry {
                    path: rel_str,
                    name: item.file_name().to_string_lossy().into_owned(),
                    is_dir: false,
                    size: metadata.len(),
                    modified: metadata
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs()),
                });
            }
        }
        if visited > 5000 || found.len() >= 100 {
            break;
        }
    }
    Ok(found)
}

#[tauri::command]
async fn move_workspace_file(
    window: WebviewWindow,
    app: AppHandle,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    from: String,
    to: String,
    state: tauri::State<'_, WorkspaceRoot>,
    execution_id: Option<String>,
    approval_id: Option<String>,
) -> Result<(), String> {
    require_assistant_window(window.label())?;
    let eid = execution_id.unwrap_or_else(|| next_random_hex_id("exec"));
    run_authorized_tool(
        Some(&app),
        &exec_mgr,
        Some(&state),
        &eid,
        "move_workspace_file",
        &json!({ "from": from, "to": to }),
        approval_id.as_deref(),
        true,
    )
    .await
    .map(|_| ())
}

#[tauri::command]
async fn ollama_status(base_url: Option<String>) -> OllamaStatus {
    let url = match validate_ollama_url(base_url.as_deref()) {
        Ok(u) => u,
        Err(err) => {
            return OllamaStatus {
                running: false,
                url: base_url.unwrap_or_default(),
                models: vec![],
                error: Some(err),
            }
        }
    };
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
    {
        Ok(c) => c,
        Err(err) => {
            return OllamaStatus {
                running: false,
                url,
                models: vec![],
                error: Some(err.to_string()),
            }
        }
    };
    match client.get(format!("{url}/api/tags")).send().await {
        Ok(resp) if resp.status().is_success() => {
            let body: Value = resp.json().await.unwrap_or(Value::Null);
            let models = body
                .get("models")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            OllamaStatus {
                running: true,
                url,
                models,
                error: None,
            }
        }
        Ok(resp) => OllamaStatus {
            running: false,
            url,
            models: vec![],
            error: Some(format!("HTTP {}", resp.status())),
        },
        Err(_) => OllamaStatus {
            running: false,
            url,
            models: vec![],
            error: Some("Ollama is not running on this device.".into()),
        },
    }
}

#[tauri::command]
async fn ai_chat_request(payload: AiChatPayload) -> Result<AiChatResponse, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let system = payload.system_prompt.unwrap_or_else(|| {
        "You are Terminal Buddy, a friendly, concise floating desktop companion.".to_string()
    });

    match payload.provider.as_str() {
        "ollama" => {
            let base = validate_ollama_url(payload.ollama_url.as_deref())?;
            let mut msgs = vec![json!({ "role": "system", "content": system })];
            for m in payload.messages {
                msgs.push(json!({ "role": m.role, "content": m.content }));
            }
            let body = json!({
                "model": payload.model,
                "messages": msgs,
                "stream": false
            });
            let resp = client
                .post(format!("{base}/api/chat"))
                .json(&body)
                .send()
                .await
                .map_err(|_| "Could not reach local Ollama. Start Ollama or switch to Local Mode.".to_string())?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(format!("Ollama returned {status}: {}", text.chars().take(180).collect::<String>()));
            }
            let data: Value = resp.json().await.map_err(|e| format!("Invalid Ollama response: {e}"))?;
            let reply = data
                .pointer("/message/content")
                .and_then(Value::as_str)
                .ok_or_else(|| "Ollama did not return a message.".to_string())?;
            Ok(AiChatResponse {
                reply: reply.to_string(),
                provider: payload.provider,
                model: payload.model,
            })
        }
        "gemini" => {
            let key = load_byok_key_with(&KeyringByokStore, "gemini")?
                .ok_or_else(|| "Add your free Gemini AI Studio API key in AI & Cost settings.".to_string())?;
            let model = if payload.model.trim().is_empty() {
                "gemini-2.0-flash"
            } else {
                payload.model.trim()
            };
            let contents: Vec<Value> = payload
                .messages
                .into_iter()
                .map(|m| {
                    let role = if m.role == "assistant" { "model" } else { "user" };
                    json!({ "role": role, "parts": [{ "text": m.content }] })
                })
                .collect();
            let body = json!({
                "system_instruction": { "parts": [{ "text": system }] },
                "contents": contents
            });
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            );
            let resp = client
                .post(url)
                .header("x-goog-api-key", &key)
                .json(&body)
                .send()
                .await
                .map_err(|e| format!("Could not reach Gemini API: {}", redact_secret(&e.to_string(), &key)))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                let redacted = redact_secret(&text, &key);
                let safe: String = redacted.chars().take(180).collect();
                return Err(format!("Gemini returned {status}: {safe}"));
            }
            let data: Value = resp.json().await.map_err(|e| format!("Invalid Gemini response: {}", redact_secret(&e.to_string(), &key)))?;
            let reply = data
                .pointer("/candidates/0/content/parts/0/text")
                .and_then(Value::as_str)
                .ok_or_else(|| "Gemini did not return text.".to_string())?;
            Ok(AiChatResponse {
                reply: reply.to_string(),
                provider: payload.provider,
                model: model.to_string(),
            })
        }
        "groq" | "openrouter" => {
            let key = load_byok_key_with(&KeyringByokStore, &payload.provider)?
                .ok_or_else(|| format!("Add your free {} API key in AI & Cost settings.", payload.provider))?;
            let endpoint = if payload.provider == "groq" {
                "https://api.groq.com/openai/v1/chat/completions"
            } else {
                "https://openrouter.ai/api/v1/chat/completions"
            };
            let mut msgs = vec![json!({ "role": "system", "content": system })];
            for m in payload.messages {
                msgs.push(json!({ "role": m.role, "content": m.content }));
            }
            let body = json!({
                "model": payload.model,
                "messages": msgs
            });
            let mut req = client.post(endpoint).bearer_auth(&key).json(&body);
            if payload.provider == "openrouter" {
                req = req
                    .header("HTTP-Referer", "https://terminal-buddy.local")
                    .header("X-Title", "Terminal Buddy");
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Could not reach {} API: {}", payload.provider, redact_secret(&e.to_string(), &key)))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                let redacted = redact_secret(&text, &key);
                let safe: String = redacted.chars().take(180).collect();
                return Err(format!("{} returned {status}: {safe}", payload.provider));
            }
            let data: Value = resp.json().await.map_err(|e| format!("Invalid API response: {}", redact_secret(&e.to_string(), &key)))?;
            let reply = data
                .pointer("/choices/0/message/content")
                .and_then(Value::as_str)
                .ok_or_else(|| "Provider did not return a reply.".to_string())?;
            Ok(AiChatResponse {
                reply: reply.to_string(),
                provider: payload.provider,
                model: payload.model,
            })
        }
        other => Err(format!("Unsupported AI provider: {other}")),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentSendPayload {
    run_id: Option<String>,
    prompt: String,
    provider: Option<String>,
    model: Option<String>,
    ollama_url: Option<String>,
    active_goals: Option<Vec<agent::AgentGoalSummary>>,
}

fn collect_agent_tools(mcp_mgr: &McpManager) -> Vec<llm::LlmToolDefinition> {
    let mut tools = vec![
        llm::LlmToolDefinition {
            name: "open_app".into(),
            description: "Open any installed Windows desktop or Store app by name.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "name": { "type": "string", "description": "App name to launch" } },
                "required": ["name"]
            }),
        },
        llm::LlmToolDefinition {
            name: "close_app".into(),
            description: "Close a running non-system Windows app by name or window title.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "name": { "type": "string", "description": "Running app name to close" } },
                "required": ["name"]
            }),
        },
        llm::LlmToolDefinition {
            name: "list_running_apps".into(),
            description: "Read the titles of all currently open desktop application windows.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        llm::LlmToolDefinition {
            name: "read_window_text".into(),
            description: "Read visible UI text inside an open Windows application window (read-only).".into(),
            parameters: json!({
                "type": "object",
                "properties": { "window_title": { "type": "string", "description": "Target window title" } },
                "required": ["window_title"]
            }),
        },
        llm::LlmToolDefinition {
            name: "get_system_stats".into(),
            description: "Read live Windows CPU usage percentage and RAM usage.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
    ];
    for (server_id, tool) in mcp_mgr.enabled_tools_snapshot() {
        tools.push(llm::LlmToolDefinition {
            name: format!("mcp__{server_id}__{}", tool.name),
            description: format!("[MCP:{server_id}] {}", tool.description),
            parameters: tool.input_schema,
        });
    }
    tools
}

fn resolve_provider_credentials(
    provider: llm::LlmProviderId,
    ollama_url: Option<&str>,
) -> Result<(Option<String>, Option<String>), llm::LlmError> {
    match provider {
        llm::LlmProviderId::Ollama => {
            let base = validate_ollama_url(ollama_url)
                .map_err(|_| llm::LlmError::Config("Local AI endpoint is invalid.".into()))?;
            Ok((Some(base), None))
        }
        llm::LlmProviderId::Gemini
        | llm::LlmProviderId::Groq
        | llm::LlmProviderId::OpenRouter => {
            let id = match provider {
                llm::LlmProviderId::Gemini => "gemini",
                llm::LlmProviderId::Groq => "groq",
                llm::LlmProviderId::OpenRouter => "openrouter",
                llm::LlmProviderId::Ollama => unreachable!(),
            };
            let key = load_byok_key_with(&KeyringByokStore, id)
                .map_err(|_| llm::LlmError::AuthMissing)?
                .ok_or(llm::LlmError::AuthMissing)?;
            Ok((None, Some(key)))
        }
    }
}

fn emit_agent_stream(
    app: &AppHandle,
    run_id: &str,
    kind: agent::AgentStreamKind,
    content: impl Into<String>,
) {
    let _ = app.emit(
        "agent://stream",
        agent::AgentStreamEvent {
            run_id: run_id.to_string(),
            kind,
            content: content.into(),
        },
    );
}

#[tauri::command]
async fn agent_send_message(
    app: AppHandle,
    agent_rt: tauri::State<'_, agent::AgentRuntime>,
    llm_client: tauri::State<'_, llm::LlmClient>,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    mcp_mgr: tauri::State<'_, McpManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    memory: tauri::State<'_, MemoryStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    reminders: tauri::State<'_, ReminderStore>,
    runtime_sup: tauri::State<'_, RuntimeSupervisor>,
    payload: AgentSendPayload,
) -> Result<agent::AgentTurnOutput, String> {
    let trimmed = payload.prompt.trim().to_string();
    if trimmed.is_empty() {
        return Err("Enter a message first.".into());
    }

    let now = proactive_now_ms();
    let goals = payload.active_goals.unwrap_or_default();
    let (intent, ctx) = agent_rt.prepare_turn(
        &trimmed,
        &memory,
        &proactive,
        &reminders,
        &goals,
        runtime_sup.is_monitoring_paused(),
        now,
    );

    let run = agent_rt.begin_run_with_id(payload.run_id, intent.kind_name(), now)?;
    let run_id = run.run_id.clone();
    let cancel_signal = agent_rt
        .run_cancel_signal(&run_id)
        .ok_or_else(|| "Agent run unavailable.".to_string())?;
    let _ = agent_rt.append_message(agent::AgentMessageRole::User, trimmed.clone(), now);

    emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Status, "Thinking...");

    let provider_opt = payload
        .provider
        .as_deref()
        .and_then(llm::LlmProviderId::parse);

    // Local deterministic intent handling (or Local Mode fallback).
    if provider_opt.is_none() || !matches!(intent, agent::AgentIntent::ConversationFallback { .. }) {
        let reply = match &intent {
            agent::AgentIntent::Application { action, target } => {
                let (tool_name, args) = match action {
                    agent::AppIntentAction::Open => ("open_windows_app", json!({ "appKey": target })),
                    agent::AppIntentAction::Close => ("close_windows_app", json!({ "appKey": target })),
                    agent::AppIntentAction::ListRunning => ("list_running_apps", json!({})),
                    agent::AppIntentAction::SystemStats => ("get_system_stats", json!({})),
                    agent::AppIntentAction::OpenFileManager => ("open_file_manager", json!({})),
                    agent::AppIntentAction::OpenTaskManager => ("open_task_manager", json!({})),
                    agent::AppIntentAction::CloseTaskManager => ("close_task_manager", json!({})),
                };
                match run_authorized_tool(
                    Some(&app),
                    &exec_mgr,
                    Some(&workspace),
                    &run_id,
                    tool_name,
                    &args,
                    None,
                    true,
                )
                .await
                {
                    Ok(out) => out,
                    Err(err) => {
                        let _ = agent_rt.fail_run(&run_id, err.clone(), proactive_now_ms());
                        emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Error, &err);
                        return Err(err);
                    }
                }
            }
            agent::AgentIntent::Note { title, .. } => format!("Ready to save note “{title}”."),
            agent::AgentIntent::Checklist { items } => {
                if items.is_empty() {
                    "List items after a colon to build a checklist.".into()
                } else {
                    items.iter().map(|i| format!("□ {i}")).collect::<Vec<_>>().join("\n")
                }
            }
            agent::AgentIntent::FileSearch { query } => {
                format!("Ready to search your selected folder for “{query}”.")
            }
            agent::AgentIntent::Reminder { minutes, message } => {
                format!("Ready to schedule reminder in {minutes} min: {message}.")
            }
            agent::AgentIntent::Goal { goal } => {
                if goal.trim().is_empty() {
                    "What goal would you like me to plan? Try “goal: review my notes and save a sprint plan”."
                        .into()
                } else {
                    format!("Planning goal: “{goal}”.")
                }
            }
            agent::AgentIntent::ConversationFallback { .. } => {
                "I’m in Local Mode right now. Ask to save a note, search your folder, build a checklist, or connect AI in settings."
                    .into()
            }
        };
        let _ = agent_rt.append_message(agent::AgentMessageRole::Assistant, reply.clone(), proactive_now_ms());
        let done = agent_rt.complete_run(&run_id, proactive_now_ms())?;
        emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Done, &reply);
        return Ok(agent::AgentTurnOutput {
            run_id,
            intent,
            reply,
            status: done.status,
            mode_label: "Local Mode".into(),
        });
    }

    let provider_id = provider_opt.unwrap();
    let (base_url, api_key) = match resolve_provider_credentials(provider_id, payload.ollama_url.as_deref()) {
        Ok(creds) => creds,
        Err(err) => {
            let safe = err.to_safe_user_message();
            let _ = agent_rt.fail_run(&run_id, safe.clone(), proactive_now_ms());
            emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Error, &safe);
            return Err(safe);
        }
    };

    if let Err(err) = exec_mgr.begin_execution(&run_id) {
        let _ = agent_rt.fail_run(&run_id, err.clone(), proactive_now_ms());
        emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Error, &err);
        return Err(err);
    }
    exec_mgr.set_state(Some(&app), &run_id, "agent_send_message", ExecutionState::Running, None);

    let tools = collect_agent_tools(&mcp_mgr);
    let system_prompt = agent::build_agent_system_prompt(&ctx, !tools.is_empty());
    let mut llm_messages: Vec<llm::LlmChatMessage> = ctx
        .recent_turns
        .iter()
        .map(|m| {
            let role = match m.role {
                agent::AgentMessageRole::User => "user",
                agent::AgentMessageRole::Assistant => "assistant",
                agent::AgentMessageRole::System => "system",
            };
            llm::LlmChatMessage::text(role, &m.content)
        })
        .collect();
    llm_messages.push(llm::LlmChatMessage::text("user", &trimmed));

    let model = payload.model.unwrap_or_default();
    let mut final_reply = String::new();
    let mut run_error: Option<(llm::LlmError, String)> = None;

    const MAX_TOOL_ROUNDS: usize = 4;
    for _round in 0..MAX_TOOL_ROUNDS {
        if cancel_signal.is_cancelled() || exec_mgr.check_active(&run_id).is_err() {
            run_error = Some((llm::LlmError::Cancelled, "Response interrupted.".into()));
            break;
        }
        let req = llm::LlmRequest {
            provider: provider_id,
            model: model.clone(),
            base_url: base_url.clone(),
            api_key: api_key.clone(),
            system_prompt: system_prompt.clone(),
            messages: llm_messages.clone(),
            tools: tools.clone(),
            stream: true,
        };
        let stream_res = llm_client
            .execute_streaming(&req, &cancel_signal, |delta| {
                if !cancel_signal.is_cancelled() {
                    emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Delta, delta);
                }
            })
            .await;

        let resp = match stream_res {
            Ok(r) => r,
            Err(err) => {
                let safe = err.to_safe_user_message();
                run_error = Some((err, safe));
                break;
            }
        };

        if resp.tool_calls.is_empty() {
            final_reply = resp.reply.trim().to_string();
            break;
        }

        llm_messages.push(llm::LlmChatMessage {
            role: "assistant".into(),
            content: resp.reply.clone(),
            tool_calls: resp.tool_calls.clone(),
            tool_call_id: None,
            tool_name: None,
        });
        emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Status, "Running action...");

        for call in resp.tool_calls {
            if cancel_signal.is_cancelled() || exec_mgr.check_active(&run_id).is_err() {
                run_error = Some((llm::LlmError::Cancelled, "Response interrupted.".into()));
                break;
            }
            let tool_out = match run_authorized_tool(
                Some(&app),
                &exec_mgr,
                Some(&workspace),
                &run_id,
                &call.name,
                &call.arguments,
                None,
                false,
            )
            .await
            {
                Ok(out) => out,
                Err(err) => format!("ERROR: {err}"),
            };
            let redacted = api_key
                .as_deref()
                .map(|k| redact_secret(&tool_out, k))
                .unwrap_or(tool_out);
            llm_messages.push(llm::LlmChatMessage::tool_result(&call.id, &call.name, redacted));
        }
        if run_error.is_some() {
            break;
        }
    }

    if let Some((err_kind, safe_msg)) = run_error {
        let exec_state = if err_kind == llm::LlmError::Cancelled {
            let _ = agent_rt.cancel_run(&run_id, proactive_now_ms());
            ExecutionState::Cancelled
        } else if err_kind == llm::LlmError::Timeout {
            let _ = agent_rt.fail_run(&run_id, safe_msg.clone(), proactive_now_ms());
            ExecutionState::TimedOut
        } else {
            let _ = agent_rt.fail_run(&run_id, safe_msg.clone(), proactive_now_ms());
            ExecutionState::Failed
        };
        exec_mgr.set_state(
            Some(&app),
            &run_id,
            "agent_send_message",
            exec_state,
            Some(safe_msg.clone()),
        );
        emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Error, &safe_msg);
        return Err(safe_msg);
    }

    if final_reply.is_empty() {
        final_reply = "Completed requested steps.".into();
    }
    let _ = agent_rt.append_message(
        agent::AgentMessageRole::Assistant,
        final_reply.clone(),
        proactive_now_ms(),
    );
    let done = agent_rt.complete_run(&run_id, proactive_now_ms())?;
    exec_mgr.set_state(Some(&app), &run_id, "agent_send_message", ExecutionState::Completed, None);
    emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Done, &final_reply);

    Ok(agent::AgentTurnOutput {
        run_id,
        intent,
        reply: final_reply,
        status: done.status,
        mode_label: "Connected AI".into(),
    })
}

#[tauri::command]
fn agent_cancel_run(
    app: AppHandle,
    agent_rt: tauri::State<'_, agent::AgentRuntime>,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    run_id: String,
) -> Result<agent::AgentRunSnapshot, String> {
    let snap = agent_rt.cancel_run(&run_id, proactive_now_ms())?;
    let _ = exec_mgr.cancel_execution(Some(&app), &run_id);
    emit_agent_stream(&app, &run_id, agent::AgentStreamKind::Error, "Response interrupted.");
    Ok(snap)
}

#[tauri::command]
fn agent_get_run_status(agent_rt: tauri::State<'_, agent::AgentRuntime>) -> agent::AgentStatusView {
    agent_rt.status_view()
}

fn persist_goal_store(app: &AppHandle, store: &GoalStore) -> Result<(), String> {
    let _io_guard = store.io_lock()?;
    let handle = app
        .store(goal_store_file(is_e2e_store_mode()))
        .map_err(|_| "Could not open goal store.".to_string())?;
    let val = serde_json::to_value(store.export_envelope())
        .map_err(|_| "Failed to serialize goal store.".to_string())?;
    handle.set("goals", val);
    handle
        .save()
        .map_err(|_| "Could not persist goal store.".to_string())?;
    Ok(())
}

fn available_goal_tools(mcp_mgr: &McpManager) -> std::collections::HashSet<String> {
    let mut set: std::collections::HashSet<String> = TOOL_REGISTRY
        .iter()
        .map(|s| s.name.to_string())
        .collect();
    for alias in ["open_app", "close_app"] {
        set.insert(alias.to_string());
    }
    for (server_id, tool) in mcp_mgr.enabled_tools_snapshot() {
        set.insert(format!("mcp__{server_id}__{}", tool.name));
    }
    set
}

fn goal_tool_requires_approval(mcp_mgr: &McpManager, tool_name: &str) -> Result<bool, String> {
    match PolicyEngine::evaluate_with_mcp(Some(mcp_mgr), tool_name, &json!({}), false) {
        PolicyDecision::Allow => Ok(false),
        PolicyDecision::RequireApproval { .. } => Ok(true),
        PolicyDecision::Deny(reason) => {
            // Allow arg-validation-dependent tools during planning; execution will validate args + policy.
            let resolved = mcp::parse_ollama_mcp_alias(tool_name)
                .unwrap_or_else(|| canonical_tool_name(tool_name).to_string());
            if let Some(spec) = lookup_tool_spec(&resolved) {
                Ok(spec.requires_approval)
            } else {
                Err(reason)
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoalPlanPayload {
    objective: String,
    provider: Option<String>,
    model: Option<String>,
    ollama_url: Option<String>,
}

#[tauri::command]
async fn goal_create_and_plan(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    agent_rt: tauri::State<'_, agent::AgentRuntime>,
    llm_client: tauri::State<'_, llm::LlmClient>,
    mcp_mgr: tauri::State<'_, McpManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    memory: tauri::State<'_, MemoryStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    reminders: tauri::State<'_, ReminderStore>,
    runtime_sup: tauri::State<'_, RuntimeSupervisor>,
    payload: GoalPlanPayload,
) -> Result<GoalRecord, String> {
    let now = goal_now_ms();
    let snapshot = goals.export_envelope();
    let created = goals.create_goal(payload.objective.clone(), now)?;
    let has_ws = workspace_root(&workspace).is_ok();
    let avail = available_goal_tools(&mcp_mgr);

    let provider_opt = payload
        .provider
        .as_deref()
        .and_then(llm::LlmProviderId::parse);

    let steps = if let Some(provider_id) = provider_opt {
        if let Ok((base_url, api_key)) = resolve_provider_credentials(provider_id, payload.ollama_url.as_deref()) {
            let summaries = goals.to_agent_goal_summaries();
            let (_, ctx) = agent_rt.prepare_turn(
                &payload.objective,
                &memory,
                &proactive,
                &reminders,
                &summaries,
                runtime_sup.is_monitoring_paused(),
                now,
            );
            let cancel = llm::CancelSignal::new();
            Planner::plan_with_llm(
                &llm_client,
                provider_id,
                payload.model.unwrap_or_default(),
                base_url,
                api_key,
                &payload.objective,
                &ctx,
                has_ws,
                &avail,
                &|t| goal_tool_requires_approval(&mcp_mgr, t),
                &cancel,
            )
            .await?
        } else {
            Planner::build_deterministic_plan(
                &payload.objective,
                has_ws,
                &avail,
                &|t| goal_tool_requires_approval(&mcp_mgr, t),
            )?
        }
    } else {
        Planner::build_deterministic_plan(
            &payload.objective,
            has_ws,
            &avail,
            &|t| goal_tool_requires_approval(&mcp_mgr, t),
        )?
    };

    let planned = goals.set_planned(&created.id, steps, goal_now_ms())?;
    let ready = goals.mark_ready(&planned.id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    record_audit_event(Some(&app), &ready.id, "goal_planned", "goal_store", &ready.id, "allow", None);
    Ok(ready)
}

#[tauri::command]
fn goal_list(goals: tauri::State<'_, GoalStore>, status: Option<GoalStatus>) -> Vec<GoalRecord> {
    goals.list_goals(status)
}

#[tauri::command]
fn goal_get(goals: tauri::State<'_, GoalStore>, goal_id: String) -> Option<GoalRecord> {
    goals.get_goal(&goal_id)
}

async fn execute_goal_runner_loop(
    app: &AppHandle,
    goals: &GoalStore,
    runner: &GoalRunner,
    exec_mgr: &ExecutionManager,
    workspace: &WorkspaceRoot,
    memory: &MemoryStore,
    runtime_sup: &RuntimeSupervisor,
    goal_id: &str,
) -> Result<GoalRecord, String> {
    let run_id = next_random_hex_id("grun");
    let cancel_signal = runner.register_run(goal_id, &run_id)?;
    let snapshot = goals.export_envelope();
    if let Err(err) = goals.begin_goal_run(goal_id, &run_id, goal_now_ms()) {
        runner.finish_run(goal_id, &run_id);
        return Err(err);
    }
    if let Err(err) = persist_goal_store(app, goals) {
        goals.restore_envelope(snapshot);
        runner.finish_run(goal_id, &run_id);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    record_audit_event(Some(app), &run_id, "goal_started", "goal_runner", goal_id, "allow", None);

    loop {
        if cancel_signal.is_cancelled() || runtime_sup.is_shutting_down() {
            let res = goals.finish_goal_run(
                goal_id,
                &run_id,
                GoalStatus::Cancelled,
                Some("Cancelled.".into()),
                goal_now_ms(),
            );
            let _ = persist_goal_store(app, goals);
            runner.finish_run(goal_id, &run_id);
            let _ = app.emit("agent://goals", ());
            record_audit_event(Some(app), &run_id, "goal_cancelled", "goal_runner", goal_id, "cancelled", None);
            return res;
        }
        if runtime_sup.is_monitoring_paused() {
            let res = goals.finish_goal_run(
                goal_id,
                &run_id,
                GoalStatus::Paused,
                Some("Monitoring is paused.".into()),
                goal_now_ms(),
            );
            let _ = persist_goal_store(app, goals);
            runner.finish_run(goal_id, &run_id);
            let _ = app.emit("agent://goals", ());
            return res;
        }

        let Some(current_goal) = goals.get_goal(goal_id) else {
            runner.finish_run(goal_id, &run_id);
            return Err("Goal not found.".into());
        };
        if !runner.is_active(goal_id, &run_id) || current_goal.active_run_id.as_deref() != Some(&run_id) {
            runner.finish_run(goal_id, &run_id);
            return Err("Goal run is no longer active.".into());
        }

        let next_idx = current_goal
            .steps
            .iter()
            .position(|s| s.status == GoalStepStatus::Pending || s.status == GoalStepStatus::WaitingForApproval);
        let Some(idx) = next_idx else {
            let completed = goals.finish_goal_run(goal_id, &run_id, GoalStatus::Completed, None, goal_now_ms())?;
            let _ = persist_goal_store(app, goals);
            runner.finish_run(goal_id, &run_id);
            let _ = app.emit("agent://goals", ());
            record_audit_event(Some(app), &run_id, "goal_completed", "goal_runner", goal_id, "completed", None);
            return Ok(completed);
        };

        let step = current_goal.steps[idx].clone();
        if step.requires_approval || step.status == GoalStepStatus::WaitingForApproval {
            let waiting = goals.update_step_for_run(
                goal_id,
                &run_id,
                idx,
                GoalStepStatus::WaitingForApproval,
                None,
                None,
                goal_now_ms(),
            )?;
            let _ = persist_goal_store(app, goals);
            runner.finish_run(goal_id, &run_id);
            let _ = app.emit("agent://goals", ());
            record_audit_event(
                Some(app),
                &run_id,
                "goal_step_awaiting_approval",
                "goal_runner",
                &step.id,
                "awaiting_approval",
                None,
            );
            return Ok(waiting);
        }

        goals.update_step_for_run(goal_id, &run_id, idx, GoalStepStatus::Running, None, None, goal_now_ms())?;
        let _ = persist_goal_store(app, goals);

        let step_result: Result<String, String> = match step.kind {
            GoalStepKind::Informational => match step.tool_name.as_deref() {
                Some("search_memory") => {
                    let q = step.tool_args.get("query").and_then(Value::as_str).unwrap_or(&current_goal.objective);
                    Ok(goals::run_informational_memory_step(memory, q))
                }
                Some("search_workspace") => match workspace_root(workspace) {
                    Ok(root) => {
                        let q = step.tool_args.get("query").and_then(Value::as_str).unwrap_or(&current_goal.objective);
                        match search_workspace_inner(&root, q) {
                            Ok(hits) if hits.is_empty() => Ok("No matching workspace files found.".into()),
                            Ok(hits) => Ok(hits.into_iter().take(10).map(|h| h.path).collect::<Vec<_>>().join("\n")),
                            Err(e) => Err(e),
                        }
                    }
                    Err(_) => Ok("No workspace folder selected.".into()),
                },
                _ => {
                    let prior: Vec<String> = current_goal
                        .steps
                        .iter()
                        .filter_map(|s| s.output.as_ref().map(|o| format!("- {}: {}", s.title, o)))
                        .collect();
                    Ok(if prior.is_empty() {
                        format!("Prepared plan for “{}”.", current_goal.objective)
                    } else {
                        prior.join("\n")
                    })
                }
            },
            GoalStepKind::ToolAction => {
                let tname = step.tool_name.as_deref().unwrap_or("");
                let step_exec_id = format!("{run_id}_{idx}");
                run_authorized_tool(
                    Some(app),
                    exec_mgr,
                    Some(workspace),
                    &step_exec_id,
                    tname,
                    &step.tool_args,
                    None,
                    true,
                )
                .await
            }
            GoalStepKind::MemoryWrite | GoalStepKind::ReminderCreate => {
                Err("Action step requires explicit user approval.".into())
            }
        };

        match step_result {
            Ok(out) => {
                goals.update_step_for_run(
                    goal_id,
                    &run_id,
                    idx,
                    GoalStepStatus::Completed,
                    Some(out),
                    None,
                    goal_now_ms(),
                )?;
                let _ = persist_goal_store(app, goals);
                let _ = app.emit("agent://goals", ());
                record_audit_event(Some(app), &run_id, "goal_step_completed", "goal_runner", &step.id, "completed", None);
            }
            Err(err) => {
                let failed = goals.update_step_for_run(
                    goal_id,
                    &run_id,
                    idx,
                    GoalStepStatus::Failed,
                    None,
                    Some(err.clone()),
                    goal_now_ms(),
                )?;
                let _ = persist_goal_store(app, goals);
                runner.finish_run(goal_id, &run_id);
                let _ = app.emit("agent://goals", ());
                record_audit_event(
                    Some(app),
                    &run_id,
                    "goal_step_failed",
                    "goal_runner",
                    &step.id,
                    "failed",
                    Some(&err),
                );
                return Ok(failed);
            }
        }
    }
}

#[tauri::command]
async fn goal_start(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    runner: tauri::State<'_, GoalRunner>,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    memory: tauri::State<'_, MemoryStore>,
    runtime_sup: tauri::State<'_, RuntimeSupervisor>,
    goal_id: String,
) -> Result<GoalRecord, String> {
    execute_goal_runner_loop(
        &app,
        &goals,
        &runner,
        &exec_mgr,
        &workspace,
        &memory,
        &runtime_sup,
        &goal_id,
    )
    .await
}

#[tauri::command]
async fn goal_approve_step(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    runner: tauri::State<'_, GoalRunner>,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    mcp_mgr: tauri::State<'_, McpManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    memory: tauri::State<'_, MemoryStore>,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    runtime_sup: tauri::State<'_, RuntimeSupervisor>,
    goal_id: String,
    step_id: String,
    approval_id: Option<String>,
) -> Result<GoalRecord, String> {
    let goal = goals
        .get_goal(&goal_id)
        .ok_or_else(|| "Goal not found.".to_string())?;
    let step = goal
        .steps
        .iter()
        .find(|s| s.id == step_id.trim())
        .ok_or_else(|| "Step not found.".to_string())?
        .clone();
    if step.status != GoalStepStatus::WaitingForApproval {
        return Err("Step is not awaiting approval.".into());
    }

    let handle_step_error = |err: String| -> String {
        let snap = goals.export_envelope();
        let update_res = if err.to_ascii_lowercase().contains("cancelled") {
            goals.cancel_waiting_step(&goal_id, &step_id, err.clone(), goal_now_ms())
        } else {
            goals.fail_waiting_step(&goal_id, &step_id, err.clone(), goal_now_ms())
        };
        if update_res.is_ok() {
            if persist_goal_store(&app, &goals).is_err() {
                goals.restore_envelope(snap);
            } else {
                let _ = app.emit("agent://goals", ());
            }
        }
        err
    };

    let output = match step.kind {
        GoalStepKind::ToolAction => {
            let tname = step.tool_name.as_deref().unwrap_or("");
            let step_exec_id = next_random_hex_id("gexec");
            if let Err(err) = exec_mgr.begin_execution(&step_exec_id) {
                return Err(handle_step_error(err));
            }
            let effective_approval_id = match approval_id {
                Some(aid) => Some(aid),
                None => match exec_mgr.issue_goal_step_grant(
                    Some(&app),
                    Some(&mcp_mgr),
                    &step_exec_id,
                    tname,
                    &step.tool_args,
                ) {
                    Ok(id) => id,
                    Err(err) => return Err(handle_step_error(err)),
                },
            };
            let outcome = run_authorized_tool(
                Some(&app),
                &exec_mgr,
                Some(&workspace),
                &step_exec_id,
                tname,
                &step.tool_args,
                effective_approval_id.as_deref(),
                false,
            )
            .await;

            let (final_state, event_type, decision) = match &outcome {
                Ok(_) => (ExecutionState::Completed, "tool_completed", "completed"),
                Err(err) if err.contains("timed out") => (ExecutionState::TimedOut, "tool_timed_out", "timed_out"),
                Err(err) if err.contains("cancelled") => (ExecutionState::Cancelled, "tool_cancelled", "cancelled"),
                Err(err) if err.contains("denied") || err.contains("Approval") || err.contains("blocked") => {
                    (ExecutionState::Denied, "tool_denied", "deny")
                }
                Err(_) => (ExecutionState::Failed, "tool_failed", "failed"),
            };
            exec_mgr.set_state(
                Some(&app),
                &step_exec_id,
                tname,
                final_state,
                outcome.as_ref().err().cloned(),
            );
            record_audit_event(
                Some(&app),
                &step_exec_id,
                event_type,
                &canonical_tool_name(tname),
                &safe_approval_target(tname, &step.tool_args),
                decision,
                outcome.as_ref().err().map(String::as_str),
            );

            match outcome {
                Ok(out) => out,
                Err(err) => return Err(handle_step_error(err)),
            }
        }
        GoalStepKind::MemoryWrite => {
            let summary: String = goal
                .steps
                .iter()
                .filter_map(|s| s.output.as_ref())
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let content = if summary.trim().is_empty() {
                goal.objective.clone()
            } else {
                format!("{}: {}", goal.objective, summary)
            };
            let mem_snapshot = memory.export_envelope();
            let rec = match memory.upsert_record(None, MemoryKind::ProjectContext, content) {
                Ok(r) => r,
                Err(err) => return Err(handle_step_error(err)),
            };
            if let Err(err) = persist_memory_store(&app, &memory) {
                memory.restore_envelope(mem_snapshot);
                return Err(handle_step_error(err));
            }
            format!("Saved memory record {}.", rec.id)
        }
        GoalStepKind::ReminderCreate => {
            let mins = step
                .tool_args
                .get("minutes")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .max(1);
            let msg = step
                .tool_args
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or(&goal.objective)
                .to_string();
            let now = proactive_now_ms();
            let rem_snapshot = reminders.export_envelope();
            let rec = match reminders.create_reminder(
                msg,
                format!("Scheduled from goal {}", goal.id),
                now + mins * 60_000,
                "UTC".into(),
                now,
            ) {
                Ok(r) => r,
                Err(err) => return Err(handle_step_error(err)),
            };
            if let Err(err) = persist_reminder_store(&app, &reminders) {
                reminders.restore_envelope(rem_snapshot);
                return Err(handle_step_error(err));
            }
            proactive.notify_scheduler();
            let _ = app.emit("proactive://reminders", ());
            format!("Scheduled reminder {} in {mins} min.", rec.id)
        }
        GoalStepKind::Informational => "Approved.".into(),
    };

    let goal_snapshot = goals.export_envelope();
    let updated = goals.approve_step(&goal_id, &step_id, output, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(goal_snapshot);
        return Err(err);
    }
    record_audit_event(Some(&app), &goal_id, "goal_step_approved", "goal_runner", &step_id, "allow", None);
    let _ = app.emit("agent://goals", ());

    if updated.status == GoalStatus::Ready {
        return execute_goal_runner_loop(
            &app,
            &goals,
            &runner,
            &exec_mgr,
            &workspace,
            &memory,
            &runtime_sup,
            &goal_id,
        )
        .await;
    }
    Ok(updated)
}

#[tauri::command]
fn goal_reject_step(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    goal_id: String,
    step_id: String,
) -> Result<GoalRecord, String> {
    let snapshot = goals.export_envelope();
    let updated = goals.reject_step(&goal_id, &step_id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    record_audit_event(Some(&app), &goal_id, "goal_step_rejected", "goal_runner", &step_id, "deny", None);
    Ok(updated)
}

#[tauri::command]
fn goal_pause(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    runner: tauri::State<'_, GoalRunner>,
    goal_id: String,
) -> Result<GoalRecord, String> {
    let _ = runner.cancel_goal_run(&goal_id);
    let snapshot = goals.export_envelope();
    let paused = goals.pause_goal(&goal_id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    Ok(paused)
}

#[tauri::command]
async fn goal_resume(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    runner: tauri::State<'_, GoalRunner>,
    exec_mgr: tauri::State<'_, ExecutionManager>,
    workspace: tauri::State<'_, WorkspaceRoot>,
    memory: tauri::State<'_, MemoryStore>,
    runtime_sup: tauri::State<'_, RuntimeSupervisor>,
    goal_id: String,
) -> Result<GoalRecord, String> {
    let snapshot = goals.export_envelope();
    goals.mark_ready(&goal_id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    execute_goal_runner_loop(
        &app,
        &goals,
        &runner,
        &exec_mgr,
        &workspace,
        &memory,
        &runtime_sup,
        &goal_id,
    )
    .await
}

#[tauri::command]
fn goal_cancel(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    runner: tauri::State<'_, GoalRunner>,
    goal_id: String,
) -> Result<GoalRecord, String> {
    let _ = runner.cancel_goal_run(&goal_id);
    let snapshot = goals.export_envelope();
    let cancelled = goals.cancel_goal(&goal_id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    record_audit_event(Some(&app), &goal_id, "goal_cancelled", "goal_runner", &goal_id, "cancelled", None);
    Ok(cancelled)
}

#[tauri::command]
fn goal_retry_step(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    goal_id: String,
    step_id: String,
) -> Result<GoalRecord, String> {
    let snapshot = goals.export_envelope();
    let updated = goals.prepare_retry_step(&goal_id, &step_id, goal_now_ms())?;
    if let Err(err) = persist_goal_store(&app, &goals) {
        goals.restore_envelope(snapshot);
        return Err(err);
    }
    let _ = app.emit("agent://goals", ());
    record_audit_event(Some(&app), &goal_id, "goal_step_retried", "goal_runner", &step_id, "allow", None);
    Ok(updated)
}

#[tauri::command]
fn goal_delete(
    app: AppHandle,
    goals: tauri::State<'_, GoalStore>,
    goal_id: String,
) -> Result<bool, String> {
    let snapshot = goals.export_envelope();
    let deleted = goals.delete_goal(&goal_id)?;
    if deleted {
        if let Err(err) = persist_goal_store(&app, &goals) {
            goals.restore_envelope(snapshot);
            return Err(err);
        }
        let _ = app.emit("agent://goals", ());
    }
    Ok(deleted)
}

// Uses Tauri set_ignore_cursor_events instead of Win32 SetWindowRgn so DWM
// transparency stays intact while empty margins pass clicks to apps behind.
#[tauri::command(rename_all = "camelCase")]
fn update_hit_region(
    window: WebviewWindow,
    menu_open: bool,
    overlay: tauri::State<'_, OverlayInteractive>,
) {
    if let Ok(mut guard) = overlay.0.lock() {
        *guard = menu_open;
    }
    if menu_open {
        let _ = window.set_ignore_cursor_events(false);
    }
}

#[tauri::command]
fn log_event(message: String) {
    let safe = sanitize_log_message(&message);
    if !safe.is_empty() {
        log::info!(target: "terminal_buddy", "{}", safe);
    }
}

#[tauri::command]
fn hide_companion(window: WebviewWindow) {
    log::info!(target: "terminal_buddy", "window_hide");
    let _ = window.hide();
}

#[tauri::command]
fn get_runtime_state(runtime: tauri::State<'_, RuntimeSupervisor>) -> RuntimeStateSnapshot {
    runtime.snapshot()
}

#[tauri::command]
fn set_monitoring_paused(
    app: AppHandle,
    runtime: tauri::State<'_, RuntimeSupervisor>,
    paused: bool,
) -> RuntimeStateSnapshot {
    runtime.set_monitoring_paused(Some(&app), paused)
}

fn is_e2e_store_mode() -> bool {
    settings_store_file() == "settings.e2e.json"
}

fn persist_memory_store(app: &AppHandle, store: &MemoryStore) -> Result<(), String> {
    let _io_guard = store.io_lock()?;
    let handle = app
        .store(memory_store_file(is_e2e_store_mode()))
        .map_err(|_| "Could not open memory store.".to_string())?;
    let val = serde_json::to_value(store.export_envelope())
        .map_err(|_| "Could not serialize memory store.".to_string())?;
    handle.set("memory", val);
    handle
        .save()
        .map_err(|_| "Could not persist memory store to disk.".to_string())
}

fn persist_audit_store(app: &AppHandle, store: &AuditStore) -> Result<(), String> {
    let _io_guard = store.io_lock()?;
    let handle = app
        .store(audit_store_file(is_e2e_store_mode()))
        .map_err(|_| "Could not open audit store.".to_string())?;
    let val = serde_json::to_value(store.export_envelope())
        .map_err(|_| "Could not serialize audit store.".to_string())?;
    handle.set("audit", val);
    handle
        .save()
        .map_err(|_| "Could not persist audit store to disk.".to_string())
}

fn record_audit_event(
    app: Option<&AppHandle>,
    execution_id: &str,
    event_type: &str,
    tool_name: &str,
    target: &str,
    decision: &str,
    outcome: Option<&str>,
) {
    let Some(handle) = app else {
        return;
    };
    if let Some(audit) = handle.try_state::<AuditStore>() {
        audit.record_event(execution_id, event_type, tool_name, target, decision, outcome);
        if let Err(err) = persist_audit_store(handle, &audit) {
            log::warn!(target: "terminal_buddy", "audit_persist_failed: {err}");
        }
    }
}

#[tauri::command]
fn list_memory_records(
    window: WebviewWindow,
    memory: tauri::State<'_, MemoryStore>,
) -> Result<Vec<MemoryRecord>, String> {
    require_assistant_window(window.label())?;
    Ok(memory.list_records())
}

#[tauri::command]
fn upsert_memory_record(
    window: WebviewWindow,
    app: AppHandle,
    memory: tauri::State<'_, MemoryStore>,
    id: Option<String>,
    kind: MemoryKind,
    content: String,
) -> Result<MemoryRecord, String> {
    require_assistant_window(window.label())?;
    let snapshot = memory.export_envelope();
    let record = memory.upsert_record(id, kind, content)?;
    if let Err(err) = persist_memory_store(&app, &memory) {
        memory.restore_envelope(snapshot);
        return Err(err);
    }
    record_audit_event(
        Some(&app),
        "memory",
        "memory_upsert",
        "memory_store",
        &record.id,
        "allow",
        None,
    );
    Ok(record)
}

#[tauri::command]
fn delete_memory_record(
    window: WebviewWindow,
    app: AppHandle,
    memory: tauri::State<'_, MemoryStore>,
    id: String,
) -> Result<bool, String> {
    require_assistant_window(window.label())?;
    let snapshot = memory.export_envelope();
    let deleted = memory.delete_record(&id)?;
    if deleted {
        if let Err(err) = persist_memory_store(&app, &memory) {
            memory.restore_envelope(snapshot);
            return Err(err);
        }
        record_audit_event(
            Some(&app),
            "memory",
            "memory_delete",
            "memory_store",
            &id,
            "allow",
            None,
        );
    }
    Ok(deleted)
}

#[tauri::command]
fn list_audit_records(
    window: WebviewWindow,
    audit: tauri::State<'_, AuditStore>,
    limit: Option<usize>,
) -> Result<Vec<AuditRecord>, String> {
    require_assistant_window(window.label())?;
    Ok(audit.list_records(limit.unwrap_or(100)))
}

fn persist_reminder_store(app: &AppHandle, store: &ReminderStore) -> Result<(), String> {
    let _io_guard = store.io_lock()?;
    let handle = app
        .store(reminder_store_file(is_e2e_store_mode()))
        .map_err(|_| "Could not open reminder store.".to_string())?;
    let val = serde_json::to_value(store.export_envelope())
        .map_err(|_| "Could not serialize reminder store.".to_string())?;
    handle.set("reminders", val);
    handle
        .save()
        .map_err(|_| "Could not persist reminder store to disk.".to_string())
}

#[tauri::command]
fn list_proactive_reminders(reminders: tauri::State<'_, ReminderStore>) -> Vec<ReminderRecord> {
    reminders.list_reminders()
}

#[tauri::command]
fn create_proactive_reminder(
    window: WebviewWindow,
    app: AppHandle,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    title: String,
    description: String,
    scheduled_at_ms: u64,
    timezone: String,
) -> Result<ReminderRecord, String> {
    require_assistant_window(window.label())?;
    let snapshot = reminders.export_envelope();
    let rec = reminders.create_reminder(title, description, scheduled_at_ms, timezone, proactive_now_ms())?;
    if let Err(err) = persist_reminder_store(&app, &reminders) {
        reminders.restore_envelope(snapshot);
        return Err(err);
    }
    proactive.notify_scheduler();
    let _ = app.emit("proactive://reminders", ());
    record_audit_event(Some(&app), "proactive", "reminder_create", "reminder_store", &rec.id, "allow", None);
    Ok(rec)
}

#[tauri::command]
fn update_proactive_reminder(
    window: WebviewWindow,
    app: AppHandle,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    id: String,
    title: String,
    description: String,
    scheduled_at_ms: u64,
    timezone: String,
) -> Result<ReminderRecord, String> {
    require_assistant_window(window.label())?;
    let snapshot = reminders.export_envelope();
    let rec = reminders.update_reminder(&id, title, description, scheduled_at_ms, timezone, proactive_now_ms())?;
    if let Err(err) = persist_reminder_store(&app, &reminders) {
        reminders.restore_envelope(snapshot);
        return Err(err);
    }
    proactive.dismiss_for_reminder(&rec.id);
    proactive.notify_scheduler();
    let _ = app.emit("proactive://reminders", ());
    let _ = app.emit("proactive://notifications", ());
    record_audit_event(Some(&app), "proactive", "reminder_update", "reminder_store", &rec.id, "allow", None);
    Ok(rec)
}

#[tauri::command]
fn complete_proactive_reminder(
    app: AppHandle,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    id: String,
) -> Result<ReminderRecord, String> {
    let snapshot = reminders.export_envelope();
    let rec = reminders.complete_reminder(&id, proactive_now_ms())?;
    if let Err(err) = persist_reminder_store(&app, &reminders) {
        reminders.restore_envelope(snapshot);
        return Err(err);
    }
    proactive.dismiss_for_reminder(&rec.id);
    let _ = app.emit("proactive://reminders", ());
    let _ = app.emit("proactive://notifications", ());
    record_audit_event(Some(&app), "proactive", "reminder_complete", "reminder_store", &rec.id, "allow", None);
    Ok(rec)
}

#[tauri::command]
fn snooze_proactive_reminder(
    app: AppHandle,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    id: String,
    minutes: u64,
) -> Result<ReminderRecord, String> {
    let snapshot = reminders.export_envelope();
    let rec = reminders.snooze_reminder(&id, minutes, proactive_now_ms())?;
    if let Err(err) = persist_reminder_store(&app, &reminders) {
        reminders.restore_envelope(snapshot);
        return Err(err);
    }
    proactive.dismiss_for_reminder(&rec.id);
    proactive.notify_scheduler();
    let _ = app.emit("proactive://reminders", ());
    let _ = app.emit("proactive://notifications", ());
    record_audit_event(Some(&app), "proactive", "reminder_snooze", "reminder_store", &rec.id, "allow", None);
    Ok(rec)
}

#[tauri::command]
fn delete_proactive_reminder(
    window: WebviewWindow,
    app: AppHandle,
    reminders: tauri::State<'_, ReminderStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
    id: String,
) -> Result<bool, String> {
    require_assistant_window(window.label())?;
    let snapshot = reminders.export_envelope();
    let deleted = reminders.delete_reminder(&id)?;
    if deleted {
        if let Err(err) = persist_reminder_store(&app, &reminders) {
            reminders.restore_envelope(snapshot);
            return Err(err);
        }
        proactive.dismiss_for_reminder(&id);
        let _ = app.emit("proactive://reminders", ());
        let _ = app.emit("proactive://notifications", ());
        record_audit_event(Some(&app), "proactive", "reminder_delete", "reminder_store", &id, "allow", None);
    }
    Ok(deleted)
}

#[tauri::command]
fn list_proactive_notifications(
    proactive: tauri::State<'_, ProactiveRuntime>,
) -> Vec<ProactiveNotification> {
    proactive.list_notifications()
}

#[tauri::command]
fn dismiss_proactive_notification(
    app: AppHandle,
    proactive: tauri::State<'_, ProactiveRuntime>,
    id: String,
) -> bool {
    let ok = proactive.dismiss_notification(&id);
    if ok {
        let _ = app.emit("proactive://notifications", ());
    }
    ok
}

#[tauri::command]
fn get_proactive_summary(
    runtime: tauri::State<'_, RuntimeSupervisor>,
    reminders: tauri::State<'_, ReminderStore>,
    memory: tauri::State<'_, MemoryStore>,
    proactive: tauri::State<'_, ProactiveRuntime>,
) -> ProactiveContextSummary {
    proactive.context_summary(&reminders, &memory, runtime.is_monitoring_paused(), proactive_now_ms())
}

fn shutdown_runtime_and_exit(app: &AppHandle) {
    log::info!(target: "terminal_buddy", "runtime_shutdown_begin");
    if let Some(goal_runner) = app.try_state::<GoalRunner>() {
        for (goal_id, run_id) in goal_runner.cancel_all() {
            if let Some(goals) = app.try_state::<GoalStore>() {
                let _ = goals.finish_goal_run(
                    &goal_id,
                    &run_id,
                    GoalStatus::Paused,
                    Some("Interrupted by application shutdown.".into()),
                    goal_now_ms(),
                );
            }
        }
    }
    if let Some(agent_rt) = app.try_state::<agent::AgentRuntime>() {
        let _ = agent_rt.cancel_all_active(proactive_now_ms());
    }
    if let Some(exec_mgr) = app.try_state::<ExecutionManager>() {
        exec_mgr.cancel_all_active(Some(app));
    }
    if let Some(mcp_mgr) = app.try_state::<McpManager>() {
        mcp_mgr.disconnect_all();
    }
    if let Some(proactive) = app.try_state::<ProactiveRuntime>() {
        proactive.notify_scheduler();
    }
    if let Some(runtime) = app.try_state::<RuntimeSupervisor>() {
        let workers = runtime.begin_shutdown();
        if let Some(proactive) = app.try_state::<ProactiveRuntime>() {
            proactive.notify_scheduler();
        }
        for handle in workers {
            let _ = handle.join();
        }
    }
    if let Some(reminders) = app.try_state::<ReminderStore>() {
        let _ = persist_reminder_store(app, &reminders);
    }
    if let Some(memory) = app.try_state::<MemoryStore>() {
        let _ = persist_memory_store(app, &memory);
    }
    if let Some(audit) = app.try_state::<AuditStore>() {
        let _ = persist_audit_store(app, &audit);
    }
    if let Some(goals) = app.try_state::<GoalStore>() {
        let _ = persist_goal_store(app, &goals);
    }
    for label in ["main", "assistant"] {
        if let Some(win) = app.get_webview_window(label) {
            let _ = win.close();
        }
    }
    app.exit(0);
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    shutdown_runtime_and_exit(&app);
}

fn show_pet(app: &AppHandle) {
    if let Some(assistant) = app.get_webview_window("assistant") {
        let _ = assistant.hide();
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_always_on_top(true);
        let _ = window.set_focus();
    }
}

fn toggle_pet_focus(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        match window.is_visible() {
            Ok(true) => {
                if let Ok(true) = window.is_focused() {
                    let _ = window.hide();
                } else {
                    let _ = window.set_always_on_top(true);
                    let _ = window.set_focus();
                    let _ = app.emit("pet://focus-composer", ());
                }
            }
            _ => {
                show_pet(app);
                let _ = app.emit("pet://focus-composer", ());
            }
        }
    }
}

fn register_toggle_shortcut(app: &AppHandle) -> String {
    let primary = Shortcut::new(Some(Modifiers::ALT | Modifiers::SUPER), Code::KeyP);
    let fallback = Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyP);
    let handler = |app: &AppHandle, _shortcut: &Shortcut, event: tauri_plugin_global_shortcut::ShortcutEvent| {
        if event.state() == ShortcutState::Pressed {
            toggle_pet_focus(app);
        }
    };
    if app.global_shortcut().on_shortcut(primary, handler).is_ok() {
        log::info!(target: "terminal_buddy", "shortcut_registered Alt+Win+P");
        return "Alt+Win+P".to_string();
    }
    if app.global_shortcut().on_shortcut(fallback, handler).is_ok() {
        log::warn!(target: "terminal_buddy", "shortcut_fallback Alt+Shift+P");
        return "Alt+Shift+P".to_string();
    }
    log::warn!(target: "terminal_buddy", "shortcut_registration_failed");
    "Tray only".to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default()
        .manage(WorkspaceRoot::default())
        .manage(ShortcutStateLabel::default())
        .manage(OverlayInteractive::default())
        .manage(ExecutionManager::default())
        .manage(McpManager::default())
        .manage(RuntimeSupervisor::default())
        .manage(MemoryStore::default())
        .manage(AuditStore::default())
        .manage(ReminderStore::default())
        .manage(ProactiveRuntime::default())
        .manage(agent::AgentRuntime::default())
        .manage(llm::LlmClient::default())
        .manage(GoalStore::default())
        .manage(GoalRunner::default())
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_log::Builder::new()
                .max_file_size(2_000_000)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepAll)
                .build(),
        );
    if cfg!(debug_assertions) {
        builder = builder.plugin(tauri_plugin_wdio::init());
    }
    #[cfg(all(debug_assertions, feature = "webdriver-tests"))]
    {
        builder = builder.plugin(tauri_plugin_wdio_webdriver::init());
    }
    builder
        .invoke_handler(tauri::generate_handler![
            hide_companion,
            quit_app,
            log_event,
            update_hit_region,
            open_assistant,
            open_mini_and_pets,
            open_assistant_with_tab,
            open_file_manager,
            open_task_manager,
            close_task_manager,
            open_windows_app,
            close_windows_app,
            list_running_apps,
            read_window_text,
            execute_guarded_tool,
            resolve_execution_approval,
            cancel_execution,
            ollama_tool_chat,
            get_system_stats,
            start_pet_drag,
            assistant_is_visible,
            get_shortcut_label,
            set_pet_state,
            notify_pet_changed,
            notify_settings_changed,
            notify_sentinel_changed,
            notify_notifications_changed,
            show_pet_window,
            authorize_workspace,
            list_workspace_files,
            read_workspace_text,
            search_workspace,
            move_workspace_file,
            ollama_status,
            ai_chat_request,
            agent_send_message,
            agent_cancel_run,
            agent_get_run_status,
            goal_create_and_plan,
            goal_list,
            goal_get,
            goal_start,
            goal_approve_step,
            goal_reject_step,
            goal_pause,
            goal_resume,
            goal_cancel,
            goal_retry_step,
            goal_delete,
            google_oauth::google_status,
            google_oauth::google_connect,
            google_oauth::google_disconnect,
            google_oauth::google_sync_readonly,
            list_connected_apps,
            get_connected_app_health,
            disconnect_connected_app,
            list_mcp_servers,
            check_blender_env,
            add_mcp_server,
            remove_mcp_server,
            connect_mcp_server,
            disconnect_mcp_server,
            check_mcp_server_health,
            toggle_mcp_tool,
            set_mcp_tool_risk,
            get_runtime_state,
            set_monitoring_paused,
            list_memory_records,
            upsert_memory_record,
            delete_memory_record,
            list_audit_records,
            list_proactive_reminders,
            create_proactive_reminder,
            update_proactive_reminder,
            complete_proactive_reminder,
            snooze_proactive_reminder,
            delete_proactive_reminder,
            list_proactive_notifications,
            dismiss_proactive_notification,
            get_proactive_summary,
            set_byok_key,
            has_byok_keys,
            delete_byok_key,
            dismiss_legacy_byok_key,
            migrate_byok_keys
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let shutting_down = window
                    .app_handle()
                    .try_state::<RuntimeSupervisor>()
                    .map(|r| r.is_shutting_down())
                    .unwrap_or(false);
                if decide_window_close(window.label(), shutting_down) == WindowCloseAction::Hide {
                    api.prevent_close();
                    let _ = window.hide();
                    if window.label() == "assistant" {
                        show_pet(window.app_handle());
                    }
                }
            }
        })
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .expect("main pet window is declared in tauri.conf.json");
            let _ = window.set_always_on_top(true);
            let _ = window.set_skip_taskbar(true);
            let _ = window.set_decorations(false);
            let _ = window.set_resizable(false);
            let _ = window.set_shadow(false);
            log::info!(target: "terminal_buddy", "app_startup");

            if let Ok(store) = app.store(settings_store_file()) {
                if let Some(raw_servers) = store.get("mcpServers") {
                    if let Ok(configs) = serde_json::from_value::<Vec<McpServerConfig>>(raw_servers) {
                        if let Some(mcp_state) = app.try_state::<McpManager>() {
                            mcp_state.load_configs(configs);
                        }
                    }
                }
            }
            if let Ok(mem_store) = app.store(memory_store_file(is_e2e_store_mode())) {
                if let Some(mem_state) = app.try_state::<MemoryStore>() {
                    mem_state.load_from_value(mem_store.get("memory"));
                }
            }
            if let Ok(aud_store) = app.store(audit_store_file(is_e2e_store_mode())) {
                if let Some(aud_state) = app.try_state::<AuditStore>() {
                    aud_state.load_from_value(aud_store.get("audit"));
                }
            }
            if let Ok(rem_store) = app.store(reminder_store_file(is_e2e_store_mode())) {
                if let Some(rem_state) = app.try_state::<ReminderStore>() {
                    rem_state.load_from_value(rem_store.get("reminders"));
                }
            }
            if let Ok(goal_store) = app.store(goal_store_file(is_e2e_store_mode())) {
                if let Some(goal_state) = app.try_state::<GoalStore>() {
                    goal_state.load_from_value(goal_store.get("goals"));
                }
            }

            // Park the floating companion above the taskbar at the lower-right of the primary display.
            if let Ok(Some(monitor)) = window.primary_monitor() {
                let scale = monitor.scale_factor();
                let origin = monitor.position();
                let size = monitor.size();
                let x = origin.x as f64 / scale + size.width as f64 / scale - PET_WINDOW_W - 18.0;
                let y = origin.y as f64 / scale + size.height as f64 / scale - PET_WINDOW_H - 48.0;
                let _ = window.set_position(LogicalPosition::new(x.max(8.0), y.max(8.0)));
            }

            let active_shortcut = register_toggle_shortcut(app.handle());
            if let Some(state) = app.try_state::<ShortcutStateLabel>() {
                if let Ok(mut guard) = state.0.lock() {
                    *guard = active_shortcut;
                }
            }

            let open_hana = MenuItem::with_id(app, "open_hana", "Open Hana", true, None::<&str>)?;
            let toggle_mini = MenuItem::with_id(app, "toggle_mini", "Show/Hide Floating Mini", true, None::<&str>)?;
            let pause_monitoring = MenuItem::with_id(app, "pause_monitoring", "Pause Monitoring", true, None::<&str>)?;
            let settings_item = MenuItem::with_id(app, "settings", "Settings", true, None::<&str>)?;
            let exit_item = MenuItem::with_id(app, "exit", "Exit", true, None::<&str>)?;
            if let Some(runtime) = app.try_state::<RuntimeSupervisor>() {
                runtime.set_pause_menu_item(pause_monitoring.clone());
            }
            let menu = Menu::with_items(
                app,
                &[&open_hana, &toggle_mini, &pause_monitoring, &settings_item, &exit_item],
            )?;

            let mut tray = TrayIconBuilder::with_id("terminal-buddy")
                .tooltip("Terminal Buddy")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "open_hana" => {
                        let _ = open_assistant_tab(app.clone(), None);
                    }
                    "toggle_mini" => {
                        if let Some(window) = app.get_webview_window("main") {
                            if window.is_visible().unwrap_or(false) {
                                let _ = window.hide();
                            } else {
                                show_pet(app);
                            }
                        }
                    }
                    "pause_monitoring" => {
                        if let Some(runtime) = app.try_state::<RuntimeSupervisor>() {
                            runtime.toggle_monitoring_paused(Some(app));
                        }
                    }
                    "settings" => {
                        let _ = open_assistant_tab(app.clone(), Some("providers".to_string()));
                    }
                    "exit" => {
                        shutdown_runtime_and_exit(app);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let _ = open_assistant_tab(tray.app_handle().clone(), None);
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            tray.build(app)?;

            // Poll cursor bounds at ~15 Hz to toggle transparent-margin click-through
            // without SetWindowRgn (which breaks Windows 11 DWM glass).
            let handle = app.handle().clone();
            let shutdown_flag = app
                .try_state::<RuntimeSupervisor>()
                .map(|r| r.shutdown_flag())
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            let hit_worker = std::thread::spawn(move || {
                let mut last_ignore: Option<bool> = None;
                while !shutdown_flag.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(65));
                    if shutdown_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let Some(win) = handle.get_webview_window("main") else { continue };
                    if !win.is_visible().unwrap_or(false) {
                        continue;
                    }
                    let overlay_open = handle
                        .try_state::<OverlayInteractive>()
                        .and_then(|s| s.0.lock().ok().map(|g| *g))
                        .unwrap_or(false);
                    let ignore = if overlay_open {
                        false
                    } else if let (Ok(cursor), Ok(pos), Ok(size)) = (
                        win.cursor_position(),
                        win.outer_position(),
                        win.outer_size(),
                    ) {
                        let w = size.width as f64;
                        let h = size.height as f64;
                        if w <= 0.0 || h <= 0.0 {
                            false
                        } else {
                            let rx = (cursor.x - pos.x as f64) / w;
                            let ry = (cursor.y - pos.y as f64) / h;
                            // Interactive zone covers centered 3D pet + bottom capsule dock.
                            !(rx >= 0.18 && rx <= 0.82 && ry >= 0.40 && ry <= 1.0)
                        }
                    } else {
                        false
                    };
                    if last_ignore != Some(ignore) {
                        if win.set_ignore_cursor_events(ignore).is_ok() {
                            last_ignore = Some(ignore);
                        }
                    }
                }
            });
            if let Some(runtime) = app.try_state::<RuntimeSupervisor>() {
                runtime.register_worker(hit_worker);
            }

            let proactive_handle = app.handle().clone();
            let proactive_shutdown = app
                .try_state::<RuntimeSupervisor>()
                .map(|r| r.shutdown_flag())
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
            let proactive_worker = std::thread::spawn(move || {
                while !proactive_shutdown.load(Ordering::Acquire) {
                    let paused = proactive_handle
                        .try_state::<RuntimeSupervisor>()
                        .map(|r| r.is_monitoring_paused())
                        .unwrap_or(false);
                    if let (Some(proactive), Some(reminders)) = (
                        proactive_handle.try_state::<ProactiveRuntime>(),
                        proactive_handle.try_state::<ReminderStore>(),
                    ) {
                        let created = proactive.evaluate_tick(&reminders, paused, proactive_now_ms());
                        if !created.is_empty() {
                            let _ = persist_reminder_store(&proactive_handle, &reminders);
                            let _ = proactive_handle.emit("proactive://reminders", ());
                            let _ = proactive_handle.emit("proactive://notifications", ());
                        }
                        proactive.wait_next_tick(Duration::from_secs(5));
                    } else {
                        std::thread::sleep(Duration::from_secs(5));
                    }
                }
            });
            if let Some(runtime) = app.try_state::<RuntimeSupervisor>() {
                runtime.register_worker(proactive_worker);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Terminal Buddy");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_workspace(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tb-test-{name}-{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn strips_windows_verbatim_prefixes() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\D:\Project\hana")),
            r"D:\Project\hana"
        );
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\dir")),
            r"\\server\share\dir"
        );
        assert_eq!(strip_verbatim_prefix(Path::new("notes/a.md")), "notes/a.md");
    }

    #[test]
    fn validates_local_ollama_urls_only() {
        assert_eq!(
            validate_ollama_url(Some("http://127.0.0.1:11434/")).unwrap(),
            "http://127.0.0.1:11434"
        );
        assert_eq!(
            validate_ollama_url(Some("http://localhost:11434")).unwrap(),
            "http://localhost:11434"
        );
        assert!(validate_ollama_url(Some("https://example.com")).is_err());
        assert!(validate_ollama_url(Some("http://localhost.evil.com:11434")).is_err());
        assert!(validate_ollama_url(Some("http://127.0.0.1.attacker.net")).is_err());
        assert!(validate_ollama_url(Some("http://localhost@evil.com:11434")).is_err());
        assert!(validate_ollama_url(Some("https://127.0.0.1:11434")).is_err());
    }

    #[test]
    fn sanitizes_shell_and_wildcard_characters() {
        assert_eq!(sanitize_query("Chrome; calc.exe $(whoami) *", 60), "Chrome calc.exe whoami");
        assert_eq!(sanitize_query("'*?`|\n\r", 60), "");
        assert_eq!(sanitize_query("Visual Studio Code", 60), "Visual Studio Code");
    }

    #[test]
    fn protects_critical_windows_and_app_processes() {
        assert!(is_protected_process("explorer"));
        assert!(is_protected_process("lsass"));
        assert!(is_protected_process("csrss"));
        assert!(is_protected_process("msedgewebview2"));
        assert!(is_protected_process("ollama"));
        assert!(is_protected_process("terminal-buddy"));
        assert!(!is_protected_process("notepad"));
    }

    #[test]
    fn rejects_path_traversal_and_absolute_paths() {
        let root = temp_workspace("safe");
        std::fs::write(root.join("ok.txt"), "hello").unwrap();
        assert!(safe_workspace_path(&root, "ok.txt").is_ok());
        assert!(safe_workspace_path(&root, "../outside.txt").is_err());
        assert!(safe_workspace_path(&root, "").is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn move_checks_resolved_destination_and_rejects_dot_names() {
        let root = temp_workspace("move");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("a.txt"), "one").unwrap();
        std::fs::write(root.join("sub/b.txt"), "two").unwrap();
        assert!(move_workspace_file_inner(&root, "a.txt", "sub/b.txt").is_err());
        assert!(move_workspace_file_inner(&root, "a.txt", "sub/.").is_err());
        assert!(move_workspace_file_inner(&root, "a.txt", "sub/..").is_err());
        assert!(move_workspace_file_inner(&root, "a.txt", "sub/c.txt").is_ok());
        assert!(root.join("sub/c.txt").exists());
        assert!(!root.join("a.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    struct MockByokStore {
        entries: Mutex<std::collections::HashMap<String, String>>,
        delete_calls: Mutex<usize>,
        fail_set: Option<String>,
        fail_get: Option<String>,
        fail_delete: Option<String>,
    }

    impl MockByokStore {
        fn new() -> Self {
            Self {
                entries: Mutex::new(std::collections::HashMap::new()),
                delete_calls: Mutex::new(0),
                fail_set: None,
                fail_get: None,
                fail_delete: None,
            }
        }

        fn delete_count(&self) -> usize {
            *self.delete_calls.lock().unwrap()
        }
    }

    impl ByokStore for MockByokStore {
        fn get(&self, provider: &str) -> Result<Option<String>, String> {
            if self.fail_get.as_deref() == Some(provider) {
                return Err("mock read error".into());
            }
            Ok(self.entries.lock().unwrap().get(provider).cloned())
        }
        fn set(&self, provider: &str, secret: &str) -> Result<(), String> {
            if self.fail_set.as_deref() == Some(provider) {
                return Err("mock write error".into());
            }
            self.entries.lock().unwrap().insert(provider.to_string(), secret.to_string());
            Ok(())
        }
        fn delete(&self, provider: &str) -> Result<(), String> {
            *self.delete_calls.lock().unwrap() += 1;
            if self.fail_delete.as_deref() == Some(provider) {
                return Err("mock delete error".into());
            }
            self.entries.lock().unwrap().remove(provider);
            Ok(())
        }
    }

    fn legacy_value(raw: &serde_json::Map<String, serde_json::Value>, provider: &str) -> Option<String> {
        raw.get("byokKeys")
            .and_then(|v| v.as_object())
            .and_then(|m| m.get(provider))
            .and_then(|v| v.as_str())
            .map(str::to_string)
    }

    struct MockPreferencesStore {
        data: Mutex<serde_json::Map<String, serde_json::Value>>,
        persisted: Mutex<serde_json::Map<String, serde_json::Value>>,
        saves: Mutex<usize>,
        fail_save_on: Option<usize>,
    }

    impl MockPreferencesStore {
        fn with_legacy(entries: &[(&str, &str)]) -> Self {
            let mut byok = serde_json::Map::new();
            for (provider, value) in entries {
                byok.insert(provider.to_string(), serde_json::Value::String(value.to_string()));
            }
            let mut data = serde_json::Map::new();
            data.insert("byokKeys".to_string(), serde_json::Value::Object(byok));
            Self {
                persisted: Mutex::new(data.clone()),
                data: Mutex::new(data),
                saves: Mutex::new(0),
                fail_save_on: None,
            }
        }

        fn legacy(&self, provider: &str) -> Option<String> {
            legacy_value(&self.data.lock().unwrap(), provider)
        }

        fn persisted_legacy(&self, provider: &str) -> Option<String> {
            legacy_value(&self.persisted.lock().unwrap(), provider)
        }

        fn save_count(&self) -> usize {
            *self.saves.lock().unwrap()
        }
    }

    impl PreferencesStore for MockPreferencesStore {
        fn preferences(&self) -> serde_json::Map<String, serde_json::Value> {
            self.data.lock().unwrap().clone()
        }

        fn set_preferences(&self, raw: serde_json::Map<String, serde_json::Value>) {
            *self.data.lock().unwrap() = raw;
        }

        fn save(&self) -> Result<(), String> {
            let count = {
                let mut saves = self.saves.lock().unwrap();
                *saves += 1;
                *saves
            };
            if self.fail_save_on == Some(count) {
                return Err("mock settings save error".into());
            }
            let snapshot = self.data.lock().unwrap().clone();
            *self.persisted.lock().unwrap() = snapshot;
            Ok(())
        }
    }

    #[test]
    fn byok_clear_success_removes_only_target_and_persists_once() {
        let prefs = MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem"), ("groq", "legacy-groq")]);
        let keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();

        assert!(clear_byok_key_with(&prefs, &keyring, "gemini").is_ok());
        assert_eq!(prefs.legacy("gemini"), None);
        assert_eq!(prefs.legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(prefs.persisted_legacy("gemini"), None);
        assert_eq!(prefs.persisted_legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(keyring.get("gemini").unwrap(), None);
        assert_eq!(prefs.save_count(), 1);
        assert_eq!(keyring.delete_count(), 1);
    }

    #[test]
    fn byok_clear_stops_before_deletion_when_settings_save_fails() {
        let mut prefs = MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem")]);
        prefs.fail_save_on = Some(1);
        let keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();

        let err = clear_byok_key_with(&prefs, &keyring, "gemini").unwrap_err();
        assert!(err.contains("persist settings"), "{err}");
        assert_eq!(keyring.get("gemini").unwrap().as_deref(), Some("stored-gem"));
        assert_eq!(keyring.delete_count(), 0);
        assert_eq!(prefs.legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(prefs.persisted_legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(prefs.save_count(), 1);
    }

    #[test]
    fn byok_clear_restores_legacy_when_credential_deletion_fails() {
        let prefs = MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem"), ("groq", "legacy-groq")]);
        let mut keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();
        keyring.fail_delete = Some("gemini".to_string());

        let err = clear_byok_key_with(&prefs, &keyring, "gemini").unwrap_err();
        assert!(err.contains("delete error"), "{err}");
        assert_eq!(prefs.legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(prefs.legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(prefs.persisted_legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(prefs.persisted_legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(keyring.get("gemini").unwrap().as_deref(), Some("stored-gem"));
        assert_eq!(prefs.save_count(), 2);
    }

    #[test]
    fn byok_clear_reports_rollback_failure_without_secrets() {
        let mut prefs = MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem")]);
        prefs.fail_save_on = Some(2);
        let mut keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();
        keyring.fail_delete = Some("gemini".to_string());

        let err = clear_byok_key_with(&prefs, &keyring, "gemini").unwrap_err();
        assert!(err.contains("delete error"), "{err}");
        assert!(err.contains("rollback persistence failed"), "{err}");
        assert!(!err.contains("succeeded"), "{err}");
        assert!(!err.contains("legacy-gem"));
        assert!(!err.contains("stored-gem"));
        assert_eq!(prefs.legacy("gemini").as_deref(), Some("legacy-gem"));
        // The rollback save failed, so disk still reflects the earlier removal.
        assert_eq!(prefs.persisted_legacy("gemini"), None);
        assert_eq!(prefs.save_count(), 2);
    }

    #[test]
    fn byok_settings_store_filename_matches_frontend_e2e_switch() {
        assert_eq!(settings_store_file_for(false, None), "settings.json");
        assert_eq!(settings_store_file_for(false, Some("0")), "settings.json");
        assert_eq!(settings_store_file_for(false, Some("1")), "settings.e2e.json");
        assert_eq!(settings_store_file_for(true, None), "settings.e2e.json");

        // Frontend STORE_FILE in src/settings.ts is selected by VITE_E2E === "1".
        // Verify the resolver actually used by every app.store(...) call under the
        // current build/runtime configuration, not just the helper's isolated values.
        let frontend_e2e = option_env!("VITE_E2E") == Some("1")
            || std::env::var("VITE_E2E").as_deref() == Ok("1");
        let expected = if cfg!(feature = "webdriver-tests") || frontend_e2e {
            "settings.e2e.json"
        } else {
            "settings.json"
        };
        assert_eq!(settings_store_file(), expected);
    }

    #[test]
    fn redacts_secret_crossing_180_char_boundary_before_truncation() {
        let prefix = "x".repeat(170);
        let secret = "sk-secret-value-crossing-boundary";
        let full = format!("{prefix}{secret} trailing");
        let redacted = redact_secret(&full, secret);
        let truncated: String = redacted.chars().take(180).collect();
        assert!(!truncated.contains("sk-secret"));
        assert!(truncated.ends_with("[REDACTED]"));
    }

    #[test]
    fn byok_store_retrieve_delete_and_validate_provider() {
        let store = MockByokStore::new();
        assert!(validate_byok_provider("ollama").is_err());
        assert!(store_byok_key_with(&store, "gemini", "   ").is_err());
        assert!(store_byok_key_with(&store, "gemini", "test-secret-1").is_ok());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap().as_deref(), Some("test-secret-1"));
        assert!(delete_byok_key_with(&store, "gemini").is_ok());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap(), None);
    }

    #[test]
    fn byok_save_then_clear_does_not_restore_legacy_on_restart() {
        let store = MockByokStore::new();
        store_byok_key_with(&store, "gemini", "saved-cred").unwrap();
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap().as_deref(), Some("saved-cred"));
        assert!(delete_byok_key_with(&store, "gemini").is_ok());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap(), None);

        // Simulate a restart migration with no legacy copy left: the cleared key stays cleared.
        let mut prefs = serde_json::json!({ "byokKeys": {} }).as_object_mut().unwrap().clone();
        assert!(remove_legacy_byok_key_from_prefs(&mut prefs, "gemini").is_none());
        let res = migrate_byok_keys_with(&store, std::collections::HashMap::new());
        assert!(res.migrated.is_empty());
        assert!(res.conflicts.is_empty());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap(), None);
    }

    #[test]
    fn byok_clear_preserves_other_providers_and_rolls_back_on_partial_failure() {
        let mut prefs = serde_json::json!({
            "byokKeys": { "gemini": "legacy-gem", "groq": "legacy-groq", "openrouter": "legacy-or" }
        })
        .as_object_mut()
        .unwrap()
        .clone();

        let removed = remove_legacy_byok_key_from_prefs(&mut prefs, "gemini");
        assert_eq!(removed.as_deref(), Some("legacy-gem"));
        let byok = prefs.get("byokKeys").unwrap().as_object().unwrap();
        assert!(byok.get("gemini").is_none());
        assert_eq!(byok.get("groq").unwrap().as_str(), Some("legacy-groq"));
        assert_eq!(byok.get("openrouter").unwrap().as_str(), Some("legacy-or"));

        // Partial failure: deletion failed, so legacy plaintext is restored.
        restore_legacy_byok_key_to_prefs(&mut prefs, "gemini", removed.unwrap());
        let byok = prefs.get("byokKeys").unwrap().as_object().unwrap();
        assert_eq!(byok.get("gemini").unwrap().as_str(), Some("legacy-gem"));
        assert_eq!(byok.len(), 3);
    }

    #[test]
    fn byok_delete_failure_reports_error() {
        let mut store = MockByokStore::new();
        store.set("gemini", "cred").unwrap();
        store.fail_delete = Some("gemini".to_string());
        assert!(delete_byok_key_with(&store, "gemini").is_err());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap().as_deref(), Some("cred"));
    }

    #[test]
    fn byok_migration_reports_conflict_when_existing_differs() {
        let store = MockByokStore::new();
        store.set("gemini", "existing-cred").unwrap();

        let mut incoming = std::collections::HashMap::new();
        incoming.insert("gemini".to_string(), "different-legacy-cred".to_string());

        let res = migrate_byok_keys_with(&store, incoming);
        assert!(res.migrated.is_empty());
        assert!(res.skipped_existing.is_empty());
        assert_eq!(res.conflicts, vec!["gemini"]);
        assert!(res.failed.is_empty());
        // Existing credential is never overwritten.
        assert_eq!(store.get("gemini").unwrap().as_deref(), Some("existing-cred"));
    }

    #[test]
    fn byok_migration_skips_when_existing_matches_legacy() {
        let store = MockByokStore::new();
        store.set("gemini", "same-cred").unwrap();

        let mut incoming = std::collections::HashMap::new();
        incoming.insert("gemini".to_string(), "same-cred".to_string());

        let res = migrate_byok_keys_with(&store, incoming);
        assert!(res.migrated.is_empty());
        assert_eq!(res.skipped_existing, vec!["gemini"]);
        assert!(res.conflicts.is_empty());
        assert!(res.failed.is_empty());
        assert_eq!(store.get("gemini").unwrap().as_deref(), Some("same-cred"));
    }

    #[test]
    fn byok_migration_preserves_existing_and_reports_partial_failures() {
        let mut store = MockByokStore::new();
        store.set("gemini", "existing-cred").unwrap();
        store.fail_set = Some("openrouter".to_string());

        let mut incoming = std::collections::HashMap::new();
        incoming.insert("gemini".to_string(), "legacy-should-not-overwrite".to_string());
        incoming.insert("groq".to_string(), "legacy-groq-key".to_string());
        incoming.insert("openrouter".to_string(), "legacy-openrouter-key".to_string());

        let res = migrate_byok_keys_with(&store, incoming);
        // gemini differs from the stored credential => explicit conflict, never overwrite.
        assert_eq!(res.conflicts, vec!["gemini"]);
        assert_eq!(res.migrated, vec!["groq"]);
        assert_eq!(res.failed, vec!["openrouter"]);
        assert!(res.skipped_existing.is_empty());
        // Existing credential is never overwritten.
        assert_eq!(store.get("gemini").unwrap().as_deref(), Some("existing-cred"));
        assert_eq!(store.get("groq").unwrap().as_deref(), Some("legacy-groq-key"));
        assert_eq!(store.get("openrouter").unwrap(), None);

        // Repeated migration of same legacy for groq (already stored same? no, different) reports conflict, not overwrite.
        let mut repeat = std::collections::HashMap::new();
        repeat.insert("groq".to_string(), "other-groq".to_string());
        let res2 = migrate_byok_keys_with(&store, repeat);
        assert_eq!(res2.conflicts, vec!["groq"]);
        assert!(res2.migrated.is_empty());
        assert!(res2.skipped_existing.is_empty());
        assert_eq!(store.get("groq").unwrap().as_deref(), Some("legacy-groq-key"));
    }

    #[test]
    fn byok_migration_failure_then_retry_succeeds() {
        let mut store = MockByokStore::new();
        store.fail_set = Some("groq".to_string());

        let mut incoming = std::collections::HashMap::new();
        incoming.insert("groq".to_string(), "legacy-groq-key".to_string());

        let res = migrate_byok_keys_with(&store, incoming.clone());
        assert!(res.migrated.is_empty());
        assert_eq!(res.failed, vec!["groq"]);
        assert_eq!(store.get("groq").unwrap(), None);

        // Retry after failure should succeed and only then be considered migrated.
        store.fail_set = None;
        let res2 = migrate_byok_keys_with(&store, incoming);
        assert_eq!(res2.migrated, vec!["groq"]);
        assert!(res2.failed.is_empty());
        assert_eq!(store.get("groq").unwrap().as_deref(), Some("legacy-groq-key"));
    }

    #[test]
    fn byok_status_reports_unavailable_when_store_read_fails() {
        let mut store = MockByokStore::new();
        store.fail_get = Some("gemini".to_string());

        let gemini = load_byok_key_with(&store, "gemini");
        let groq = load_byok_key_with(&store, "groq");

        assert!(gemini.is_err());
        assert_eq!(groq.unwrap(), None);
    }

    #[test]
    fn redacts_secret_from_error_messages() {
        assert_eq!(
            redact_secret("Upstream rejected key=super-secret-value!", "super-secret-value"),
            "Upstream rejected key=[REDACTED]!"
        );
    }

    #[test]
    fn tool_registry_classifies_all_builtin_tools_and_denies_unknown() {
        assert_eq!(TOOL_REGISTRY.len(), 15);
        assert!(lookup_tool_spec("list_running_apps").is_some());
        assert_eq!(lookup_tool_spec("open_app").map(|s| s.name), Some("open_windows_app"));
        assert_eq!(lookup_tool_spec("close_app").map(|s| s.name), Some("close_windows_app"));
        assert_eq!(lookup_tool_spec("close_windows_app").map(|s| s.risk), Some(RiskLevel::Critical));
        assert_eq!(lookup_tool_spec("read_window_text").map(|s| s.category), Some(ToolCategory::DesktopRead));
        assert_eq!(lookup_tool_spec("unknown_shell_exec"), None);
        assert!(matches!(
            PolicyEngine::evaluate("unknown_shell_exec", &json!({}), true),
            PolicyDecision::Deny(_)
        ));
    }

    #[test]
    fn policy_allows_low_risk_readonly_tools_without_grant() {
        assert_eq!(
            PolicyEngine::evaluate("list_running_apps", &json!({}), false),
            PolicyDecision::Allow
        );
        assert_eq!(
            PolicyEngine::evaluate("get_system_stats", &json!({}), false),
            PolicyDecision::Allow
        );
        assert_eq!(
            PolicyEngine::evaluate("search_workspace", &json!({ "query": "notes" }), false),
            PolicyDecision::Allow
        );
    }

    #[test]
    fn policy_requires_approval_for_medium_high_critical_tools_without_grant() {
        assert!(matches!(
            PolicyEngine::evaluate("open_windows_app", &json!({ "name": "Notepad" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::Medium, .. }
        ));
        assert!(matches!(
            PolicyEngine::evaluate("read_window_text", &json!({ "window_title": "Notepad" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::High, .. }
        ));
        assert!(matches!(
            PolicyEngine::evaluate("move_workspace_file", &json!({ "from": "a.txt", "to": "b.txt" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::High, .. }
        ));
        assert!(matches!(
            PolicyEngine::evaluate("close_windows_app", &json!({ "name": "Notepad" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::Critical, .. }
        ));
    }

    #[test]
    fn policy_allows_high_risk_tool_only_with_valid_grant() {
        assert_eq!(
            PolicyEngine::evaluate("close_windows_app", &json!({ "name": "Notepad" }), true),
            PolicyDecision::Allow
        );
        assert_eq!(
            PolicyEngine::evaluate("move_workspace_file", &json!({ "from": "a.txt", "to": "b.txt" }), true),
            PolicyDecision::Allow
        );
    }

    #[test]
    fn policy_rejects_invalid_args_protected_processes_and_sensitive_windows() {
        assert!(matches!(
            PolicyEngine::evaluate("close_windows_app", &json!({ "name": "a" }), true),
            PolicyDecision::Deny(_)
        ));
        assert!(matches!(
            PolicyEngine::evaluate("close_windows_app", &json!({ "name": "lsass" }), true),
            PolicyDecision::Deny(_)
        ));
        assert!(matches!(
            PolicyEngine::evaluate("close_windows_app", &json!({ "name": "explorer" }), true),
            PolicyDecision::Deny(_)
        ));
        assert!(matches!(
            PolicyEngine::evaluate("read_window_text", &json!({}), true),
            PolicyDecision::Deny(_)
        ));
        assert!(matches!(
            PolicyEngine::evaluate("read_window_text", &json!({ "window_title": "Bitwarden" }), true),
            PolicyDecision::Deny(_)
        ));
        assert!(matches!(
            PolicyEngine::evaluate("read_workspace_text", &json!({ "path": ".env" }), true),
            PolicyDecision::Deny(_)
        ));
    }

    #[test]
    fn canonical_args_hash_is_order_independent_for_object_keys() {
        let a = json!({ "b": 2, "a": { "y": "two", "x": "one" } });
        let b = json!({ "a": { "x": "one", "y": "two" }, "b": 2 });
        assert_eq!(canonical_args_json(&a), canonical_args_json(&b));
        assert_eq!(hash_canonical_args(&a), hash_canonical_args(&b));
        let c = json!({ "a": { "x": "one", "y": "three" }, "b": 2 });
        assert_ne!(hash_canonical_args(&a), hash_canonical_args(&c));
    }

    #[test]
    fn sensitive_workspace_path_blocks_env_keys_git_and_case_variants() {
        assert!(is_sensitive_workspace_rel_path(".env"));
        assert!(is_sensitive_workspace_rel_path(".ENV.Local"));
        assert!(is_sensitive_workspace_rel_path("config/.git/config"));
        assert!(is_sensitive_workspace_rel_path("certs\\server.PEM"));
        assert!(is_sensitive_workspace_rel_path("keys/id_rsa"));
        assert!(is_sensitive_workspace_rel_path("google_credentials.json"));
        assert!(is_sensitive_workspace_rel_path("../outside.txt"));
        assert!(is_sensitive_workspace_rel_path("C:secret.txt"));
        assert!(!is_sensitive_workspace_rel_path("notes/sprint-plan.md"));
    }

    #[test]
    fn execution_manager_enforces_one_time_grant_mismatch_expiry_and_restart() {
        let mgr = ExecutionManager::default();
        let args = json!({ "appKey": "Notepad" });
        mgr.begin_execution("exec-1").unwrap();
        let grant_id = mgr.issue_grant_for_test("exec-1", "close_windows_app", &args, Duration::from_secs(30));

        // Mismatched arguments fail without allowing execution.
        let wrong_hash = hash_canonical_args(&json!({ "appKey": "Calculator" }));
        assert!(mgr.consume_grant(&grant_id, "exec-1", "close_windows_app", &wrong_hash).is_err());

        // First valid consume succeeds; replay fails.
        let grant_id_2 = mgr.issue_grant_for_test("exec-1", "close_windows_app", &args, Duration::from_secs(30));
        let right_hash = hash_canonical_args(&args);
        assert!(mgr.consume_grant(&grant_id_2, "exec-1", "close_windows_app", &right_hash).is_ok());
        assert!(mgr.consume_grant(&grant_id_2, "exec-1", "close_windows_app", &right_hash).is_err());

        // Expired grant is rejected.
        mgr.begin_execution("exec-2").unwrap();
        let expired_id = mgr.issue_grant_for_test("exec-2", "close_windows_app", &args, Duration::from_secs(0));
        std::thread::sleep(Duration::from_millis(5));
        assert!(mgr.consume_grant(&expired_id, "exec-2", "close_windows_app", &right_hash).is_err());

        // Restart fail-closed: new ExecutionManager has no pending grants.
        let fresh_mgr = ExecutionManager::default();
        let fresh_grant = mgr.issue_grant_for_test("exec-1", "close_windows_app", &args, Duration::from_secs(30));
        assert!(fresh_mgr.consume_grant(&fresh_grant, "exec-1", "close_windows_app", &right_hash).is_err());
    }

    #[test]
    fn execution_manager_prevents_duplicate_ids_and_concurrent_replay() {
        let mgr = Arc::new(ExecutionManager::default());
        assert!(mgr.begin_execution("dup-1").is_ok());
        assert!(mgr.begin_execution("dup-1").is_err());

        let args = json!({ "appKey": "Notepad" });
        let grant_id = mgr.issue_grant_for_test("dup-1", "open_windows_app", &args, Duration::from_secs(30));
        let hash = hash_canonical_args(&args);

        let mut handles = Vec::new();
        for _ in 0..4 {
            let m = Arc::clone(&mgr);
            let gid = grant_id.clone();
            let h = hash.clone();
            handles.push(std::thread::spawn(move || {
                m.consume_grant(&gid, "dup-1", "open_windows_app", &h).is_ok()
            }));
        }
        let successes: usize = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count();
        assert_eq!(successes, 1);
    }

    #[test]
    fn execution_manager_cancellation_and_blocking_timeout_work() {
        let mgr = ExecutionManager::with_timeouts(
            Duration::from_millis(30),
            Duration::from_secs(5),
            Duration::from_secs(10),
        );
        mgr.begin_execution("cancel-1").unwrap();
        mgr.cancel_execution(None, "cancel-1").unwrap();
        assert_eq!(mgr.get_state("cancel-1"), Some(ExecutionState::Cancelled));
        assert!(mgr.check_active("cancel-1").is_err());

        let timed_out = tauri::async_runtime::block_on(run_blocking_with_timeout(
            Duration::from_millis(25),
            || {
                std::thread::sleep(Duration::from_millis(120));
                "late"
            },
        ));
        assert!(timed_out.is_err());
    }

    #[test]
    fn process_validation_blocks_ambiguous_empty_and_protected_candidates() {
        assert!(validate_close_candidates("nothing", &[]).is_err());
        assert!(validate_close_candidates(
            "lsass",
            &[ProcessCandidate {
                pid: 4,
                process_name: "lsass".into(),
                window_title: "".into(),
            }]
        )
        .is_err());
        // Ambiguous wildcard matching two different process names is rejected.
        assert!(validate_close_candidates(
            "co",
            &[
                ProcessCandidate {
                    pid: 100,
                    process_name: "Code".into(),
                    window_title: "VS Code".into(),
                },
                ProcessCandidate {
                    pid: 200,
                    process_name: "ControlPanel".into(),
                    window_title: "Control".into(),
                },
            ]
        )
        .is_err());
        // Multiple PIDs of the SAME exact app are allowed.
        assert_eq!(
            validate_close_candidates(
                "notepad",
                &[
                    ProcessCandidate {
                        pid: 10,
                        process_name: "Notepad".into(),
                        window_title: "a.txt".into(),
                    },
                    ProcessCandidate {
                        pid: 11,
                        process_name: "Notepad".into(),
                        window_title: "b.txt".into(),
                    },
                ]
            )
            .unwrap()
            .len(),
            2
        );
    }

    #[test]
    fn sensitive_files_blocked_in_workspace_read_and_move() {
        let root = temp_workspace("sensitive-files");
        std::fs::write(root.join(".env"), "API_KEY=secret").unwrap();
        std::fs::write(root.join("note.txt"), "hello").unwrap();

        assert!(safe_workspace_path(&root, ".env").is_err());
        assert!(safe_workspace_path(&root, ".ENV").is_err());
        assert!(move_workspace_file_inner(&root, ".env", "public.txt").is_err());
        assert!(move_workspace_file_inner(&root, "note.txt", ".env.bak").is_err());
        assert!(safe_workspace_path(&root, "note.txt").is_ok());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tool_registry_includes_external_google_tools_with_policy() {
        let sync_spec = lookup_tool_spec("google_sync_readonly").unwrap();
        assert_eq!(sync_spec.source, ToolSource::External);
        assert_eq!(sync_spec.category, ToolCategory::External);
        assert_eq!(sync_spec.risk, RiskLevel::Low);
        assert_eq!(
            PolicyEngine::evaluate("google_sync_readonly", &json!({}), false),
            PolicyDecision::Allow
        );

        let connect_spec = lookup_tool_spec("google_connect").unwrap();
        assert_eq!(connect_spec.source, ToolSource::External);
        assert!(matches!(
            PolicyEngine::evaluate("google_connect", &json!({ "clientId": "abc.apps.googleusercontent.com" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::Medium, .. }
        ));
        assert!(matches!(
            PolicyEngine::evaluate("google_connect", &json!({ "clientId": "" }), true),
            PolicyDecision::Deny(_)
        ));

        let disconnect_spec = lookup_tool_spec("google_disconnect").unwrap();
        assert_eq!(disconnect_spec.source, ToolSource::External);
        assert!(matches!(
            PolicyEngine::evaluate("google_disconnect", &json!({}), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::High, .. }
        ));
    }

    #[test]
    fn phase4_window_guards_and_log_sanitization_enforce_boundaries() {
        assert!(require_assistant_window("assistant").is_ok());
        assert!(require_assistant_window("main").is_err());
        assert!(require_assistant_window("unknown").is_err());

        let dirty = "line1\nFAKE_LOG_ENTRY\r\n\t\x1b[31mred";
        let clean = sanitize_log_message(dirty);
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\r'));
        assert!(!clean.contains('\x1b'));

        let long = "a".repeat(400);
        assert_eq!(sanitize_log_message(&long).chars().count(), 256);
    }

    #[test]
    fn phase4_tauri_config_and_capabilities_follow_least_privilege() {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf.pointer("/app/withGlobalTauri"), Some(&Value::Bool(false)));
        let csp = conf
            .pointer("/app/security/csp")
            .and_then(Value::as_str)
            .unwrap();
        assert!(csp.contains("script-src 'self';"));
        assert!(!csp.contains("script-src 'self' 'unsafe-inline'"));

        let main_cap: Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert_eq!(main_cap.get("windows"), Some(&json!(["main"])));
        let main_perms = main_cap.get("permissions").and_then(Value::as_array).unwrap();
        assert!(!main_perms.iter().any(|p| p.as_str() == Some("dialog:allow-open")));

        let assistant_cap: Value = serde_json::from_str(include_str!("../capabilities/assistant.json")).unwrap();
        assert_eq!(assistant_cap.get("windows"), Some(&json!(["assistant"])));
        let assistant_perms = assistant_cap.get("permissions").and_then(Value::as_array).unwrap();
        assert!(assistant_perms.iter().any(|p| p.as_str() == Some("dialog:allow-open")));
        assert!(!assistant_perms.iter().any(|p| p.as_str() == Some("autostart:default")));
        assert!(!assistant_perms.iter().any(|p| p.as_str() == Some("global-shortcut:default")));
    }

    #[test]
    fn connected_apps_registry_exposes_metadata_without_raw_secrets() {
        let apps = ConnectedAppsRegistry::list_apps(None);
        assert_eq!(apps.len(), 1);
        let google = &apps[0];
        assert_eq!(google.id, "google");
        assert_eq!(google.scopes, vec!["gmail.readonly", "calendar.readonly"]);
        for tool in &google.tools {
            assert!(lookup_tool_spec(tool).is_some(), "Missing ToolSpec for {tool}");
        }
        assert!(google.credential_ref.starts_with("keyring:"));
        let serialized = serde_json::to_string(google).unwrap();
        assert!(!serialized.contains("access_token"));
        assert!(!serialized.contains("refresh_token"));
        assert!(!serialized.contains("client_secret"));
    }

    #[test]
    fn connected_apps_registry_rejects_unknown_app_and_enforces_window_and_policy() {
        assert!(ConnectedAppsRegistry::get_app("unknown_service", None).is_err());
        assert!(ConnectedAppsRegistry::disconnect_tool_for("unknown_service").is_err());
        assert_eq!(ConnectedAppsRegistry::disconnect_tool_for("google").unwrap(), "google_disconnect");
        assert!(require_assistant_window("main").is_err());
        assert!(matches!(
            PolicyEngine::evaluate("google_disconnect", &json!({ "appId": "google" }), false),
            PolicyDecision::RequireApproval { risk: RiskLevel::High, .. }
        ));
    }

    #[test]
    fn phase6_mcp_policy_and_connected_apps_enforce_permissions_and_approval() {
        let mcp = McpManager::default();
        mcp.upsert_server(McpServerConfig {
            id: "notes-mcp".into(),
            name: "Notes MCP".into(),
            command: "node".into(),
            args: vec!["index.js".into()],
        })
        .unwrap();

        // Disconnected server cannot execute tools.
        assert!(matches!(
            PolicyEngine::evaluate_with_mcp(Some(&mcp), "mcp:notes-mcp:search", &json!({}), true),
            PolicyDecision::Deny(_)
        ));

        // Simulate connected server with one discovered tool.
        let apps = ConnectedAppsRegistry::list_apps(Some(&mcp));
        assert!(apps.iter().any(|a| a.id == "mcp:notes-mcp" && a.state == AppConnectionState::Disconnected));

        // Test PolicyEngine::evaluate_with_mcp via alias & disabled/enabled states using McpManager::load_configs + test helper.
        assert!(PolicyEngine::evaluate_with_mcp(Some(&mcp), "unknown_mcp", &json!({}), true) == PolicyDecision::Deny("Unknown or disallowed tool: unknown_mcp".into()));
    }

    #[test]
    fn milestone_a_window_close_hides_until_shutdown() {
        assert_eq!(decide_window_close("main", false), WindowCloseAction::Hide);
        assert_eq!(decide_window_close("assistant", false), WindowCloseAction::Hide);
        assert_eq!(decide_window_close("main", true), WindowCloseAction::AllowClose);
        assert_eq!(decide_window_close("assistant", true), WindowCloseAction::AllowClose);
    }

    #[test]
    fn milestone_a_runtime_supervisor_manages_pause_workers_and_shutdown() {
        let supervisor = RuntimeSupervisor::default();
        assert!(!supervisor.is_monitoring_paused());
        assert!(!supervisor.is_shutting_down());

        let snap = supervisor.toggle_monitoring_paused(None);
        assert!(snap.monitoring_paused);
        assert!(!snap.shutting_down);

        let snap2 = supervisor.set_monitoring_paused(None, false);
        assert!(!snap2.monitoring_paused);

        let flag = supervisor.shutdown_flag();
        let worker = std::thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        supervisor.register_worker(worker);

        let handles = supervisor.begin_shutdown();
        assert!(supervisor.is_shutting_down());
        assert_eq!(handles.len(), 1);
        for h in handles {
            let _ = h.join();
        }
    }

    #[test]
    fn d2_agent_tool_calls_enforce_policy_and_reject_unknown_tools() {
        tauri::async_runtime::block_on(async {
            let exec_mgr = ExecutionManager::default();
            let agent_rt = agent::AgentRuntime::default();
            let run = agent_rt.begin_run("conversation_fallback", 1_000).unwrap();
            exec_mgr.begin_execution(&run.run_id).unwrap();

            // Unknown tool must be rejected by PolicyEngine even when called from AgentRuntime flow.
            let unknown_res = run_authorized_tool(
                None,
                &exec_mgr,
                None,
                &run.run_id,
                "arbitrary_shell_exec",
                &json!({}),
                None,
                false,
            )
            .await;
            assert!(unknown_res.is_err());

            // High-risk tool without ApprovalGrant must be rejected.
            let unapproved_res = run_authorized_tool(
                None,
                &exec_mgr,
                None,
                &run.run_id,
                "close_windows_app",
                &json!({ "name": "Notepad" }),
                None,
                false,
            )
            .await;
            assert!(unapproved_res.is_err());

            // Cancellation propagates to both AgentRuntime and ExecutionManager without affecting future runs.
            let flag = agent_rt.run_cancel_signal(&run.run_id).unwrap();
            agent_rt.cancel_run(&run.run_id, 1_010).unwrap();
            exec_mgr.cancel_execution(None, &run.run_id).unwrap();
            assert!(flag.is_cancelled());
            assert!(exec_mgr.check_active(&run.run_id).is_err());

            let next_run = agent_rt.begin_run("conversation_fallback", 1_020).unwrap();
            let next_flag = agent_rt.run_cancel_signal(&next_run.run_id).unwrap();
            assert!(!next_flag.is_cancelled());
            assert!(agent_rt.cancel_run("stale_run_id", 1_025).is_err());
            assert!(!next_flag.is_cancelled());
        });
    }

    #[test]
    fn d3_goal_tool_steps_enforce_policy_approval_and_audit() {
        tauri::async_runtime::block_on(async {
            let mcp_mgr = McpManager::default();
            let avail = available_goal_tools(&mcp_mgr);
            assert!(avail.contains("close_windows_app"));
            assert!(!avail.contains("arbitrary_shell"));

            // Planner must reject unknown tools and mark high-risk tools as requires_approval.
            let bad = vec![goals::ProposedPlanStep {
                title: "Bad".into(),
                kind: "tool_action".into(),
                tool_name: Some("arbitrary_shell".into()),
                tool_args: None,
                expected_outcome: None,
            }];
            assert!(Planner::validate_plan_proposals(bad, &avail, &|t| goal_tool_requires_approval(&mcp_mgr, t)).is_err());

            let close_plan = Planner::validate_plan_proposals(
                vec![goals::ProposedPlanStep {
                    title: "Close Notepad".into(),
                    kind: "tool_action".into(),
                    tool_name: Some("close_windows_app".into()),
                    tool_args: Some(json!({ "appKey": "Notepad" })),
                    expected_outcome: Some("Closed".into()),
                }],
                &avail,
                &|t| goal_tool_requires_approval(&mcp_mgr, t),
            )
            .unwrap();
            assert!(close_plan[0].requires_approval);

            // Executing tool step without ApprovalGrant must fail PolicyEngine and record audit.
            let exec_mgr = ExecutionManager::default();
            let res = run_authorized_tool(
                None,
                &exec_mgr,
                None,
                "grun_test_0",
                "close_windows_app",
                &json!({ "appKey": "Notepad" }),
                None,
                true,
            )
            .await;
            assert!(res.is_err());

            // AuditStore records goal lifecycle events safely.
            let audit = AuditStore::default();
            audit.record_event("grun_test_0", "goal_step_awaiting_approval", "goal_runner", "step_1", "awaiting_approval", None);
            assert_eq!(audit.list_records(5).len(), 1);
        });
    }

    #[test]
    fn d3_1_goal_step_grant_binding_rejection_and_failure_transitions() {
        tauri::async_runtime::block_on(async {
            let exec_mgr = ExecutionManager::default();
            let mcp_mgr = McpManager::default();
            let args = json!({ "appKey": "Notepad" });

            // 1. Policy denial (protected process) is rejected before grant issuance.
            exec_mgr.begin_execution("gexec_deny").unwrap();
            let denied = exec_mgr.issue_goal_step_grant(
                None,
                Some(&mcp_mgr),
                "gexec_deny",
                "close_windows_app",
                &json!({ "appKey": "explorer" }),
            );
            assert!(denied.is_err());

            // 2. Explicit goal step approval issues a one-time grant bound to (execution_id, tool_name, args_hash).
            exec_mgr.begin_execution("gexec_ok").unwrap();
            let aid = exec_mgr
                .issue_goal_step_grant(None, Some(&mcp_mgr), "gexec_ok", "close_windows_app", &args)
                .unwrap()
                .expect("high-risk tool must issue an ApprovalGrant");

            // Mismatched execution_id, tool_name, or args_hash must be rejected without consuming the valid grant?
            // Note: consume_grant removes by approval_id, so test mismatched cases with separate grants.
            exec_mgr.begin_execution("gexec_bad_exec").unwrap();
            let aid_exec = exec_mgr
                .issue_goal_step_grant(None, Some(&mcp_mgr), "gexec_bad_exec", "close_windows_app", &args)
                .unwrap()
                .unwrap();
            assert!(exec_mgr
                .authorize_tool_call(None, "gexec_ok", "close_windows_app", &args, Some(&aid_exec))
                .await
                .is_err());

            exec_mgr.begin_execution("gexec_bad_args").unwrap();
            let aid_args = exec_mgr
                .issue_goal_step_grant(None, Some(&mcp_mgr), "gexec_bad_args", "close_windows_app", &args)
                .unwrap()
                .unwrap();
            assert!(exec_mgr
                .authorize_tool_call(
                    None,
                    "gexec_bad_args",
                    "close_windows_app",
                    &json!({ "appKey": "Calc" }),
                    Some(&aid_args),
                )
                .await
                .is_err());

            // Valid grant succeeds once (no second interactive prompt) and rejects duplicate replay.
            assert!(exec_mgr
                .authorize_tool_call(None, "gexec_ok", "close_windows_app", &args, Some(&aid))
                .await
                .is_ok());
            assert!(exec_mgr
                .authorize_tool_call(None, "gexec_ok", "close_windows_app", &args, Some(&aid))
                .await
                .is_err());

            // 3. Failure & cancellation transitions never leave step stuck in WaitingForApproval.
            let gstore = GoalStore::default();
            let g = gstore.create_goal("Close Notepad".into(), 100).unwrap();
            let steps = Planner::validate_plan_proposals(
                vec![goals::ProposedPlanStep {
                    title: "Close Notepad".into(),
                    kind: "tool_action".into(),
                    tool_name: Some("close_windows_app".into()),
                    tool_args: Some(args),
                    expected_outcome: None,
                }],
                &available_goal_tools(&mcp_mgr),
                &|t| goal_tool_requires_approval(&mcp_mgr, t),
            )
            .unwrap();
            let step_id = steps[0].id.clone();
            gstore.set_planned(&g.id, steps, 101).unwrap();
            gstore.mark_ready(&g.id, 102).unwrap();
            gstore.begin_goal_run(&g.id, "grun_1", 103).unwrap();
            gstore
                .update_step_for_run(&g.id, "grun_1", 0, GoalStepStatus::WaitingForApproval, None, None, 104)
                .unwrap();
            let failed = gstore
                .fail_waiting_step(&g.id, &step_id, "Policy denied".into(), 105)
                .unwrap();
            assert_eq!(failed.status, GoalStatus::Failed);
            assert_eq!(failed.steps[0].status, GoalStepStatus::Failed);

            // Retry brings it back to WaitingForApproval, then cancel transitions cleanly to Cancelled.
            gstore.prepare_retry_step(&g.id, &step_id, 106).unwrap();
            let cancelled = gstore
                .cancel_waiting_step(&g.id, &step_id, "Cancelled".into(), 107)
                .unwrap();
            assert_eq!(cancelled.status, GoalStatus::Cancelled);
            assert_eq!(cancelled.steps[0].status, GoalStepStatus::Cancelled);
        });
    }

    #[test]
    fn check_blender_env_detects_local_install_mcp_binary_and_addon_without_spawning() {
        let root = temp_workspace("blender-env");
        let pf = root.join("ProgramFiles");
        let blender_dir = pf.join("Blender Foundation").join("Blender 5.3");
        std::fs::create_dir_all(&blender_dir).unwrap();
        std::fs::write(blender_dir.join("blender.exe"), b"").unwrap();
        std::fs::write(blender_dir.join("readme.html"), b"<h1>Blender 5.3.1</h1>").unwrap();

        let local_app = root.join("LocalAppData");
        let uv_bin = local_app.join("uv").join("bin");
        std::fs::create_dir_all(&uv_bin).unwrap();
        let mcp_exe_name = if cfg!(windows) { "mcp-for-blender.exe" } else { "mcp-for-blender" };
        let mcp_exe = uv_bin.join(mcp_exe_name);
        std::fs::write(&mcp_exe, b"").unwrap();

        let app_data = root.join("AppData");
        let addons = app_data
            .join("Blender Foundation")
            .join("Blender")
            .join("5.3")
            .join("scripts")
            .join("addons");
        std::fs::create_dir_all(&addons).unwrap();
        std::fs::write(addons.join("blender_mcp.py"), b"# addon").unwrap();

        let detected = detect_blender_env_with(
            &[pf],
            Some(&local_app),
            Some(&app_data),
            None,
            None,
        );
        assert!(detected.blender_installed);
        assert_eq!(detected.blender_version.as_deref(), Some("5.3.1"));
        assert!(detected.blender_path.as_deref().unwrap().ends_with("blender.exe"));
        assert_eq!(detected.mcp_command, strip_verbatim_prefix(&mcp_exe));
        assert_eq!(detected.mcp_args, vec!["--host", "127.0.0.1"]);
        assert!(detected.addon_installed);

        // Fallback when nothing exists uses uvx + mcp-for-blender.
        let empty = temp_workspace("blender-env-empty");
        let fallback = detect_blender_env_with(&[empty.clone()], Some(&empty), Some(&empty), None, None);
        assert!(!fallback.blender_installed);
        assert_eq!(fallback.blender_path, None);
        assert_eq!(fallback.blender_version, None);
        assert_eq!(fallback.mcp_command, "uvx");
        assert_eq!(fallback.mcp_args, vec!["mcp-for-blender", "--host", "127.0.0.1"]);
        assert!(!fallback.addon_installed);

        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(empty);
    }
}
