import { invoke } from "@tauri-apps/api/core";
import type { ChatMessage, LocalNote } from "./assistantData";
import { parseMeetingText } from "./notifications";
import type { AiProvider, PetSettings } from "./settings";

export type OllamaStatus = {
  running: boolean;
  url: string;
  models: string[];
  error: string | null;
};

export type AiAction =
  | { type: "create_note"; title: string; body: string }
  | { type: "search_files"; query: string }
  | { type: "start_goal"; goal: string }
  | { type: "open_file_manager" }
  | { type: "open_task_manager" }
  | { type: "close_task_manager" }
  | { type: "open_app"; app: string }
  | { type: "close_app"; app: string }
  | { type: "list_running_apps" }
  | { type: "check_system_stats" }
  | { type: "add_meeting"; title: string; timeHHMM: string }
  | { type: "add_task"; title: string; priority: "high" | "normal" }
  | { type: "show_today_plan" }
  | { type: "test_alert"; kind: "mail" | "meeting" | "message" }
  | { type: "open_tab"; tab: "ask" | "inbox" | "goals" | "files" | "notes" | "history" | "pets" | "providers" };

export type AiTurnResult = {
  reply: string;
  providerUsed: AiProvider;
  actions: AiAction[];
  mood: "wave" | "speaking";
};

type ToolContext = {
  settings: PetSettings;
  notes: LocalNote[];
  history: ChatMessage[];
  workspaceFolder?: string;
};

export function providerLabel(provider: AiProvider): string {
  switch (provider) {
    case "ollama": return "Ollama Local";
    case "gemini": return "Gemini Free";
    case "groq": return "Groq Free";
    case "openrouter": return "OpenRouter :free";
    default: return "Local Tools";
  }
}

export async function checkOllamaStatus(url?: string): Promise<OllamaStatus> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return { running: false, url: url ?? "http://127.0.0.1:11434", models: [], error: "Desktop app required to probe localhost Ollama." };
  }
  try {
    return await invoke<OllamaStatus>("ollama_status", { baseUrl: url ?? null });
  } catch (error) {
    return { running: false, url: url ?? "http://127.0.0.1:11434", models: [], error: String(error) };
  }
}

function parseNoteIntent(text: string): { title: string; body: string } | null {
  const m = text.match(/^(?:add|create|save|write|jot|note|remember)\s+(?:a\s+)?(?:note|memo|reminder)?\s*(?:that|about|called|:|-|—)?\s*([\s\S]+)$/i);
  if (!m) return null;
  const startsWithNoteVerb = /^(?:note|remember)\b/i.test(text) || /\b(?:note|memo|reminder)\b/i.test(text);
  if (!startsWithNoteVerb) return null;
  const raw = m[1].trim();
  if (!raw) return null;
  const [firstLine, ...rest] = raw.split("\n");
  if (firstLine.includes("—")) {
    const [t, b] = firstLine.split("—", 2);
    return { title: t.trim() || "Quick note", body: [b.trim(), ...rest].filter(Boolean).join("\n") };
  }
  if (firstLine.includes(":")) {
    const [t, b] = firstLine.split(":", 2);
    if (t.trim().length <= 48 && b.trim()) {
      return { title: t.trim(), body: [b.trim(), ...rest].join("\n") };
    }
  }
  return { title: firstLine.slice(0, 48).trim() || "Quick note", body: rest.length ? rest.join("\n") : raw };
}

function parseSearchIntent(text: string): string | null {
  const m = text.match(/^(?:please\s+)?(?:search|find|locate|look\s+for|open\s+file)\s+(?:for\s+|my\s+)?(.+)$/i);
  if (!m) return null;
  if (/\bnotes?\b/i.test(m[1])) return null;
  const cleaned = m[1].replace(/\s+in\s+(?:my\s+|the\s+)?(?:files?|folder|workspace)$/i, "").trim();
  return cleaned || null;
}

