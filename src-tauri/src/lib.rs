mod google_oauth;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AiChatPayload {
    provider: String,
    model: String,
    ollama_url: Option<String>,
    system_prompt: Option<String>,
    messages: Vec<AiMessage>,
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
            Err(_) => {
                Err("Could not remove credential from Windows Credential Manager".to_string())
            }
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

fn store_byok_key_with<S: ByokStore>(
    store: &S,
    provider: &str,
    api_key: &str,
) -> Result<(), String> {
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

#[tauri::command]
fn set_byok_key(app: AppHandle, provider: String, api_key: String) -> Result<(), String> {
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

fn remove_legacy_byok_key_from_prefs(
    raw: &mut serde_json::Map<String, serde_json::Value>,
    provider: &str,
) -> Option<String> {
    let Some(mut byok) = raw.get("byokKeys").and_then(|v| v.as_object().cloned()) else {
        return None;
    };
    let removed = byok
        .remove(provider)
        .and_then(|v| v.as_str().map(|s| s.to_string()));
    if removed.is_some() {
        if byok.is_empty() {
            raw.remove("byokKeys");
        } else {
            raw.insert("byokKeys".to_string(), serde_json::Value::Object(byok));
        }
    }
    removed
}

fn restore_legacy_byok_key_to_prefs(
    raw: &mut serde_json::Map<String, serde_json::Value>,
    provider: &str,
    value: String,
) {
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
            return Err(format!(
                "Could not persist settings while clearing pending legacy key: {err}"
            ));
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
fn delete_byok_key(app: AppHandle, provider: String) -> Result<(), String> {
    let id = validate_byok_provider(&provider)?;
    let store = app
        .store(settings_store_file())
        .map_err(|_| "Could not open settings store.".to_string())?;
    clear_byok_key_with(store.as_ref(), &KeyringByokStore, id)
}

#[tauri::command]
fn dismiss_legacy_byok_key(app: AppHandle, provider: String) -> Result<(), String> {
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
        store.save().map_err(|_| {
            "Could not persist settings while removing pending legacy key.".to_string()
        })?;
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
    let parsed = url::Url::parse(candidate).map_err(|_| "Invalid Ollama URL format".to_string())?;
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
    if relative.is_empty() || Path::new(relative).is_absolute() {
        return Err("Choose a file inside the selected workspace".into());
    }
    let candidate = root.join(relative);
    let resolved = candidate
        .canonicalize()
        .map_err(|_| "That path is no longer available".to_string())?;
    if !resolved.starts_with(root) {
        return Err("The path is outside the selected workspace".into());
    }
    Ok(resolved)
}

fn move_workspace_file_inner(root: &Path, from: &str, to: &str) -> Result<(), String> {
    let source = safe_workspace_path(root, from)?;
    if !source.is_file() {
        return Err("Only files can be moved or renamed".into());
    }
    let trimmed_to = to.trim();
    if trimmed_to.is_empty() || Path::new(trimmed_to).is_absolute() {
        return Err("Enter a destination inside the selected folder".into());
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

#[tauri::command]
fn open_file_manager() -> Result<(), String> {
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

#[tauri::command]
fn open_task_manager() -> Result<(), String> {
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

#[tauri::command]
fn close_task_manager() -> Result<(), String> {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "$procs = Get-Process -Name Taskmgr -ErrorAction SilentlyContinue; if (-not $procs) { Write-Output 'NOT_RUNNING'; exit 0 }; $closed = $false; foreach ($p in $procs) { if ($p.CloseMainWindow()) { $closed = $true } }; if (-not $closed) { Stop-Process -Name Taskmgr -Force -ErrorAction Stop }; Write-Output 'CLOSED'",
            ])
            .output()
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
        Err("Task Manager is only supported on Windows".into())
    }
}

fn is_protected_process(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "system"
            | "idle"
            | "smss"
            | "csrss"
            | "wininit"
            | "services"
            | "lsass"
            | "lsaiso"
            | "winlogon"
            | "dwm"
            | "svchost"
            | "explorer"
            | "sihost"
            | "fontdrvhost"
            | "audiodg"
            | "conhost"
            | "ctfmon"
            | "dllhost"
            | "runtimebroker"
            | "searchhost"
            | "shellexperiencehost"
            | "startmenuexperiencehost"
            | "taskhostw"
            | "textinputhost"
            | "wudfhost"
            | "msedgewebview2"
            | "ollama"
            | "terminal-buddy"
            | "terminal_buddy"
    )
}

#[tauri::command]
async fn open_windows_app(app_key: String) -> Result<String, String> {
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
        let output = tauri::async_runtime::spawn_blocking(move || {
            let script = format!(
                "$q = '{safe_q}'; $apps = Get-StartApps | Where-Object {{ $_.Name -like \"*$q*\" }}; if (-not $apps) {{ Write-Output 'NOT_FOUND'; exit 0 }}; $exact = $apps | Where-Object {{ $_.Name -ieq $q }} | Select-Object -First 1; $pick = if ($exact) {{ $exact }} else {{ $apps | Select-Object -First 1 }}; Start-Process explorer.exe -ArgumentList \"shell:AppsFolder\\$($pick.AppID)\"; Write-Output \"OPENED:$($pick.Name)\""
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not search installed apps: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if let Some(name) = stdout.strip_prefix("OPENED:") {
            return Ok(format!("Opened {name}."));
        }
        if stdout.contains("NOT_FOUND") {
            return Err(format!(
                "Could not find an installed app matching “{query}”."
            ));
        }
        Err(format!("Could not launch “{query}”."))
    }
    #[cfg(not(windows))]
    {
        let _ = app_key;
        Err("App launcher is only supported on Windows".into())
    }
}

#[tauri::command]
async fn close_windows_app(app_key: String) -> Result<String, String> {
    #[cfg(windows)]
    {
        let query = sanitize_query(&app_key, 60);
        if query.len() < 2 {
            return Err("Provide at least 2 characters for the app name to close.".into());
        }
        let lowered = query.to_ascii_lowercase();
        let search_term = match lowered.as_str() {
            "task manager" | "taskmgr" | "task manger" => "taskmgr".to_string(),
            "camera" => "camera".to_string(),
            "calculator" | "calc" => "calculator".to_string(),
            "file manager" | "file explorer" => {
                return Err("File Explorer shares the Windows desktop shell process, so I won’t force-close it.".into());
            }
            _ => query.clone(),
        };
        if is_protected_process(&search_term) {
            return Err(format!(
                "“{query}” is a protected system process and will not be closed."
            ));
        }

        let safe_q = search_term.replace('\'', "''");
        let output = tauri::async_runtime::spawn_blocking(move || {
            let script = format!(
                "$q = '{safe_q}'; $blocked = @('system','idle','smss','csrss','wininit','services','lsass','winlogon','dwm','svchost','explorer','sihost','fontdrvhost','terminal-buddy','terminal_buddy'); $procs = Get-Process | Where-Object {{ ($_.ProcessName -like \"*$q*\" -or $_.MainWindowTitle -like \"*$q*\") -and ($blocked -notcontains $_.ProcessName.ToLower()) }}; if (-not $procs) {{ Write-Output 'NOT_RUNNING'; exit 0 }}; $names = @(); foreach ($p in $procs) {{ $names += $p.ProcessName; if (-not $p.CloseMainWindow()) {{ Stop-Process -Id $p.Id -Force -ErrorAction Stop }} }}; Write-Output \"CLOSED:$(($names | Sort-Object -Unique) -join ', ')\""
            );
            std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &script])
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not close {query}: {e}"))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if stdout.contains("NOT_RUNNING") {
            return Err(format!("No running app matched “{query}”."));
        }
        if let Some(names) = stdout.strip_prefix("CLOSED:") {
            return Ok(format!("Closed {names}."));
        }
        Err(format!(
            "Windows blocked closing “{query}” (it may require administrator privileges)."
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = app_key;
        Err("App closing is only supported on Windows".into())
    }
}

#[tauri::command]
async fn read_window_text(window_title: Option<String>) -> Result<String, String> {
    #[cfg(windows)]
    {
        let query = sanitize_query(window_title.as_deref().unwrap_or(""), 60);
        let safe_q = query.replace('\'', "''");
        let output = tauri::async_runtime::spawn_blocking(move || {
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
  if ($q -eq '' -or $name -like "*$q*") {{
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
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not read window content: {e}"))?;

        let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if text == "WINDOW_NOT_FOUND" || text.is_empty() {
            return Err(if query.is_empty() {
                "No readable desktop window was found.".into()
            } else {
                format!("No open window matched “{query}”.")
            });
        }
        Ok(text.chars().take(2400).collect())
    }
    #[cfg(not(windows))]
    {
        let _ = window_title;
        Err("Window reading is only supported on Windows".into())
    }
}

async fn execute_os_tool(name: &str, args: &Value) -> String {
    match name {
        "open_app" => {
            let app = args.get("name").and_then(Value::as_str).unwrap_or("");
            match open_windows_app(app.to_string()).await {
                Ok(msg) => msg,
                Err(err) => format!("ERROR: {err}"),
            }
        }
        "close_app" => {
            let app = args.get("name").and_then(Value::as_str).unwrap_or("");
            match close_windows_app(app.to_string()).await {
                Ok(msg) => msg,
                Err(err) => format!("ERROR: {err}"),
            }
        }
        "list_running_apps" => match list_running_apps().await {
            Ok(list) if !list.is_empty() => format!("Open windows: {}", list.join(" | ")),
            Ok(_) => "No visible desktop windows found.".into(),
            Err(err) => format!("ERROR: {err}"),
        },
        "read_window_text" => {
            let title = args
                .get("window_title")
                .and_then(Value::as_str)
                .map(str::to_string);
            match read_window_text(title).await {
                Ok(text) => text,
                Err(err) => format!("ERROR: {err}"),
            }
        }
        "get_system_stats" => match get_system_stats().await {
            Ok(stats) => stats,
            Err(err) => format!("ERROR: {err}"),
        },
        other => format!("ERROR: Unknown tool '{other}'"),
    }
}

#[tauri::command]
async fn ollama_tool_chat(payload: AiChatPayload) -> Result<AiChatResponse, String> {
    let base = validate_ollama_url(payload.ollama_url.as_deref())?;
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
                "description": "Read visible UI text inside an open Windows application window (read-only) to inspect its contents, status, or settings.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "window_title": { "type": "string", "description": "Optional partial window title (e.g. Settings, Notepad). Omit to read the top desktop window." }
                    }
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

    let mut msgs = vec![json!({ "role": "system", "content": system })];
    for m in payload.messages {
        msgs.push(json!({ "role": m.role, "content": m.content }));
    }

    for _round in 0..3 {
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
            .map_err(|_| {
                "Could not reach local Ollama. Start Ollama or switch to Local Mode.".to_string()
            })?;
        if !resp.status().is_success() {
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            return Err(format!(
                "Ollama returned {status}: {}",
                text.chars().take(180).collect::<String>()
            ));
        }
        let data: Value = resp
            .json()
            .await
            .map_err(|e| format!("Invalid Ollama response: {e}"))?;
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
                model: payload.model,
            });
        }

        msgs.push(message);
        for call in tool_calls {
            let fname = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let args = call
                .pointer("/function/arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            log::info!(target: "terminal_buddy", "ollama_tool_call name={fname}");
            let result = execute_os_tool(fname, &args).await;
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
        model: payload.model,
    })
}

#[tauri::command]
async fn list_running_apps() -> Result<Vec<String>, String> {
    #[cfg(windows)]
    {
        let output = tauri::async_runtime::spawn_blocking(|| {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "Get-Process | Where-Object { $_.MainWindowTitle -ne '' } | Select-Object -ExpandProperty MainWindowTitle | Sort-Object -Unique | Select-Object -First 20",
                ])
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Could not list running apps: {e}"))?;
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect())
    }
    #[cfg(not(windows))]
    {
        Ok(vec![])
    }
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

#[tauri::command]
async fn get_system_stats() -> Result<String, String> {
    #[cfg(windows)]
    {
        let output = tauri::async_runtime::spawn_blocking(|| {
            std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    "$cpu = (Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average; $os = Get-CimInstance Win32_OperatingSystem; $tot = [math]::Round($os.TotalVisibleMemorySize/1MB,1); $free = [math]::Round($os.FreePhysicalMemory/1MB,1); $used = [math]::Round($tot - $free,1); Write-Output \"CPU: $([math]::Round($cpu))% | RAM: $used / $tot GB ($free GB free)\"",
                ])
                .output()
        })
        .await
        .map_err(|e| e.to_string())?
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
        Err("System stats are only supported on Windows".into())
    }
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
    path: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<String, String> {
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
    relative: Option<String>,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<Vec<WorkspaceEntry>, String> {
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
        entries.push(WorkspaceEntry {
            path: rel.to_string_lossy().replace('\\', "/"),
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
        "txt"
            | "md"
            | "markdown"
            | "json"
            | "csv"
            | "log"
            | "html"
            | "xml"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "css"
            | "py"
    )
}

#[tauri::command]
fn read_workspace_text(
    path: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<String, String> {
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
    query: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<Vec<WorkspaceEntry>, String> {
    let root = workspace_root(&state)?;
    let term = query.trim().to_lowercase();
    if term.is_empty() {
        return Err("Enter a search term".into());
    }
    let mut pending = vec![(root.clone(), 0usize)];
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
            if kind.is_dir() {
                pending.push((path.clone(), depth + 1));
                continue;
            }
            let name_match = item
                .file_name()
                .to_string_lossy()
                .to_lowercase()
                .contains(&term);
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
                let Ok(rel) = path.strip_prefix(&root) else {
                    continue;
                };
                found.push(WorkspaceEntry {
                    path: rel.to_string_lossy().replace('\\', "/"),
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
fn move_workspace_file(
    from: String,
    to: String,
    state: tauri::State<'_, WorkspaceRoot>,
) -> Result<(), String> {
    let root = workspace_root(&state)?;
    move_workspace_file_inner(&root, &from, &to)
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
                .map_err(|_| {
                    "Could not reach local Ollama. Start Ollama or switch to Local Mode."
                        .to_string()
                })?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(format!(
                    "Ollama returned {status}: {}",
                    text.chars().take(180).collect::<String>()
                ));
            }
            let data: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid Ollama response: {e}"))?;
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
            let key = load_byok_key_with(&KeyringByokStore, "gemini")?.ok_or_else(|| {
                "Add your free Gemini AI Studio API key in AI & Cost settings.".to_string()
            })?;
            let model = if payload.model.trim().is_empty() {
                "gemini-2.0-flash"
            } else {
                payload.model.trim()
            };
            let contents: Vec<Value> = payload
                .messages
                .into_iter()
                .map(|m| {
                    let role = if m.role == "assistant" {
                        "model"
                    } else {
                        "user"
                    };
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
                .map_err(|e| {
                    format!(
                        "Could not reach Gemini API: {}",
                        redact_secret(&e.to_string(), &key)
                    )
                })?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                let redacted = redact_secret(&text, &key);
                let safe: String = redacted.chars().take(180).collect();
                return Err(format!("Gemini returned {status}: {safe}"));
            }
            let data: Value = resp.json().await.map_err(|e| {
                format!(
                    "Invalid Gemini response: {}",
                    redact_secret(&e.to_string(), &key)
                )
            })?;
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
            let key =
                load_byok_key_with(&KeyringByokStore, &payload.provider)?.ok_or_else(|| {
                    format!(
                        "Add your free {} API key in AI & Cost settings.",
                        payload.provider
                    )
                })?;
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
            let resp = req.send().await.map_err(|e| {
                format!(
                    "Could not reach {} API: {}",
                    payload.provider,
                    redact_secret(&e.to_string(), &key)
                )
            })?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                let redacted = redact_secret(&text, &key);
                let safe: String = redacted.chars().take(180).collect();
                return Err(format!("{} returned {status}: {safe}", payload.provider));
            }
            let data: Value = resp.json().await.map_err(|e| {
                format!(
                    "Invalid API response: {}",
                    redact_secret(&e.to_string(), &key)
                )
            })?;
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
    log::info!(target: "terminal_buddy", "{}", message);
}

#[tauri::command]
fn hide_companion(window: WebviewWindow) {
    log::info!(target: "terminal_buddy", "window_hide");
    let _ = window.hide();
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    log::info!(target: "terminal_buddy", "app_quit");
    app.exit(0);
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
    let handler = |app: &AppHandle,
                   _shortcut: &Shortcut,
                   event: tauri_plugin_global_shortcut::ShortcutEvent| {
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
            google_oauth::google_status,
            google_oauth::google_connect,
            google_oauth::google_disconnect,
            google_oauth::google_sync_readonly,
            set_byok_key,
            has_byok_keys,
            delete_byok_key,
            dismiss_legacy_byok_key,
            migrate_byok_keys
        ])
        .on_window_event(|window, event| {
            if window.label() == "assistant" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                    show_pet(window.app_handle());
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

            let show = MenuItem::with_id(app, "show", "Show mini", true, None::<&str>)?;
            let pets = MenuItem::with_id(app, "pets", "Mini & Pets", true, None::<&str>)?;
            let hide = MenuItem::with_id(app, "hide", "Hide mini", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show, &pets, &hide, &quit])?;

            let mut tray = TrayIconBuilder::with_id("terminal-buddy")
                .tooltip("Terminal Buddy")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id().as_ref() {
                    "show" => show_pet(app),
                    "pets" => {
                        let _ = open_assistant_tab(app.clone(), Some("pets".to_string()));
                    }
                    "hide" => {
                        log::info!(target: "terminal_buddy", "tray_hide");
                        if let Some(window) = app.get_webview_window("main") {
                            let _ = window.hide();
                        }
                    }
                    "quit" => {
                        log::info!(target: "terminal_buddy", "tray_quit");
                        app.exit(0)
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
                        toggle_pet_focus(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
                tray = tray.icon(icon);
            }
            tray.build(app)?;

            // Poll cursor bounds at ~15 Hz to toggle transparent-margin click-through
            // without SetWindowRgn (which breaks Windows 11 DWM glass).
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let mut last_ignore: Option<bool> = None;
                loop {
                    std::thread::sleep(Duration::from_millis(65));
                    let Some(win) = handle.get_webview_window("main") else {
                        continue;
                    };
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
        assert_eq!(
            sanitize_query("Chrome; calc.exe $(whoami) *", 60),
            "Chrome calc.exe whoami"
        );
        assert_eq!(sanitize_query("'*?`|\n\r", 60), "");
        assert_eq!(
            sanitize_query("Visual Studio Code", 60),
            "Visual Studio Code"
        );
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
            self.entries
                .lock()
                .unwrap()
                .insert(provider.to_string(), secret.to_string());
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

    fn legacy_value(
        raw: &serde_json::Map<String, serde_json::Value>,
        provider: &str,
    ) -> Option<String> {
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
                byok.insert(
                    provider.to_string(),
                    serde_json::Value::String(value.to_string()),
                );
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
        let prefs =
            MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem"), ("groq", "legacy-groq")]);
        let keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();

        assert!(clear_byok_key_with(&prefs, &keyring, "gemini").is_ok());
        assert_eq!(prefs.legacy("gemini"), None);
        assert_eq!(prefs.legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(prefs.persisted_legacy("gemini"), None);
        assert_eq!(
            prefs.persisted_legacy("groq").as_deref(),
            Some("legacy-groq")
        );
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
        assert_eq!(
            keyring.get("gemini").unwrap().as_deref(),
            Some("stored-gem")
        );
        assert_eq!(keyring.delete_count(), 0);
        assert_eq!(prefs.legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(
            prefs.persisted_legacy("gemini").as_deref(),
            Some("legacy-gem")
        );
        assert_eq!(prefs.save_count(), 1);
    }

    #[test]
    fn byok_clear_restores_legacy_when_credential_deletion_fails() {
        let prefs =
            MockPreferencesStore::with_legacy(&[("gemini", "legacy-gem"), ("groq", "legacy-groq")]);
        let mut keyring = MockByokStore::new();
        keyring.set("gemini", "stored-gem").unwrap();
        keyring.fail_delete = Some("gemini".to_string());

        let err = clear_byok_key_with(&prefs, &keyring, "gemini").unwrap_err();
        assert!(err.contains("delete error"), "{err}");
        assert_eq!(prefs.legacy("gemini").as_deref(), Some("legacy-gem"));
        assert_eq!(prefs.legacy("groq").as_deref(), Some("legacy-groq"));
        assert_eq!(
            prefs.persisted_legacy("gemini").as_deref(),
            Some("legacy-gem")
        );
        assert_eq!(
            prefs.persisted_legacy("groq").as_deref(),
            Some("legacy-groq")
        );
        assert_eq!(
            keyring.get("gemini").unwrap().as_deref(),
            Some("stored-gem")
        );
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
        assert_eq!(
            settings_store_file_for(false, Some("1")),
            "settings.e2e.json"
        );
        assert_eq!(settings_store_file_for(true, None), "settings.e2e.json");

        // Frontend STORE_FILE in src/settings.ts is selected by VITE_E2E === "1".
        // Verify the resolver actually used by every app.store(...) call under the
        // current build/runtime configuration, not just the helper's isolated values.
        let frontend_e2e =
            option_env!("VITE_E2E") == Some("1") || std::env::var("VITE_E2E").as_deref() == Ok("1");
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
        assert_eq!(
            load_byok_key_with(&store, "gemini").unwrap().as_deref(),
            Some("test-secret-1")
        );
        assert!(delete_byok_key_with(&store, "gemini").is_ok());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap(), None);
    }

    #[test]
    fn byok_save_then_clear_does_not_restore_legacy_on_restart() {
        let store = MockByokStore::new();
        store_byok_key_with(&store, "gemini", "saved-cred").unwrap();
        assert_eq!(
            load_byok_key_with(&store, "gemini").unwrap().as_deref(),
            Some("saved-cred")
        );
        assert!(delete_byok_key_with(&store, "gemini").is_ok());
        assert_eq!(load_byok_key_with(&store, "gemini").unwrap(), None);

        // Simulate a restart migration with no legacy copy left: the cleared key stays cleared.
        let mut prefs = serde_json::json!({ "byokKeys": {} })
            .as_object_mut()
            .unwrap()
            .clone();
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
        assert_eq!(
            load_byok_key_with(&store, "gemini").unwrap().as_deref(),
            Some("cred")
        );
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
        assert_eq!(
            store.get("gemini").unwrap().as_deref(),
            Some("existing-cred")
        );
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
        incoming.insert(
            "gemini".to_string(),
            "legacy-should-not-overwrite".to_string(),
        );
        incoming.insert("groq".to_string(), "legacy-groq-key".to_string());
        incoming.insert(
            "openrouter".to_string(),
            "legacy-openrouter-key".to_string(),
        );

        let res = migrate_byok_keys_with(&store, incoming);
        // gemini differs from the stored credential => explicit conflict, never overwrite.
        assert_eq!(res.conflicts, vec!["gemini"]);
        assert_eq!(res.migrated, vec!["groq"]);
        assert_eq!(res.failed, vec!["openrouter"]);
        assert!(res.skipped_existing.is_empty());
        // Existing credential is never overwritten.
        assert_eq!(
            store.get("gemini").unwrap().as_deref(),
            Some("existing-cred")
        );
        assert_eq!(
            store.get("groq").unwrap().as_deref(),
            Some("legacy-groq-key")
        );
        assert_eq!(store.get("openrouter").unwrap(), None);

        // Repeated migration of same legacy for groq (already stored same? no, different) reports conflict, not overwrite.
        let mut repeat = std::collections::HashMap::new();
        repeat.insert("groq".to_string(), "other-groq".to_string());
        let res2 = migrate_byok_keys_with(&store, repeat);
        assert_eq!(res2.conflicts, vec!["groq"]);
        assert!(res2.migrated.is_empty());
        assert!(res2.skipped_existing.is_empty());
        assert_eq!(
            store.get("groq").unwrap().as_deref(),
            Some("legacy-groq-key")
        );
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
        assert_eq!(
            store.get("groq").unwrap().as_deref(),
            Some("legacy-groq-key")
        );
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
            redact_secret(
                "Upstream rejected key=super-secret-value!",
                "super-secret-value"
            ),
            "Upstream rejected key=[REDACTED]!"
        );
    }
}
