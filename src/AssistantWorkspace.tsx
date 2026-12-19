import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import {
  WELCOME_MESSAGE,
  readChatMessages,
  readNotes,
  readTaskHistory,
  writeChatMessages,
  writeNotes,
  writeTaskHistory,
  type AgentStep,
  type ChatMessage,
  type LocalNote,
} from "./assistantData";
import { checkOllamaStatus, providerLabel, runAssistantTurn, type OllamaStatus } from "./aiClient";
import {
  connectGoogleReadOnly,
  disconnectGoogle,
  getGoogleStatus,
  syncGoogleIntoPetAlerts,
  type GoogleStatus,
} from "./googleConnector";
import {
  executeReadStep,
  planMuseGoal,
  readMuseGoals,
  readMuseReminders,
  writeMuseGoals,
  writeMuseReminders,
  type MuseGoal,
  type MuseReminder,
} from "./museAgent";
import MuseGoalsView from "./MuseGoalsView";
import {
  pushNotification,
  readDailyTasks,
  readMeetings,
  readNotifications,
  todayISO,
  writeDailyTasks,
  writeMeetings,
  writeNotifications,
  type DailyTask,
  type NotificationKind,
  type PetNotification,
  type ScheduleMeeting,
} from "./notifications";
import TodayAlertsView from "./TodayAlertsView";
import { getPetEntry, type PetEntry } from "./petCatalog";
import PetsGallery from "./PetsGallery";
import {
  DEFAULT_BYOK_STATUS,
  DEFAULT_MODELS,
  DEFAULT_SETTINGS,
  EMPTY_BYOK_MIGRATION_STATUS,
  dismissLegacyByokKey,
  getByokKeyStatus,
  getLastByokMigrationStatus,
  readSettings,
  removeByokKey,
  saveByokKey,
  writeSettings,
  type AiProvider,
  type ByokKeyStatus,
  type ByokMigrationStatus,
  type ByokProvider,
  type PetSettings,
} from "./settings";

type Tab = "ask" | "inbox" | "goals" | "pets" | "files" | "notes" | "history" | "providers";
type FileEntry = { path: string; name: string; is_dir: boolean; size: number; modified: number | null };

