import { invoke } from "@tauri-apps/api/core";
import { assistantModeLabel, sendAgentMessage } from "./agentClient";
import type { AiProvider, PetSettings } from "./settings";

export type OllamaStatus = {
  running: boolean;
  url: string;
  models: string[];
  error: string | null;
};

/** Used strictly inside the AI & Cost configuration tab, never in chat/goal/error UI. */
export function providerLabel(provider: AiProvider): string {
  switch (provider) {
    case "ollama":
      return "Ollama Local";
    case "gemini":
      return "Gemini Free";
    case "groq":
      return "Groq Free";
    case "openrouter":
      return "OpenRouter :free";
    default:
      return "Local Tools";
  }
}

export async function checkOllamaStatus(url?: string): Promise<OllamaStatus> {
  if (!("__TAURI_INTERNALS__" in window)) {
    return {
      running: false,
      url: url ?? "http://127.0.0.1:11434",
      models: [],
      error: "Desktop app required to probe local AI.",
    };
  }
  try {
    return await invoke<OllamaStatus>("ollama_status", { baseUrl: url ?? null });
  } catch (error) {
    return {
      running: false,
      url: url ?? "http://127.0.0.1:11434",
      models: [],
      error: String(error),
    };
  }
}

export function buildDynamicTouchFallback(petName: string, provider: AiProvider, sentinelBadge: string): string {
  if (sentinelBadge) return `${petName}: ${sentinelBadge} — click ◎ to review.`;
  const hour = new Date().getHours();
  const timeGreeting = hour < 12 ? "Morning" : hour < 18 ? "Afternoon" : "Evening";
  const timeStr = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const options = [
    `${timeGreeting}! ${petName} is online (${assistantModeLabel(provider)}).`,
    `It’s ${timeStr} — want to check CPU or jot a note?`,
    `${petName} here! Click ✎ to chat or set a goal.`,
    `All systems ready at ${timeStr}. What’s next?`,
  ];
  return options[Math.floor(Math.random() * options.length)];
}

export async function generateDynamicTouchGreeting(
  petName: string,
  settings: PetSettings,
): Promise<string | null> {
  if (settings.aiProvider === "local" || !("__TAURI_INTERNALS__" in window)) return null;
  try {
    const res = await sendAgentMessage({
      prompt: `Give a brief, friendly 4-8 word greeting as ${petName} for ${new Date().toLocaleTimeString()}.`,
      settings,
    });
    const clean = res.reply.replace(/^["']|["']$/g, "").trim();
    return clean ? clean.slice(0, 80) : null;
  } catch {
    return null;
  }
}
