# Hana — Target Architecture (`HANA_TARGET_ARCHITECTURE.md`)

## 1. Four Core Systems

Hana's target architecture organizes all capabilities around four cleanly separated systems while preserving existing Phase 2–6 components (`PolicyEngine`, `ExecutionManager`, `ConnectedAppsRegistry`, `McpManager`, `google_oauth.rs`):

```mermaid
flowchart TB
  subgraph UI["Presentation Layer (Main Pet + Assistant Workspace)"]
    Home["Home / Chat / Goals / Inbox / Files / Notes / Activity / Connections / AI & Models"]
    Mini["Floating Pet + Dock + MiniChat + Voice + ApprovalCard"]
  end

  subgraph Brain["1. Agent Brain (Unified Orchestrator)"]
    Router["Intent & Context Router"]
    Mem["Short-Term + Persistent Memory"]
    Planner["Task Planner & Step Decomposer"]
    LLM["Streaming LLM Adapter (Internal Routing)"]
  end

  subgraph Exec["4. Context-Aware Execution Engine (Rust)"]
    Engine["ExecutionManager (IDs, Cancel, Timeouts, Grants)"]
    Policy["PolicyEngine + Unified ToolRegistry"]
    Audit["Redacted Audit & Activity Store"]
  end

  subgraph MCP["2. MCP Runtime (Rust)"]
    McpMgr["McpManager (Stdio + Streamable HTTP)"]
    Disc["Tool / Resource / Prompt Discovery"]
    ConnReg["ConnectedAppsRegistry (Google + MCP + Future)"]
  end

  subgraph Win["3. Native Windows Runtime (Rust)"]
    OS["App Control + Workspace FS"]
    Mon["Screen-Time Monitor (Opt-In, Pausable)"]
    Tray["Tray Supervisor + Background Scheduler + Notifications"]
    Voice["Voice Pipeline (PTT / STT / TTS / Barge-In)"]
  end

  UI --> Brain
  Brain -->|"Tool / Action Requests"| Engine
  Engine --> Policy
  Policy -->|"External"| MCP
  Policy -->|"Native"| Win
  Engine -->|"execution://approval-requested"| UI
  Tray -->|"Events / Reminders"| UI
```

## 2. Module Boundaries & Responsibilities

| System | Layer | Existing Foundation to Reuse | Target Additions |
|---|---|---|---|
| **1. Agent Brain** | TS + Rust | `aiClient.ts`, `museAgent.ts`, `ai_chat_request`, `ollama_tool_chat` | Unified `AgentTurn` pipeline, memory retrieval, streaming `ai://chunk` events, context-filtered tool injection, internal-only model routing |
| **2. MCP Runtime** | Rust | `mcp.rs`, `google_oauth.rs`, `ConnectedAppsRegistry` | Reconnect/health monitor, `resources/list` + `prompts/list`, Streamable HTTP/SSE transport, unified external connector adapter |
| **3. Native Windows Runtime** | Rust | `open_windows_app`, `close_windows_app`, `read_window_text`, `WorkspaceRoot`, `TrayIconBuilder` | Hide-on-close tray lifecycle, Rust background scheduler (reminders/sync), opt-in foreground-app Screen-Time monitor, `Pause Monitoring` state, graceful `Exit` shutdown |
| **4. Context-Aware Execution Engine** | Rust + TS | `PolicyEngine`, `TOOL_REGISTRY`, `ExecutionManager`, `ApprovalCard.tsx` | Context-scoped tool selection, structured `AuditEvent` persistence for the `Activity` tab, cancellation propagation into streaming & MCP calls |

## 3. Key Architectural Decisions

| Decision | Choice | Alternatives Considered | Trade-offs & Security Impact | Status |
|---|---|---|---|---|
| **Orchestration Split** | Keep reasoning/planning in TypeScript (`AgentBrain`) + all authorization/execution/secrets in Rust | Move entire LLM planner to Rust | Keeps rapid UI/React iteration while preserving Rust as the strict security boundary | **Recommended** |
| **Provider Abstraction** | Internalize provider/model IDs in `settings` & Rust; UI shows capability modes (`Offline`, `Local`, `Cloud`) | Expose raw provider/model names everywhere | Prevents leaking internal routing details in UX; trivial to map internally | **Confirmed (per spec)** |
| **Background Runtime** | Move reminder/sync/screen-time ticks to a Rust `RuntimeSupervisor` with `CancellationToken` | Keep `setInterval` in `App.tsx` WebView | Survives window hide/reload; cleanly shuts down on tray `Exit` | **Recommended** |
| **MCP Transport** | Keep stdio JSON-RPC 2.0 first; add Streamable HTTP/SSE behind same `McpManager` | Use Node/Python sidecar proxy | Zero extra runtime dependencies; strict localhost/HTTPS validation | **Recommended** |
| **Voice Stack** | Native Windows Speech / WebView PTT + cancellable TTS first; optional local Whisper later | Bundle heavy Whisper model by default | Avoids bloating installer/RAM on 7.2 GB devices while supporting PTT & interruption | **Requires approval** |
