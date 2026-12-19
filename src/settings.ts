import { DEFAULT_PET_ID, type PetEntry } from "./petCatalog";

export type MotionMode = "system" | "full" | "reduced";
export type AiProvider = "local" | "ollama" | "gemini" | "groq" | "openrouter";
export type ByokProvider = "gemini" | "groq" | "openrouter";
export type ByokKeyStatusEntry = {
  configured: boolean;
  available: boolean;
  error?: string;
};
export type ByokKeyStatus = Record<ByokProvider, ByokKeyStatusEntry>;

export type ByokMigrationResult = {
  migrated: string[];
  skippedExisting: string[];
  conflicts: string[];
  failed: string[];
};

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
  shortcutLabel: string;
  showDiagnostics: boolean;
  googleClientId: string;
  googleAutoSync: boolean;
};

export const BYOK_PROVIDERS: ByokProvider[] = ["gemini", "groq", "openrouter"];
export const DEFAULT_BYOK_STATUS: ByokKeyStatus = {
  gemini: { configured: false, available: true },
  groq: { configured: false, available: true },
  openrouter: { configured: false, available: true },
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
    shortcutLabel: typeof value?.shortcutLabel === "string" && value.shortcutLabel.trim() ? value.shortcutLabel.trim() : "Alt+Win+P",
    showDiagnostics: value?.showDiagnostics === true,
    googleClientId: typeof value?.googleClientId === "string" ? value.googleClientId.trim() : "",
    googleAutoSync: value?.googleAutoSync === true,
  };
}

export function extractLegacyByokKeys(raw: unknown): Record<string, string> {
  if (!raw || typeof raw !== "object") return {};
  const legacy = (raw as Record<string, unknown>).byokKeys;
  if (!legacy || typeof legacy !== "object") return {};
  const extracted: Record<string, string> = {};
  for (const provider of BYOK_PROVIDERS) {
    const val = (legacy as Record<string, unknown>)[provider];
    if (typeof val === "string" && val.trim()) {
      extracted[provider] = val.trim();
    }
  }
  return extracted;
}

/**
 * Migrates legacy plaintext `byokKeys` out of settings without deleting any
 * credential until Windows Credential Manager confirms storage (or already has one).
 */
export async function migrateLegacyByokKeys(
  raw: Record<string, unknown>,
  migrateFn: (keys: Record<string, string>) => Promise<ByokMigrationResult>,
): Promise<{
  cleaned: Record<string, unknown>;
  changed: boolean;
  remainingFailed: string[];
  conflicts: string[];
  confirmedProviders: string[];
}> {
  const legacyKeys = extractLegacyByokKeys(raw);
  const hadLegacyProp = Object.prototype.hasOwnProperty.call(raw, "byokKeys");
  const keysToMigrate = Object.keys(legacyKeys);

  if (keysToMigrate.length === 0) {
    if (!hadLegacyProp) {
      return { cleaned: raw, changed: false, remainingFailed: [], conflicts: [], confirmedProviders: [] };
    }
    const cleaned = { ...raw };
    delete cleaned.byokKeys;
    return { cleaned, changed: true, remainingFailed: [], conflicts: [], confirmedProviders: [] };
  }

  let migration: ByokMigrationResult;
  try {
    migration = await migrateFn(legacyKeys);
  } catch {
    // Preserve every plaintext key when migration fails unexpectedly (e.g. storage unavailable).
    return { cleaned: raw, changed: false, remainingFailed: keysToMigrate, conflicts: [], confirmedProviders: [] };
  }

  // Only keys confirmed stored (migrated) or confirmed identical (skippedExisting) are removed.
  // Conflicts and failures keep the legacy plaintext so the user can resolve explicitly.
  const confirmed = new Set([...migration.migrated, ...migration.skippedExisting]);
  const remaining: Record<string, string> = {};
  for (const provider of keysToMigrate) {
    if (!confirmed.has(provider)) {
      remaining[provider] = legacyKeys[provider];
    }
  }

  const cleaned = { ...raw };
  const remainingFailed = Object.keys(remaining).filter((p) => migration.failed.includes(p));
  const conflicts = Object.keys(remaining).filter((p) => migration.conflicts.includes(p));
  if (Object.keys(remaining).length === 0) {
    delete cleaned.byokKeys;
  } else {
    cleaned.byokKeys = remaining;
  }

  const changed = Object.keys(remaining).length !== keysToMigrate.length;
  return { cleaned, changed, remainingFailed, conflicts, confirmedProviders: [...confirmed] };
}