function parseChecklistIntent(text: string): string[] | null {
  const m = text.match(/\b(?:make|create|build|write)\s+(?:a\s+)?(?:to.?do\s*(?:list)?|checklist|task\s*list|plan)\s*[:\-]?\s*([\s\S]*)$/i);
  if (!m) return null;
  const items = m[1]
    .split(/[\n,;]+|\s+and\s+/i)
    .map((item) => item.replace(/^[-•*\d.)\s]+/, "").trim())
    .filter(Boolean);
  return items;
}

export function runLocalIntentEngine(raw: string, notes: LocalNote[], workspaceFolder?: string): AiTurnResult {
  const text = raw.trim();
  const lower = text.toLowerCase();

  // Pure greetings only (don't swallow "hi why" or "hey explain ...")
  if (/^(hi|hello|hey|yo|good\s+(?:morning|afternoon|evening)|sup)(\s+(?:there|buddy|mochi|pip|pebble|spark))?[!?.]*$/i.test(lower)) {
    return {
      reply: "Hey! Ready to help. Ask me anything, or try: “save a note: sprint ideas”, “find budget”, or “make a checklist: design, build, test”.",
      providerUsed: "local",
      actions: [],
      mood: "wave",
    };
  }

  // Muse Goals / Autonomous workflows / Reminders
  const goalPrefix = text.match(/^(?:goal|muse)\s*[:\-]\s*([\s\S]+)$/i);
  if (goalPrefix) {
    return {
      reply: `Starting Muse goal: “${goalPrefix[1].trim()}”. Opening Muse Goals to track steps & approvals.`,
      providerUsed: "local",
      actions: [{ type: "start_goal", goal: goalPrefix[1].trim() }],
      mood: "wave",
    };
  }
  if (/\bremind\s+me\s+(?:in\s+)?\d+\s*(?:m|min|mins|minutes?|h|hr|hrs|hours?)\b/i.test(lower)) {
    return {
      reply: "Sending your reminder to Muse Goals for confirmation.",
      providerUsed: "local",
      actions: [{ type: "start_goal", goal: text }],
      mood: "wave",
    };
  }
  if (/\b(open|show|view)\b.*\b(goals?|sentinel|reminders?)\b/i.test(lower)) {
    return {
      reply: "Opening Muse Goals & Sentinel Watch.",
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "goals" }],
      mood: "wave",
    };
  }

  const closeAppMap: Array<[RegExp, string, string]> = [
    [/\b(?:close|kill|stop|exit|quit)\b.*\bcamera\b/i, "camera", "Camera"],
    [/\b(?:close|kill|stop|exit|quit)\b.*\bcalc(?:ulator)?\b/i, "calculator", "Calculator"],
    [/\b(?:close|kill|stop|exit|quit)\b.*\bnotepad\b/i, "notepad", "Notepad"],
    [/\b(?:close|kill|stop|exit|quit)\b.*\b(?:terminal|powershell|cmd)\b/i, "terminal", "Windows Terminal"],
    [/\b(?:close|kill|stop|exit|quit)\b.*\bpaint\b/i, "paint", "Paint"],
  ];
  for (const [pattern, appKey, label] of closeAppMap) {
    if (pattern.test(lower)) {
      return {
        reply: `Closing ${label}.`,
        providerUsed: "local",
        actions: [{ type: "close_app", app: appKey }],
        mood: "wave",
      };
    }
  }

  // Schedule meeting / Today plan / Tasks / Test alerts
  if (/\b(?:add|schedule|set|create)\s+(?:a\s+)?meeting\b/i.test(lower)) {
    const parsed = parseMeetingText(text);
    if (parsed) {
      return {
        reply: `Added meeting “${parsed.title}” at ${parsed.timeHHMM}. I’ll show a mobile-style alert 10 min before and at start time.`,
        providerUsed: "local",
        actions: [{ type: "add_meeting", title: parsed.title, timeHHMM: parsed.timeHHMM }],
        mood: "wave",
      };
    }
    return {
      reply: "Include a time like: “add meeting: Design sync at 14:30”.",
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "inbox" }],
      mood: "speaking",
    };
  }
  if (/\b(?:add|create|new)\s+(?:an?\s+)?(?:important\s+|priority\s+)?task\s*[:\-]?\s*(.+)$/i.test(text)) {
    const tm = text.match(/\b(?:add|create|new)\s+(?:an?\s+)?(important\s+|priority\s+)?task\s*[:\-]?\s*(.+)$/i)!;
    const priority = tm[1] ? "high" : "normal";
    const title = tm[2].trim();
    return {
      reply: `Added ${priority === "high" ? "high-priority " : ""}task “${title}” to Today’s Plan.`,
      providerUsed: "local",
      actions: [{ type: "add_task", title, priority }],
      mood: "wave",
    };
  }
  if (/\b(?:today'?s?\s*plan|my\s*schedule|check\s*mail|my\s*meetings|my\s*alerts|inbox)\b/i.test(lower)) {
    return {
      reply: "Checking today’s plan, meetings, and alerts…",
      providerUsed: "local",
      actions: [{ type: "show_today_plan" }],
      mood: "speaking",
    };
  }
  if (/\btest\s+(mail|email|meeting|message)\s*alert\b/i.test(lower)) {
    const kind = /meeting/i.test(lower) ? "meeting" : /message/i.test(lower) ? "message" : "mail";
    return {
      reply: `Showing a test ${kind} heads-up banner above your pet.`,
      providerUsed: "local",
      actions: [{ type: "test_alert", kind }],
      mood: "wave",
    };
  }

  // Read-only list of open/running desktop apps
  if (/\b(?:what|which|list|show|read)\b.*\b(?:apps?|windows?|programs?)\b.*\b(?:open|running)\b/i.test(lower)) {
    return {
      reply: "Reading currently open apps…",
      providerUsed: "local",
      actions: [{ type: "list_running_apps" }],
      mood: "speaking",
    };
  }

  // Open Windows File Explorer, Task Manager, or check live CPU/RAM
  const wantsTaskMgr = /\b(?:open|launch|start|show)\b.*\b(?:task\s*mana?ger|taskmgr)\b/i.test(lower);
  const wantsCpuRam = /\b(?:cpu|ram|memory|system\s*(?:stats|usage|level|load)|pc\s*(?:stats|usage))\b/i.test(lower)
    && /\b(?:check|show|get|what|level|usage|stats|status|how)\b/i.test(lower);

  if (wantsTaskMgr || wantsCpuRam) {
    const actions: AiAction[] = [];
    if (wantsTaskMgr) actions.push({ type: "open_task_manager" });
    if (wantsCpuRam) actions.push({ type: "check_system_stats" });
    return {
      reply: wantsTaskMgr && wantsCpuRam
        ? "Opening Task Manager and checking live CPU / RAM…"
        : wantsTaskMgr
          ? "Opening Windows Task Manager."
          : "Checking live CPU / RAM…",
      providerUsed: "local",
      actions,
      mood: "wave",
    };
  }

  if (/\b(?:close|kill|stop|exit|quit)\b.*\b(?:task\s*mana?ger|taskmgr)\b/i.test(lower)) {
    return {
      reply: "Closing Windows Task Manager.",
      providerUsed: "local",
      actions: [{ type: "close_task_manager" }],
      mood: "wave",
    };
  }

  // Generic dynamic close / open for ANY installed Windows app
  const genericClose = text.match(/^(?:please\s+)?(?:can\s+you\s+)?(?:close|kill|exit|quit|stop)\s+(?:the\s+)?(.+?)[.!?]*$/i);
  if (genericClose && !/\b(?:chat|menu|tab|window|pet|mini)\b/i.test(genericClose[1])) {
    const appName = genericClose[1].trim();
    return {
      reply: `Closing ${appName}…`,
      providerUsed: "local",
      actions: [{ type: "close_app", app: appName }],
      mood: "wave",
    };
  }

  const genericOpen = text.match(/^(?:please\s+)?(?:can\s+you\s+)?(?:open|launch|start)\s+(?:the\s+)?(.+?)[.!?]*$/i);
  if (genericOpen && !/\b(?:notes?|files?|pet|gallery|goals?|inbox|providers?|settings?\s+tab)\b/i.test(genericOpen[1])) {
    const appName = genericOpen[1].trim();
    return {
      reply: `Opening ${appName}…`,
      providerUsed: "local",
      actions: [{ type: "open_app", app: appName }],
      mood: "wave",
    };
  }

  const appMap: Array<[RegExp, string, string]> = [
    [/\b(?:open|launch|start)\b.*\bcamera\b/i, "camera", "Camera"],
    [/\b(?:open|launch|start)\b.*\bcalc(?:ulator)?\b/i, "calculator", "Calculator"],
    [/\b(?:open|launch|start)\b.*\bnotepad\b/i, "notepad", "Notepad"],
    [/\b(?:open|launch|start)\b.*\b(?:windows\s*settings|settings)\b/i, "settings", "Windows Settings"],
    [/\b(?:open|launch|start)\b.*\b(?:terminal|powershell|cmd)\b/i, "terminal", "Windows Terminal"],
    [/\b(?:open|launch|start)\b.*\bpaint\b/i, "paint", "Paint"],
  ];
  for (const [pattern, appKey, label] of appMap) {
    if (pattern.test(lower)) {
      return {
        reply: `Opening ${label}.`,
        providerUsed: "local",
        actions: [{ type: "open_app", app: appKey }],
        mood: "wave",
      };
    }
  }

  if (/\b(?:open|launch|start|show)\b.*\b(?:file\s*mana?ger|file\s*explorer|windows\s*explorer|explorer)\b/i.test(lower)) {
    return {
      reply: "Opening Windows File Explorer.",
      providerUsed: "local",
      actions: [{ type: "open_file_manager" }],
      mood: "wave",
    };
  }
  if (/\b(?:open|show)\b.*\b(?:local\s*files|files?\s*tab)\b/i.test(lower)) {
    return {
      reply: "Opening Local files.",
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "files" }],
      mood: "wave",
    };
  }

  // Pet / gallery navigation
  if (/\b(change|switch|pick|show|open)\b.*\b(pet|mascot|character|gallery|mini)\b/i.test(lower)) {
    return {
      reply: "Opening Mini & Pets so you can swap between Mochi, Pip, Pebble, Spark, or None.",
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "pets" }],
      mood: "wave",
    };
  }

  // AI provider setup navigation
  if (/\b(ollama|gemini|groq|openrouter|api\s*key|provider|cost|free\s*ai)\b/i.test(lower)) {
    return {
      reply: "You can run completely free with Local Tools, local Ollama, or a free-tier BYOK key (Gemini / Groq / OpenRouter :free). Opening AI & Cost.",
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "providers" }],
      mood: "speaking",
    };
  }

  // List or search notes
  if (/\b(list|show|view|search|find)\b.*\bnotes?\b/i.test(lower)) {
    const queryMatch = lower.match(/\bnotes?\s+(?:about|for|matching|with)\s+(.+)$/);
    const term = queryMatch?.[1]?.trim() ?? "";
    const hits = term
      ? notes.filter((n) => `${n.title}\n${n.body}`.toLowerCase().includes(term))
      : notes;
    if (hits.length === 0) {
      return {
        reply: term
          ? `No saved notes matched “${term}”. Say “save a note: ...” to create one.`
          : "You don’t have any notes saved yet. Try “save a note: buy milk”.",
        providerUsed: "local",
        actions: [{ type: "open_tab", tab: "notes" }],
        mood: "speaking",
      };
    }
    const lines = hits.slice(0, 6).map((n) => `• ${n.title}${n.body ? ` — ${n.body.slice(0, 48)}` : ""}`);
    return {
      reply: `Here ${hits.length === 1 ? "is your note" : `are ${hits.length} notes`}:\n${lines.join("\n")}`,
      providerUsed: "local",
      actions: [{ type: "open_tab", tab: "notes" }],
      mood: "speaking",
    };
  }

  // Create note
  const note = parseNoteIntent(text);
  if (note) {
    return {
      reply: `Saved note “${note.title}” locally on this device.`,
      providerUsed: "local",
      actions: [{ type: "create_note", title: note.title, body: note.body }],
      mood: "wave",
    };
  }

  // Search workspace files
  const query = parseSearchIntent(text);
  if (query) {
    return {
      reply: workspaceFolder
        ? `Searching your selected folder for “${query}”…`
        : `To search for “${query}”, pick a workspace folder in Local Files first. I never scan your whole drive.`,
      providerUsed: "local",
      actions: workspaceFolder ? [{ type: "search_files", query }] : [{ type: "open_tab", tab: "files" }],
      mood: "speaking",
    };
  }

  // Checklist
  const checklist = parseChecklistIntent(text);
  if (checklist !== null) {
    return {
      reply: checklist.length
        ? `Here’s your checklist:\n${checklist.map((item) => `□ ${item}`).join("\n")}`
        : "Try listing items after a colon, e.g. “make a checklist: outline, draft, review”.",
      providerUsed: "local",
      actions: [],
      mood: "speaking",
    };
  }

  // Time / date helper
  if (/\b(what time|current time|today'?s? date|what day)\b/i.test(lower)) {
    const now = new Date();
    return {
      reply: `It’s ${now.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })} on ${now.toLocaleDateString([], { weekday: "long", month: "short", day: "numeric" })}.`,
      providerUsed: "local",
      actions: [],
      mood: "speaking",
    };
  }

  // Help / capabilities
  if (/^(help|\?|what can you do|commands)\b/i.test(lower)) {
    return {
      reply: [
        "Here’s what works free & offline right now:",
        "• Notes: “save a note: title — details” or “show my notes”",
        "• Files: “find budget” (inside your chosen folder only)",
        "• Lists: “make a checklist: item 1, item 2”",
        "• Pets: “open pet gallery”",
        "• Free AI chat: connect Ollama or a free Gemini / Groq / OpenRouter key in AI & Cost.",
      ].join("\n"),
      providerUsed: "local",
      actions: [],
      mood: "speaking",
    };
  }

  return {
    reply:
      "I’m in $0 Local Tools mode right now, so I can save/list notes, search your chosen folder, and build checklists. For open-ended AI chat, connect free local Ollama or a free-tier BYOK key in AI & Cost.",
    providerUsed: "local",
    actions: [],
    mood: "speaking",
  };
}

