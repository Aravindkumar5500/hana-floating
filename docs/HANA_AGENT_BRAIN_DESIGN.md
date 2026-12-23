# Hana — Agent Brain Design (`HANA_AGENT_BRAIN_DESIGN.md`)

## 1. Purpose & Design Goals

Replace the three disconnected execution paths (`runLocalIntentEngine`, `ollama_tool_chat`, `museAgent.ts`) with a single **context-aware Agent Brain** that:
1. Understands whether a request needs a direct reply, memory lookup, MCP tool, native Windows action, or a multi-step Muse plan.
2. Filters tools by **relevance and connection state** (never dumping every tool/service on every turn).
3. Hides underlying AI provider/model names from user-facing UI (exposing only abstract capability status such as `Ready`, `Offline`, or `Cloud Assisted`).
4. Supports streaming responses, interruption/cancellation, and graceful fallback.

## 2. End-to-End Brain Pipeline

```mermaid
sequenceDiagram
  participant U as User (Chat / Voice / Goal)
  participant B as Agent Brain (Input + Context)
  participant M as Memory & Context Store
  participant P as Planner & Tool Router
  participant E as Rust ExecutionEngine
  participant L as LLM Streaming Proxy

  U->>B: User utterance / command
  B->>M: Retrieve relevant short-term + persistent memory
  B->>P: Classify intent (Direct / Native / MCP / Multi-step)
  P->>P: Select minimal relevant tool subset
  alt Deterministic Safe Match
    P->>E: executeGuardedTool(executionId, tool, args)
  else LLM Reasoning / Tool-Calling
    P->>L: Stream turn with filtered tool schemas
    L-->>B: Text chunks (ai://chunk) or tool_calls
    B->>E: Authorize & execute tool_call (with ApprovalCard if needed)
    E-->>L: Redacted tool result
  end
  L-->>U: Final streamed response + memory update
```

## 3. Core Subsystems

### A. User Input Processing & Intent Detection
- **Stage 1 (Fast Deterministic Classifier):** Preserves zero-latency offline handling for explicit commands (`save a note`, `make a checklist`, `open <app>`, `add meeting`, `goal: ...`) without wasting LLM tokens.
- **Stage 2 (Semantic / LLM Routing):** Open-ended questions, ambiguous requests, or compound tasks (`"Check my unread emails and remind me if anything is urgent"`) enter the LLM planner/tool-caller.

### B. Memory Architecture
1. **Short-Term Memory (Working Context):** Last `N` turns (e.g., 12 messages) + active window/workspace context + active execution IDs.
2. **Persistent Memory (Structured Local Store):**
   - Existing: `notes.json`, `daily-tasks.json`, `meetings.json`, `assistant-history.json`.
   - New (`memory.json` via `tauri-plugin-store`): Keyed user preferences/facts (`kind: "fact" | "preference" | "project_context"`, `content`, `updatedAt`, `pinned`), explicitly inspectable/deletable by the user in Settings/Notes.
3. **Context Retrieval:** Lightweight keyword + recency scoring over `notes` and `memory` (no external vector DB dependency required initially) injected into the system prompt only when relevant.

### C. Context-Aware Tool Selection & Routing
Instead of sending all 15+ built-in + MCP tools on every request:
- **Intent Tagging:** Classify request domains (`desktop_app`, `workspace_files`, `email_calendar`, `mcp:<server_id>`, `notes_tasks`, `general_chat`).
- **Capability Gate:** Only include tool schemas whose domain matches the request **and** whose backend dependency is ready (e.g. `google_sync_readonly` only if `google` is `connected`; `search_workspace` only if `WorkspaceRoot` is selected; `mcp:*` only if server is `connected` and tool is `enabled`).
- **Internal Model Routing:** `settings.ts` retains internal provider/model config; UI displays only `"Assistant Ready (Local)"` / `"Assistant Ready (Cloud)"` / `"Offline Tools"` — never `"Ollama"`, `"Gemini"`, `"Groq"`, or `"OpenRouter"` in user-facing chat bubbles/pills.

### D. Streaming, Error Recovery & Cancellation
- **Streaming:** Add `ai_chat_stream` in Rust emitting `ai://chunk` (`{ executionId, delta, done }`) using `reqwest` byte stream (`bytes_stream` / chunked SSE parsing), aborting immediately when `ExecutionManager::cancel_execution(executionId)` sets `cancel_flag`.
- **Error Recovery:**
  - Tool failure → return structured `ERROR:` to LLM so it can explain or try a safe alternative (never fabricating success).
  - Provider unreachable → fall back to `Local Tools` with a neutral message (`"Cloud assistant unavailable; using offline tools."`).
  - Multi-step Muse Goals → persist step state after every step so interrupted goals can resume or be cancelled cleanly.