export function applyMigrationCleanupToCurrent(
  currentRaw: Record<string, unknown>,
  migratedInput: Record<string, string>,
  confirmedProviders: Set<string>,
): { next: Record<string, unknown>; changed: boolean } {
  const next: Record<string, unknown> = { ...currentRaw };
  if (!Object.prototype.hasOwnProperty.call(currentRaw, "byokKeys")) {
    return { next, changed: false };
  }
  const currentLegacy = extractLegacyByokKeys(currentRaw);
  const remaining: Record<string, string> = {};
  for (const [provider, currentValue] of Object.entries(currentLegacy)) {
    if (confirmedProviders.has(provider) && migratedInput[provider] === currentValue) {
      continue;
    }
    remaining[provider] = currentValue;
  }
  if (Object.keys(remaining).length === 0) {
    delete next.byokKeys;
  } else {
    next.byokKeys = remaining;
  }
  const hadPropBefore = Object.prototype.hasOwnProperty.call(currentRaw, "byokKeys");
  const hasPropAfter = Object.prototype.hasOwnProperty.call(next, "byokKeys");
  const changed =
    hadPropBefore !== hasPropAfter ||
    JSON.stringify(currentRaw.byokKeys) !== JSON.stringify(next.byokKeys);
  return { next, changed };
}

let preferenceWriteQueue: Promise<void> = Promise.resolve();

function enqueuePreferenceOp<T>(fn: () => Promise<T>): Promise<T> {
  const next = preferenceWriteQueue.then(fn, fn);
  preferenceWriteQueue = next.then(
    () => undefined,
    () => undefined,
  );
  return next;
}

let migrationInFlight: Promise<void> | null = null;

export type ByokMigrationStatus = {
  pendingProviders: ByokProvider[];
  conflicts: ByokProvider[];
  failed: ByokProvider[];
  storageUnavailable: boolean;
  browserLegacyPresent: boolean;
};

export const EMPTY_BYOK_MIGRATION_STATUS: ByokMigrationStatus = {
  pendingProviders: [],
  conflicts: [],
  failed: [],
  storageUnavailable: false,
  browserLegacyPresent: false,
};

let lastByokMigrationStatus: ByokMigrationStatus = { ...EMPTY_BYOK_MIGRATION_STATUS };

export function getLastByokMigrationStatus(): ByokMigrationStatus {
  return lastByokMigrationStatus;
}

function toProviderList(values: string[]): ByokProvider[] {
  return values.filter((v): v is ByokProvider => BYOK_PROVIDERS.includes(v as ByokProvider));
}