function getModelForProvider(settings: PetSettings, provider: AiProvider): string {
  switch (provider) {
    case "ollama": return settings.ollamaModel;
    case "gemini": return settings.geminiModel;
    case "groq": return settings.groqModel;
    case "openrouter": return settings.openrouterModel;
    default: return "local-tools";
  }
}

export async function runAssistantTurn(raw: string, ctx: ToolContext): Promise<AiTurnResult> {
  const { settings, notes, history, workspaceFolder } = ctx;
  const provider = settings.aiProvider;

  // Always run deterministic local tool intents immediately for notes/files/pet commands.
  const localAttempt = runLocalIntentEngine(raw, notes, workspaceFolder);
  if (localAttempt.actions.length > 0 || provider === "local") {
    return localAttempt;
  }

  // External / local LLM call via Rust backend proxy.
  if (!("__TAURI_INTERNALS__" in window)) {
    return {
      ...localAttempt,
      reply: `${localAttempt.reply}\n(Tip: run the desktop app via Tauri to reach ${providerLabel(provider)}.)`,
    };
  }

  const apiKey =
    provider === "gemini" || provider === "groq" || provider === "openrouter"
      ? settings.byokKeys[provider] ?? null
      : null;

  const trimmedHistory = history
    .slice(-8)
    .map((m) => ({ role: m.role, content: m.text }));

  try {
    const command = provider === "ollama" ? "ollama_tool_chat" : "ai_chat_request";
    const response = await invoke<{ reply: string; provider: string; model: string }>(command, {
      payload: {
        provider,
        model: getModelForProvider(settings, provider),
        ollamaUrl: settings.ollamaUrl,
        apiKey,
        systemPrompt:
          provider === "ollama"
            ? "You are Terminal Buddy, a helpful Windows desktop assistant. Use the provided tools whenever the user asks to open/close an app, read text inside an open window (like Settings, Windows Update, Notepad, or Browser), list running apps, or check CPU/RAM. Report ONLY real tool output concisely. NEVER claim you opened, closed, checked, or read something without calling a tool first."
            : "You are Terminal Buddy, a cute, helpful, concise desktop companion. Keep answers short, practical, and friendly. NEVER pretend or claim that you opened an app, ran a command, or checked CPU/files unless a built-in tool actually ran it.",
        messages: [...trimmedHistory, { role: "user", content: raw.trim() }],
      },
    });
    return {
      reply: response.reply,
      providerUsed: provider,
      actions: [],
      mood: "speaking",
    };
  } catch (error) {
    return {
      reply: `Could not reach ${providerLabel(provider)} (${String(error)}).\nFalling back to local helper — try a note/checklist command or check AI & Cost settings.`,
      providerUsed: "local",
      actions: [],
      mood: "speaking",
    };
  }
}