const prettySize = (bytes: number) =>
  bytes < 1024 ? `${bytes} B` : bytes < 1024 ** 2 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 ** 2).toFixed(1)} MB`;

const TAB_TITLES: Record<Tab, string> = {
  ask: "What can I help with?",
  inbox: "Inbox, Meetings & Today’s Plan",
  goals: "Muse Goals & Sentinel",
  pets: "Mini & Pets",
  files: "Your local files",
  notes: "Your notes",
  history: "Task history",
  providers: "AI & Cost settings",
};

const emitPetState = (state: string) => {
  if ("__TAURI_INTERNALS__" in window) {
    void invoke("set_pet_state", { state }).catch(() => {});
  }
};

export default function AssistantWorkspace() {
  const [tab, setTab] = useState<Tab>(() => {
    const param = new URLSearchParams(window.location.search).get("tab");
    if (param === "inbox" || param === "goals" || param === "pets" || param === "files" || param === "notes" || param === "history" || param === "providers") return param;
    return "ask";
  });
  const [settings, setSettings] = useState<PetSettings>(DEFAULT_SETTINGS);
  const [settingsReady, setSettingsReady] = useState(false);
  const settingsDirty = useRef(false);
  const lastSyncedSettings = useRef("");
  const lastLocalWriteAt = useRef(0);
  const updateSettings = (updater: (current: PetSettings) => PetSettings) => {
    settingsDirty.current = true;
    lastLocalWriteAt.current = Date.now();
    setSettingsReady(true);
    setSettings(updater);
  };
  const [shortcutLabel, setShortcutLabel] = useState("Alt+Win+P");
  const [folder, setFolder] = useState("");
  const [currentSubdir, setCurrentSubdir] = useState<string | null>(null);
  const [files, setFiles] = useState<FileEntry[]>([]);
  const [fileQuery, setFileQuery] = useState("");
  const [selected, setSelected] = useState<FileEntry | null>(null);
  const [preview, setPreview] = useState("");
  const [moveTo, setMoveTo] = useState("");
  const [fileStatus, setFileStatus] = useState("");
  const [notes, setNotes] = useState<LocalNote[]>([]);
  const [noteSearch, setNoteSearch] = useState("");
  const [editing, setEditing] = useState<LocalNote | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([WELCOME_MESSAGE]);
  const [history, setHistory] = useState<AgentStep[]>([]);
  const [prompt, setPrompt] = useState("");
  const [taskBusy, setTaskBusy] = useState(false);
  const [goals, setGoals] = useState<MuseGoal[]>([]);
  const [reminders, setReminders] = useState<MuseReminder[]>([]);
  const [goalBusy, setGoalBusy] = useState(false);
  const [notifications, setNotifications] = useState<PetNotification[]>([]);
  const [meetings, setMeetings] = useState<ScheduleMeeting[]>([]);
  const [dailyTasks, setDailyTasks] = useState<DailyTask[]>([]);
  const [ollama, setOllama] = useState<OllamaStatus | null>(null);
  const [probingOllama, setProbingOllama] = useState(false);
  const [googleStatus, setGoogleStatus] = useState<GoogleStatus>({ connected: false, clientId: null, message: null });
  const [googleSecret, setGoogleSecret] = useState("");
  const [googleBusy, setGoogleBusy] = useState(false);
  const [googleNote, setGoogleNote] = useState("");
  const [byokStatus, setByokStatus] = useState<ByokKeyStatus>({ ...DEFAULT_BYOK_STATUS });
  const [byokStatusReady, setByokStatusReady] = useState(false);
  const [byokDrafts, setByokDrafts] = useState<Record<ByokProvider, string>>({
    gemini: "",
    groq: "",
    openrouter: "",
  });
  const [byokBusy, setByokBusy] = useState(false);
  const [byokNote, setByokNote] = useState("");
  const [byokMigration, setByokMigration] = useState<ByokMigrationStatus>({ ...EMPTY_BYOK_MIGRATION_STATUS });

  const refreshByokStatus = async () => {
    setByokStatusReady(false);
    try {
      setByokStatus(await getByokKeyStatus());
    } finally {
      setByokStatusReady(true);
    }
  };

  const activePet = getPetEntry(settings.activePet, settings.customPets);

  useEffect(() => {
    void readNotes().then(setNotes);
    void readTaskHistory().then(setHistory);
    void readChatMessages().then(setMessages);
    void readMuseGoals().then(setGoals);
    void readMuseReminders().then(setReminders);
    void readNotifications().then(setNotifications);
    void readMeetings().then(setMeetings);
    void readDailyTasks().then(setDailyTasks);
    void readSettings().then((s) => {
      if (!settingsDirty.current) {
        lastSyncedSettings.current = JSON.stringify(s);
        setSettings(s);
        setShortcutLabel(s.shortcutLabel);
      }
      setSettingsReady(true);
      setByokMigration(getLastByokMigrationStatus());
      // Browser mode is reported as unavailable by getByokKeyStatus(); both modes must verify first.
      void refreshByokStatus().catch(() => {});
    });
    if ("__TAURI_INTERNALS__" in window) {
      void invoke<string>("get_shortcut_label")
        .then((label) => setShortcutLabel(label))
        .catch(() => {});
      void getGoogleStatus()
        .then(setGoogleStatus)
        .catch(() => {});
    }
  }, []);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const unlistenNav = listen<string>("assistant://navigate", (event) => {
      const next = event.payload;
      if (next === "ask" || next === "inbox" || next === "goals" || next === "pets" || next === "files" || next === "notes" || next === "history" || next === "providers") {
        setTab(next);
      }
    });
    const unlistenSentinel = listen("sentinel://updated", () => {
      void readMuseGoals().then(setGoals);
      void readMuseReminders().then(setReminders);
    });
    const unlistenNotifications = listen("notifications://updated", () => {
      void readNotifications().then(setNotifications);
      void readMeetings().then(setMeetings);
      void readDailyTasks().then(setDailyTasks);
    });
    const unlistenSettings = listen("settings://updated", () => {
      // Ignore our own immediate save echoes so fast typing/pasting never gets overwritten.
      if (Date.now() - lastLocalWriteAt.current < 800) return;
      void readSettings().then((s) => {
        const serialized = JSON.stringify(s);
        if (serialized === lastSyncedSettings.current) return;
        lastSyncedSettings.current = serialized;
        setSettings(s);
        setShortcutLabel(s.shortcutLabel);
      });
    });
    return () => {
      void unlistenNav.then((fn) => fn());
      void unlistenSentinel.then((fn) => fn());
      void unlistenNotifications.then((fn) => fn());
      void unlistenSettings.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    if (!settingsReady) return;
    const serialized = JSON.stringify(settings);
    if (serialized === lastSyncedSettings.current) return;
    lastSyncedSettings.current = serialized;
    lastLocalWriteAt.current = Date.now();
    void writeSettings(settings);
  }, [settings, settingsReady]);

  useEffect(() => {
    if (editing) setEditing((current) => (current ? { ...current, updatedAt: Date.now() } : current));
  }, [editing?.title, editing?.body]);

  const filteredNotes = useMemo(
    () => notes.filter((note) => `${note.title}\n${note.body}`.toLowerCase().includes(noteSearch.toLowerCase())),
    [notes, noteSearch],
  );

  const saveGoals = (next: MuseGoal[]) => {
    setGoals(next);
    void writeMuseGoals(next);
    if ("__TAURI_INTERNALS__" in window) void invoke("notify_sentinel_changed").catch(() => {});
  };
  const saveReminders = (next: MuseReminder[]) => {
    setReminders(next);
    void writeMuseReminders(next);
    if ("__TAURI_INTERNALS__" in window) void invoke("notify_sentinel_changed").catch(() => {});
  };

  const runGoalStepsFrom = async (goalId: string, initialGoals: MuseGoal[]) => {
    const goal = initialGoals.find((g) => g.id === goalId);
    if (!goal) return;
    const steps = [...goal.steps];
    const outputs: string[] = steps.filter((s) => s.status === "done" && s.output).map((s) => s.output!);

    for (let i = 0; i < steps.length; i++) {
      if (steps[i].status !== "pending") continue;
      if (steps[i].requiresApproval) {
        steps[i] = { ...steps[i], status: "awaiting_approval" };
        saveGoals(
          initialGoals.map((g) =>
            g.id === goalId ? { ...g, steps: [...steps], status: "awaiting_approval", updatedAt: Date.now() } : g,
          ),
        );
        emitPetState("wave");
        return;
      }

      steps[i] = { ...steps[i], status: "running" };
      saveGoals(
        initialGoals.map((g) => (g.id === goalId ? { ...g, steps: [...steps], status: "running", updatedAt: Date.now() } : g)),
      );
      try {
        const out = await executeReadStep(steps[i], {
          notes,
          previousOutputs: outputs,
          settings,
          hasWorkspace: Boolean(folder),
        });
        outputs.push(out);
        steps[i] = { ...steps[i], status: "done", output: out };
      } catch (err) {
        steps[i] = { ...steps[i], status: "failed", output: String(err) };
      }
      initialGoals = initialGoals.map((g) =>
        g.id === goalId ? { ...g, steps: [...steps], updatedAt: Date.now() } : g,
      );
      saveGoals(initialGoals);
    }

    const doneGoals = initialGoals.map((g) =>
      g.id === goalId ? { ...g, steps: [...steps], status: "done" as const, updatedAt: Date.now() } : g,
    );
    saveGoals(doneGoals);
    recordTask(`Muse Goal: ${goal.title}`, outputs.at(-1) ?? "Completed");
  };

  const startMuseGoal = async (goalText: string) => {
    if (goalBusy) return;
    setGoalBusy(true);
    setTab("goals");
    emitPetState("thinking");
    try {
      const steps = await planMuseGoal(goalText, settings, Boolean(folder));
      const newGoal: MuseGoal = {
        id: crypto.randomUUID(),
        title: goalText,
        status: "running",
        steps,
        createdAt: Date.now(),
        updatedAt: Date.now(),
      };
      const updated = [newGoal, ...goals];
      saveGoals(updated);
      await runGoalStepsFrom(newGoal.id, updated);
    } finally {
      setGoalBusy(false);
      emitPetState("idle");
    }
  };

  const approveMuseStep = async (goalId: string, stepId: string) => {
    const goal = goals.find((g) => g.id === goalId);
    if (!goal) return;
    const step = goal.steps.find((s) => s.id === stepId);
    if (!step) return;
    let output = "Approved.";

    if (step.kind === "create_note") {
      const summaryBody = goal.steps
        .filter((s) => s.status === "done" && s.output)
        .map((s) => `## ${s.title}\n${s.output}`)
        .join("\n\n");
      const title = step.params.title || `Muse: ${goal.title.slice(0, 40)}`;
      const note: LocalNote = { id: crypto.randomUUID(), title, body: summaryBody || goal.title, updatedAt: Date.now() };
      saveNotes([note, ...notes]);
      output = `Saved note “${title}”.`;
    } else if (step.kind === "create_reminder") {
      const mins = Math.max(1, Number(step.params.minutes) || 10);
      const rem: MuseReminder = {
        id: crypto.randomUUID(),
        text: step.params.text || goal.title,
        dueAt: Date.now() + mins * 60_000,
        triggered: false,
        done: false,
      };
      saveReminders([rem, ...reminders]);
      output = `Reminder scheduled in ${mins} min.`;
    }

    const updated = goals.map((g) =>
      g.id === goalId
        ? {
            ...g,
            steps: g.steps.map((s) => (s.id === stepId ? { ...s, status: "done" as const, output } : s)),
            updatedAt: Date.now(),
          }
        : g,
    );
    saveGoals(updated);
    await runGoalStepsFrom(goalId, updated);
  };

  const rejectMuseStep = (goalId: string, stepId: string) => {
    saveGoals(
      goals.map((g) =>
        g.id === goalId
          ? {
              ...g,
              status: "done",
              steps: g.steps.map((s) =>
                s.id === stepId ? { ...s, status: "rejected" as const, output: "Skipped by user." } : s,
              ),
              updatedAt: Date.now(),
            }
          : g,
      ),
    );
  };

  const deleteMuseGoal = (goalId: string) => saveGoals(goals.filter((g) => g.id !== goalId));
  const toggleReminder = (id: string) =>
    saveReminders(reminders.map((r) => (r.id === id ? { ...r, done: !r.done } : r)));
  const deleteReminder = (id: string) => saveReminders(reminders.filter((r) => r.id !== id));

  const addMeeting = (title: string, timeHHMM: string) => {
    const item: ScheduleMeeting = {
      id: crypto.randomUUID(),
      title,
      timeHHMM,
      dateISO: todayISO(),
      notifiedSoon: false,
      notifiedStart: false,
      done: false,
    };
    const next = [...meetings, item];
    setMeetings(next);
    void writeMeetings(next);
  };
  const toggleMeeting = (id: string) => {
    const next = meetings.map((m) => (m.id === id ? { ...m, done: !m.done } : m));
    setMeetings(next);
    void writeMeetings(next);
  };
  const deleteMeeting = (id: string) => {
    const next = meetings.filter((m) => m.id !== id);
    setMeetings(next);
    void writeMeetings(next);
  };
  const addDailyTask = (title: string, priority: "high" | "normal") => {
    const item: DailyTask = { id: crypto.randomUUID(), title, priority, done: false, createdAt: Date.now() };
    const next = [item, ...dailyTasks];
    setDailyTasks(next);
    void writeDailyTasks(next);
  };
  const toggleDailyTask = (id: string) => {
    const next = dailyTasks.map((t) => (t.id === id ? { ...t, done: !t.done } : t));
    setDailyTasks(next);
    void writeDailyTasks(next);
  };
  const deleteDailyTask = (id: string) => {
    const next = dailyTasks.filter((t) => t.id !== id);
    setDailyTasks(next);
    void writeDailyTasks(next);
  };
  const dismissNotification = (id: string) => {
    const next = notifications.map((n) => (n.id === id ? { ...n, read: true, dismissed: true } : n));
    setNotifications(next);
    void writeNotifications(next);
  };
  const clearAllNotifications = () => {
    setNotifications([]);
    void writeNotifications([]);
  };
  const sendTestAlert = (kind: NotificationKind) => {
    const payload =
      kind === "mail"
        ? {
            kind: "mail" as const,
            title: "Sample email alert",
            body: "Preview of how unread mail notifications highlight above your pet.",
            targetTab: "inbox" as const,
          }
        : kind === "meeting"
          ? {
              kind: "meeting" as const,
              title: "Meeting in 10 min",
              body: "Preview: Project sync starts soon. Add real meetings in Inbox & Plan.",
              timeLabel: "In 10m",
              targetTab: "inbox" as const,
            }
          : {
              kind: "message" as const,
              title: "Important message",
              body: "Heads-up notifications stay highlighted until you open or dismiss them.",
              targetTab: "inbox" as const,
            };
    void pushNotification(payload).then((created) => {
      setNotifications((curr) => [created, ...curr]);
    });
  };

  const saveNotes = (next: LocalNote[]) => {
    setNotes(next);
    void writeNotes(next);
  };
  const recordTask = (request: string, result: string) => {
    const step: AgentStep = { id: crypto.randomUUID(), request, result, createdAt: Date.now() };
    setHistory((current) => {
      const next = [step, ...current].slice(0, 100);
      void writeTaskHistory(next);
      return next;
    });
  };

  const selectPet = (petId: string) => {
    updateSettings((s) => ({ ...s, activePet: petId }));
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("notify_pet_changed", { petId }).catch(() => {});
    }
  };

  const addCustomPet = (entry: PetEntry) => {
    updateSettings((s) => ({ ...s, customPets: [...s.customPets, entry] }));
  };

  const hideMini = () => {
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("hide_companion").catch(() => {});
    }
  };

  const showFloatingMini = () => {
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("show_pet_window").catch(() => {});
    }
  };

  const probeOllama = async () => {
    setProbingOllama(true);
    const status = await checkOllamaStatus(settings.ollamaUrl);
    setOllama(status);
    if (status.running && status.models.length > 0 && !status.models.includes(settings.ollamaModel)) {
      setSettings((s) => ({ ...s, ollamaModel: status.models[0] }));
    }
    setProbingOllama(false);
  };

  const handleSaveByokKey = async (provider: ByokProvider) => {
    const trimmed = byokDrafts[provider].trim();
    if (!trimmed) {
      setByokNote("Enter a non-empty API key before saving.");
      return;
    }
    setByokBusy(true);
    setByokNote("");
    try {
      await saveByokKey(provider, trimmed);
      setByokDrafts((prev) => ({ ...prev, [provider]: "" }));
      await refreshByokStatus();
      // Re-read settings to refresh pending-legacy migration status after save (save clears matching pending legacy).
      await readSettings().then(() => setByokMigration(getLastByokMigrationStatus()));
      setByokNote("Saved securely in Windows Credential Manager.");
    } catch (error) {
      setByokNote(String(error));
      await refreshByokStatus();
    } finally {
      setByokBusy(false);
    }
  };

  const handleClearByokKey = async (provider: ByokProvider) => {
    setByokBusy(true);
    setByokNote("");
    try {
      await removeByokKey(provider);
      setByokDrafts((prev) => ({ ...prev, [provider]: "" }));
      await refreshByokStatus();
      await readSettings().then(() => setByokMigration(getLastByokMigrationStatus()));
      setByokNote(
        "__TAURI_INTERNALS__" in window
          ? "Removed key from Windows Credential Manager."
          : "Removed pending legacy key from browser storage.",
      );
    } catch (error) {
      // Partial-failure safe: backend rolls back legacy removal if secure delete fails.
      setByokNote(String(error));
      await refreshByokStatus();
      await readSettings().then(() => setByokMigration(getLastByokMigrationStatus()));
    } finally {
      setByokBusy(false);
    }
  };

  const handleDismissLegacyByok = async (provider: ByokProvider) => {
    setByokBusy(true);
    setByokNote("");
    try {
      await dismissLegacyByokKey(provider);
      await readSettings().then(() => setByokMigration(getLastByokMigrationStatus()));
      await refreshByokStatus();
      setByokNote(`Removed unresolved legacy key for ${providerLabel(provider)}. It was not migrated.`);
    } catch (error) {
      setByokNote(String(error));
    } finally {
      setByokBusy(false);
    }
  };

  const handleGoogleConnect = async () => {
    if (!settings.googleClientId.trim()) {
      setGoogleNote("Paste your Google Cloud Desktop OAuth Client ID first.");
      return;
    }
    setGoogleBusy(true);
    setGoogleNote("Waiting for Google sign-in in your browser…");
    try {
      const status = await connectGoogleReadOnly(settings.googleClientId, googleSecret);
      setGoogleStatus(status);
      setGoogleSecret("");
      setGoogleNote("Connected with read-only Gmail & Calendar scopes. Token saved in Windows Credential Manager.");
    } catch (error) {
      setGoogleNote(String(error));
    } finally {
      setGoogleBusy(false);
    }
  };

  const handleGoogleSync = async () => {
    setGoogleBusy(true);
    setGoogleNote("Syncing unread emails & today’s calendar (read-only)…");
    try {
      const { newEmails, newEvents } = await syncGoogleIntoPetAlerts();
      setGoogleNote(`Synced: ${newEmails} new email alert${newEmails === 1 ? "" : "s"}, ${newEvents} new calendar event${newEvents === 1 ? "" : "s"}.`);
    } catch (error) {
      setGoogleNote(String(error));
    } finally {
      setGoogleBusy(false);
    }
  };

  const handleGoogleDisconnect = async () => {
    setGoogleBusy(true);
    try {
      await disconnectGoogle();
      setGoogleStatus({ connected: false, clientId: null, message: "Not connected" });
      setGoogleNote("Disconnected and removed token from Windows Credential Manager.");
    } catch (error) {
      setGoogleNote(String(error));
    } finally {
      setGoogleBusy(false);
    }
  };

  const chooseFolder = async () => {
    const picked = await open({ directory: true, multiple: false, title: "Choose a local workspace folder" });
    if (typeof picked !== "string") return;
    try {
      const authorized = await invoke<string>("authorize_workspace", { path: picked });
      setFolder(authorized);
      setCurrentSubdir(null);
      setFileStatus("");
      setSelected(null);
      setPreview("");
      const entries = await invoke<FileEntry[]>("list_workspace_files", { relative: null });
      setFiles(entries);
    } catch (error) {
      setFileStatus(String(error));
    }
  };
  const loadFolder = async (relative: string | null) => {
    setSelected(null);
    setPreview("");
    setFileStatus("");
    try {
      setFiles(await invoke<FileEntry[]>("list_workspace_files", { relative }));
      setCurrentSubdir(relative);
    } catch (error) {
      setFileStatus(String(error));
    }
  };
  const searchFiles = async (query = fileQuery) => {
    if (!folder) {
      setFileStatus("Choose a workspace folder first. The app only searches the folder you select.");
      return [];
    }
    if (!query.trim()) {
      await loadFolder(currentSubdir);
      return [];
    }
    setFileStatus("Searching selected folder…");
    try {
      const results = await invoke<FileEntry[]>("search_workspace", { query: query.trim() });
      setFiles(results);
      setSelected(null);
      setPreview("");
      setFileStatus(`${results.length} match${results.length === 1 ? "" : "es"} shown (up to 100) · scanned up to 5,000 entries`);
      return results;
    } catch (error) {
      setFileStatus(String(error));
      return [];
    }
  };
  const openFile = async (entry: FileEntry) => {
    if (entry.is_dir) {
      await loadFolder(entry.path);
      return;
    }
    setSelected(entry);
    setPreview("");
    setMoveTo(entry.path);
    setFileStatus("");
    try {
      setPreview(await invoke<string>("read_workspace_text", { path: entry.path }));
    } catch (error) {
      setPreview(String(error));
    }
  };
  const applyMove = async () => {
    if (!selected) return;
    try {
      await invoke("move_workspace_file", { from: selected.path, to: moveTo.trim() });
      setFileStatus(`Moved “${selected.name}” to “${moveTo.trim()}”.`);
      setSelected(null);
      setPreview("");
      await loadFolder(currentSubdir);
    } catch (error) {
      setFileStatus(String(error));
    }
  };

  const addNote = (title = "Untitled note", body = "") => {
    const note = { id: crypto.randomUUID(), title, body, updatedAt: Date.now() };
    saveNotes([note, ...notes]);
    setEditing(note);
    setTab("notes");
  };
  const saveEditing = () => {
    if (!editing) return;
    const clean = { ...editing, title: editing.title.trim() || "Untitled note", updatedAt: Date.now() };
    saveNotes([clean, ...notes.filter((note) => note.id !== clean.id)]);
    setEditing(clean);
  };
  const deleteNote = (id: string) => {
    saveNotes(notes.filter((note) => note.id !== id));
    if (editing?.id === id) setEditing(null);
  };

  const answerTask = async (raw: string) => {
    const request = raw.trim();
    if (!request || taskBusy) return;
    setPrompt("");
    const userMsg: ChatMessage = { id: crypto.randomUUID(), role: "user", text: request, createdAt: Date.now() };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    void writeChatMessages(nextHistory);
    setTaskBusy(true);
    emitPetState("thinking");

    let reply = "";
    let usedProvider: AiProvider = settings.aiProvider;
    try {
      const turn = await runAssistantTurn(request, { settings, notes, history: nextHistory, workspaceFolder: folder });
      reply = turn.reply;
      usedProvider = turn.providerUsed;
      for (const action of turn.actions) {
        if (action.type === "create_note") {
          addNote(action.title, action.body);
        } else if (action.type === "start_goal") {
          void startMuseGoal(action.goal);
        } else if (action.type === "open_file_manager" && "__TAURI_INTERNALS__" in window) {
          void invoke("open_file_manager").catch(() => {});
        } else if (action.type === "open_task_manager" && "__TAURI_INTERNALS__" in window) {
          void invoke("open_task_manager").catch(() => {});
        } else if (action.type === "close_task_manager" && "__TAURI_INTERNALS__" in window) {
          void invoke("close_task_manager").catch((err) => { reply = String(err); });
        } else if (action.type === "open_app" && "__TAURI_INTERNALS__" in window) {
          try {
            reply = await invoke<string>("open_windows_app", { appKey: action.app });
          } catch (err) {
            reply = String(err);
          }
        } else if (action.type === "close_app" && "__TAURI_INTERNALS__" in window) {
          try {
            reply = await invoke<string>("close_windows_app", { appKey: action.app });
          } catch (err) {
            reply = String(err);
          }
        } else if (action.type === "list_running_apps" && "__TAURI_INTERNALS__" in window) {
          try {
            const apps = await invoke<string[]>("list_running_apps");
            reply = apps.length
              ? `Open windows (${apps.length}):\n${apps.slice(0, 12).map((a) => `• ${a}`).join("\n")}`
              : "No visible app windows found.";
          } catch (err) {
            reply = String(err);
          }
        } else if (action.type === "add_meeting") {
          addMeeting(action.title, action.timeHHMM);
          setTab("inbox");
        } else if (action.type === "add_task") {
          addDailyTask(action.title, action.priority);
          setTab("inbox");
        } else if (action.type === "show_today_plan") {
          const todayM = meetings.filter((m) => m.dateISO === todayISO() && !m.done);
          const openT = dailyTasks.filter((t) => !t.done);
          const unreadN = notifications.filter((n) => !n.read && !n.dismissed);
          reply = [
            `Today’s Plan (${todayISO()}):`,
            `• Meetings: ${todayM.length ? todayM.map((m) => `${m.timeHHMM} ${m.title}`).join(", ") : "none scheduled"}`,
            `• Tasks: ${openT.length ? openT.map((t) => `${t.priority === "high" ? "[HIGH] " : ""}${t.title}`).join(", ") : "none open"}`,
            `• Unread alerts: ${unreadN.length}`,
          ].join("\n");
          setTab("inbox");
        } else if (action.type === "test_alert") {
          sendTestAlert(action.kind);
        } else if (action.type === "check_system_stats" && "__TAURI_INTERNALS__" in window) {
          try {
            const stats = await invoke<string>("get_system_stats");
            reply = `${reply}\n${stats}`;
          } catch (err) {
            reply = `${reply}\n(${String(err)})`;
          }
        } else if (action.type === "search_files") {
          setFileQuery(action.query);
          const found = await searchFiles(action.query);
          setTab("files");
          reply = `Found ${found.length} matching file${found.length === 1 ? "" : "s"} for “${action.query}”. Review them in Local files.`;
        } else if (action.type === "open_tab") {
          setTab(action.tab);
        }
      }
      emitPetState(turn.mood);
      window.setTimeout(() => emitPetState("idle"), 1800);
    } catch (error) {
      reply = `I couldn’t finish that task: ${String(error)}`;
      emitPetState("idle");
    }

    const botMsg: ChatMessage = {
      id: crypto.randomUUID(),
      role: "assistant",
      text: reply,
      createdAt: Date.now(),
      provider: usedProvider,
    };
    const finalHistory = [...nextHistory, botMsg];
    setMessages(finalHistory);
    void writeChatMessages(finalHistory);
    recordTask(request, reply);
    setTaskBusy(false);
  };

  return (
    <main className="assistant-window">
      <aside className="assistant-sidebar">
        <div className="assistant-brand">
          <div className="assistant-mark" aria-hidden="true">
            {activePet.fallbackUrl ? <img src={activePet.fallbackUrl} alt="" /> : "TB"}
          </div>
          <div>
            <strong>{activePet.name === "None" ? "Terminal Buddy" : activePet.name}</strong>
            <span>PERSONAL ASSISTANT</span>
          </div>
        </div>
        <button
          className="assistant-new-task"
          onClick={() => {
            setTab("ask");
            setPrompt("");
          }}
        >
          ＋ <span>New task</span>
        </button>
        <nav className="assistant-nav" aria-label="Assistant workspace">
          {(
            [
              ["ask", "✦", "Ask Buddy"],
              ["inbox", "◷", "Inbox & Plan"],
              ["goals", "◎", "Muse Goals"],
              ["pets", "◉", "Mini & Pets"],
              ["files", "▤", "Local files"],
              ["notes", "▧", "Notes"],
              ["history", "↻", "Task history"],
              ["providers", "⚡", "AI & Cost"],
            ] as const
          ).map(([id, icon, label]) => (
            <button key={id} className={tab === id ? "active" : ""} onClick={() => setTab(id)}>
              <span aria-hidden="true">{icon}</span>
              {label}
            </button>
          ))}
        </nav>
        <div className="assistant-sidebar-actions">
          <button type="button" className="subtle-button" onClick={showFloatingMini}>
            Show floating mini
          </button>
        </div>
        <div className="assistant-sidebar-footer">
          <span className="privacy-dot" /> Your data stays on this device
        </div>
      </aside>

      <section className="assistant-content">
        <header className="assistant-header">
          <div>
            <span className="eyebrow">PERSONAL WORKSPACE</span>
            <h1>{TAB_TITLES[tab]}</h1>
          </div>
          <span className="provider-state">
            <i /> {providerLabel(settings.aiProvider).toUpperCase()}
          </span>
        </header>

        {tab === "ask" && (
          <div className="ask-layout">
            <div className="conversation" aria-live="polite">
              {messages.map((message) => (
                <article className={`message ${message.role}`} key={message.id}>
                  <span className="message-avatar">{message.role === "assistant" ? activePet.name.slice(0, 1) : "YOU"}</span>
                  <div className="message-card">
                    {message.text.split("\n").map((line, n) => (
                      <div key={n}>{line}</div>
                    ))}
                  </div>
                </article>
              ))}
            </div>
            <div className="task-suggestions">
              <span>TRY A TASK</span>
              <button onClick={() => void answerTask("search for budget")}>⌕ Search local files</button>
              <button onClick={() => addNote()}>▧ Capture a note</button>
              <button onClick={() => void answerTask("make a checklist: plan the day, review notes")}>☷ Make a checklist</button>
              <button onClick={() => setTab("pets")}>◉ Switch pet</button>
            </div>
            <form
              className="task-composer"
              onSubmit={(e) => {
                e.preventDefault();
                void answerTask(prompt);
              }}
            >
              <textarea
                aria-label="Describe a task"
                value={prompt}
                onChange={(e) => setPrompt(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    void answerTask(prompt);
                  }
                }}
                placeholder="Ask me to find a file, save a note, build a checklist, or chat with your AI provider…"
              />
              <div className="composer-footer">
                <span>Enter to send · Shift+Enter for a new line</span>
                <button disabled={!prompt.trim() || taskBusy}>{taskBusy ? "Working…" : "Run task →"}</button>
              </div>
            </form>
          </div>
        )}

        {tab === "inbox" && (
          <TodayAlertsView
            notifications={notifications}
            meetings={meetings}
            tasks={dailyTasks}
            onAddMeeting={addMeeting}
            onToggleMeeting={toggleMeeting}
            onDeleteMeeting={deleteMeeting}
            onAddTask={addDailyTask}
            onToggleTask={toggleDailyTask}
            onDeleteTask={deleteDailyTask}
            onDismissNotification={dismissNotification}
            onClearNotifications={clearAllNotifications}
            onSendTestAlert={sendTestAlert}
          />
        )}

        {tab === "goals" && (
          <MuseGoalsView
            goals={goals}
            reminders={reminders}
            busy={goalBusy}
            onStartGoal={startMuseGoal}
            onApproveStep={approveMuseStep}
            onRejectStep={rejectMuseStep}
            onDeleteGoal={deleteMuseGoal}
            onToggleReminder={toggleReminder}
            onDeleteReminder={deleteReminder}
          />
        )}

        {tab === "pets" && (
          <PetsGallery
            settings={settings}
            shortcutLabel={shortcutLabel}
            onSelectPet={selectPet}
            onAddCustomPet={addCustomPet}
            onHideMini={hideMini}
          />
        )}

        {tab === "files" && (
          <div className="files-layout">
            <div className="workspace-callout">
              <div>
                <strong>{folder ? "Selected workspace" : "Choose a folder to begin"}</strong>
                <span>{folder || "Search and preview files only inside a folder you select."}</span>
              </div>
              <button onClick={() => void chooseFolder()}>{folder ? "Change folder" : "Choose folder"}</button>
            </div>
            <form
              className="file-search"
              onSubmit={(e) => {
                e.preventDefault();
                void searchFiles();
              }}
            >
              <span>⌕</span>
              <input value={fileQuery} onChange={(e) => setFileQuery(e.target.value)} placeholder="Search names and text files" />
              <button disabled={!folder}>Search</button>
              {currentSubdir && (
                <button
                  type="button"
                  className="subtle-button"
                  onClick={() => {
                    const parent = currentSubdir.includes("/") ? currentSubdir.slice(0, currentSubdir.lastIndexOf("/")) : null;
                    void loadFolder(parent);
                  }}
                >
                  ↑ Up
                </button>
              )}
              <button type="button" className="subtle-button" onClick={() => void loadFolder(null)} disabled={!folder}>
                Root
              </button>
            </form>
            {currentSubdir && (
              <div className="file-breadcrumbs">
                <button type="button" onClick={() => void loadFolder(null)}>Workspace</button>
                {currentSubdir.split("/").map((seg, idx, arr) => {
                  const target = arr.slice(0, idx + 1).join("/");
                  return (
                    <span key={target}>
                      {" / "}
                      <button type="button" onClick={() => void loadFolder(target)}>{seg}</button>
                    </span>
                  );
                })}
              </div>
            )}
            {fileStatus && (
              <p className="inline-status" role="status">
                {fileStatus}
              </p>
            )}
            <div className="file-browser">
              <div className="file-list" aria-label="Workspace files">
                {files.map((entry) => (
                  <button
                    key={entry.path}
                    className={`file-row ${selected?.path === entry.path ? "selected" : ""}`}
                    onClick={() => void openFile(entry)}
                  >
                    <span className="file-icon">{entry.is_dir ? "▰" : "▤"}</span>
                    <span className="file-name">
                      <strong>{entry.name}</strong>
                      <small>{entry.path}</small>
                    </span>
                    <span className="file-size">{entry.is_dir ? "Folder" : prettySize(entry.size)}</span>
                  </button>
                ))}
                {folder && files.length === 0 && (
                  <div className="empty-state">No files here yet. Browse into a folder or search for a file.</div>
                )}
              </div>
              <aside className="file-detail">
                {selected ? (
                  <>
                    <span className="eyebrow">FILE PREVIEW</span>
                    <h2>{selected.name}</h2>
                    <p className="file-detail-path">
                      {selected.path} · {prettySize(selected.size)}
                    </p>
                    <pre>{preview}</pre>
                    <div className="move-preview">
                      <label htmlFor="move-destination">New path</label>
                      <input id="move-destination" value={moveTo} onChange={(e) => setMoveTo(e.target.value)} />
                      <p>
                        Preview: <b>{selected.path}</b> → <b>{moveTo || "(enter a new path)"}</b>
                      </p>
                      <button disabled={!moveTo.trim() || moveTo.trim() === selected.path} onClick={() => void applyMove()}>
                        Approve move / rename
                      </button>
                      <small>This action runs only after you approve it. Destination folders must already exist inside this workspace.</small>
                    </div>
                  </>
                ) : (
                  <div className="empty-state">Select a text file to preview it. Binary files stay untouched.</div>
                )}
              </aside>
            </div>
            <p className="safety-caption">Read-only search · text preview up to 1 MB · no whole-drive scanning</p>
          </div>
        )}

        {tab === "notes" && (
          <div className="notes-layout">
            <div className="notes-toolbar">
              <label className="note-search">
                ⌕ <input value={noteSearch} onChange={(e) => setNoteSearch(e.target.value)} placeholder="Search your notes" />
              </label>
              <button onClick={() => addNote()}>＋ New note</button>
            </div>
            <div className="notes-browser">
              <div className="notes-list">
                {filteredNotes.map((note) => (
                  <button
                    key={note.id}
                    className={`note-row ${editing?.id === note.id ? "selected" : ""}`}
                    onClick={() => setEditing(note)}
                  >
                    <strong>{note.title}</strong>
                    <span>{note.body.slice(0, 100) || "No content yet"}</span>
                    <small>{new Date(note.updatedAt).toLocaleString()}</small>
                  </button>
                ))}
                {filteredNotes.length === 0 && (
                  <div className="empty-state">No notes yet. Capture a thought and keep it here on this device.</div>
                )}
              </div>
              <section className="note-editor">
                {editing ? (
                  <>
                    <label>
                      Title
                      <input value={editing.title} onChange={(e) => setEditing({ ...editing, title: e.target.value })} />
                    </label>
                    <label>
                      Note
                      <textarea
                        value={editing.body}
                        onChange={(e) => setEditing({ ...editing, body: e.target.value })}
                        placeholder="Write something worth remembering…"
                      />
                    </label>
                    <div className="note-editor-actions">
                      <button onClick={saveEditing}>Save note</button>
                      <button className="danger-button" onClick={() => deleteNote(editing.id)}>
                        Delete
                      </button>
                    </div>
                    <span className="safety-caption">Saved locally · not uploaded</span>
                  </>
                ) : (
                  <div className="empty-state">Choose a note or create a new one.</div>
                )}
              </section>
            </div>
          </div>
        )}

        {tab === "history" && (
          <div className="history-list">
            {history.map((item) => (
              <article key={item.id} className="history-card">
                <span className="history-mark">✓</span>
                <div>
                  <strong>{item.request}</strong>
                  <p>{item.result}</p>
                  <small>{new Date(item.createdAt).toLocaleString()}</small>
                </div>
              </article>
            ))}
            {history.length === 0 && <div className="empty-state">Your completed local tasks will appear here.</div>}
            <button
              className="subtle-button"
              disabled={!history.length}
              onClick={() => {
                setHistory([]);
                void writeTaskHistory([]);
              }}
            >
              Clear history
            </button>
          </div>
        )}

        {tab === "providers" && (
          <div className="providers-layout">
            <div className="provider-cards">
              {(
                [
                  ["local", "Local Tools", "$0 · Offline", "Instant notes, workspace search, checklists & pet commands with zero network calls."],
                  ["ollama", "Ollama Local", "$0 · Private", "Runs open models locally on your PC via http://127.0.0.1:11434."],
                  ["gemini", "Gemini AI Studio", "Free tier · BYOK", "Optional user API key for gemini-2.0-flash. Stored only on this device."],
                  ["groq", "Groq Cloud", "Free tier · BYOK", "Ultra-fast Llama models with your own free Groq API key."],
                  ["openrouter", "OpenRouter :free", "Free tier · BYOK", "Access community :free models via OpenRouter with your own key."],
                ] as const
              ).map(([id, title, cost, desc]) => (
                <button
                  key={id}
                  type="button"
                  className={`provider-card ${settings.aiProvider === id ? "selected" : ""}`}
                  onClick={() => updateSettings((s) => ({ ...s, aiProvider: id }))}
                >
                  <div className="provider-card-head">
                    <strong>{title}</strong>
                    <span>{cost}</span>
                  </div>
                  <p>{desc}</p>
                </button>
              ))}
            </div>

            {settings.aiProvider === "ollama" && (
              <section className="provider-config">
                <h3>Local Ollama setup</h3>
                <label>
                  Endpoint (localhost only)
                  <input
                    value={settings.ollamaUrl}
                    onChange={(e) => updateSettings((s) => ({ ...s, ollamaUrl: e.target.value }))}
                  />
                </label>
                <label>
                  Model
                  <input
                    value={settings.ollamaModel}
                    onChange={(e) => updateSettings((s) => ({ ...s, ollamaModel: e.target.value }))}
                    placeholder={DEFAULT_MODELS.ollama}
                  />
                </label>
                <div className="provider-config-actions">
                  <button type="button" className="primary-button" onClick={() => void probeOllama()} disabled={probingOllama}>
                    {probingOllama ? "Checking…" : "Detect Ollama"}
                  </button>
                  {ollama && (
                    <span className="inline-status">
                      {ollama.running
                        ? `Running · ${ollama.models.length} model${ollama.models.length === 1 ? "" : "s"} found`
                        : ollama.error ?? "Not running — install Ollama and run: ollama pull qwen2.5:3b"}
                    </span>
                  )}
                </div>
              </section>
            )}

            {(settings.aiProvider === "gemini" || settings.aiProvider === "groq" || settings.aiProvider === "openrouter") && (
              <section className="provider-config">
                <h3>{providerLabel(settings.aiProvider)} API key (BYOK)</h3>
                <label>
                  API Key (stored securely in Windows Credential Manager, never in settings.json)
                  <input
                    type="password"
                    autoComplete="off"
                    value={byokDrafts[settings.aiProvider]}
                    onChange={(e) => {
                      const provider = settings.aiProvider as ByokProvider;
                      const value = e.target.value;
                      setByokDrafts((prev) => ({ ...prev, [provider]: value }));
                    }}
                    placeholder={
                      byokStatus[settings.aiProvider].configured
                        ? "Saved securely — paste a new key to replace…"
                        : "Paste your free-tier API key…"
                    }
                  />
                </label>
                <div className="provider-config-actions">
                  <button
                    type="button"
                    className="primary-button"
                    disabled={
                      byokBusy ||
                      !byokStatusReady ||
                      !byokDrafts[settings.aiProvider].trim() ||
                      !byokStatus[settings.aiProvider].available
                    }
                    onClick={() => void handleSaveByokKey(settings.aiProvider as ByokProvider)}
                  >
                    {byokBusy ? "Saving…" : byokStatus[settings.aiProvider].configured ? "Replace key" : "Save key"}
                  </button>
                  {(byokStatus[settings.aiProvider].configured || byokMigration.pendingProviders.includes(settings.aiProvider as ByokProvider)) && (
                    <button
                      type="button"
                      className="subtle-button"
                      disabled={byokBusy}
                      onClick={() => void handleClearByokKey(settings.aiProvider as ByokProvider)}
                    >
                      Clear key
                    </button>
                  )}
                  {byokMigration.conflicts.includes(settings.aiProvider as ByokProvider) && (
                    <button
                      type="button"
                      className="subtle-button"
                      disabled={byokBusy}
                      onClick={() => void handleDismissLegacyByok(settings.aiProvider as ByokProvider)}
                    >
                      Discard unresolved legacy key
                    </button>
                  )}
                  <span className="inline-status">
                    {byokNote ||
                      (!byokStatusReady
                        ? "Checking secure storage…"
                        : !byokStatus[settings.aiProvider].available
                          ? `Storage unavailable / error: ${byokStatus[settings.aiProvider].error ?? "Credential Manager unavailable."}`
                          : byokStatus[settings.aiProvider].configured
                            ? "Configured securely in Windows Credential Manager."
                            : "Not configured.")}
                  </span>
                </div>
                {byokMigration.pendingProviders.includes(settings.aiProvider as ByokProvider) && (
                  <p className="safety-caption" role="status">
                    {byokMigration.conflicts.includes(settings.aiProvider as ByokProvider)
                      ? "A legacy plaintext key for this provider conflicts with an existing Credential Manager entry. It was NOT overwritten and NOT discarded. Save a new key to replace intentionally, or use \"Discard unresolved legacy key\" to remove only the legacy copy."
                      : byokMigration.storageUnavailable || !byokStatus[settings.aiProvider].available
                        ? "A legacy plaintext key is still present but secure storage is unavailable. It has NOT been discarded. Open the desktop app and resolve migration when Credential Manager is available."
                        : "A legacy plaintext key is still pending migration and has NOT been discarded. It will be removed only after secure storage confirms the migration."}
                  </p>
                )}
                <label>
                  Model ID
                  <input
                    value={
                      settings.aiProvider === "gemini"
                        ? settings.geminiModel
                        : settings.aiProvider === "groq"
                          ? settings.groqModel
                          : settings.openrouterModel
                    }
                    onChange={(e) => {
                      const val = e.target.value;
                      if (settings.aiProvider === "gemini") updateSettings((s) => ({ ...s, geminiModel: val }));
                      else if (settings.aiProvider === "groq") updateSettings((s) => ({ ...s, groqModel: val }));
                      else updateSettings((s) => ({ ...s, openrouterModel: val }));
                    }}
                  />
                </label>
              </section>
            )}

            <section className="provider-config">
              <h3>Google Read-Only Connector (Gmail &amp; Calendar)</h3>
              <p className="safety-caption">
                Uses OAuth 2.0 PKCE loopback with strictly <strong>gmail.readonly</strong> &amp; <strong>calendar.readonly</strong> scopes.
                Tokens are stored only in <strong>Windows Credential Manager</strong> — never uploaded or used to send/delete anything.
              </p>
              <label>
                Google Cloud Desktop OAuth Client ID (free)
                <input
                  value={settings.googleClientId}
                  onChange={(e) => updateSettings((s) => ({ ...s, googleClientId: e.target.value }))}
                  placeholder="1234567890-abc.apps.googleusercontent.com"
                />
              </label>
              <label>
                Client Secret (optional — only if your Google Desktop client requires it)
                <input
                  type="password"
                  autoComplete="off"
                  value={googleSecret}
                  onChange={(e) => setGoogleSecret(e.target.value)}
                  placeholder="Optional"
                />
              </label>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={settings.googleAutoSync}
                  onChange={(e) => updateSettings((s) => ({ ...s, googleAutoSync: e.target.checked }))}
                />
                Auto-sync unread mail &amp; calendar every 5 min into floating pet banners
              </label>
              <div className="provider-config-actions">
                {!googleStatus.connected ? (
                  <button type="button" className="primary-button" onClick={() => void handleGoogleConnect()} disabled={googleBusy}>
                    {googleBusy ? "Connecting…" : "Connect Google (Read-Only)"}
                  </button>
                ) : (
                  <>
                    <button type="button" className="primary-button" onClick={() => void handleGoogleSync()} disabled={googleBusy}>
                      {googleBusy ? "Syncing…" : "Sync now"}
                    </button>
                    <button type="button" className="subtle-button" onClick={() => void handleGoogleDisconnect()} disabled={googleBusy}>
                      Disconnect
                    </button>
                  </>
                )}
                <span className="inline-status">
                  {googleNote || googleStatus.message || "Not connected"}
                </span>
              </div>
              <small className="safety-caption">
                Free setup: Google Cloud Console → Enable Gmail API &amp; Calendar API → OAuth consent screen (add your email as Test user + read-only scopes) → Create Credentials → OAuth Client ID → Desktop app.
              </small>
            </section>

            <section className="provider-config">
              <h3>Desktop companion options</h3>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={settings.showDiagnostics}
                  onChange={(e) => updateSettings((s) => ({ ...s, showDiagnostics: e.target.checked }))}
                />
                Show FPS / frame diagnostics on the floating mini window
              </label>
            </section>
          </div>
        )}

        <footer className="assistant-footer">
          <span>⌂ Selected-folder access only · Shortcut: {shortcutLabel}</span>
          <span>Active AI: {providerLabel(settings.aiProvider)}</span>
        </footer>
      </section>
    </main>
  );
}
