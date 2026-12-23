# Hana — MCP Runtime Design (`HANA_MCP_RUNTIME_DESIGN.md`)

## 1. Purpose & Separation from Native Windows Capabilities

- **MCP Runtime (`src-tauri/src/mcp.rs`):** Handles external services, developer tools, GitHub/browser/SaaS connectors, and third-party local/remote MCP servers via JSON-RPC 2.0.
- **Native Windows Runtime (`src-tauri/src/lib.rs`):** Handles OS-only capabilities that MCP cannot provide safely (Win32 tray, active-window screen-time monitoring, `explorer.exe`/`taskmgr.exe`, canonical `WorkspaceRoot` file browsing, Windows Credential Manager).
- **Rule:** Never fake a connected state. A connector reports `connected` only after a real OAuth token validation or MCP `initialize` + `tools/list` handshake succeeds.

## 2. MCP Lifecycle & Runtime Architecture

```mermaid
stateDiagram-v2
  [*] --> Disconnected
  Disconnected --> Connecting: connect_mcp_server()
  Connecting --> Connected: initialize + tools/list OK
  Connecting --> Error: Spawn / handshake / timeout failure
  Connected --> Disconnected: disconnect_mcp_server() / Exit
  Connected --> Error: Broken pipe / RPC failure
  Error --> Connecting: Reconnect (manual or backoff)
```

### Existing Implementation (`src-tauri/src/mcp.rs` + `src/mcpClient.ts`)
- **Transport:** Stdio JSON-RPC 2.0 (`Command::new` with `Stdio::piped()`, `stdin`/`stdout`, no shell wrapper).
- **Discovery:** `initialize` (`protocolVersion: "2024-11-05"`) → `notifications/initialized` → `tools/list`.
- **Per-Tool Controls:** `enabled: bool` and `risk: McpRiskLevel` (`medium | high | critical`, defaulting to `high`), persisted/managed from `AssistantWorkspace`.
- **Execution Boundary:** All `tools/call` invocations run through `ExecutionManager` + `PolicyEngine::evaluate_with_mcp` (`ApprovalCard` required).

## 3. Target MCP Runtime Enhancements

1. **Resources & Prompts Discovery:**
   - Extend `McpServerView` with `resources` (`resources/list`, `resources/read` gated by `PolicyEngine`) and `prompts` (`prompts/list`, `prompts/get`) so Muse workflows can attach MCP context resources safely.
2. **Streamable HTTP / SSE Transport (Remote MCP):**
   - Support HTTPS / localhost HTTP MCP endpoints alongside stdio, with strict SSRF validation (`url::Url::parse`, block link-local/metadata IPs `169.254.169.254`, require HTTPS for non-localhost) and optional bearer token stored in Windows Credential Manager (`dev.hana.terminalbuddy.mcp.<server_id>`).
3. **Health Monitoring & Reconnection:**
   - Periodic lightweight `ping` (or `tools/list` health check) when `Connected`; surface degraded/crashed state in `ConnectedAppsRegistry` (`AppHealthStatus::Degraded`) with explicit user-triggered or bounded-backoff reconnect.
4. **Timeout & Cancellation:**
   - Wrap stdio `BufReader::read_line` and HTTP requests with `ExecutionManager::per_tool_timeout` and `cancel_flag`, killing hung/cancelled child requests cleanly without leaving zombie processes.
5. **Service Connectors (Gmail, Calendar, GitHub, Browser):**
   - **Gmail & Calendar:** Continue using `google_oauth.rs` (PKCE + `keyring`) registered in `ConnectedAppsRegistry`, extended with on-demand message summary (`messages/{id}?format=full` only when user asks to summarize) and `open_external_url` (`https://mail.google.com/...` only on explicit user action) plus Calendar delta/change detection.
   - **GitHub / Browser:** Connect via standard MCP servers (e.g., official GitHub MCP / Playwright/Browser MCP) registered in `McpManager` + `ConnectedAppsRegistry`, with every mutating tool (`create_issue`, `navigate`, `click`) gated by `PolicyEngine` approval.
