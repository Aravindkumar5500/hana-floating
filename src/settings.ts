import { DEFAULT_PET_ID, type PetEntry } from "./petCatalog";

export type MotionMode = "system" | "full" | "reduced";
export type AiProvider = "local" | "ollama" | "gemini" | "groq" | "openrouter";

export type PetSettings = {
  scale: number;
  motion: MotionMode;
  launchAtLogin: boolean;
  position: { x: number; y: number } | null;
  activePet: string;
  customPets: PetEntry[];
  aiProvider: AiProvider;
  ollamaUrl: string;
  ollamaModel: string;
  geminiModel: string;
  groqModel: string;
  openrouterModel: string;
  byokKeys: Partial<Record<"gemini" | "groq" | "openrouter", string>>;
  shortcutLabel: string;
  showDiagnostics: boolean;
  googleClientId: string;
  googleAutoSync: boolean;
};

export const DEFAULT_OLLAMA_URL = "http://127.0.0.1:11434";
export const DEFAULT_MODELS = {
  ollama: "qwen2.5:1.5b",
  gemini: "gemini-2.0-flash",
  groq: "llama-3.3-70b-versatile",
  openrouter: "meta-llama/llama-3.3-70b-instruct:free",
} as const;

export const DEFAULT_SETTINGS: PetSettings = {
  scale: 100,
  motion: "system",
  launchAtLogin: false,
  position: null,
  activePet: DEFAULT_PET_ID,
  customPets: [],
  aiProvider: "local",
  ollamaUrl: DEFAULT_OLLAMA_URL,
  ollamaModel: DEFAULT_MODELS.ollama,
  geminiModel: DEFAULT_MODELS.gemini,
  groqModel: DEFAULT_MODELS.groq,
  openrouterModel: DEFAULT_MODELS.openrouter,
  byokKeys: {},
  shortcutLabel: "Alt+Win+P",
  showDiagnostics: false,
  googleClientId: "",
  googleAutoSync: false,
};

export function shouldReduceMotion(mode: MotionMode, systemPrefersReduced: boolean): boolean {
  return mode === "reduced" || (mode === "system" && systemPrefersReduced);
}

const E2E = import.meta.env.VITE_E2E === "1";
const KEY = E2E ? "terminal-buddy.preferences.e2e.v1" : "terminal-buddy.preferences.v1";
const STORE_FILE = E2E ? "settings.e2e.json" : "settings.json";
const VALID_PROVIDERS: AiProvider[] = ["local", "ollama", "gemini", "groq", "openrouter"];

function normalizeUrl(raw: unknown): string {
  if (typeof raw !== "string" || !raw.trim()) return DEFAULT_OLLAMA_URL;
  try {
    const parsed = new URL(raw.trim());
    if (
      parsed.protocol === "http:" &&
      !parsed.username &&
      !parsed.password &&
      (parsed.hostname === "127.0.0.1" || parsed.hostname === "localhost")
    ) {
      return `http://${parsed.hostname}:${parsed.port || "11434"}`;
    }
  } catch {
    // invalid URL falls back to local default
  }
  return DEFAULT_OLLAMA_URL;
}

function normalizeCustomPets(raw: unknown): PetEntry[] {
  if (!Array.isArray(raw)) return [];
  return raw.filter((item): item is PetEntry =>
    Boolean(item && typeof item === "object" && typeof (item as PetEntry).id === "string" && typeof (item as PetEntry).name === "string"),
  );
}

export function normalizeSettings(value: Partial<PetSettings> | null | undefined): PetSettings {
  const aiProvider: AiProvider = VALID_PROVIDERS.includes((value?.aiProvider ?? "") as AiProvider)
    ? (value!.aiProvider as AiProvider)
    : "local";
  const byokKeys: PetSettings["byokKeys"] = {};
  if (value?.byokKeys && typeof value.byokKeys === "object") {
    for (const provider of ["gemini", "groq", "openrouter"] as const) {
      const k = value.byokKeys[provider];
      if (typeof k === "string" && k.trim()) byokKeys[provider] = k.trim();
    }
  }
  return {
    scale: Math.max(80, Math.min(120, Number(value?.scale) || 100)),
    motion: ["system", "full", "reduced"].includes(value?.motion ?? "") ? value!.motion! : "system",
    launchAtLogin: value?.launchAtLogin === true,
    position:
      value?.position && Number.isFinite(value.position.x) && Number.isFinite(value.position.y)
        ? value.position
        : null,
    activePet: typeof value?.activePet === "string" && value.activePet.trim() ? value.activePet.trim() : DEFAULT_PET_ID,
    customPets: normalizeCustomPets(value?.customPets),
    aiProvider,
    ollamaUrl: normalizeUrl(value?.ollamaUrl),
    ollamaModel: typeof value?.ollamaModel === "string" && value.ollamaModel.trim() ? value.ollamaModel.trim() : DEFAULT_MODELS.ollama,
    geminiModel: typeof value?.geminiModel === "string" && value.geminiModel.trim() ? value.geminiModel.trim() : DEFAULT_MODELS.gemini,
    groqModel: typeof value?.groqModel === "string" && value.groqModel.trim() ? value.groqModel.trim() : DEFAULT_MODELS.groq,
    openrouterModel: typeof value?.openrouterModel === "string" && value.openrouterModel.trim() ? value.openrouterModel.trim() : DEFAULT_MODELS.openrouter,
    byokKeys,
    shortcutLabel: typeof value?.shortcutLabel === "string" && value.shortcutLabel.trim() ? value.shortcutLabel.trim() : "Alt+Win+P",
    showDiagnostics: value?.showDiagnostics === true,
    googleClientId: typeof value?.googleClientId === "string" ? value.googleClientId.trim() : "",
    googleAutoSync: value?.googleAutoSync === true,
  };
}

export async function readSettings(): Promise<PetSettings> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const store = await load(STORE_FILE, { defaults: { preferences: DEFAULT_SETTINGS }, autoSave: true });
      await store.reload();
      return normalizeSettings(await store.get<PetSettings>("preferences"));
    }
    return normalizeSettings(JSON.parse(localStorage.getItem(KEY) ?? "null"));
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export async function writeSettings(settings: PetSettings): Promise<void> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const { invoke } = await import("@tauri-apps/api/core");
      const store = await load(STORE_FILE, { defaults: { preferences: DEFAULT_SETTINGS }, autoSave: true });
      await store.set("preferences", settings);
      await store.save();
      void invoke("notify_settings_changed").catch(() => {});
      return;
    }
    localStorage.setItem(KEY, JSON.stringify(settings));
  } catch (error) {
    console.warn("Could not save local preferences", error);
  }
}
