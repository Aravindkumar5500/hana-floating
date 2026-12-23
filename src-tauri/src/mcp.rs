use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpRiskLevel {
    Medium,
    High,
    Critical,
}

impl Default for McpRiskLevel {
    fn default() -> Self {
        Self::High
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpServerConfig {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub enabled: bool,
    pub risk: McpRiskLevel,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpServerView {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub state: String,
    pub error: Option<String>,
    pub tools: Vec<McpToolInfo>,
}

struct LiveMcpProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: Option<BufReader<ChildStdout>>,
}

struct McpServerEntry {
    config: McpServerConfig,
    state: String,
    error: Option<String>,
    tools: Vec<McpToolInfo>,
    process: Option<LiveMcpProcess>,
}

pub struct McpManager {
    servers: Mutex<HashMap<String, McpServerEntry>>,
    next_rpc_id: AtomicU64,
}

impl Default for McpManager {
    fn default() -> Self {
        Self {
            servers: Mutex::new(HashMap::new()),
            next_rpc_id: AtomicU64::new(1),
        }
    }
}

impl Drop for McpManager {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.servers.lock() {
            for entry in guard.values_mut() {
                if let Some(mut proc) = entry.process.take() {
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                }
            }
        }
    }
}

pub fn isolated_mcp_env() -> Vec<(String, String)> {
    const ALLOWED_KEYS: &[&str] = &[
        "PATH",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
    ];
    std::env::vars()
        .filter(|(k, _)| {
            let upper = k.to_ascii_uppercase();
            ALLOWED_KEYS.contains(&upper.as_str())
        })
        .collect()
}

pub fn validate_mcp_server_id(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if id.is_empty() || id.len() > 40 {
        return Err("MCP server ID must be 1–40 characters.".into());
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        return Err("MCP server ID may only contain a-z, 0-9, '-' and '_'.".into());
    }
    Ok(id)
}

pub fn validate_mcp_command(command: &str) -> Result<String, String> {
    let trimmed = command.trim();
    if trimmed.is_empty() || trimmed.len() > 260 {
        return Err("Provide a valid MCP server command.".into());
    }
    if trimmed.chars().any(|c| matches!(c, '\n' | '\r' | '\0' | ';' | '|' | '&' | '`' | '$')) {
        return Err("MCP command contains disallowed control or shell characters.".into());
    }
    Ok(trimmed.to_string())
}

pub fn parse_mcp_tool_name(name: &str) -> Option<(String, String)> {
    let trimmed = name.trim();
    let rest = trimmed.strip_prefix("mcp:")?;
    let (server_id, tool_name) = rest.split_once(':')?;
    if server_id.is_empty() || tool_name.is_empty() {
        return None;
    }
    Some((server_id.to_string(), tool_name.to_string()))
}

pub fn parse_ollama_mcp_alias(name: &str) -> Option<String> {
    let rest = name.trim().strip_prefix("mcp__")?;
    let (server_id, tool_name) = rest.split_once("__")?;
    if server_id.is_empty() || tool_name.is_empty() {
        return None;
    }
    Some(format!("mcp:{server_id}:{tool_name}"))
}

fn send_json_rpc_with_timeout(
    proc: &mut LiveMcpProcess,
    id: u64,
    method: &str,
    params: Value,
    timeout: Duration,
) -> Result<Value, String> {
    let req = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": method,
        "params": params
    });
    let line = serde_json::to_string(&req).map_err(|e| format!("JSON serialize error: {e}"))?;
    writeln!(proc.stdin, "{line}").map_err(|e| format!("MCP stdin write failed: {e}"))?;
    proc.stdin
        .flush()
        .map_err(|e| format!("MCP stdin flush failed: {e}"))?;

    let mut stdout = proc
        .stdout
        .take()
        .ok_or_else(|| "MCP stdout handle unavailable.".to_string())?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut resp_line = String::new();
        let mut result: Result<Value, String> =
            Err("Timed out waiting for matching JSON-RPC response from MCP server.".into());
        for _ in 0..32 {
            resp_line.clear();
            match stdout.read_line(&mut resp_line) {
                Ok(0) => {
                    result = Err("MCP server closed stdout unexpectedly.".into());
                    break;
                }
                Ok(_) => {
                    let trimmed = resp_line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                        continue;
                    };
                    if val.get("id").and_then(Value::as_u64) == Some(id) {
                        if let Some(err) = val.get("error") {
                            let msg = err
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("MCP server returned an error");
                            result = Err(msg.to_string());
                        } else {
                            result = Ok(val.get("result").cloned().unwrap_or(Value::Null));
                        }
                        break;
                    }
                }
                Err(e) => {
                    result = Err(format!("MCP stdout read failed: {e}"));
                    break;
                }
            }
        }
        let _ = tx.send((stdout, result));
    });

    match rx.recv_timeout(timeout) {
        Ok((returned_stdout, res)) => {
            proc.stdout = Some(returned_stdout);
            res
        }
        Err(_) => Err(format!(
            "MCP server timed out after {}s waiting for '{method}'.",
            timeout.as_secs().max(1)
        )),
    }
}

