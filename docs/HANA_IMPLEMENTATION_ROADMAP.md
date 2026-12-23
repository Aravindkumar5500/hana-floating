# Hana — Implementation Roadmap (`HANA_IMPLEMENTATION_ROADMAP.md`)

**Dependency-aware roadmap building incrementally on Phases 1–6.**

```mermaid
flowchart LR
  S1["Milestone A: Tray & Background Runtime Supervisor"] --> S2["Milestone B: Proactive Email, Calendar & Screen Time"]
  S3["Milestone C: Unified Agent Brain + Streaming + Memory"] --> S4["Milestone D: MCP HTTP/Resources & Connectors"]
  S2 --> S5["Milestone E: UI Workspace Alignment & Brand Polish"]
  S3 --> S5
  S4 --> S5
  S5 --> S6["Milestone F: Voice PTT / TTS / Interruption"]
```

## Milestone A: Tray Lifecycle & Rust `RuntimeSupervisor`
- **Scope:** Intercept `main` `CloseRequested` to hide to tray; update tray menu (`Open Hana`, `Show/Hide Mini`, `Pause Monitoring`, `Settings`, `Exit`); move reminder/sync timers into Rust `RuntimeSupervisor` with clean `Exit` shutdown (`ExecutionManager` cancel + `McpManager` kill).
- **Acceptance Criteria:** Closing `main` or `assistant` hides to tray; `Exit` terminates all background tasks and child MCP processes cleanly; `Pause Monitoring` halts monitoring ticks immediately.

## Milestone B: Proactive Email, Calendar & Screen Time
- **Scope:**
  - **Email:** On-demand full-message fetch & summarization inside Hana; explicit user-approved "Open original email"; clear `No Access` state when permissions/scopes are missing or revoked.
  - **Calendar:** Diff/update detection for changed or cancelled meetings; automatic reminder updates.
  - **Screen Time:** Opt-in foreground-app usage tracker in `RuntimeSupervisor` with focus/break reminders and `Pause Monitoring` support.
- **Acceptance Criteria:** No fake emails/meetings; revoked Google token shows `No Access`; screen-time stops immediately when paused.

## Milestone C: Unified Agent Brain, Streaming & Memory
- **Scope:** Unify `aiClient.ts` + `museAgent.ts` + `ollama_tool_chat` into `AgentBrain`; add `memory.json` persistent user memory + keyword/recency retrieval; add `ai_chat_stream` (`ai://chunk`) with `cancel_execution` abort; enable context-filtered tool calling for both local and cloud models; hide raw provider/model names from user-facing UI.
- **Acceptance Criteria:** Streaming responses cancel cleanly mid-stream; tools injected only when relevant & connected; UI never exposes internal provider/model names in chat pills/headers.

## Milestone D: MCP Runtime Completion (HTTP/SSE, Resources, Reconnect)
- **Scope:** Add `resources/list`, `prompts/list`, Streamable HTTP/SSE transport with SSRF/HTTPS validation, and health/reconnect handling in `mcp.rs`; wire GitHub / browser MCP presets cleanly into `ConnectedAppsRegistry`.
- **Acceptance Criteria:** Both stdio and remote MCP servers discover tools/resources, enforce `PolicyEngine` + `ApprovalCard`, and recover or report `Degraded` on disconnect.

## Milestone E: Workspace UI Alignment (`Home`, `Activity`, `Connections`, `AI & Models`)
- **Scope:** Align `AssistantWorkspace.tsx` tabs to `Home`, `Chat`, `Goals & Plans`, `Inbox & Calendar`, `Files & Workspace`, `Notes`, `Activity` (backed by `ExecutionManager` audit trail), `Connections` (Unified Connected Apps + MCP), and `AI & Models` (internal routing without leaking provider names in user-facing surfaces); preserve Mini & Pets dock, palettes, and themes.
- **Acceptance Criteria:** All 9 workspace areas and Mini & Pets work with existing palettes/themes; `Activity` shows real execution/approval audit events.

## Milestone F: Voice Assistant (PTT, TTS, Interruption)
- **Scope:** Reliable push-to-talk capture, cancellable TTS playback, and barge-in interruption wired to `cancel_execution` + `AgentBrain` + `ApprovalCard` for voice-triggered tools.
- **Acceptance Criteria:** PTT works cleanly, speaking/cancelling interrupts active TTS/LLM output, and voice-triggered high-risk tools still require explicit approval.
