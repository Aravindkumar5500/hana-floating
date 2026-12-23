# Hana — Current Architecture (`HANA_CURRENT_ARCHITECTURE.md`)

**Status:** Verified against repository source (`package.json` `0.2.0`, Tauri 2 + React 19 + TypeScript + Rust).

## 1. High-Level System Overview

Hana (packaged as `terminal-buddy`, identifier `dev.hana.terminalbuddy`) is a dual-window Tauri 2 desktop application for Windows:
- **`main` window (`360×520`, frameless, transparent, always-on-top, skipTaskbar):** Renders the 3D pet (`src/PetCanvas.tsx` via Three.js), floating notification banner (`src/App.tsx`), 3-button dock, settings popup, and compact `MiniChatPopover` (`src/MiniChatPopover.tsx`).
- **`assistant` window (`1020×740`, resizable, hidden by default):** Renders `src/AssistantWorkspace.tsx` with 8 tabs (`ask`, `inbox`, `goals`, `pets`, `files`, `notes`, `history`, `providers`) plus `ApprovalCard` (`src/components/ApprovalCard.tsx`).
- **Rust Backend (`src-tauri/src/lib.rs`, `google_oauth.rs`, `mcp.rs`):** Hosts Tauri IPC commands, Windows Credential Manager (`keyring`) storage for BYOK & Google OAuth tokens, `PolicyEngine` + `ExecutionManager`, `ConnectedAppsRegistry`, `McpManager` (stdio JSON-RPC 2.0), Ollama/BYOK HTTP proxy, workspace FS tools, and system tray/global shortcut management.

```mermaid
flowchart TB
  subgraph MainWin["Main Window (main)"]
    App["App.tsx (3D Pet + Sentinel Poll + Alerts)"]
    Mini["MiniChatPopover.tsx (Chat + Voice + ApprovalCard)"]
  end
  subgraph AsstWin["Assistant Window (assistant)"]
    WS["AssistantWorkspace.tsx (8 Tabs + ApprovalCard)"]
    Muse["MuseGoalsView.tsx / TodayAlertsView.tsx / PetsGallery.tsx"]
  end
  subgraph FE["Frontend Services"]
    Brain["aiClient.ts / museAgent.ts"]
    Safety["executionSafety.ts"]
    Store["settings.ts / assistantData.ts / notifications.ts"]
    Conn["connectedApps.ts / googleConnector.ts / mcpClient.ts"]
  end
  subgraph Rust["Rust Backend (src-tauri/src)"]
    IPC["Tauri IPC Commands (lib.rs)"]
    Policy["PolicyEngine + TOOL_REGISTRY + ExecutionManager"]
    Google["google_oauth.rs (PKCE + Keyring + Gmail/Calendar)"]
    MCP["mcp.rs (McpManager stdio JSON-RPC)"]
    OS["Windows OS Tools (PowerShell / UIAutomation) + Workspace FS"]
    Tray["System Tray + Global Shortcut + 15Hz Hit-Test"]
  end
  MainWin --> FE
  AsstWin --> FE
  FE -->|"invoke() / listen()"| IPC
  IPC --> Policy
  Policy --> Google
  Policy --> MCP
  Policy --> OS
```

## 2. Existing Module Inventory

