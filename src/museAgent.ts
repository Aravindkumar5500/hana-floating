import { invoke } from "@tauri-apps/api/core";
import type { LocalNote } from "./assistantData";
import { checkOllamaStatus } from "./aiClient";
import type { PetSettings } from "./settings";

export type MuseStepKind =
  | "search_files"
  | "read_file"
  | "search_notes"
  | "summarize"
  | "create_note"
  | "move_file"
  | "create_reminder";

export type MuseStepStatus =
  | "pending"
  | "running"
  | "awaiting_approval"
  | "done"
  | "rejected"
  | "failed";

export type MuseStep = {
  id: string;
  title: string;
  kind: MuseStepKind;
  requiresApproval: boolean;
  status: MuseStepStatus;
  params: Record<string, string>;
  output?: string;
};

export type MuseGoal = {
  id: string;
  title: string;
  status: "running" | "awaiting_approval" | "done" | "paused";
  steps: MuseStep[];
  createdAt: number;
  updatedAt: number;
};

export type MuseReminder = {
  id: string;
  text: string;
  dueAt: number;
  triggered: boolean;
  done: boolean;
};

const E2E = import.meta.env.VITE_E2E === "1";

async function readLocal<T>(file: string, key: string, fallback: T): Promise<T> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(file, { defaults: { [key]: fallback }, autoSave: true });
      return (await store.get<T>(key)) ?? fallback;
    }
    return JSON.parse(localStorage.getItem(`terminal-buddy.${key}.v1`) ?? "null") ?? fallback;
  } catch {
    return fallback;
  }
}

async function writeLocal<T>(file: string, key: string, value: T): Promise<void> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(file, { autoSave: true });
      await store.set(key, value);
      await store.save();
      return;
    }
    localStorage.setItem(`terminal-buddy.${key}.v1`, JSON.stringify(value));
  } catch (error) {
    console.warn(`Could not save ${key}`, error);
  }
}

export const readMuseGoals = () =>
  readLocal<MuseGoal[]>(E2E ? "muse-goals.e2e.json" : "muse-goals.json", "museGoals", []);
export const writeMuseGoals = (goals: MuseGoal[]) =>
  writeLocal(E2E ? "muse-goals.e2e.json" : "muse-goals.json", "museGoals", goals.slice(0, 30));

export const readMuseReminders = () =>
  readLocal<MuseReminder[]>(E2E ? "muse-reminders.e2e.json" : "muse-reminders.json", "museReminders", []);
export const writeMuseReminders = (items: MuseReminder[]) =>
  writeLocal(E2E ? "muse-reminders.e2e.json" : "muse-reminders.json", "museReminders", items.slice(0, 40));

export function parseReminderMinutes(text: string): { minutes: number; message: string } | null {
  const m = text.match(/remind\s+me\s+(?:in\s+)?(\d+)\s*(hours?|hrs|hr|minutes?|mins|min|h|m)\b\s*(?:to\s+|about\s+)?([\s\S]+)$/i);
  if (!m) return null;
  const rawNum = Number(m[1]);
  if (!Number.isFinite(rawNum) || rawNum <= 0) return null;
  const unit = m[2].toLowerCase();
  const minutes = unit.startsWith("h") ? rawNum * 60 : rawNum;
  const message = m[3].trim() || "Scheduled Muse check-in";
  return { minutes, message };
}

