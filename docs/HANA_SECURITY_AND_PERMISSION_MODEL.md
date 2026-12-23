# Hana — Security & Permission Model (`HANA_SECURITY_AND_PERMISSION_MODEL.md`)

## 1. Preserved Phase 1–5 Security Foundations

All existing protections are mandatory baselines and must never be weakened:
1. **Credential Boundary (Phase 1 & 3):** BYOK keys (`dev.hana.terminalbuddy.byok`) and Google OAuth tokens (`dev.hana.terminalbuddy.google`) live strictly in Windows Credential Manager via Rust `keyring`. Secrets are never serialized into `settings.json` or returned to React. `google_disconnect` revokes tokens at Google before local deletion.
2. **Execution Safety (Phase 2):**
   - `PolicyEngine` + `TOOL_REGISTRY` (default-deny for unknown tools).
   - `ExecutionManager` with unique `executionId` / `approvalId`, 15s tool / 90s run timeouts, cancellation flags, and 120s one-time `ApprovalGrant`s bound to `hash_canonical_args` (`BTreeMap`-sorted JSON + SHA-256).
   - Atomic grant consumption under `Mutex` (never held across `.await` or OS blocking calls); fail-closed on restart.
3. **Filesystem, Process & Window Safety (Phase 2):**
   - `is_sensitive_workspace_rel_path` (blocks `.env*`, `.git`, `.ssh`, `*.pem`/`*.key`, `*credential*`/`*secret*`, `..`, `Component::Prefix` drive-relative paths) + symlink skip + `WorkspaceRoot` canonicalization.
   - `validate_close_candidates` (blocks ambiguous wildcard kills and `is_protected_process`; verifies PID + `ProcessName` immediately before closing).
   - `read_window_text` (requires explicit `window_title` ≥ 2 chars, enforces `is_sensitive_window_title` before & after match).
4. **Tauri & IPC Hardening (Phase 4):**
   - `withGlobalTauri: false`, CSP `script-src 'self'; object-src 'none'; base-uri 'self'; frame-ancestors 'none';`.
   - Split per-window capabilities (`capabilities/default.json` for `main`; `capabilities/assistant.json` for `assistant`).
   - `require_assistant_window` on credential, workspace, and MCP management commands; `sanitize_log_message` on `log_event`.

## 2. Target Security Additions

| Area | Gap Identified | Target Mitigation |
|---|---|---|
| **MCP Trust Boundary** | Stdio MCP servers are external code | Run with minimal env (`env_clear()` + explicit allowlisted vars only), per-tool `enabled` + `RiskLevel` (`Medium`/`High`/`Critical`), mandatory `ApprovalGrant` for execution, and strict URL validation for future HTTP/SSE MCP. |
| **Screen-Time Privacy** | New monitoring capability | Strictly opt-in; record only process name + aggregate seconds (no window titles/URLs/keystrokes); instant `Pause Monitoring` kill switch in tray. |
| **Direct Command Surface** | `google_connect` still callable directly without `ExecutionManager` | Route `google_connect` through `ExecutionManager` or explicit user-action token so all external auth changes are audited. |
| **Activity / Audit Log** | `AuditEvent` currently only goes to `tauri_plugin_log` | Persist redacted `AuditEvent` ring buffer (`audit-log.json` or `ExecutionManager` history) for the `Activity` tab without ever logging secrets or raw PII bodies. |
| **Release Capabilities** | `wdio:default` present in capabilities | Keep `wdio:default` scoped to debug/E2E builds or remove in release capability manifest. |