### Frontend (`src/`)
- `src/App.tsx`: Floating companion lifecycle, `petState.ts` transitions, 20s `refreshSentinel()` (checks `checkDueMeetings`, `readMuseReminders`, `readMuseGoals`), 5-min `googleAutoSync`, cross-window `settings://updated` / `notifications://updated` / `pet://changed` listeners, `autostart` toggle, `update_hit_region`.
- `src/MiniChatPopover.tsx`: Compact chat UI, Web Speech API (`SpeechRecognition`) dictation, runs `runAssistantTurn`, dispatches OS `AiAction`s via `executeGuardedTool`, renders compact `<ApprovalCard />`.
- `src/AssistantWorkspace.tsx`: Full 8-tab dashboard, local files browser (`authorize_workspace`, `list_workspace_files`, `read_workspace_text`, `search_workspace`, `move_workspace_file`), notes CRUD, Muse Goal Runner (`startMuseGoal`, `runGoalStepsFrom`, `approveMuseStep`), BYOK Credential Manager UI, Connected Apps Registry, MCP Connections UI, Google OAuth UI.
- `src/aiClient.ts`: `runLocalIntentEngine` (regex matching for notes, checklists, files, apps, meetings, tasks, alerts, Muse goals) + `runAssistantTurn` (routes to `ollama_tool_chat` or `ai_chat_request`).
- `src/museAgent.ts`: `buildDeterministicPlan`, `planMuseGoal` (JSON plan from LLM + `mcp_tool` support), `executeReadStep` (`search_notes`, `search_files`, `summarize`), `muse-goals.json` & `muse-reminders.json` persistence.
- `src/executionSafety.ts` & `src/components/ApprovalCard.tsx`: Shared `useExecutionSafety()` hook listening to `execution://approval-requested` & `execution://status`, invoking `execute_guarded_tool`, `resolve_execution_approval`, `cancel_execution`.
- `src/connectedApps.ts`, `src/googleConnector.ts`, `src/mcpClient.ts`: Connected Apps client, Google read-only sync (`executeGuardedTool("google_sync_readonly", {})`) with `localStorage` seen-ID deduplication, and stdio MCP lifecycle wrappers.
- `src/settings.ts`, `src/assistantData.ts`, `src/notifications.ts`: `tauri-plugin-store` / `localStorage` persistence (`settings.json`, `notes.json`, `chat.json`, `notifications.json`, `meetings.json`, `daily-tasks.json`, `assistant-history.json`).

### Backend (`src-tauri/src/`)
- `src-tauri/src/lib.rs`:
  - **Phase 1 BYOK:** `KeyringByokStore` (`dev.hana.terminalbuddy.byok`), `set_byok_key`, `has_byok_keys`, `delete_byok_key`, `dismiss_legacy_byok_key`, `migrate_byok_keys`, `redact_secret`.
  - **Phase 2 Execution Safety:** `TOOL_REGISTRY` (15 specs), `PolicyEngine` (`evaluate`, `evaluate_with_mcp`), `hash_canonical_args` (SHA-256 over `BTreeMap`-sorted JSON), `ExecutionManager` (execution IDs, 15s tool / 90s run timeouts, 120s one-time `ApprovalGrant`, `Condvar` wait, cancellation), `is_sensitive_workspace_rel_path`, `validate_close_candidates`, `is_sensitive_window_title`.
  - **Phase 4 Hardening:** `withGlobalTauri: false`, `script-src 'self'`, split `capabilities/default.json` (`main`) & `capabilities/assistant.json` (`assistant`), `require_assistant_window`, `sanitize_log_message`.
  - **Phase 5 Connected Apps:** `ConnectedAppsRegistry` (`list_connected_apps`, `get_connected_app_health`, `disconnect_connected_app`).
  - **AI Proxy & OS Tools:** `ai_chat_request` (non-streaming `ollama`/`gemini`/`groq`/`openrouter`), `ollama_tool_chat` (3-round tool loop), `open_windows_app`, `close_windows_app`, `read_window_text`, `list_running_apps`, `get_system_stats`, workspace FS commands.
- `src-tauri/src/google_oauth.rs`: PKCE loopback OAuth 2.0 (`127.0.0.1:0`), `keyring` token storage (`dev.hana.terminalbuddy.google`), token refresh, `google_disconnect` revocation, Gmail unread metadata (max 5) & Calendar 24h events (max 10).
- `src-tauri/src/mcp.rs`: `McpManager` stdio JSON-RPC 2.0 client (`initialize`, `tools/list`, `tools/call`), per-tool `enabled` & `McpRiskLevel`.

## 3. Existing Lifecycle & Persistence Summary
- Closing `assistant` hides it and shows `main`; closing `main` is not intercepted in `on_window_event` (system tray `Hide mini` hides `main`; `Quit` exits).
- All polling timers (`refreshSentinel` 20s, `googleAutoSync` 5m) live inside React `useEffect` in `App.tsx` (not Rust), meaning background reminders pause if `main` WebView is unloaded.
- No SQLite/vector database exists; all local data is JSON via `tauri-plugin-store` (or `localStorage` in browser mode) and secrets are in Windows Credential Manager.