export function buildDeterministicPlan(goalText: string, hasWorkspace: boolean): MuseStep[] {
  const lower = goalText.toLowerCase();
  const steps: MuseStep[] = [];

  const reminder = parseReminderMinutes(goalText);
  if (reminder) {
    steps.push({
      id: crypto.randomUUID(),
      title: `Schedule reminder in ${reminder.minutes} min: ${reminder.message}`,
      kind: "create_reminder",
      requiresApproval: true,
      status: "pending",
      params: { minutes: String(reminder.minutes), text: reminder.message },
    });
    return steps;
  }

  const searchMatch = goalText.match(/(?:find|search|scan|check|summarize)\s+(?:files?\s+(?:for|about)\s+)?["']?([a-z0-9._\- ]{2,40})["']?/i);
  if (hasWorkspace && (/\b(file|files|doc|docs|folder|code|readme|project|budget)\b/i.test(lower) || searchMatch)) {
    const query = searchMatch?.[1]?.trim() || goalText.split(/\s+/).slice(-2).join(" ");
    steps.push({
      id: crypto.randomUUID(),
      title: `Search workspace for “${query}”`,
      kind: "search_files",
      requiresApproval: false,
      status: "pending",
      params: { query },
    });
  }

  if (/\b(note|notes|idea|ideas|memory|remember)\b/i.test(lower) || steps.length === 0) {
    const term = searchMatch?.[1]?.trim() ?? "";
    steps.push({
      id: crypto.randomUUID(),
      title: term ? `Search local notes for “${term}”` : "Review existing local notes",
      kind: "search_notes",
      requiresApproval: false,
      status: "pending",
      params: { query: term },
    });
  }

  steps.push({
    id: crypto.randomUUID(),
    title: "Synthesize findings and action plan",
    kind: "summarize",
    requiresApproval: false,
    status: "pending",
    params: { goal: goalText },
  });

  if (/\b(save|create|write|draft|note|plan|report|checklist|organize)\b/i.test(lower)) {
    steps.push({
      id: crypto.randomUUID(),
      title: `Save summary note for “${goalText.slice(0, 36)}”`,
      kind: "create_note",
      requiresApproval: true,
      status: "pending",
      params: { title: `Muse: ${goalText.slice(0, 42)}` },
    });
  }

  return steps;
}

export async function planMuseGoal(
  goalText: string,
  settings: PetSettings,
  hasWorkspace: boolean,
): Promise<MuseStep[]> {
  const fallback = buildDeterministicPlan(goalText, hasWorkspace);

  // If user wants a reminder, deterministic step is exact.
  if (parseReminderMinutes(goalText)) return fallback;

  // Use local Ollama or BYOK to refine step titles/summary when available.
  if (settings.aiProvider !== "local" && "__TAURI_INTERNALS__" in window) {
    try {
      if (settings.aiProvider === "ollama") {
        const status = await checkOllamaStatus(settings.ollamaUrl);
        if (!status.running) return fallback;
      }
      const apiKey =
        settings.aiProvider === "gemini" || settings.aiProvider === "groq" || settings.aiProvider === "openrouter"
          ? settings.byokKeys[settings.aiProvider] ?? null
          : null;
      const model =
        settings.aiProvider === "ollama"
          ? settings.ollamaModel
          : settings.aiProvider === "gemini"
            ? settings.geminiModel
            : settings.aiProvider === "groq"
              ? settings.groqModel
              : settings.openrouterModel;

      const resp = await invoke<{ reply: string }>("ai_chat_request", {
        payload: {
          provider: settings.aiProvider,
          model,
          ollamaUrl: settings.ollamaUrl,
          apiKey,
          systemPrompt:
            "You are Muse, an autonomous task planner. Return ONLY a JSON array of 2-4 concise step objects: [{\"title\":\"...\",\"kind\":\"search_notes|search_files|summarize|create_note\",\"query\":\"optional\"}]. Keep create_note last if saving output.",
          messages: [{ role: "user", content: `Goal: ${goalText}\nWorkspace selected: ${hasWorkspace}` }],
        },
      });
      const jsonMatch = resp.reply.match(/\[[\s\S]*\]/);
      if (jsonMatch) {
        const parsed = JSON.parse(jsonMatch[0]) as Array<{ title?: string; kind?: string; query?: string }>;
        if (Array.isArray(parsed) && parsed.length > 0) {
          return parsed.slice(0, 4).map((item) => {
            const kind: MuseStepKind =
              item.kind === "search_files" && hasWorkspace
                ? "search_files"
                : item.kind === "create_note"
                  ? "create_note"
                  : item.kind === "search_notes"
                    ? "search_notes"
                    : "summarize";
            return {
              id: crypto.randomUUID(),
              title: String(item.title || "Execute step").slice(0, 80),
              kind,
              requiresApproval: kind === "create_note",
              status: "pending",
              params: {
                query: String(item.query || ""),
                goal: goalText,
                title: `Muse: ${goalText.slice(0, 40)}`,
              },
            };
          });
        }
      }
    } catch {
      // Fall back cleanly to deterministic planner.
    }
  }

  return fallback;
}

export async function executeReadStep(
  step: MuseStep,
  context: {
    notes: LocalNote[];
    previousOutputs: string[];
    settings: PetSettings;
    hasWorkspace: boolean;
  },
): Promise<string> {
  if (step.kind === "search_notes") {
    const q = (step.params.query || "").toLowerCase();
    const hits = q
      ? context.notes.filter((n) => `${n.title}\n${n.body}`.toLowerCase().includes(q))
      : context.notes;
    if (hits.length === 0) return "No matching local notes found.";
    return hits
      .slice(0, 5)
      .map((n) => `• ${n.title}: ${n.body.slice(0, 90) || "(empty)"}`)
      .join("\n");
  }

  if (step.kind === "search_files") {
    if (!context.hasWorkspace || !("__TAURI_INTERNALS__" in window)) {
      return "Skipped file search (no workspace folder selected).";
    }
    const q = step.params.query?.trim() || "readme";
    const entries = await invoke<Array<{ path: string; name: string }>>("search_workspace", { query: q });
    if (entries.length === 0) return `No workspace files matched “${q}”.`;
    return entries
      .slice(0, 6)
      .map((e) => `• ${e.path}`)
      .join("\n");
  }

  if (step.kind === "summarize") {
    const joined = context.previousOutputs.filter(Boolean).join("\n\n");
    if (context.settings.aiProvider !== "local" && "__TAURI_INTERNALS__" in window) {
      try {
        const apiKey =
          context.settings.aiProvider === "gemini" ||
          context.settings.aiProvider === "groq" ||
          context.settings.aiProvider === "openrouter"
            ? context.settings.byokKeys[context.settings.aiProvider] ?? null
            : null;
        const model =
          context.settings.aiProvider === "ollama"
            ? context.settings.ollamaModel
            : context.settings.aiProvider === "gemini"
              ? context.settings.geminiModel
              : context.settings.aiProvider === "groq"
                ? context.settings.groqModel
                : context.settings.openrouterModel;
        const resp = await invoke<{ reply: string }>("ai_chat_request", {
          payload: {
            provider: context.settings.aiProvider,
            model,
            ollamaUrl: context.settings.ollamaUrl,
            apiKey,
            systemPrompt:
              "You are Muse. Summarize the gathered context into a concise, actionable 3-5 bullet result.",
            messages: [
              {
                role: "user",
                content: `Goal: ${step.params.goal || "Summarize"}\n\nContext gathered:\n${joined || "No files/notes matched; provide a practical starter plan."}`,
              },
            ],
          },
        });
        return resp.reply;
      } catch {
        // Fall through to deterministic summary.
      }
    }
    return joined
      ? `Compiled findings:\n${joined}`
      : `Prepared action checklist for “${step.params.goal || "your goal"}”.`;
  }

  return "Step completed.";
}
