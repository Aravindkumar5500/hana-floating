export type LocalNote = { id: string; title: string; body: string; updatedAt: number };
export type AgentStep = { id: string; request: string; result: string; createdAt: number };
export type ChatMessage = { id: string; role: "user" | "assistant"; text: string; createdAt: number; provider?: string };

const E2E = import.meta.env.VITE_E2E === "1";

export const WELCOME_MESSAGE: ChatMessage = {
  id: "welcome",
  role: "assistant",
  text: "Hi! I’m your floating desktop buddy. Ask me to save a note, find a file, build a checklist, or connect free local Ollama / BYOK cloud AI.",
  createdAt: Date.now(),
  provider: "local",
};

async function readCollection<T>(file: string, key: string, fallback: T): Promise<T> {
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

async function writeCollection<T>(file: string, key: string, value: T): Promise<void> {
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
    console.error(`Could not save local ${key}`, error);
  }
}

export const readNotes = () => readCollection<LocalNote[]>(E2E ? "notes.e2e.json" : "notes.json", "notes", []);
export const writeNotes = (notes: LocalNote[]) => writeCollection(E2E ? "notes.e2e.json" : "notes.json", "notes", notes);
export const readTaskHistory = () => readCollection<AgentStep[]>(E2E ? "assistant-history.e2e.json" : "assistant-history.json", "tasks", []);
export const writeTaskHistory = (tasks: AgentStep[]) => writeCollection(E2E ? "assistant-history.e2e.json" : "assistant-history.json", "tasks", tasks);
export const readChatMessages = () =>
  readCollection<ChatMessage[]>(E2E ? "chat.e2e.json" : "chat.json", "messages", [WELCOME_MESSAGE]);
export const writeChatMessages = (messages: ChatMessage[]) =>
  writeCollection(E2E ? "chat.e2e.json" : "chat.json", "messages", messages.slice(-80));