fn send_json_rpc(
    proc: &mut LiveMcpProcess,
    id: u64,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    send_json_rpc_with_timeout(proc, id, method, params, Duration::from_secs(10))
}

pub fn validate_mcp_tool_arguments(schema: &Value, arguments: &Value) -> Result<(), String> {
    let Some(obj) = arguments.as_object() else {
        return Err("MCP tool arguments must be a JSON object.".into());
    };
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for req in required {
            if let Some(key) = req.as_str() {
                match obj.get(key) {
                    None | Some(Value::Null) => {
                        return Err(format!("Missing required MCP tool argument '{key}'."));
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(props) = schema.get("properties").and_then(Value::as_object) {
        for (key, val) in obj {
            let Some(prop_schema) = props.get(key) else {
                continue;
            };
            let Some(expected) = prop_schema.get("type").and_then(Value::as_str) else {
                continue;
            };
            let valid = match expected {
                "string" => val.is_string(),
                "number" => val.is_number(),
                "integer" => val.is_i64() || val.is_u64(),
                "boolean" => val.is_boolean(),
                "array" => val.is_array(),
                "object" => val.is_object(),
                _ => true,
            };
            if !valid {
                return Err(format!(
                    "Invalid type for MCP tool argument '{key}': expected {expected}."
                ));
            }
        }
    }
    Ok(())
}

fn send_notification(proc: &mut LiveMcpProcess, method: &str) -> Result<(), String> {
    let note = json!({
        "jsonrpc": "2.0",
        "method": method,
        "params": {}
    });
    let line = serde_json::to_string(&note).map_err(|e| e.to_string())?;
    writeln!(proc.stdin, "{line}").map_err(|e| e.to_string())?;
    proc.stdin.flush().map_err(|e| e.to_string())
}

impl McpManager {
    pub fn load_configs(&self, configs: Vec<McpServerConfig>) {
        let Ok(mut guard) = self.servers.lock() else {
            return;
        };
        for cfg in configs {
            let Ok(id) = validate_mcp_server_id(&cfg.id) else {
                continue;
            };
            guard.entry(id.clone()).or_insert_with(|| McpServerEntry {
                config: McpServerConfig { id, ..cfg },
                state: "disconnected".into(),
                error: None,
                tools: Vec::new(),
                process: None,
            });
        }
    }

    pub fn export_configs(&self) -> Vec<McpServerConfig> {
        let Ok(guard) = self.servers.lock() else {
            return Vec::new();
        };
        let mut list: Vec<McpServerConfig> = guard.values().map(|e| e.config.clone()).collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    pub fn upsert_server(&self, config: McpServerConfig) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(&config.id)?;
        let name = config.name.trim();
        if name.is_empty() {
            return Err("Provide a display name for the MCP server.".into());
        }
        let command = validate_mcp_command(&config.command)?;
        if config.args.len() > 32
            || config.args.iter().any(|a| a.contains('\0') || a.len() > 2048)
        {
            return Err("MCP server arguments contain invalid or overly long values.".into());
        }
        let clean = McpServerConfig {
            id: id.clone(),
            name: name.to_string(),
            command,
            args: config.args,
        };
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        if let Some(existing) = guard.get_mut(&id) {
            if let Some(mut proc) = existing.process.take() {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
            }
            existing.config = clean;
            existing.state = "disconnected".into();
            existing.error = None;
            existing.tools.clear();
            return Ok(Self::to_view(existing));
        }
        let entry = McpServerEntry {
            config: clean,
            state: "disconnected".into(),
            error: None,
            tools: Vec::new(),
            process: None,
        };
        let view = Self::to_view(&entry);
        guard.insert(id, entry);
        Ok(view)
    }

    pub fn remove_server(&self, server_id: &str) -> Result<(), String> {
        let id = validate_mcp_server_id(server_id)?;
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let Some(mut entry) = guard.remove(&id) else {
            return Err(format!("MCP server '{id}' not found."));
        };
        if let Some(mut proc) = entry.process.take() {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
        Ok(())
    }

    fn refresh_entry_liveness(entry: &mut McpServerEntry) {
        if let Some(proc) = entry.process.as_mut() {
            if let Ok(Some(status)) = proc.child.try_wait() {
                entry.process = None;
                entry.state = "error".into();
                entry.error = Some(format!("MCP server exited unexpectedly ({status})."));
            }
        }
    }

    pub fn list_servers(&self) -> Vec<McpServerView> {
        let Ok(mut guard) = self.servers.lock() else {
            return Vec::new();
        };
        for entry in guard.values_mut() {
            Self::refresh_entry_liveness(entry);
        }
        let mut out: Vec<McpServerView> = guard.values().map(Self::to_view).collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn check_server_health(&self, server_id: &str) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(server_id)?;
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let entry = guard
            .get_mut(&id)
            .ok_or_else(|| format!("MCP server '{id}' not found."))?;
        Self::refresh_entry_liveness(entry);
        Ok(Self::to_view(entry))
    }

    pub fn get_tool_policy(&self, server_id: &str, tool_name: &str) -> Option<(bool, bool, McpRiskLevel)> {
        let mut guard = self.servers.lock().ok()?;
        let entry = guard.get_mut(server_id)?;
        Self::refresh_entry_liveness(entry);
        let connected = entry.state == "connected" && entry.process.is_some();
        let tool = entry.tools.iter().find(|t| t.name == tool_name)?;
        Some((connected, tool.enabled, tool.risk))
    }

    pub fn set_tool_enabled(&self, server_id: &str, tool_name: &str, enabled: bool) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(server_id)?;
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let entry = guard
            .get_mut(&id)
            .ok_or_else(|| format!("MCP server '{id}' not found."))?;
        let tool = entry
            .tools
            .iter_mut()
            .find(|t| t.name == tool_name)
            .ok_or_else(|| format!("Tool '{tool_name}' not found on MCP server '{id}'."))?;
        tool.enabled = enabled;
        Ok(Self::to_view(entry))
    }

    pub fn set_tool_risk(&self, server_id: &str, tool_name: &str, risk: McpRiskLevel) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(server_id)?;
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let entry = guard
            .get_mut(&id)
            .ok_or_else(|| format!("MCP server '{id}' not found."))?;
        let tool = entry
            .tools
            .iter_mut()
            .find(|t| t.name == tool_name)
            .ok_or_else(|| format!("Tool '{tool_name}' not found on MCP server '{id}'."))?;
        tool.risk = risk;
        Ok(Self::to_view(entry))
    }

    pub fn enabled_tools_snapshot(&self) -> Vec<(String, McpToolInfo)> {
        let Ok(guard) = self.servers.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in guard.values() {
            if entry.state != "connected" || entry.process.is_none() {
                continue;
            }
            for tool in &entry.tools {
                if tool.enabled {
                    out.push((entry.config.id.clone(), tool.clone()));
                }
            }
        }
        out
    }

    pub fn connect_server(&self, server_id: &str) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(server_id)?;
        let config = {
            let mut guard = self
                .servers
                .lock()
                .map_err(|_| "MCP manager unavailable.".to_string())?;
            let entry = guard
                .get_mut(&id)
                .ok_or_else(|| format!("MCP server '{id}' not found."))?;
            if let Some(mut old) = entry.process.take() {
                let _ = old.child.kill();
                let _ = old.child.wait();
            }
            entry.config.clone()
        };

        let mut child = Command::new(&config.command)
            .args(&config.args)
            .env_clear()
            .envs(isolated_mcp_env())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if let Ok(mut guard) = self.servers.lock() {
                    if let Some(entry) = guard.get_mut(&id) {
                        entry.state = "error".into();
                        entry.error = Some(format!("Failed to start '{}': {e}", config.command));
                    }
                }
                format!("Failed to start MCP server '{}': {e}", config.command)
            })?;

        let stdin = child.stdin.take().ok_or_else(|| "MCP stdin unavailable.".to_string())?;
        let stdout = child.stdout.take().ok_or_else(|| "MCP stdout unavailable.".to_string())?;
        let mut proc = LiveMcpProcess {
            child,
            stdin,
            stdout: Some(BufReader::new(stdout)),
        };

        let init_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let init_res = send_json_rpc(
            &mut proc,
            init_id,
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "terminal-buddy", "version": "0.2.0" }
            }),
        );
        if let Err(err) = init_res {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
            if let Ok(mut guard) = self.servers.lock() {
                if let Some(entry) = guard.get_mut(&id) {
                    entry.state = "error".into();
                    entry.error = Some(err.clone());
                }
            }
            return Err(err);
        }
        let _ = send_notification(&mut proc, "notifications/initialized");

        let list_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let tools_res = send_json_rpc(&mut proc, list_id, "tools/list", json!({}));
        let discovered: Vec<McpToolInfo> = match tools_res {
            Ok(val) => {
                let mut seen_names = HashSet::new();
                val.get("tools")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|t| {
                                let name = t.get("name").and_then(Value::as_str)?.trim().to_string();
                                if name.is_empty() || !seen_names.insert(name.clone()) {
                                    return None;
                                }
                                Some(McpToolInfo {
                                    name,
                                    description: t
                                        .get("description")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_string(),
                                    input_schema: t
                                        .get("inputSchema")
                                        .cloned()
                                        .unwrap_or_else(|| json!({ "type": "object", "properties": {} })),
                                    enabled: true,
                                    risk: McpRiskLevel::High,
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Err(err) => {
                let _ = proc.child.kill();
                let _ = proc.child.wait();
                if let Ok(mut guard) = self.servers.lock() {
                    if let Some(entry) = guard.get_mut(&id) {
                        entry.state = "error".into();
                        entry.error = Some(err.clone());
                    }
                }
                return Err(err);
            }
        };

        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let entry = guard
            .get_mut(&id)
            .ok_or_else(|| format!("MCP server '{id}' was removed during connect."))?;
        // Preserve previous enabled/risk settings for matching tool names.
        let prev_prefs: HashMap<String, (bool, McpRiskLevel)> = entry
            .tools
            .iter()
            .map(|t| (t.name.clone(), (t.enabled, t.risk)))
            .collect();
        entry.tools = discovered
            .into_iter()
            .map(|mut t| {
                if let Some((enabled, risk)) = prev_prefs.get(&t.name) {
                    t.enabled = *enabled;
                    t.risk = *risk;
                }
                t
            })
            .collect();
        entry.state = "connected".into();
        entry.error = None;
        entry.process = Some(proc);
        Ok(Self::to_view(entry))
    }

    pub fn disconnect_server(&self, server_id: &str) -> Result<McpServerView, String> {
        let id = validate_mcp_server_id(server_id)?;
        let mut guard = self
            .servers
            .lock()
            .map_err(|_| "MCP manager unavailable.".to_string())?;
        let entry = guard
            .get_mut(&id)
            .ok_or_else(|| format!("MCP server '{id}' not found."))?;
        if let Some(mut proc) = entry.process.take() {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
        entry.state = "disconnected".into();
        entry.error = None;
        Ok(Self::to_view(entry))
    }

    pub fn disconnect_all(&self) {
        if let Ok(mut guard) = self.servers.lock() {
            for entry in guard.values_mut() {
                if let Some(mut proc) = entry.process.take() {
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                }
                entry.state = "disconnected".into();
                entry.error = None;
            }
        }
    }

    pub fn call_tool(
        &self,
        server_id: &str,
        tool_name: &str,
        arguments: Value,
        timeout: Duration,
    ) -> Result<String, String> {
        let id = validate_mcp_server_id(server_id)?;
        let rpc_id = self.next_rpc_id.fetch_add(1, Ordering::Relaxed);
        let mut proc = {
            let mut guard = self
                .servers
                .lock()
                .map_err(|_| "MCP manager unavailable.".to_string())?;
            let entry = guard
                .get_mut(&id)
                .ok_or_else(|| format!("MCP server '{id}' not found."))?;
            Self::refresh_entry_liveness(entry);
            if entry.state != "connected" {
                return Err(format!("MCP server '{id}' is not connected."));
            }
            let tool = entry
                .tools
                .iter()
                .find(|t| t.name == tool_name)
                .ok_or_else(|| format!("Tool '{tool_name}' not found on '{id}'."))?;
            if !tool.enabled {
                return Err(format!("MCP tool '{tool_name}' on '{id}' is disabled by user policy."));
            }
            validate_mcp_tool_arguments(&tool.input_schema, &arguments)?;
            entry
                .process
                .take()
                .ok_or_else(|| format!("MCP server '{id}' process is unavailable."))?
        };

        let call_res = send_json_rpc_with_timeout(
            &mut proc,
            rpc_id,
            "tools/call",
            json!({
                "name": tool_name,
                "arguments": arguments
            }),
            timeout,
        );

        // Return process handle cleanly (or mark disconnected on broken pipe).
        if let Ok(mut guard) = self.servers.lock() {
            if let Some(entry) = guard.get_mut(&id) {
                if call_res.is_ok() {
                    entry.process = Some(proc);
                } else {
                    let _ = proc.child.kill();
                    let _ = proc.child.wait();
                    entry.state = "error".into();
                    entry.error = call_res.as_ref().err().cloned();
                }
            }
        }

        let val = call_res?;
        if let Some(arr) = val.get("content").and_then(Value::as_array) {
            let text: Vec<String> = arr
                .iter()
                .filter_map(|item| item.get("text").and_then(Value::as_str).map(str::to_string))
                .collect();
            if !text.is_empty() {
                return Ok(text.join("\n"));
            }
        }
        Ok(val.to_string())
    }

    fn to_view(entry: &McpServerEntry) -> McpServerView {
        McpServerView {
            id: entry.config.id.clone(),
            name: entry.config.name.clone(),
            command: entry.config.command.clone(),
            args: entry.config.args.clone(),
            state: entry.state.clone(),
            error: entry.error.clone(),
            tools: entry.tools.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_mcp_server_ids_and_commands() {
        assert_eq!(validate_mcp_server_id("My_Server-1").unwrap(), "my_server-1");
        assert!(validate_mcp_server_id("").is_err());
        assert!(validate_mcp_server_id("bad id!").is_err());
        assert!(validate_mcp_command("npx").is_ok());
        assert!(validate_mcp_command("npx; whoami").is_err());
        assert!(validate_mcp_command("").is_err());
    }

    #[test]
    fn parses_mcp_tool_names_and_ollama_aliases() {
        assert_eq!(
            parse_mcp_tool_name("mcp:github:list_issues"),
            Some(("github".into(), "list_issues".into()))
        );
        assert_eq!(parse_mcp_tool_name("mcp:missing_tool"), None);
        assert_eq!(
            parse_ollama_mcp_alias("mcp__github__list_issues"),
            Some("mcp:github:list_issues".into())
        );
    }

    #[test]
    fn manages_server_lifecycle_and_tool_permissions() {
        let mgr = McpManager::default();
        let view = mgr
            .upsert_server(McpServerConfig {
                id: "local-fs".into(),
                name: "Local FS".into(),
                command: "node".into(),
                args: vec!["server.js".into()],
            })
            .unwrap();
        assert_eq!(view.state, "disconnected");

        {
            let mut guard = mgr.servers.lock().unwrap();
            let entry = guard.get_mut("local-fs").unwrap();
            entry.state = "connected".into();
            entry.tools.push(McpToolInfo {
                name: "read_notes".into(),
                description: "Read notes".into(),
                input_schema: json!({ "type": "object" }),
                enabled: true,
                risk: McpRiskLevel::High,
            });
        }

        let updated = mgr.set_tool_enabled("local-fs", "read_notes", false).unwrap();
        assert!(!updated.tools[0].enabled);
        let updated = mgr.set_tool_risk("local-fs", "read_notes", McpRiskLevel::Critical).unwrap();
        assert_eq!(updated.tools[0].risk, McpRiskLevel::Critical);

        mgr.remove_server("local-fs").unwrap();
        assert!(mgr.list_servers().is_empty());
    }

    #[test]
    fn isolated_mcp_env_excludes_non_allowlisted_secrets() {
        let env = isolated_mcp_env();
        for (k, _) in &env {
            let upper = k.to_ascii_uppercase();
            assert!(!upper.contains("KEY") && !upper.contains("SECRET") && !upper.contains("TOKEN"));
        }
    }

    #[test]
    fn validates_mcp_tool_arguments_against_schema() {
        let schema = json!({
            "type": "object",
            "required": ["query", "limit"],
            "properties": {
                "query": { "type": "string" },
                "limit": { "type": "integer" },
                "dryRun": { "type": "boolean" }
            }
        });
        assert!(validate_mcp_tool_arguments(
            &schema,
            &json!({ "query": "hana", "limit": 5, "dryRun": true })
        )
        .is_ok());
        assert!(validate_mcp_tool_arguments(&schema, &json!("not-an-object")).is_err());
        assert!(validate_mcp_tool_arguments(&schema, &json!({ "query": "hana" })).is_err());
        assert!(validate_mcp_tool_arguments(
            &schema,
            &json!({ "query": "hana", "limit": "five" })
        )
        .is_err());
        assert!(validate_mcp_tool_arguments(
            &schema,
            &json!({ "query": "hana", "limit": 5, "dryRun": "yes" })
        )
        .is_err());
    }

    #[test]
    fn rejects_invalid_args_and_unavailable_or_disabled_mcp_calls() {
        let mgr = McpManager::default();
        assert!(mgr
            .upsert_server(McpServerConfig {
                id: "bad-args".into(),
                name: "Bad Args".into(),
                command: "node".into(),
                args: vec!["bad\0arg".into()],
            })
            .is_err());

        mgr.upsert_server(McpServerConfig {
            id: "mock-srv".into(),
            name: "Mock".into(),
            command: "node".into(),
            args: vec!["mock.js".into()],
        })
        .unwrap();

        let err = mgr
            .call_tool("mock-srv", "ping", json!({}), Duration::from_secs(1))
            .unwrap_err();
        assert!(err.contains("not connected"));

        {
            let mut guard = mgr.servers.lock().unwrap();
            let entry = guard.get_mut("mock-srv").unwrap();
            entry.state = "connected".into();
            entry.tools.push(McpToolInfo {
                name: "search".into(),
                description: "Search".into(),
                input_schema: json!({
                    "type": "object",
                    "required": ["q"],
                    "properties": { "q": { "type": "string" } }
                }),
                enabled: false,
                risk: McpRiskLevel::High,
            });
        }

        let disabled_err = mgr
            .call_tool("mock-srv", "search", json!({ "q": "test" }), Duration::from_secs(1))
            .unwrap_err();
        assert!(disabled_err.contains("disabled"));

        mgr.set_tool_enabled("mock-srv", "search", true).unwrap();
        let schema_err = mgr
            .call_tool("mock-srv", "search", json!({}), Duration::from_secs(1))
            .unwrap_err();
        assert!(schema_err.contains("Missing required"));
    }

    #[test]
    fn detects_exited_process_and_disconnects_cleanly() {
        let mgr = McpManager::default();
        mgr.upsert_server(McpServerConfig {
            id: "ephemeral".into(),
            name: "Ephemeral".into(),
            command: "cmd".into(),
            args: vec![],
        })
        .unwrap();

        let mut child = Command::new("cmd")
            .args(["/c", "exit", "0"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let _ = child.wait();

        {
            let mut guard = mgr.servers.lock().unwrap();
            let entry = guard.get_mut("ephemeral").unwrap();
            entry.state = "connected".into();
            entry.process = Some(LiveMcpProcess {
                child,
                stdin,
                stdout: Some(BufReader::new(stdout)),
            });
        }

        let health = mgr.check_server_health("ephemeral").unwrap();
        assert_eq!(health.state, "error");
        assert!(health.error.unwrap_or_default().contains("exited unexpectedly"));

        mgr.disconnect_all();
        let list = mgr.list_servers();
        assert_eq!(list[0].state, "disconnected");
    }
}
