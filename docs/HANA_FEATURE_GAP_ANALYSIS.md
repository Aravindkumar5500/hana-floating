# Hana — Feature Gap Analysis (`HANA_FEATURE_GAP_ANALYSIS.md`)

**Legend:**
- **Implemented & verified:** Code exists, wired end-to-end, unit-tested.
- **Implemented but incomplete:** Core works, missing key product/runtime requirements.
- **Partially implemented:** Foundations exist, major pieces missing.
- **UI only / Backend missing / Not implemented:** Self-explanatory.
- **Requires runtime verification:** Built/unit-tested, needs live Windows/WebView2 run.

## 1. Verified Feature Inventory

| Area | Feature | Status | Evidence & Notes |
|---|---|---|---|
| **Core Shell** | Dual-window Tauri 2 shell (`main` + `assistant`) | Implemented & verified | `tauri.conf.json`, `lib.rs` |
| **3D Companion** | Three.js 3D pet + 8 animations + fallback | Implemented & verified | `PetCanvas.tsx`, `petState.ts` (requires live WebGL check) |
| **Tray & Lifecycle** | System tray (`Show mini`, `Mini & Pets`, `Hide mini`, `Quit`) | Implemented but incomplete | `lib.rs:3444`; lacks `Open Hana`, `Pause Monitoring`, `Settings`, `Exit`; closing `main` not intercepted to hide-to-tray |
| **AI Providers** | Ollama local + Gemini/Groq/OpenRouter BYOK proxy | Implemented & verified | `lib.rs:ai_chat_request`, `KeyringByokStore` |
| **Streaming AI** | Token-by-token streaming responses | **Not implemented** | `stream: false` in `ai_chat_request` & `ollama_tool_chat` |
| **Agent Brain** | Regex local intent + 3-round Ollama tool loop + Muse planner | Partially implemented | `aiClient.ts`, `museAgent.ts`; no unified Brain, no semantic memory/RAG, no BYOK tool-calling |
| **Memory** | Short-term chat (80 msgs) + Notes + History | Partially implemented | `assistantData.ts`; no persistent structured user/episodic memory or semantic retrieval |
| **Execution Safety** | `PolicyEngine`, `ExecutionManager`, `ApprovalCard`, one-time grants | Implemented & verified | `lib.rs`, `executionSafety.ts`, `ApprovalCard.tsx` |
| **MCP Runtime** | Stdio JSON-RPC 2.0 client, tool discovery, per-tool enable/risk, Muse & Ollama wiring | Implemented but incomplete | `mcp.rs`, `mcpClient.ts`; stdio only (no HTTP/SSE), no MCP `resources`/`prompts`, no live E2E server test |
| **Connected Apps** | `ConnectedAppsRegistry` (`google` + `mcp:*`) | Implemented & verified | `lib.rs`, `connectedApps.ts` |
| **Google OAuth** | PKCE loopback, Keyring, revocation, unread Gmail metadata + 24h Calendar | Implemented but incomplete | `google_oauth.rs`; no full email body summarization on request, no "open original email", no meeting-change diffing |
| **Screen Time** | App usage monitoring, focus/break reminders, Pause Monitoring | **Not implemented** | No Rust/Windows active-window tracker or screen-time store exists |
| **Voice Assistant** | Browser `SpeechRecognition` dictation in Mini Chat | Partially implemented | `MiniChatPopover.tsx`; no TTS, no push-to-talk hotkey, no wake-word, no barge-in/interruption |
| **UI Mapping** | 8 tabs (`ask`, `inbox`, `goals`, `pets`, `files`, `notes`, `history`, `providers`) | Implemented but incomplete | `AssistantWorkspace.tsx`; lacks dedicated `Home` view, leaks provider names (`Ollama Local`, `Gemini Free`) in UI pills/labels |
| **Security Hardening** | CSP `script-src 'self'`, `withGlobalTauri: false`, split capabilities, window guards | Implemented & verified | `tauri.conf.json`, `capabilities/*.json`, `lib.rs` |

## 2. Top Architectural Gaps
1. **Fragmented Agent Brain:** Three separate paths (`runLocalIntentEngine`, `ollama_tool_chat`, `museAgent.ts`) with no shared context builder, no memory retrieval, no BYOK tool-calling, and no streaming.
2. **Tray & Background Runtime Split:** Background polling (`refreshSentinel`, `googleAutoSync`) runs in `main` WebView JS rather than a cancellable Rust supervisor; closing `main` doesn't hide to tray, and `Pause Monitoring` doesn't exist.
3. **Proactive Assistant Gaps:**
   - **Email:** Fetches unread snippets only; cannot summarize full message body on demand or open original email thread URL on explicit user request; `No Access` state is only a generic error string.
   - **Calendar:** Only reads next-24h events; does not detect updated/rescheduled/cancelled meetings or update existing reminders.
   - **Screen Time:** Completely absent (tracking, focus/break nudges, pause toggle).
4. **MCP Transport & Discovery Gaps:** Stdio-only (no Streamable HTTP/SSE for remote MCP servers), no MCP `resources/list` or `prompts/list`, and no reconnection/backoff on crashed child processes.
5. **Voice Gaps:** WebView `SpeechRecognition` only (often unavailable in WebView2 without Google speech endpoint); no TTS, no push-to-talk, no interruption.
6. **UI Alignment:** No `Home` overview tab; internal provider/model names (`Ollama Local`, `Gemini`, `Groq`) are exposed in `MiniChatPopover` pill and `AssistantWorkspace` header/tabs.
