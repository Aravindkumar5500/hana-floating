import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import Chip from "@mui/material/Chip";
import {
  AlertTriangle,
  Box,
  CalendarClock,
  CheckCircle2,
  ChevronRight,
  Cpu,
  FileText,
  FolderOpen,
  FolderUp,
  History,
  KeyRound,
  Layers,
  Mail,
  Mic,
  MicOff,
  Plug,
  Plus,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  ShieldCheck,
  Sparkles,
  Square,
  Target,
  Trash2,
  VolumeX,
} from "lucide-react";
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
import { checkOllamaStatus, providerLabel, type OllamaStatus } from "./aiClient";
import {
  approveGoalStep,
  assistantModeLabel,
  cancelAgentRun,
  cancelGoal,
  createAndPlanGoal,
  createClientRunId,
  deleteGoal,
  listGoals,
  pauseGoal,
  rejectGoalStep,
  resumeGoal,
  retryGoalStep,
  sanitizeUserError,
  sendAgentMessage,
  startGoal,
  subscribeAgentGoals,
  subscribeAgentStream,
  type GoalRecord,
} from "./agentClient";
import {
  connectGoogleReadOnly,
  getGoogleStatus,
  syncGoogleIntoPetAlerts,
  type GoogleStatus,
} from "./googleConnector";
import {
  disconnectConnectedApp,
  listConnectedApps,
  type ConnectedAppRecord,
} from "./connectedApps";
import {
  DEFAULT_BLENDER_ENV,
  addMcpServer,
  checkBlenderEnv,
  checkMcpServerHealth,
  connectMcpServer,
  disconnectMcpServer,
  listMcpServers,
  removeMcpServer,
  setMcpToolRisk,
  toggleMcpTool,
  type BlenderEnvInfo,
  type McpRiskLevel,
  type McpServerView,
} from "./mcpClient";
import {
  speakResponse,
  startPushToTalk,
  stopSpeaking,
  type VoiceController,
  type VoiceState,
} from "./voiceAssistant";
import {
  readMuseReminders,
  writeMuseReminders,
  type MuseReminder,
} from "./museAgent";
import MuseGoalsView from "./MuseGoalsView";
import ApprovalCard from "./components/ApprovalCard";
import { useExecutionSafety } from "./executionSafety";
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
import {
  completeProactiveReminder,
  createProactiveReminder,
  deleteProactiveReminder,
  getProactiveSummary,
  listProactiveReminders,
  snoozeProactiveReminder,
  updateProactiveReminder,
  type ProactiveContextSummary,
  type ProactiveReminder,
} from "./proactive";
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
  type ByokKeyStatus,
  type ByokMigrationStatus,
  type ByokProvider,
  type PetSettings,
} from "./settings";
import { useQuinciEntrance } from "./lib/motion";

type Tab = "ask" | "inbox" | "goals" | "pets" | "files" | "notes" | "history" | "providers";
type FileEntry = { path: string; name: string; is_dir: boolean; size: number; modified: number | null };

