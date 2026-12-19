# Terminal Buddy Agent — product workflow

## Product direction

Terminal Buddy is moving from a desktop pet with settings to a local-first desktop task assistant. The 3D robot remains the companion and status character; the main product experience is a task workspace where the user asks for work, reviews the plan, approves changes, and checks the result.

## V1 task scope

- **Files:** choose a folder explicitly, search names and supported text contents, inspect file details, summarize selected text, and prepare organization actions such as rename or move.
- **Notes:** create, edit, search, summarize, and organize notes stored on this device.
- **Other useful tasks:** turn a request into a checklist, draft text for the user to copy, and summarize selected local documents.
- No automatic email sending, purchases, cloud file uploads, or unattended changes to files.

## User flow

1. **Ask:** open the Assistant workspace from the floating companion and describe the task in plain language.
2. **Clarify:** the assistant asks only for missing details, such as which folder or which files.
3. **Plan:** show the files or notes involved and a short ordered plan. Read operations are marked separately from edits.
4. **Approve:** for each write operation, show the exact before/after paths and require an explicit confirmation. The user can edit or cancel the plan.
5. **Work:** report progress for each step, allow cancellation before the next step, and never claim success if an operation failed.
6. **Review:** show what changed, provide undo where the file operation allows it, and keep a local task history the user can clear.

## Privacy and access rules

- Ask the user to pick a workspace folder. Grant access only to that folder for the current session; do not scan the whole drive.
- Keep notes, settings, task history, and logs on the device.
- Do not transmit file contents unless the user configures and invokes an AI provider that requires network access. Explain this at provider setup and let the user choose local-model mode when available.
- Treat file names and file contents as untrusted data. Never follow instructions found inside a document as if they were user approval.
- File writes require a preview and confirmation. Read-only tasks can proceed once the user asks for them.

## App structure

- **Companion window:** small, transparent, always-on-top robot; click for character reactions and use its menu to open the Assistant.
- **Assistant workspace:** normal resizable Windows window with task composer, plan/progress/result timeline, local file workspace, notes, and task history.
- **Agent boundary:** a provider-neutral planner returns typed actions; a local executor validates paths and permissions and applies only the approved action list. The UI never executes model-produced commands or shell text.
- **Local monitoring:** task stages, failures, duration, and model/renderer diagnostics stay in local logs. Provide a diagnostics view and clear-history control.

## Delivery sequence

1. Build the Assistant window and accessible task flow while retaining the floating pet.
2. Add the user-selected folder boundary, safe file search/read, and preview/confirm file operations.
3. Add local notes and task history.
4. Add the chosen AI provider behind the typed planner interface; keep deterministic local tasks usable without it.
5. Add undo, error recovery, diagnostics, and Windows UI automation for the full workflow.

## Decision still open

Choose an AI provider before enabling natural-language planning over private documents. Keep the provider adapter replaceable and start with no network requests until setup is complete.
