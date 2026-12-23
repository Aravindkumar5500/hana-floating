import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { AiProvider, PetSettings } from "./settings";

export type AgentStreamKind = "status" | "delta" | "done" | "error";

export type AgentStreamEvent = {
  runId: string;
  kind: AgentStreamKind;
  content: string;
};

export type AppIntentAction =
  | "open"
  | "close"
  | "list_running"
  | "system_stats"
  | "open_file_manager"
  | "open_task_manager"
  | "close_task_manager";

export type AgentIntent =
  | { kind: "note"; title: string; body: string }
  | { kind: "checklist"; items: string[] }
  | { kind: "file_search"; query: string }
  | { kind: "application"; action: AppIntentAction; target: string }
  | { kind: "reminder"; minutes: number; message: string }
  | { kind: "goal"; goal: string }
  | { kind: "conversation_fallback"; prompt: string };

export type AgentRunStatus = "idle" | "running" | "completed" | "cancelled" | "failed";

export type AgentTurnOutput = {
  runId: string;
  intent: AgentIntent;
  reply: string;
  status: AgentRunStatus;
  modeLabel: string;
};

export type AgentRunSnapshot = {
  runId: string;
  status: AgentRunStatus;
  intentKind: string;
  startedAtMs: number;
  updatedAtMs: number;
  error: string | null;
};

export type AgentStatusView = {
  activeRun: AgentRunSnapshot | null;
  recentRuns: AgentRunSnapshot[];
};

export type GoalStatus =
  | "draft"
  | "planned"
  | "ready"
  | "running"
  | "paused"
  | "waiting_for_approval"
  | "completed"
  | "failed"
  | "cancelled";

export type GoalStepStatus =
  | "pending"
  | "running"
  | "waiting_for_approval"
  | "completed"
  | "failed"
  | "rejected"
  | "cancelled";

export type GoalStepKind = "informational" | "tool_action" | "memory_write" | "reminder_create";

export type GoalStep = {
  id: string;
  index: number;
  title: string;
  kind: GoalStepKind;
  toolName: string | null;
  toolArgs: Record<string, unknown>;
  expectedOutcome: string;
  requiresApproval: boolean;
  status: GoalStepStatus;
  output: string | null;
  error: string | null;
  retryCount: number;
  maxRetries: number;
  startedAtMs: number | null;
  completedAtMs: number | null;
};

export type GoalRecord = {
  id: string;
  objective: string;
  steps: GoalStep[];
  currentStepIndex: number;
  status: GoalStatus;
  activeRunId: string | null;
  lastError: string | null;
  createdAtMs: number;
  updatedAtMs: number;
  completedAtMs: number | null;
};

export function assistantModeLabel(provider: AiProvider): string {
  return provider === "local" ? "Local Mode" : "Connected AI";
}

export function sanitizeUserError(err: unknown): string {
  const raw = String(err ?? "Something went wrong.");
  return raw
    .replace(/\b(ollama|gemini|groq|openrouter)\b/gi, "AI service")
    .replace(/https?:\/\/\S+/gi, "[endpoint]");
}

export function createClientRunId(): string {
  return `run_${crypto.randomUUID()}`;
}

export function getModelForSettings(settings: PetSettings): string {
  switch (settings.aiProvider) {
    case "ollama":
      return settings.ollamaModel;
    case "gemini":
      return settings.geminiModel;
    case "groq":
      return settings.groqModel;
    case "openrouter":
      return settings.openrouterModel;
    default:
      return "";
  }
}

