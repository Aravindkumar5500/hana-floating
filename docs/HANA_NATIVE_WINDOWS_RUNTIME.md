# Hana — Native Windows Runtime & Tray Lifecycle (`HANA_NATIVE_WINDOWS_RUNTIME.md`)

## 1. Native Windows Capabilities & Permission Matrix

| Capability | Mechanism | Permission & Safety Rules |
|---|---|---|
| **App Launch / Close** | `open_windows_app`, `close_windows_app`, `open_file_manager`, `open_task_manager`, `close_task_manager` | `PolicyEngine` + `ExecutionManager` one-time `ApprovalGrant`; `validate_close_candidates` blocks ambiguous wildcards, verifies PID + `ProcessName`, protects critical Windows processes (`is_protected_process`). |
| **Workspace Files** | `authorize_workspace`, `list_workspace_files`, `read_workspace_text`, `search_workspace`, `move_workspace_file` | Folder-picker grant (`WorkspaceRoot`), canonical `starts_with(root)`, symlink skip, case-insensitive `is_sensitive_workspace_rel_path` deny-list, `move` requires `ApprovalGrant`. |
| **Desktop Window Read** | `read_window_text` (UIAutomation) | Explicit `window_title` ≥ 2 chars, `is_sensitive_window_title` blocklist before & after match, requires `ApprovalGrant`. |
| **Screen Time & Usage** *(Target)* | Win32 `GetForegroundWindow` + `GetWindowThreadProcessId` + process name (opt-in) | **Off or explicitly permitted only**; stores only aggregated `(app_name, duration_secs, date)` — never keystrokes, screenshots, or window URLs; respects `Pause Monitoring`. |
| **Notifications** | Floating pet banner (`App.tsx`) + optional Windows Toast | Driven by verified reminders, calendar deltas, email metadata, and focus/break nudges. |
| **Startup Integration** | `tauri-plugin-autostart` | User-controlled checkbox (`launchAtLogin`). |

## 2. System Tray & Application Lifecycle

Confirmed product lifecycle requirements:
1. **Hide-on-Close (`main` & `assistant`):**
   - Intercept `WindowEvent::CloseRequested` on **both** `"main"` and `"assistant"` windows in `lib.rs` (`api.prevent_close(); window.hide();`), keeping Hana alive in the Windows system tray.
2. **Tray Menu:**
   - Replace current (`Show mini`, `Mini & Pets`, `Hide mini`, `Quit`) with:
     - **Open Hana** (opens/focuses `assistant` workspace; clicking tray left-button also reopens workspace)
     - **Show / Hide Floating Mini**
     - **Pause Monitoring** / **Resume Monitoring** (checkbox/toggle item synced with `RuntimeSupervisor`)
     - **Settings** (opens `assistant` on Settings / AI & Models)
     - **Exit** (graceful shutdown)
3. **Background Runtime Supervisor (`RuntimeSupervisor` in Rust):**
   - Owns a shared `Arc<AtomicBool>` (`paused`) and `CancellationToken` (`shutdown`).
   - Runs periodic ticks while in tray mode (even if both WebViews are hidden):
     - **Reminders & Calendar tick (20s):** Checks due `muse-reminders` and upcoming/changed Calendar meetings, emits `notifications://updated` / shows pet alert.
     - **Google Read-Only Sync tick (5m, when connected & `googleAutoSync`):** Syncs unread email metadata + Calendar changes; reports clear `No Access` state if token revoked/expired.
     - **Screen-Time tick (5s, when enabled & `!paused`):** Samples foreground app process name and increments daily focus timer; emits focus/break reminder when threshold reached.
4. **Graceful Shutdown on `Exit`:**
   - Tray **Exit** sets `shutdown = true`, cancels active `ExecutionManager` runs (`cancel_execution`), disconnects and kills all `McpManager` child processes (`Drop`), flushes `tauri-plugin-store` / screen-time totals, and calls `app.exit(0)`.

## 3. Voice Assistant Architecture (Phase 7 Design)
- **Push-to-Talk (PTT):** Global/window shortcut or Mini dock mic button starts audio capture (`Web Audio` / Web Speech API or Windows `SpeechRecognition` in Rust).
- **Text-to-Speech (TTS):** Local `window.speechSynthesis` (or Windows SAPI via Rust) with immediate `cancel()` on user barge-in.
- **Interruptible Conversations:** Speaking or pressing PTT while TTS/LLM is streaming calls `cancel_execution(executionId)` + `speechSynthesis.cancel()`.
- **Optional Wake Word:** Disabled by default; if enabled later, requires explicit microphone permission indicator and local-only keyword spotting (never streaming ambient audio to cloud).
- **Voice-Triggered Tools:** Transcripts pass through the exact same `AgentBrain` → `PolicyEngine` → `ExecutionManager` → `ApprovalCard` flow (high-risk actions still require visual/explicit approval).