export async function readSettings(): Promise<PetSettings> {
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const { invoke } = await import("@tauri-apps/api/core");
      const store = await load(STORE_FILE, { defaults: { preferences: DEFAULT_SETTINGS }, autoSave: true });
      await store.reload();
      const raw = (await store.get<Record<string, unknown>>("preferences")) ?? {};
      if (raw && Object.prototype.hasOwnProperty.call(raw, "byokKeys")) {
        if (!migrationInFlight) {
          migrationInFlight = (async () => {
            const inputSnapshot = extractLegacyByokKeys(raw);
            const res = await migrateLegacyByokKeys(raw, (keys) =>
              invoke<ByokMigrationResult>("migrate_byok_keys", { keys }),
            );
            if (res.changed) {
              await enqueuePreferenceOp(async () => {
                await store.reload();
                const current = (await store.get<Record<string, unknown>>("preferences")) ?? {};
                const { next, changed } = applyMigrationCleanupToCurrent(
                  current,
                  inputSnapshot,
                  new Set(res.confirmedProviders),
                );
                if (changed) {
                  await store.set("preferences", next);
                  await store.save();
                }
                lastByokMigrationStatus = {
                  pendingProviders: toProviderList(Object.keys(extractLegacyByokKeys(next))),
                  conflicts: toProviderList(res.conflicts),
                  failed: toProviderList(res.remainingFailed),
                  storageUnavailable: res.remainingFailed.length > 0,
                  browserLegacyPresent: false,
                };
              });
            } else {
              lastByokMigrationStatus = {
                pendingProviders: toProviderList(Object.keys(extractLegacyByokKeys(res.cleaned))),
                conflicts: toProviderList(res.conflicts),
                failed: toProviderList(res.remainingFailed),
                storageUnavailable: res.remainingFailed.length > 0,
                browserLegacyPresent: false,
              };
            }
          })().finally(() => {
            migrationInFlight = null;
          });
        }
        await migrationInFlight;
        await store.reload();
        const after = (await store.get<Record<string, unknown>>("preferences")) ?? {};
        // Refresh status from persisted state (covers cases where migration didn't run in this call).
        const pending = toProviderList(Object.keys(extractLegacyByokKeys(after)));
        lastByokMigrationStatus = {
          ...lastByokMigrationStatus,
          pendingProviders: pending,
          browserLegacyPresent: false,
        };
        return normalizeSettings(after as Partial<PetSettings>);
      }
      lastByokMigrationStatus = { ...EMPTY_BYOK_MIGRATION_STATUS };
      return normalizeSettings(raw as Partial<PetSettings> | undefined);
    }

    // Browser/localStorage path: no secure Credential Manager available.
    // Safe explicit decision: do NOT silently discard legacy plaintext keys.
    // Preserve them in localStorage under the original key, expose status for UI,
    // and never use them for API calls from browser mode.
    const parsed = JSON.parse(localStorage.getItem(KEY) ?? "null") as Record<string, unknown> | null;
    const legacy = extractLegacyByokKeys(parsed);
    const pending = toProviderList(Object.keys(legacy));
    lastByokMigrationStatus = {
      pendingProviders: pending,
      conflicts: [],
      failed: [],
      storageUnavailable: pending.length > 0,
      browserLegacyPresent: pending.length > 0,
    };
    return normalizeSettings(parsed as Partial<PetSettings> | null);
  } catch {
    return DEFAULT_SETTINGS;
  }
}

export async function writeSettings(settings: PetSettings): Promise<void> {
  const sanitized = normalizeSettings(settings);
  try {
    if ("__TAURI_INTERNALS__" in window) {
      const { load } = await import("@tauri-apps/plugin-store");
      const { invoke } = await import("@tauri-apps/api/core");
      const store = await load(STORE_FILE, { defaults: { preferences: DEFAULT_SETTINGS }, autoSave: true });
      await enqueuePreferenceOp(async () => {
        await store.reload();
        // Preserve any unmigrated/conflicting legacy plaintext keys until they are safely resolved.
        const existingRaw = (await store.get<Record<string, unknown>>("preferences")) ?? {};
        const payload: Record<string, unknown> = { ...sanitized };
        const pendingLegacy = extractLegacyByokKeys(existingRaw);
        if (Object.keys(pendingLegacy).length > 0) {
          payload.byokKeys = pendingLegacy;
        }
        await store.set("preferences", payload);
        await store.save();
      });
      void invoke("notify_settings_changed").catch(() => {});
      return;
    }

    // Browser/localStorage path: preserve any existing legacy plaintext keys (do not silently discard),
    // but never introduce new secret material into settings.
    const existingRaw = JSON.parse(localStorage.getItem(KEY) ?? "null") as Record<string, unknown> | null;
    const pendingLegacy = extractLegacyByokKeys(existingRaw);
    const payload: Record<string, unknown> = { ...sanitized };
    if (Object.keys(pendingLegacy).length > 0) {
      payload.byokKeys = pendingLegacy;
    }
    localStorage.setItem(KEY, JSON.stringify(payload));
  } catch (error) {
    console.warn("Could not save local preferences", error);
  }
}