const prettySize = (bytes: number) =>
  bytes < 1024 ? `${bytes} B` : bytes < 1024 ** 2 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 ** 2).toFixed(1)} MB`;

const TAB_TITLES: Record<Tab, string> = {
  ask: "Home & Chat",
  inbox: "Inbox & Calendar",
  goals: "Muse Goals",
  pets: "Floating Hana",
  files: "Files & Workspace",
  notes: "Notes",
  history: "Activity",
  providers: "Connections & AI",
};

function sanitizeNoteTitle(raw: string | null | undefined): string {
  const trimmed = (raw ?? "").trim();
  if (!trimmed || trimmed.replace(/[:\-–—.,;!?/\s]+/g, "").length === 0) {
    return "Untitled note";
  }
  const stripped = trimmed.replace(/^[:\-–—\s]+/, "").trim();
  return stripped || "Untitled note";
}

function sanitizeNoteBody(raw: string | null | undefined): string {
  const trimmed = (raw ?? "").trim();
  if (!trimmed || trimmed.replace(/[:\-–—.,;!?/\s]+/g, "").length === 0) {
    return "";
  }
  return trimmed;
}

const emitPetState = (state: string) => {
  if ("__TAURI_INTERNALS__" in window) {
    void invoke("set_pet_state", { state }).catch(() => { });
  }
};

export default function AssistantWorkspace() {
  const [tab, setTab] = useState<Tab>(() => {
    const param = new URLSearchParams(window.location.search).get("tab");
    if (
      param === "inbox" ||
      param === "goals" ||
      param === "pets" ||
      param === "files" ||
      param === "notes" ||
      param === "history" ||
      param === "providers"
    ) {
      return param;
    }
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
  const [streamStatus, setStreamStatus] = useState("");
  const [streamingText, setStreamingText] = useState("");
  const [voiceState, setVoiceState] = useState<VoiceState>("idle");
  const [voiceNote, setVoiceNote] = useState("");
  const voiceCtrlRef = useRef<VoiceController | null>(null);
  const voiceTriggeredRef = useRef(false);
  const [goals, setGoals] = useState<GoalRecord[]>([]);
  const [reminders, setReminders] = useState<MuseReminder[]>([]);
  const [goalBusy, setGoalBusy] = useState(false);
  const [goalError, setGoalError] = useState("");
  const activeRunIdRef = useRef<string | null>(null);
  const seenTerminalRunsRef = useRef<Set<string>>(new Set());
  const [notifications, setNotifications] = useState<PetNotification[]>([]);
  const [meetings, setMeetings] = useState<ScheduleMeeting[]>([]);
  const [dailyTasks, setDailyTasks] = useState<DailyTask[]>([]);
  const [ollama, setOllama] = useState<OllamaStatus | null>(null);
  const [probingOllama, setProbingOllama] = useState(false);
  const [googleStatus, setGoogleStatus] = useState<GoogleStatus>({ connected: false, clientId: null, message: null });
  const [connectedApps, setConnectedApps] = useState<ConnectedAppRecord[]>([]);
  const [mcpServers, setMcpServers] = useState<McpServerView[]>([]);
  const [blenderEnv, setBlenderEnv] = useState<BlenderEnvInfo>(DEFAULT_BLENDER_ENV);
  const [mcpName, setMcpName] = useState("");
  const [mcpCommand, setMcpCommand] = useState("");
  const [mcpArgs, setMcpArgs] = useState("");
  const [mcpBusy, setMcpBusy] = useState(false);
  const [mcpNote, setMcpNote] = useState("");
  const [monitoringPaused, setMonitoringPaused] = useState(false);
  const [proactiveReminders, setProactiveReminders] = useState<ProactiveReminder[]>([]);
  const [proactiveSummary, setProactiveSummary] = useState<ProactiveContextSummary | null>(null);
  const [proactiveError, setProactiveError] = useState("");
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
  const { pendingApproval, executionStatus, resolving, approve, deny, cancel } = useExecutionSafety();

  const tabContentRef = useRef<HTMLDivElement | null>(null);
  useQuinciEntrance(tabContentRef, ".quinci-tab-panel", [tab], { motionPref: settings.motion });

  const refreshByokStatus = async () => {
    setByokStatusReady(false);
    try {
      setByokStatus(await getByokKeyStatus());
    } finally {
      setByokStatusReady(true);
    }
  };

  const activePet = getPetEntry(settings.activePet, settings.customPets);

  const blenderServer = useMemo(
    () => mcpServers.find((srv) => srv.id === "blender" || srv.name.toLowerCase().includes("blender")),
    [mcpServers],
  );

  useEffect(() => {
    void readNotes().then(setNotes);
    void readTaskHistory().then(setHistory);
    void readChatMessages().then(setMessages);
    void listGoals().then(setGoals).catch(() => { });
    void readMuseReminders().then(setReminders);
    void readNotifications().then(setNotifications);
    void readMeetings().then(setMeetings);
    void readDailyTasks().then(setDailyTasks);
    void checkBlenderEnv().then(setBlenderEnv).catch(() => { });
    void readSettings().then((s) => {
      if (!settingsDirty.current) {
        lastSyncedSettings.current = JSON.stringify(s);
        setSettings(s);
        setShortcutLabel(s.shortcutLabel);
      }
      setSettingsReady(true);
      setByokMigration(getLastByokMigrationStatus());
      void refreshByokStatus().catch(() => { });
    });
    if ("__TAURI_INTERNALS__" in window) {
      void invoke<string>("get_shortcut_label")
        .then((label) => setShortcutLabel(label))
        .catch(() => { });
      void getGoogleStatus()
        .then(setGoogleStatus)
        .catch(() => { });
      void listConnectedApps()
        .then(setConnectedApps)
        .catch(() => { });
      void listMcpServers()
        .then(setMcpServers)
        .catch(() => { });
      void invoke<{ monitoringPaused: boolean }>("get_runtime_state")
        .then((snap) => setMonitoringPaused(snap.monitoringPaused))
        .catch(() => { });
      void listProactiveReminders()
        .then(setProactiveReminders)
        .catch(() => { });
      void getProactiveSummary()
        .then(setProactiveSummary)
        .catch(() => { });
    }
  }, []);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const unlistenNav = listen<string>("assistant://navigate", (event) => {
      const next = event.payload;
      if (
        next === "ask" ||
        next === "inbox" ||
        next === "goals" ||
        next === "pets" ||
        next === "files" ||
        next === "notes" ||
        next === "history" ||
        next === "providers"
      ) {
        setTab(next);
      }
    });
    const unlistenSentinel = listen("sentinel://updated", () => {
      void listGoals().then(setGoals).catch(() => { });
      void readMuseReminders().then(setReminders);
    });
    const unlistenGoals = subscribeAgentGoals(() => {
      void listGoals().then(setGoals).catch(() => { });
    });
    const unlistenStream = subscribeAgentStream((event) => {
      if (activeRunIdRef.current !== event.runId) return;
      if (event.kind === "status") {
        setStreamStatus(event.content);
      } else if (event.kind === "delta") {
        setStreamingText((prev) => prev + event.content);
      } else if (event.kind === "done" || event.kind === "error") {
        if (seenTerminalRunsRef.current.has(event.runId)) return;
        seenTerminalRunsRef.current.add(event.runId);
        if (event.kind === "error") {
          setStreamStatus(event.content);
        }
      }
    });
    const unlistenNotifications = listen("notifications://updated", () => {
      void readNotifications().then(setNotifications);
      void readMeetings().then(setMeetings);
      void readDailyTasks().then(setDailyTasks);
    });
    const unlistenSettings = listen("settings://updated", () => {
      if (Date.now() - lastLocalWriteAt.current < 800) return;
      void readSettings().then((s) => {
        const serialized = JSON.stringify(s);
        if (serialized === lastSyncedSettings.current) return;
        lastSyncedSettings.current = serialized;
        setSettings(s);
        setShortcutLabel(s.shortcutLabel);
      });
    });
    const unlistenRuntime = listen<{ monitoringPaused: boolean }>("runtime://state", (event) => {
      setMonitoringPaused(event.payload.monitoringPaused);
      void getProactiveSummary().then(setProactiveSummary).catch(() => { });
    });
    const unlistenProactive = listen("proactive://reminders", () => {
      void listProactiveReminders().then(setProactiveReminders).catch(() => { });
      void getProactiveSummary().then(setProactiveSummary).catch(() => { });
    });
    return () => {
      void unlistenNav.then((fn) => fn());
      void unlistenSentinel.then((fn) => fn());
      void unlistenGoals.then((fn) => fn());
      void unlistenStream.then((fn) => fn());
      void unlistenNotifications.then((fn) => fn());
      void unlistenSettings.then((fn) => fn());
      void unlistenRuntime.then((fn) => fn());
      void unlistenProactive.then((fn) => fn());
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
    () =>
      notes.filter((note) =>
        `${sanitizeNoteTitle(note.title)}\n${sanitizeNoteBody(note.body)}`.toLowerCase().includes(noteSearch.toLowerCase()),
      ),
    [notes, noteSearch],
  );

  const saveReminders = (next: MuseReminder[]) => {
    setReminders(next);
    void writeMuseReminders(next);
    if ("__TAURI_INTERNALS__" in window) void invoke("notify_sentinel_changed").catch(() => { });
  };

  const refreshGoals = async () => {
    const fresh = await listGoals();
    setGoals(fresh);
  };

  const startMuseGoal = async (goalText: string) => {
    if (goalBusy) return;
    setGoalBusy(true);
    setGoalError("");
    setTab("goals");
    emitPetState("thinking");
    try {
      const created = await createAndPlanGoal({ objective: goalText, settings });
      if ("__TAURI_INTERNALS__" in window) {
        const progressed = await startGoal(created.id);
        await refreshGoals();
        if (progressed.status === "completed") {
          recordTask(`Goal: ${goalText}`, "Completed");
        }
      } else {
        setGoals((prev) => [created, ...prev]);
      }
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    } finally {
      setGoalBusy(false);
      emitPetState("idle");
    }
  };

  const handleApproveGoalStep = async (goalId: string, stepId: string) => {
    setGoalError("");
    try {
      await approveGoalStep(goalId, stepId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
      await refreshGoals().catch(() => { });
    }
  };

  const handleRejectGoalStep = async (goalId: string, stepId: string) => {
    setGoalError("");
    try {
      await rejectGoalStep(goalId, stepId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    }
  };

  const handlePauseGoal = async (goalId: string) => {
    setGoalError("");
    try {
      await pauseGoal(goalId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    }
  };

  const handleResumeGoal = async (goalId: string) => {
    setGoalError("");
    try {
      await resumeGoal(goalId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
      await refreshGoals().catch(() => { });
    }
  };

  const handleCancelGoal = async (goalId: string) => {
    setGoalError("");
    try {
      await cancelGoal(goalId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    }
  };

  const handleRetryGoalStep = async (goalId: string, stepId: string) => {
    setGoalError("");
    try {
      await retryGoalStep(goalId, stepId);
      await refreshGoals();
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    }
  };

  const handleDeleteGoal = async (goalId: string) => {
    setGoalError("");
    try {
      await deleteGoal(goalId);
      setGoals((prev) => prev.filter((g) => g.id !== goalId));
    } catch (err) {
      setGoalError(sanitizeUserError(err));
    }
  };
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
      void invoke("notify_pet_changed", { petId }).catch(() => { });
    }
  };

  const addCustomPet = (entry: PetEntry) => {
    updateSettings((s) => ({ ...s, customPets: [...s.customPets, entry] }));
  };

  const hideMini = () => {
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("hide_companion").catch(() => { });
    }
  };

  const showFloatingMini = () => {
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("show_pet_window").catch(() => { });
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
      void listConnectedApps().then(setConnectedApps).catch(() => { });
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
      await disconnectConnectedApp("google");
      setGoogleStatus({ connected: false, clientId: null, message: "Not connected" });
      setGoogleNote("Disconnected, revoked token, and cleared Windows Credential Manager.");
      void listConnectedApps().then(setConnectedApps).catch(() => { });
    } catch (error) {
      setGoogleNote(String(error));
    } finally {
      setGoogleBusy(false);
    }
  };

  const refreshMcpAndApps = async () => {
    const [servers, apps] = await Promise.all([listMcpServers(), listConnectedApps()]);
    setMcpServers(servers);
    setConnectedApps(apps);
  };

  const handleAddMcpServer = async () => {
    const name = mcpName.trim();
    const command = mcpCommand.trim();
    if (!name || !command) {
      setMcpNote("Enter both an MCP server name and command.");
      return;
    }
    const id = name.toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^-|-$/g, "") || "mcp-server";
    const args = mcpArgs
      .split(/\s+/)
      .map((s) => s.trim())
      .filter(Boolean);
    setMcpBusy(true);
    setMcpNote("");
    try {
      await addMcpServer({ id, name, command, args });
      setMcpName("");
      setMcpCommand("");
      setMcpArgs("");
      await refreshMcpAndApps();
      setMcpNote(`Added MCP server “${name}”. Click Connect to discover its tools.`);
    } catch (error) {
      setMcpNote(String(error));
    } finally {
      setMcpBusy(false);
    }
  };

  const handleAddOrConnectBlenderMcp = async () => {
    setMcpBusy(true);
    setMcpNote("");
    try {
      const targetId = blenderServer?.id ?? "blender";
      if (!blenderServer) {
        await addMcpServer({
          id: "blender",
          name: "Blender MCP",
          command: blenderEnv.mcpCommand,
          args: blenderEnv.mcpArgs,
        });
        await refreshMcpAndApps();
      }
      try {
        const view = await connectMcpServer(targetId);
        await refreshMcpAndApps();
        setMcpNote(`Connected to “${view.name}” (${view.tools.length} tool${view.tools.length === 1 ? "" : "s"} discovered).`);
      } catch (connErr) {
        await refreshMcpAndApps().catch(() => { });
        setMcpNote(
          `Added Blender MCP (${blenderEnv.mcpCommand}), but could not connect yet: ${String(connErr)}. Open Blender and enable the MCP bridge on port 9876, then click Connect.`,
        );
      }
    } catch (error) {
      setMcpNote(String(error));
    } finally {
      setMcpBusy(false);
    }
  };

  const handleConnectMcpServer = async (serverId: string) => {
    setMcpBusy(true);
    setMcpNote("");
    try {
      const view = await connectMcpServer(serverId);
      await refreshMcpAndApps();
      setMcpNote(`Connected to “${view.name}” (${view.tools.length} tool${view.tools.length === 1 ? "" : "s"} discovered).`);
    } catch (error) {
      setMcpNote(String(error));
      await refreshMcpAndApps().catch(() => { });
    } finally {
      setMcpBusy(false);
    }
  };

  const handleDisconnectMcpServer = async (serverId: string) => {
    setMcpBusy(true);
    setMcpNote("");
    try {
      await disconnectMcpServer(serverId);
      await refreshMcpAndApps();
      setMcpNote(`Disconnected MCP server “${serverId}”.`);
    } catch (error) {
      setMcpNote(String(error));
    } finally {
      setMcpBusy(false);
    }
  };

  const handleCheckMcpHealth = async (serverId: string) => {
    setMcpBusy(true);
    setMcpNote("");
    try {
      const view = await checkMcpServerHealth(serverId);
      await refreshMcpAndApps();
      setMcpNote(`Health for “${view.name}”: ${view.state}${view.error ? ` (${view.error})` : ""}.`);
    } catch (error) {
      setMcpNote(String(error));
    } finally {
      setMcpBusy(false);
    }
  };

  const handleRemoveMcpServer = async (serverId: string) => {
    setMcpBusy(true);
    setMcpNote("");
    try {
      await removeMcpServer(serverId);
      await refreshMcpAndApps();
      setMcpNote(`Removed MCP server “${serverId}”.`);
    } catch (error) {
      setMcpNote(String(error));
    } finally {
      setMcpBusy(false);
    }
  };

  const handleToggleMcpTool = async (serverId: string, toolName: string, enabled: boolean) => {
    try {
      await toggleMcpTool(serverId, toolName, enabled);
      await refreshMcpAndApps();
    } catch (error) {
      setMcpNote(String(error));
    }
  };

  const handleChangeMcpRisk = async (serverId: string, toolName: string, risk: McpRiskLevel) => {
    try {
      await setMcpToolRisk(serverId, toolName, risk);
      await refreshMcpAndApps();
    } catch (error) {
      setMcpNote(String(error));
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
    const note: LocalNote = {
      id: crypto.randomUUID(),
      title: sanitizeNoteTitle(title),
      body: sanitizeNoteBody(body),
      updatedAt: Date.now(),
    };
    saveNotes([note, ...notes]);
    setEditing(note);
    setTab("notes");
  };
  const saveEditing = () => {
    if (!editing) return;
    const clean: LocalNote = {
      ...editing,
      title: sanitizeNoteTitle(editing.title),
      body: sanitizeNoteBody(editing.body),
      updatedAt: Date.now(),
    };
    saveNotes([clean, ...notes.filter((note) => note.id !== clean.id)]);
    setEditing(clean);
  };
  const deleteNote = (id: string) => {
    saveNotes(notes.filter((note) => note.id !== id));
    if (editing?.id === id) setEditing(null);
  };

  const cancelActiveTask = async () => {
    const runId = activeRunIdRef.current;
    if (!runId) return;
    setStreamStatus("Cancelling…");
    try {
      await cancelAgentRun(runId);
    } catch {
      // Run may have already finished.
    }
  };

  const answerTask = async (raw: string) => {
    const request = raw.trim();
    if (!request || taskBusy) return;
    const runId = createClientRunId();
    activeRunIdRef.current = runId;
    setPrompt("");
    setStreamStatus("Thinking…");
    setStreamingText("");

    const userMsg: ChatMessage = { id: crypto.randomUUID(), role: "user", text: request, createdAt: Date.now() };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    void writeChatMessages(nextHistory);
    setTaskBusy(true);
    emitPetState("thinking");

    let reply = "";
    try {
      const turn = await sendAgentMessage({ runId, prompt: request, settings });
      if (activeRunIdRef.current !== runId) return;
      reply = turn.reply;

      if (turn.intent.kind === "note") {
        const cleanTitle = sanitizeNoteTitle(turn.intent.title);
        const cleanBody = sanitizeNoteBody(turn.intent.body);
        addNote(cleanTitle, cleanBody);
        reply = `Saved note “${cleanTitle}”.`;
      } else if (turn.intent.kind === "goal") {
        const goalObjective = turn.intent.goal.trim();
        if (!goalObjective) {
          reply = turn.reply;
        } else {
          void startMuseGoal(goalObjective);
          reply = `Started goal “${goalObjective}”. Opening Goals.`;
        }
      } else if (turn.intent.kind === "reminder" && "__TAURI_INTERNALS__" in window) {
        await createProactiveReminder({
          title: turn.intent.message,
          description: "Scheduled from workspace chat",
          scheduledAtMs: Date.now() + turn.intent.minutes * 60_000,
        });
        setProactiveReminders(await listProactiveReminders());
        setProactiveSummary(await getProactiveSummary());
        reply = `Scheduled reminder in ${turn.intent.minutes} min: ${turn.intent.message}.`;
      } else if (turn.intent.kind === "file_search") {
        setFileQuery(turn.intent.query);
        const found = await searchFiles(turn.intent.query);
        setTab("files");
        reply = `Found ${found.length} matching file${found.length === 1 ? "" : "s"} for “${turn.intent.query}”. Review them in Local files.`;
      }

      emitPetState("speaking");
      window.setTimeout(() => emitPetState("idle"), 1800);
    } catch (error) {
      if (activeRunIdRef.current !== runId) return;
      reply = sanitizeUserError(error);
      emitPetState("idle");
    } finally {
      if (activeRunIdRef.current === runId) {
        activeRunIdRef.current = null;
        setTaskBusy(false);
        setStreamStatus("");
        setStreamingText("");
      }
    }

    const botMsg: ChatMessage = {
      id: crypto.randomUUID(),
      role: "assistant",
      text: reply,
      createdAt: Date.now(),
    };
    const finalHistory = [...nextHistory, botMsg];
    setMessages(finalHistory);
    void writeChatMessages(finalHistory);
    recordTask(request, reply);
    if (voiceTriggeredRef.current) {
      voiceTriggeredRef.current = false;
      const spoke = speakResponse(reply, {
        onStart: () => setVoiceState("speaking"),
        onEnd: () => setVoiceState("idle"),
        onError: () => setVoiceState("idle"),
      });
      if (!spoke) setVoiceState("idle");
    }
  };

  const handleWorkspaceVoice = async () => {
    if (voiceState === "listening") {
      voiceCtrlRef.current?.stopListening();
      voiceCtrlRef.current = null;
      return;
    }
    if (voiceState === "speaking") {
      stopSpeaking();
      setVoiceState("idle");
      return;
    }
    setVoiceNote("");
    const ctrl = await startPushToTalk({
      onStateChange: setVoiceState,
      onTranscript: (heard) => {
        voiceTriggeredRef.current = true;
        setVoiceState("processing");
        setPrompt((prev) => (prev ? `${prev} ${heard}` : heard));
      },
      onError: (msg) => setVoiceNote(msg),
    });
    voiceCtrlRef.current = ctrl;
  };

  useEffect(() => {
    return () => {
      voiceCtrlRef.current?.stopListening();
      stopSpeaking();
    };
  }, []);

  const navItems: ReadonlyArray<{ id: Tab; label: string; icon: React.ReactNode }> = [
    { id: "ask", label: "Home & Chat", icon: <Sparkles size={15} /> },
    { id: "inbox", label: "Inbox & Calendar", icon: <CalendarClock size={15} /> },
    { id: "goals", label: "Muse Goals", icon: <Target size={15} /> },
    { id: "pets", label: "Floating Hana", icon: <Box size={15} /> },
    { id: "files", label: "Files & Workspace", icon: <FolderOpen size={15} /> },
    { id: "notes", label: "Notes", icon: <FileText size={15} /> },
    { id: "history", label: "Activity", icon: <History size={15} /> },
    { id: "providers", label: "Connections & AI", icon: <Plug size={15} /> },
  ];

  const modeLabel = assistantModeLabel(settings.aiProvider);
  const isConnectedAi = settings.aiProvider !== "local";

  return (
    <main className="assistant-window">
      <aside className="assistant-sidebar">
        <div className="assistant-brand">
          <div
            className="assistant-mark"
            aria-hidden="true"
            style={{
              boxShadow: `0 0 0 2px color-mix(in srgb, ${activePet.accent} 24%, transparent), var(--q-shadow-xs)`,
            }}
          >
            {activePet.fallbackUrl ? <img src={activePet.fallbackUrl} alt="" /> : "H"}
          </div>
          <div>
            <strong>Hana</strong>
            <span>DESKTOP COMPANION</span>
          </div>
        </div>

        <button
          type="button"
          className="assistant-new-task"
          onClick={() => {
            setTab("ask");
            setPrompt("");
          }}
        >
          <Plus size={14} aria-hidden="true" />
          <span>New task</span>
        </button>

        <nav className="assistant-nav" aria-label="Hana workspace">
          {navItems.map((item) => (
            <button
              key={item.id}
              type="button"
              className={tab === item.id ? "active" : ""}
              aria-current={tab === item.id ? "page" : undefined}
              onClick={() => setTab(item.id)}
            >
              <span aria-hidden="true">{item.icon}</span>
              {item.label}
            </button>
          ))}
        </nav>

        <div className="assistant-sidebar-actions">
          <button type="button" className="subtle-button" onClick={showFloatingMini}>
            Show Floating Hana
          </button>
        </div>

        <div
          className="assistant-sidebar-footer"
          title="Hana is running locally · Your data stays on this device"
        >
          <span className="privacy-dot" />
          <span className="truncate">Local · On-device privacy</span>
        </div>
      </aside>

      <section className="assistant-content" ref={tabContentRef}>
        <header className="assistant-header h-16 min-h-[64px]">
          <div>
            <span className="eyebrow">HANA WORKSPACE</span>
            <h1>{TAB_TITLES[tab]}</h1>
          </div>
          <Chip
            size="small"
            className="provider-state"
            icon={<i aria-hidden="true" style={{ marginLeft: 6 }} />}
            label={`${modeLabel.toUpperCase()}${isConnectedAi ? ` · ${providerLabel(settings.aiProvider)}` : ""}`}
            variant="outlined"
            sx={{
              borderColor: isConnectedAi ? "rgba(79, 70, 229, 0.25)" : "var(--q-border)",
              backgroundColor: isConnectedAi ? "var(--q-accent-soft)" : "var(--q-bg-surface)",
              color: isConnectedAi ? "var(--q-accent)" : "var(--q-ink-secondary)",
              fontWeight: 600,
              fontSize: "10.5px",
              letterSpacing: "0.03em",
            }}
          />
        </header>

        <ApprovalCard
          approval={pendingApproval}
          status={executionStatus}
          resolving={resolving}
          onApprove={(id) => void approve(id)}
          onDeny={(id) => void deny(id)}
          onCancel={(id) => void cancel(id)}
        />

        {tab === "ask" && (
          <div className="ask-layout quinci-tab-panel">
            <div className="conversation" aria-live="polite">
              {messages.map((message) => (
                <article className={`message ${message.role}`} key={message.id}>
                  <span className="message-avatar">
                    {message.role === "assistant" ? activePet.name.slice(0, 1) : "YOU"}
                  </span>
                  <div className="message-card">
                    {message.text.split("\n").map((line, n) => (
                      <div key={n}>{line}</div>
                    ))}
                  </div>
                </article>
              ))}
              {taskBusy && (
                <article className="message assistant">
                  <span className="message-avatar">{activePet.name.slice(0, 1)}</span>
                  <div className="message-card">
                    <div>{streamingText || streamStatus || "Thinking…"}</div>
                  </div>
                </article>
              )}
            </div>

            <div className="task-suggestions">
              <span>TRY A TASK</span>
              <button type="button" onClick={() => void answerTask("search for budget")}>
                ⌕ Search local files
              </button>
              <button type="button" onClick={() => addNote()}>
                ▧ Capture a note
              </button>
              <button type="button" onClick={() => void answerTask("make a checklist: plan the day, review notes")}>
                ☷ Make a checklist
              </button>
              <button type="button" onClick={() => setTab("pets")}>
                ◉ Switch pet
              </button>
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
                placeholder="Ask me to find a file, save a note, build a checklist, or chat…"
              />
              <div className="composer-footer">
                <span>
                  {voiceState === "listening"
                    ? "Listening… speak your command"
                    : voiceState === "processing"
                      ? "Processing voice…"
                      : voiceState === "speaking"
                        ? "Speaking response…"
                        : voiceNote || "Enter to send · Shift+Enter for a new line"}
                </span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    className={`subtle-button ${voiceState === "listening" ? "is-listening" : ""}`}
                    onClick={() => void handleWorkspaceVoice()}
                    aria-label="Voice input"
                    title={voiceState === "listening" ? "Stop listening" : "Push-to-talk voice input"}
                  >
                    {voiceState === "listening" ? (
                      <>
                        <MicOff size={13} aria-hidden="true" /> Stop mic
                      </>
                    ) : (
                      <>
                        <Mic size={13} aria-hidden="true" /> ◎ Voice
                      </>
                    )}
                  </button>
                  {voiceState === "speaking" && (
                    <button
                      type="button"
                      className="subtle-button"
                      onClick={() => {
                        stopSpeaking();
                        setVoiceState("idle");
                      }}
                      aria-label="Stop speaking"
                    >
                      <VolumeX size={13} aria-hidden="true" /> Stop speaking
                    </button>
                  )}
                  {taskBusy ? (
                    <button type="button" onClick={() => void cancelActiveTask()}>
                      <Square size={12} aria-hidden="true" /> Cancel
                    </button>
                  ) : (
                    <button type="submit" disabled={!prompt.trim()}>
                      Run task →
                    </button>
                  )}
                </div>
              </div>
            </form>
          </div>
        )}

        {tab === "inbox" && (
          <div className="quinci-tab-panel flex flex-1 min-h-0 flex-col">
            <TodayAlertsView
              notifications={notifications}
              meetings={meetings}
              tasks={dailyTasks}
              proactiveReminders={proactiveReminders}
              proactiveSummary={proactiveSummary}
              proactiveError={proactiveError}
              onCreateReminder={async (input) => {
                setProactiveError("");
                try {
                  await createProactiveReminder(input);
                  setProactiveReminders(await listProactiveReminders());
                  setProactiveSummary(await getProactiveSummary());
                } catch (err) {
                  setProactiveError(String(err));
                }
              }}
              onUpdateReminder={async (input) => {
                setProactiveError("");
                try {
                  await updateProactiveReminder(input);
                  setProactiveReminders(await listProactiveReminders());
                  setProactiveSummary(await getProactiveSummary());
                } catch (err) {
                  setProactiveError(String(err));
                }
              }}
              onCompleteReminder={async (id) => {
                setProactiveError("");
                try {
                  await completeProactiveReminder(id);
                  setProactiveReminders(await listProactiveReminders());
                  setProactiveSummary(await getProactiveSummary());
                } catch (err) {
                  setProactiveError(String(err));
                }
              }}
              onSnoozeReminder={async (id, minutes) => {
                setProactiveError("");
                try {
                  await snoozeProactiveReminder(id, minutes);
                  setProactiveReminders(await listProactiveReminders());
                  setProactiveSummary(await getProactiveSummary());
                } catch (err) {
                  setProactiveError(String(err));
                }
              }}
              onDeleteReminder={async (id) => {
                setProactiveError("");
                try {
                  await deleteProactiveReminder(id);
                  setProactiveReminders(await listProactiveReminders());
                  setProactiveSummary(await getProactiveSummary());
                } catch (err) {
                  setProactiveError(String(err));
                }
              }}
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
          </div>
        )}

        {tab === "goals" && (
          <div className="quinci-tab-panel flex flex-1 min-h-0 flex-col">
            <MuseGoalsView
              goals={goals}
              reminders={reminders}
              busy={goalBusy}
              goalError={goalError}
              onStartGoal={startMuseGoal}
              onApproveStep={handleApproveGoalStep}
              onRejectStep={handleRejectGoalStep}
              onPauseGoal={handlePauseGoal}
              onResumeGoal={handleResumeGoal}
              onCancelGoal={handleCancelGoal}
              onRetryStep={handleRetryGoalStep}
              onDeleteGoal={handleDeleteGoal}
              onToggleReminder={toggleReminder}
              onDeleteReminder={deleteReminder}
            />
          </div>
        )}

        {tab === "pets" && (
          <div className="quinci-tab-panel flex flex-1 min-h-0 flex-col">
            <PetsGallery
              settings={settings}
              shortcutLabel={shortcutLabel}
              onSelectPet={selectPet}
              onAddCustomPet={addCustomPet}
              onHideMini={hideMini}
              blenderMcpState={blenderServer?.state ?? "unconfigured"}
              blenderInstalled={blenderEnv.blenderInstalled}
              onOpenConnections={() => setTab("providers")}
            />
          </div>
        )}

        {tab === "files" && (
          <div className="files-layout quinci-tab-panel">
            <div className="workspace-callout">
              <div>
                <strong>{folder ? "Selected workspace" : "Choose a folder to begin"}</strong>
                <span>{folder || "Search and preview files only inside a folder you select."}</span>
              </div>
              <button type="button" onClick={() => void chooseFolder()}>
                {folder ? "Change folder" : "Choose folder"}
              </button>
            </div>

            <form
              className="file-search"
              onSubmit={(e) => {
                e.preventDefault();
                void searchFiles();
              }}
            >
              <Search size={15} className="text-[var(--q-ink-muted)] shrink-0" aria-hidden="true" />
              <input
                value={fileQuery}
                onChange={(e) => setFileQuery(e.target.value)}
                placeholder="Search names and text files"
              />
              <button type="submit" disabled={!folder}>
                Search
              </button>
              {currentSubdir && (
                <button
                  type="button"
                  className="subtle-button"
                  onClick={() => {
                    const parent = currentSubdir.includes("/") ? currentSubdir.slice(0, currentSubdir.lastIndexOf("/")) : null;
                    void loadFolder(parent);
                  }}
                >
                  <FolderUp size={13} aria-hidden="true" /> ↑ Up
                </button>
              )}
              <button type="button" className="subtle-button" onClick={() => void loadFolder(null)} disabled={!folder}>
                Root
              </button>
            </form>

            {currentSubdir && (
              <div className="file-breadcrumbs">
                <button type="button" onClick={() => void loadFolder(null)}>
                  Workspace
                </button>
                {currentSubdir.split("/").map((seg, idx, arr) => {
                  const target = arr.slice(0, idx + 1).join("/");
                  return (
                    <span key={target} className="inline-flex items-center">
                      <ChevronRight size={12} className="text-[var(--q-ink-muted)]" aria-hidden="true" />
                      <button type="button" onClick={() => void loadFolder(target)}>
                        {seg}
                      </button>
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
                    type="button"
                    className={`file-row ${selected?.path === entry.path ? "selected" : ""}`}
                    onClick={() => void openFile(entry)}
                  >
                    <span className="file-icon" aria-hidden="true">
                      {entry.is_dir ? "▰" : "▤"}
                    </span>
                    <span className="file-name">
                      <strong>{entry.name}</strong>
                      <small>{entry.path}</small>
                    </span>
                    <span className="file-size">{entry.is_dir ? "Folder" : prettySize(entry.size)}</span>
                  </button>
                ))}
                {!folder && files.length === 0 && (
                  <div className="empty-state flex h-full flex-col items-center justify-center gap-2 py-12">
                    <FolderOpen size={26} className="text-[var(--q-ink-muted)]" aria-hidden="true" />
                    <strong className="text-[13px] font-semibold text-[var(--q-ink-primary)]">
                      No workspace folder authorized
                    </strong>
                    <span className="max-w-[260px] text-[var(--q-ink-secondary)]">
                      Choose a local folder above to browse, search, and safely preview text files.
                    </span>
                  </div>
                )}
                {folder && files.length === 0 && (
                  <div className="empty-state flex h-full flex-col items-center justify-center gap-1.5 py-12">
                    <Search size={22} className="text-[var(--q-ink-muted)]" aria-hidden="true" />
                    <span>No files here yet. Browse into a folder or search for a file.</span>
                  </div>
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
                    <div className="move-preview rounded-lg border border-amber-500/35 bg-amber-50/70 p-3">
                      <label htmlFor="move-destination">New path</label>
                      <input id="move-destination" value={moveTo} onChange={(e) => setMoveTo(e.target.value)} />
                      <p>
                        Preview: <b>{selected.path}</b> → <b>{moveTo || "(enter a new path)"}</b>
                      </p>
                      <button
                        type="button"
                        disabled={!moveTo.trim() || moveTo.trim() === selected.path}
                        onClick={() => void applyMove()}
                      >
                        Approve move / rename
                      </button>
                      <small>
                        This action runs only after you approve it. Destination folders must already exist inside this workspace.
                      </small>
                    </div>
                  </>
                ) : (
                  <div className="empty-state flex h-full flex-col items-center justify-center gap-2 py-12">
                    <FileText size={24} className="text-[var(--q-ink-muted)]" aria-hidden="true" />
                    <strong className="text-[12.5px] font-semibold text-[var(--q-ink-primary)]">
                      Text file inspector
                    </strong>
                    <span>Select a text file to preview it. Binary files stay untouched.</span>
                  </div>
                )}
              </aside>
            </div>
            <p className="safety-caption">Read-only search · text preview up to 1 MB · no whole-drive scanning</p>
          </div>
        )}

        {tab === "notes" && (
          <div className="notes-layout quinci-tab-panel">
            <div className="notes-toolbar">
              <label className="note-search">
                <Search size={14} className="text-[var(--q-ink-muted)] shrink-0" aria-hidden="true" />
                <input
                  value={noteSearch}
                  onChange={(e) => setNoteSearch(e.target.value)}
                  placeholder="Search your notes"
                />
              </label>
              <button type="button" onClick={() => addNote()}>
                ＋ New note
              </button>
            </div>

            <div className="notes-browser">
              <div className="notes-list">
                {filteredNotes.map((note) => {
                  const displayTitle = sanitizeNoteTitle(note.title);
                  const displayBody = sanitizeNoteBody(note.body);
                  return (
                    <button
                      key={note.id}
                      type="button"
                      className={`note-row ${editing?.id === note.id ? "selected" : ""}`}
                      onClick={() =>
                        setEditing({
                          ...note,
                          title: displayTitle,
                          body: displayBody,
                        })
                      }
                    >
                      <strong>{displayTitle}</strong>
                      <span>{displayBody ? displayBody.slice(0, 110) : "Empty note — click to start writing"}</span>
                      <small>{new Date(note.updatedAt).toLocaleString()}</small>
                    </button>
                  );
                })}
                {filteredNotes.length === 0 && (
                  <div className="empty-state flex h-full flex-col items-center justify-center gap-2 py-12">
                    <FileText size={24} className="text-[var(--q-ink-muted)]" aria-hidden="true" />
                    <span>No notes yet. Capture a thought and keep it here on this device.</span>
                  </div>
                )}
              </div>

              <section className="note-editor">
                {editing ? (
                  <>
                    <label>
                      Title
                      <input
                        value={editing.title}
                        onChange={(e) => setEditing({ ...editing, title: e.target.value })}
                        placeholder="Untitled note"
                      />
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
                      <button type="button" onClick={saveEditing}>
                        <Save size={13} className="inline mr-1" aria-hidden="true" />
                        Save note
                      </button>
                      <button type="button" className="danger-button" onClick={() => deleteNote(editing.id)}>
                        <Trash2 size={13} aria-hidden="true" />
                        Delete
                      </button>
                    </div>
                    <span className="safety-caption">Saved locally · not uploaded</span>
                  </>
                ) : (
                  <div className="empty-state flex h-full flex-col items-center justify-center gap-3 py-12">
                    <div className="grid h-11 w-11 place-items-center rounded-xl border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] text-[var(--q-accent)] shadow-[var(--q-shadow-xs)]">
                      <FileText size={20} aria-hidden="true" />
                    </div>
                    <div className="space-y-1">
                      <strong className="block text-[13.5px] font-semibold text-[var(--q-ink-primary)]">
                        Choose a note or create a new one.
                      </strong>
                      <span className="block max-w-[260px] text-[11.5px] text-[var(--q-ink-muted)]">
                        Notes stay encrypted at rest on your PC and never leave your device.
                      </span>
                    </div>
                    <button type="button" className="primary-button" onClick={() => addNote()}>
                      <Plus size={13} aria-hidden="true" /> Start writing
                    </button>
                  </div>
                )}
              </section>
            </div>
          </div>
        )}

        {tab === "history" && (
          <div className="history-list quinci-tab-panel">
            <div className="flex items-center justify-between gap-3 pb-1">
              <span className="text-xs font-medium text-[var(--q-ink-muted)]">
                {history.length} recent local task{history.length === 1 ? "" : "s"}
              </span>
              <button
                type="button"
                className="subtle-button"
                disabled={!history.length}
                onClick={() => {
                  setHistory([]);
                  void writeTaskHistory([]);
                }}
              >
                <RotateCcw size={12} aria-hidden="true" /> Clear history
              </button>
            </div>

            {history.map((item) => (
              <article key={item.id} className="history-card">
                <span className="history-mark" aria-hidden="true">
                  <CheckCircle2 size={14} />
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex items-center justify-between gap-2">
                    <strong className="truncate">{item.request}</strong>
                    <Chip
                      size="small"
                      label="Completed"
                      sx={{
                        height: 20,
                        fontSize: "10px",
                        backgroundColor: "var(--q-success-soft)",
                        color: "var(--q-success)",
                      }}
                    />
                  </div>
                  <p>{item.result}</p>
                  <small>{new Date(item.createdAt).toLocaleString()}</small>
                </div>
              </article>
            ))}

            {history.length === 0 && (
              <div className="empty-state rounded-xl border border-[var(--q-border)] bg-[var(--q-bg-surface)] py-12">
                Your completed local tasks will appear here.
              </div>
            )}
          </div>
        )}

        {tab === "providers" && (
          <div className="providers-layout quinci-tab-panel max-w-3xl">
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
                <div className="flex items-center justify-between gap-2">
                  <h3 className="flex items-center gap-2">
                    <Cpu size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                    Local Ollama setup
                  </h3>
                  <Chip
                    size="small"
                    label={ollama?.running ? "Running" : "Localhost"}
                    sx={{
                      height: 22,
                      fontSize: "10px",
                      backgroundColor: ollama?.running ? "var(--q-success-soft)" : "var(--q-bg-surface-subtle)",
                      color: ollama?.running ? "var(--q-success)" : "var(--q-ink-secondary)",
                    }}
                  />
                </div>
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
                    <RefreshCw size={13} aria-hidden="true" />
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
                <div className="flex items-center justify-between gap-2">
                  <h3 className="flex items-center gap-2">
                    <KeyRound size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                    {providerLabel(settings.aiProvider)} API key (BYOK)
                  </h3>
                  <Chip
                    size="small"
                    label={byokStatus[settings.aiProvider].configured ? "Key saved" : "Not configured"}
                    sx={{
                      height: 22,
                      fontSize: "10px",
                      backgroundColor: byokStatus[settings.aiProvider].configured
                        ? "var(--q-success-soft)"
                        : "var(--q-bg-surface-subtle)",
                      color: byokStatus[settings.aiProvider].configured ? "var(--q-success)" : "var(--q-ink-muted)",
                    }}
                  />
                </div>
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
                  {(byokStatus[settings.aiProvider].configured ||
                    byokMigration.pendingProviders.includes(settings.aiProvider as ByokProvider)) && (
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
              <div className="flex items-center justify-between gap-2">
                <h3 className="flex items-center gap-2">
                  <Mail size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                  Google Read-Only Connector (Gmail &amp; Calendar)
                </h3>
                <Chip
                  size="small"
                  label={googleStatus.connected ? "Connected" : "Not connected"}
                  sx={{
                    height: 22,
                    fontSize: "10px",
                    backgroundColor: googleStatus.connected ? "var(--q-success-soft)" : "var(--q-bg-surface-subtle)",
                    color: googleStatus.connected ? "var(--q-success)" : "var(--q-ink-muted)",
                  }}
                />
              </div>
              {connectedApps.length > 0 && (
                <div className="grid gap-1.5 rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] p-2.5">
                  <span className="eyebrow">Connected Apps Registry</span>
                  {connectedApps.map((app) => (
                    <div key={app.id} className="safety-caption !m-0">
                      <strong>{app.displayName}</strong> · State: <code>{app.state}</code> · Health:{" "}
                      <code>{app.health}</code>
                      <div>
                        Scopes: {app.scopes.join(", ")} · Ref: <code>{app.credentialRef}</code>
                      </div>
                    </div>
                  ))}
                </div>
              )}
              <p className="safety-caption !mt-0">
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
              <small className="safety-caption !mt-0">
                Free setup: Google Cloud Console → Enable Gmail API &amp; Calendar API → OAuth consent screen (add your email as Test user + read-only scopes) → Create Credentials → OAuth Client ID → Desktop app.
              </small>
            </section>

            <section className="provider-config">
              <div className="flex items-center justify-between gap-2">
                <h3 className="flex items-center gap-2">
                  <Layers size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                  MCP Connections (Model Context Protocol)
                </h3>
                <Chip
                  size="small"
                  label={`${mcpServers.length} configured`}
                  sx={{
                    height: 22,
                    fontSize: "10px",
                    backgroundColor: "var(--q-bg-surface-subtle)",
                    color: "var(--q-ink-secondary)",
                  }}
                />
              </div>
              <p className="safety-caption !mt-0">
                Connect local stdio MCP servers so Meta Muse &amp; Ollama can discover external tools. Every MCP tool call enforces backend PolicyEngine checks and requires approval.
              </p>

              {/* Blender MCP (3D Studio) Preset Card */}
              <div className="rounded-xl border border-[rgba(79,70,229,0.2)] bg-[linear-gradient(135deg,rgba(79,70,229,0.05)_0%,#ffffff_70%)] p-4 shadow-[var(--q-shadow-xs)]">
                <div className="flex flex-wrap items-start justify-between gap-3">
                  <div className="space-y-1">
                    <div className="flex items-center gap-2 flex-wrap">
                      <Box size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                      <strong className="text-[13px] font-semibold text-[var(--q-ink-primary)]">
                        Blender MCP (3D Studio)
                      </strong>
                      <Chip
                        size="small"
                        label={
                          blenderServer?.state === "connected"
                            ? `Connected · ${blenderServer.tools.length} tools`
                            : blenderServer?.state === "error"
                              ? "Port 9876 / Connection Error"
                              : blenderServer
                                ? "Added · Disconnected"
                                : "Preset ready"
                        }
                        sx={{
                          height: 20,
                          fontSize: "10px",
                          backgroundColor:
                            blenderServer?.state === "connected"
                              ? "var(--q-success-soft)"
                              : blenderServer?.state === "error"
                                ? "var(--q-warning-soft)"
                                : "var(--q-accent-soft)",
                          color:
                            blenderServer?.state === "connected"
                              ? "var(--q-success)"
                              : blenderServer?.state === "error"
                                ? "var(--q-warning)"
                                : "var(--q-accent)",
                        }}
                      />
                    </div>
                    <p className="m-0 text-[11.5px] text-[var(--q-ink-secondary)]">
                      {blenderEnv.blenderInstalled
                        ? `Detected Blender ${blenderEnv.blenderVersion ?? "installed"}`
                        : "Blender not detected in Program Files"}
                      {" · "}
                      {blenderEnv.addonInstalled ? "Addon installed" : "Addon not detected"}
                      {" · "}
                      <code>{blenderEnv.mcpCommand}</code> <code>{blenderEnv.mcpArgs.join(" ")}</code>
                    </p>
                  </div>
                  <div className="flex items-center gap-2">
                    {(!blenderServer || blenderServer.state !== "connected") ? (
                      <button
                        type="button"
                        className="primary-button"
                        disabled={mcpBusy}
                        onClick={() => void handleAddOrConnectBlenderMcp()}
                      >
                        {blenderServer ? "Connect Blender MCP" : "Add Blender MCP"}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="subtle-button"
                        disabled={mcpBusy}
                        onClick={() => void handleCheckMcpHealth(blenderServer.id)}
                      >
                        Check Blender health
                      </button>
                    )}
                  </div>
                </div>
                <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface)] px-3 py-2 text-[11px] text-[var(--q-ink-secondary)]">
                  <AlertTriangle size={14} className="mt-0.5 shrink-0 text-[var(--q-warning)]" aria-hidden="true" />
                  <div>
                    <strong>Blender setup:</strong> Open Blender 5.3 → 3D Viewport → press <code>N</code> →{" "}
                    <strong>MCP for Blender</strong> → <strong>Connect</strong> on port <code>9876</code>.
                    {blenderServer?.state === "error" && (
                      <div className="mt-1 text-[var(--q-warning)]">
                        Port 9876 may not be listening yet. Start Blender and enable the MCP bridge before connecting.
                      </div>
                    )}
                  </div>
                </div>
              </div>

              <label>
                Server Name
                <input
                  value={mcpName}
                  onChange={(e) => setMcpName(e.target.value)}
                  placeholder="e.g. Local Notes MCP"
                />
              </label>
              <label>
                Command
                <input
                  value={mcpCommand}
                  onChange={(e) => setMcpCommand(e.target.value)}
                  placeholder="e.g. node or npx"
                />
              </label>
              <label>
                Arguments (space-separated)
                <input
                  value={mcpArgs}
                  onChange={(e) => setMcpArgs(e.target.value)}
                  placeholder="e.g. path/to/mcp-server.js"
                />
              </label>
              <div className="provider-config-actions">
                <button type="button" className="primary-button" onClick={() => void handleAddMcpServer()} disabled={mcpBusy}>
                  Add MCP Server
                </button>
                {mcpNote && <span className="inline-status">{mcpNote}</span>}
              </div>

              {mcpServers.map((srv) => (
                <div
                  key={srv.id}
                  className="safety-caption mt-2 rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] p-3"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <strong>{srv.name}</strong> (<code>{srv.id}</code>) · State: <code>{srv.state}</code>
                      {srv.error && <span className="text-[var(--q-warning)]"> · Error: {srv.error}</span>}
                    </div>
                  </div>
                  <div className="provider-config-actions mt-2">
                    {srv.state !== "connected" ? (
                      <button
                        type="button"
                        className="primary-button"
                        onClick={() => void handleConnectMcpServer(srv.id)}
                        disabled={mcpBusy}
                      >
                        Connect
                      </button>
                    ) : (
                      <>
                        <button
                          type="button"
                          className="subtle-button"
                          onClick={() => void handleCheckMcpHealth(srv.id)}
                          disabled={mcpBusy}
                        >
                          Check health
                        </button>
                        <button
                          type="button"
                          className="subtle-button"
                          onClick={() => void handleDisconnectMcpServer(srv.id)}
                          disabled={mcpBusy}
                        >
                          Disconnect
                        </button>
                      </>
                    )}
                    <button
                      type="button"
                      className="subtle-button"
                      onClick={() => void handleRemoveMcpServer(srv.id)}
                      disabled={mcpBusy}
                    >
                      Remove
                    </button>
                  </div>
                  {srv.tools.length > 0 && (
                    <div className="mt-2.5 grid gap-1.5">
                      <strong>Discovered tools ({srv.tools.length}):</strong>
                      {srv.tools.map((tool) => (
                        <div key={tool.name} className="flex items-center gap-2">
                          <label className="check-row m-0">
                            <input
                              type="checkbox"
                              checked={tool.enabled}
                              onChange={(e) => void handleToggleMcpTool(srv.id, tool.name, e.target.checked)}
                            />
                            <code>{tool.name}</code>
                          </label>
                          <select
                            aria-label={`Risk level for ${tool.name}`}
                            value={tool.risk}
                            onChange={(e) => void handleChangeMcpRisk(srv.id, tool.name, e.target.value as McpRiskLevel)}
                          >
                            <option value="medium">medium</option>
                            <option value="high">high</option>
                            <option value="critical">critical</option>
                          </select>
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              ))}
            </section>

            <section className="provider-config">
              <h3 className="flex items-center gap-2">
                <ShieldCheck size={15} className="text-[var(--q-accent)]" aria-hidden="true" />
                Desktop companion options
              </h3>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={settings.showDiagnostics}
                  onChange={(e) => updateSettings((s) => ({ ...s, showDiagnostics: e.target.checked }))}
                />
                Show FPS / frame diagnostics on the floating mini window
              </label>
              <label className="check-row">
                <input
                  type="checkbox"
                  checked={monitoringPaused}
                  onChange={(e) => {
                    const next = e.target.checked;
                    setMonitoringPaused(next);
                    if ("__TAURI_INTERNALS__" in window) {
                      void invoke<{ monitoringPaused: boolean }>("set_monitoring_paused", { paused: next })
                        .then((snap) => setMonitoringPaused(snap.monitoringPaused))
                        .catch(() => { });
                    }
                  }}
                />
                Pause background monitoring (reminders &amp; auto-sync)
              </label>
            </section>
          </div>
        )}

        <footer className="assistant-footer h-9 min-h-[36px]">
          <span className="inline-flex items-center gap-1.5">
            ⌂ Selected-folder access only · Shortcut:{" "}
            <kbd className="rounded border border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-1.5 py-0.5 font-[var(--q-font-mono)] text-[10px] font-semibold text-[var(--q-ink-primary)] shadow-[var(--q-shadow-xs)]">
              {shortcutLabel}
            </kbd>
          </span>
          <span>Mode: {modeLabel}</span>
        </footer>
      </section>
    </main>
  );
}