function browserFallbackTurn(runId: string, prompt: string): AgentTurnOutput {
  const trimmed = prompt.trim();
  const lower = trimmed.toLowerCase();
  if (/^(?:goal|muse)\s*[:\-]?$/i.test(lower) || /^(?:set|create|add|new)\s+(?:a\s+)?goal$/i.test(lower)) {
    return {
      runId,
      intent: { kind: "goal", goal: "" },
      reply: "What goal would you like me to plan? Try “goal: review my notes and save a sprint plan”.",
      status: "completed",
      modeLabel: "Local Mode",
    };
  }
  const nlGoal = trimmed.match(/^(?:i\s+(?:want\s+to\s+)?set|set|create|add|make|start)\s+(?:a\s+new\s+|a\s+|new\s+)?goal(?:\s+(?:for|to|about))?[:\-\s]+([\s\S]+)$/i);
  if (lower.startsWith("goal:") || lower.startsWith("muse:") || nlGoal) {
    const goal = nlGoal ? nlGoal[1].trim() : trimmed.slice(5).trim();
    return {
      runId,
      intent: { kind: "goal", goal },
      reply: goal ? `Planning goal: “${goal}”.` : "What goal would you like me to plan?",
      status: "completed",
      modeLabel: "Local Mode",
    };
  }
  if (/^(?:save|add|create|write|jot)\s+(?:a\s+)?note[:\s]/i.test(lower) || /^(?:note|remember):/i.test(lower)) {
    const body = trimmed.replace(/^(?:(?:save|add|create|write|jot)\s+(?:a\s+)?note|note|remember)[:\s—-]*/i, "").trim();
    const [title, rest] = body.includes("—") ? body.split("—", 2) : [body.slice(0, 48), body];
    return {
      runId,
      intent: { kind: "note", title: title.trim() || "Quick note", body: (rest ?? body).trim() },
      reply: `Ready to save note “${title.trim() || "Quick note"}”.`,
      status: "completed",
      modeLabel: "Local Mode",
    };
  }
  return {
    runId,
    intent: { kind: "conversation_fallback", prompt: trimmed },
    reply: "I’m in Local Mode right now. Run the desktop app to use full local or connected AI.",
    status: "completed",
    modeLabel: "Local Mode",
  };
}

export async function sendAgentMessage(input: {
  runId?: string;
  prompt: string;
  settings: PetSettings;
}): Promise<AgentTurnOutput> {
  const runId = input.runId ?? createClientRunId();
  if (!("__TAURI_INTERNALS__" in window)) {
    return browserFallbackTurn(runId, input.prompt);
  }
  return invoke<AgentTurnOutput>("agent_send_message", {
    payload: {
      runId,
      prompt: input.prompt,
      provider: input.settings.aiProvider,
      model: getModelForSettings(input.settings),
      ollamaUrl: input.settings.ollamaUrl,
    },
  });
}

export async function cancelAgentRun(runId: string): Promise<AgentRunSnapshot | null> {
  if (!("__TAURI_INTERNALS__" in window)) return null;
  return invoke<AgentRunSnapshot>("agent_cancel_run", { runId });
}

export async function getAgentRunStatus(): Promise<AgentStatusView> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return { activeRun: null, recentRuns: [] };
  }
  return invoke<AgentStatusView>("agent_get_run_status");
}

export async function createAndPlanGoal(input: {
  objective: string;
  settings: PetSettings;
}): Promise<GoalRecord> {
  if (!("__TAURI_INTERNALS__" in window)) {
    const now = Date.now();
    return {
      id: `goal_${crypto.randomUUID()}`,
      objective: input.objective,
      steps: [],
      currentStepIndex: 0,
      status: "ready",
      activeRunId: null,
      lastError: null,
      createdAtMs: now,
      updatedAtMs: now,
      completedAtMs: null,
    };
  }
  return invoke<GoalRecord>("goal_create_and_plan", {
    payload: {
      objective: input.objective,
      provider: input.settings.aiProvider,
      model: getModelForSettings(input.settings),
      ollamaUrl: input.settings.ollamaUrl,
    },
  });
}

export async function listGoals(status?: GoalStatus): Promise<GoalRecord[]> {
  if (!("__TAURI_INTERNALS__" in window)) return [];
  const res = await invoke<GoalRecord[]>("goal_list", { status: status ?? null });
  return Array.isArray(res) ? res : [];
}

export async function startGoal(goalId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_start", { goalId });
}

export async function approveGoalStep(goalId: string, stepId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_approve_step", { goalId, stepId, approvalId: null });
}

export async function rejectGoalStep(goalId: string, stepId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_reject_step", { goalId, stepId });
}

export async function pauseGoal(goalId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_pause", { goalId });
}

export async function resumeGoal(goalId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_resume", { goalId });
}

export async function cancelGoal(goalId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_cancel", { goalId });
}

export async function retryGoalStep(goalId: string, stepId: string): Promise<GoalRecord> {
  return invoke<GoalRecord>("goal_retry_step", { goalId, stepId });
}

export async function deleteGoal(goalId: string): Promise<boolean> {
  if (!("__TAURI_INTERNALS__" in window)) return true;
  return invoke<boolean>("goal_delete", { goalId });
}

export function subscribeAgentStream(onEvent: (event: AgentStreamEvent) => void): Promise<() => void> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return Promise.resolve(() => {});
  }
  return listen<AgentStreamEvent>("agent://stream", (event) => {
    onEvent(event.payload);
  });
}

export function subscribeAgentGoals(onUpdate: () => void): Promise<() => void> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return Promise.resolve(() => {});
  }
  return listen("agent://goals", () => {
    onUpdate();
  });
}