export function buildDynamicTouchFallback(petName: string, provider: AiProvider, sentinelBadge: string): string {
  if (sentinelBadge) return `${petName}: ${sentinelBadge} — click ◎ to review.`;
  const hour = new Date().getHours();
  const timeGreeting = hour < 12 ? "Morning" : hour < 18 ? "Afternoon" : "Evening";
  const timeStr = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const options = [
    `${timeGreeting}! ${petName} is online (${providerLabel(provider)}).`,
    `It’s ${timeStr} — want to check CPU or jot a note?`,
    `${petName} here! Click ✎ to chat or set a Muse goal.`,
    `All systems ready at ${timeStr}. What’s next?`,
  ];
  return options[Math.floor(Math.random() * options.length)];
}

export async function generateDynamicTouchGreeting(
  petName: string,
  settings: PetSettings,
): Promise<string | null> {
  if (settings.aiProvider === "local" || !("__TAURI_INTERNALS__" in window)) return null;
  const apiKey =
    settings.aiProvider === "gemini" || settings.aiProvider === "groq" || settings.aiProvider === "openrouter"
      ? settings.byokKeys[settings.aiProvider] ?? null
      : null;
  try {
    const res = await invoke<{ reply: string }>("ai_chat_request", {
      payload: {
        provider: settings.aiProvider,
        model: getModelForProvider(settings, settings.aiProvider),
        ollamaUrl: settings.ollamaUrl,
        apiKey,
        systemPrompt: `You are ${petName}, a cute floating desktop mascot. Reply with ONE fresh, friendly 4-8 word greeting for the user. Never repeat the same cliché; no quotes.`,
        messages: [{ role: "user", content: `The user just tapped you at ${new Date().toLocaleTimeString()}. Say something brief and cheerful!` }],
      },
    });
    const clean = res.reply.replace(/^["']|["']$/g, "").trim();
    return clean ? clean.slice(0, 80) : null;
  } catch {
    return null;
  }
}