export async function getByokKeyStatus(): Promise<ByokKeyStatus> {
  if (!("__TAURI_INTERNALS__" in window)) {
    // Browser mode cannot use Windows Credential Manager.
    return {
      gemini: { configured: false, available: false, error: "Secure storage unavailable in browser mode." },
      groq: { configured: false, available: false, error: "Secure storage unavailable in browser mode." },
      openrouter: { configured: false, available: false, error: "Secure storage unavailable in browser mode." },
    };
  }
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    const status = await invoke<Partial<Record<ByokProvider, Partial<ByokKeyStatusEntry>>>>("has_byok_keys");
    const unavailable = (error: string): ByokKeyStatusEntry => ({
      configured: false,
      available: false,
      error,
    });
    const normalize = (provider: ByokProvider): ByokKeyStatusEntry => {
      const raw = status?.[provider];
      // Fail closed: missing or malformed status must never be reported as available.
      if (!raw || typeof raw !== "object") return unavailable("Credential Manager status unavailable.");
      if (typeof raw.configured !== "boolean" || typeof raw.available !== "boolean") {
        return unavailable("Credential Manager status unavailable.");
      }
      if (!raw.available) return unavailable("Credential Manager unavailable.");
      return { configured: raw.configured, available: true };
    };
    return {
      gemini: normalize("gemini"),
      groq: normalize("groq"),
      openrouter: normalize("openrouter"),
    };
  } catch {
    // Do not report "Not configured" when we couldn't read secure storage.
    return {
      gemini: { configured: false, available: false, error: "Could not read Credential Manager status." },
      groq: { configured: false, available: false, error: "Could not read Credential Manager status." },
      openrouter: { configured: false, available: false, error: "Could not read Credential Manager status." },
    };
  }
}

export async function saveByokKey(provider: ByokProvider, apiKey: string): Promise<void> {
  const trimmed = apiKey.trim();
  if (!trimmed) throw new Error("Enter a non-empty API key before saving.");
  if (!("__TAURI_INTERNALS__" in window)) {
    // Browser mode cannot store securely; keep guidance explicit. Do not persist plaintext.
    throw new Error("Secure credential storage requires the desktop app. Legacy browser-stored keys are not used and must be migrated in the desktop app.");
  }
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("set_byok_key", { provider, apiKey: trimmed });
}

export async function removeByokKey(provider: ByokProvider): Promise<void> {
  if (!("__TAURI_INTERNALS__" in window)) {
    // Browser mode: clear only the matching pending legacy key (if any) from localStorage.
    // No secure credential exists here; this preserves the "no silent discard" policy by requiring explicit action.
    const existingRaw = JSON.parse(localStorage.getItem(KEY) ?? "null") as Record<string, unknown> | null;
    if (!existingRaw || typeof existingRaw !== "object") return;
    const legacy = extractLegacyByokKeys(existingRaw);
    if (!legacy[provider]) return;
    delete legacy[provider];
    const next: Record<string, unknown> = { ...existingRaw };
    if (Object.keys(legacy).length === 0) delete next.byokKeys;
    else next.byokKeys = legacy;
    localStorage.setItem(KEY, JSON.stringify(next));
    lastByokMigrationStatus = {
      ...lastByokMigrationStatus,
      pendingProviders: toProviderList(Object.keys(legacy)),
      browserLegacyPresent: Object.keys(legacy).length > 0,
      storageUnavailable: Object.keys(legacy).length > 0,
    };
    return;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("delete_byok_key", { provider });
}

export async function dismissLegacyByokKey(provider: ByokProvider): Promise<void> {
  if (!("__TAURI_INTERNALS__" in window)) {
    await removeByokKey(provider);
    return;
  }
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("dismiss_legacy_byok_key", { provider });
}
