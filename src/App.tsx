import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalPosition, LogicalSize } from "@tauri-apps/api/dpi";
import PetCanvas from "./PetCanvas";
import MiniChatPopover from "./MiniChatPopover";
import { checkOllamaStatus, buildDynamicTouchFallback, generateDynamicTouchGreeting } from "./aiClient";
import { getGoogleStatus, syncGoogleIntoPetAlerts } from "./googleConnector";
import { readMuseGoals, readMuseReminders } from "./museAgent";
import {
  checkDueMeetings,
  notificationMeta,
  pushNotification,
  readMeetings,
  readNotifications,
  writeMeetings,
  writeNotifications,
  type PetNotification,
} from "./notifications";
import { getPetEntry } from "./petCatalog";
import { DEFAULT_SETTINGS, readSettings, writeSettings, type PetSettings } from "./settings";
import { transition, type PetState } from "./petState";
import AssistantWorkspace from "./AssistantWorkspace";

const BASE_W = 360;
const BASE_H = 520;
const TOUCH_REACTIONS = ["wave", "speaking", "thinking"] as const;

export default function App() {
  const assistantWindow = useMemo(() => {
    if (new URLSearchParams(window.location.search).get("view") === "assistant") return true;
    try {
      return "__TAURI_INTERNALS__" in window && getCurrentWindow().label === "assistant";
    } catch {
      return false;
    }
  }, []);
  return assistantWindow ? <AssistantWorkspace /> : <PetCompanion />;
}

function PetCompanion() {
  const [petState, setPetState] = useState<PetState>("loading");
  const [settings, setSettings] = useState<PetSettings>(DEFAULT_SETTINGS);
  const [settingsReady, setSettingsReady] = useState(false);
  const [greeting, setGreeting] = useState("");
  const [menuOpen, setMenuOpen] = useState(false);
  const [chatOpen, setChatOpen] = useState(false);
  const [isDragging, setIsDragging] = useState(false);
  const [chatFocusSignal, setChatFocusSignal] = useState(0);
  const [voiceSignal, setVoiceSignal] = useState(0);
  const [sentinelBadge, setSentinelBadge] = useState("");
  const [activeAlert, setActiveAlert] = useState<PetNotification | null>(null);
  const [unreadAlerts, setUnreadAlerts] = useState(0);
  const [metrics, setMetrics] = useState({ fps: 0, frameMs: 0, loadMs: 0 });

  const press = useRef<{ x: number; y: number; dragging: boolean } | null>(null);
  const draggedLast = useRef(false);
  const positionRestored = useRef(false);
  const moveSaveTimer = useRef(0);
  const landTimer = useRef(0);
  const reactionIndex = useRef(0);
  const touchSeq = useRef(0);
  const timer = useRef(0);
  const lastSyncedSettings = useRef("");
  const activePet = getPetEntry(settings.activePet, settings.customPets);

  const onState = useCallback((next: PetState) => {
    setPetState((current) =>
      transition(
        current,
        next === "fallback"
          ? "LOAD_FAILED"
          : next === "startup"
            ? "LOADED"
            : next === "idle"
              ? "TIMEOUT"
              : next === "wave"
                ? "GREET"
                : next === "thinking"
                  ? "THINK_START"
                  : next === "speaking"
                    ? "SPEAK_START"
                    : next === "dragging"
                      ? "DRAG_START"
                      : "DRAG_END",
      ),
    );
  }, []);

  const onPetMood = useCallback((mood: "thinking" | "speaking" | "wave" | "idle") => {
    setPetState((current) =>
      transition(
        current,
        mood === "thinking"
          ? "THINK_START"
          : mood === "speaking"
            ? "SPEAK_START"
            : mood === "wave"
              ? "GREET"
              : "STOP_ACTION",
      ),
    );
  }, []);

  const onMetrics = useCallback((fps: number, frameMs: number, loadMs: number) => {
    setMetrics({ fps, frameMs, loadMs });
  }, []);

  useEffect(() => {
    void readSettings().then(async (value) => {
      let next = value;
      // Auto-connect local Ollama when running with at least one installed model.
      if (value.aiProvider === "local" && "__TAURI_INTERNALS__" in window) {
        const status = await checkOllamaStatus(value.ollamaUrl);
        if (status.running && status.models.length > 0) {
          const model = status.models.includes(value.ollamaModel) ? value.ollamaModel : status.models[0];
          next = { ...value, aiProvider: "ollama", ollamaModel: model };
        }
      }
      if (next === value) {
        lastSyncedSettings.current = JSON.stringify(next);
      }
      setSettings(next);
      setSettingsReady(true);
    });
    void invoke("log_event", { message: "app_start" }).catch(() => {});
  }, []);

  const refreshNotifications = useCallback(async () => {
    const items = await readNotifications();
    const visible = items.filter((n) => !n.dismissed);
    const unread = visible.filter((n) => !n.read);
    setUnreadAlerts(unread.length);
    setActiveAlert(unread[0] ?? null);
  }, []);

  const refreshSentinel = useCallback(async () => {
    const [goals, reminders, meetings] = await Promise.all([
      readMuseGoals(),
      readMuseReminders(),
      readMeetings(),
    ]);
    const meetingCheck = checkDueMeetings(meetings);
    if (meetingCheck.alerts.length > 0) {
      await writeMeetings(meetingCheck.updated);
      for (const a of meetingCheck.alerts) {
        await pushNotification(a);
      }
      onState("wave");
    }
    const approvals = goals.filter((g) => g.status === "awaiting_approval").length;
    const dueCount = reminders.filter((r) => !r.done && r.dueAt <= Date.now()).length;
    if (approvals > 0) setSentinelBadge(`${approvals} Muse approval${approvals > 1 ? "s" : ""}`);
    else if (dueCount > 0) setSentinelBadge(`${dueCount} reminder${dueCount > 1 ? "s" : ""} due`);
    else setSentinelBadge("");
    await refreshNotifications();
  }, [onState, refreshNotifications]);

  const dismissActiveAlert = async (id: string) => {
    const items = await readNotifications();
    await writeNotifications(items.map((n) => (n.id === id ? { ...n, read: true, dismissed: true } : n)));
    await refreshNotifications();
  };

  const openAlertTarget = async (alert: PetNotification) => {
    const items = await readNotifications();
    await writeNotifications(items.map((n) => (n.id === alert.id ? { ...n, read: true } : n)));
    await refreshNotifications();
    if ("__TAURI_INTERNALS__" in window) {
      void invoke("open_assistant_with_tab", { tab: alert.targetTab }).catch(() => {});
    }
  };

  useEffect(() => {
    void refreshSentinel();
    const timerId = window.setInterval(() => void refreshSentinel(), 20_000);
    return () => window.clearInterval(timerId);
  }, [refreshSentinel]);

  useEffect(() => {
    if (!settings.googleAutoSync || !("__TAURI_INTERNALS__" in window)) return;
    const syncIfConnected = async () => {
      try {
        const status = await getGoogleStatus();
        if (status.connected) await syncGoogleIntoPetAlerts();
      } catch {
        // stay quiet if offline
      }
    };
    void syncIfConnected();
    const id = window.setInterval(() => void syncIfConnected(), 5 * 60_000);
    return () => window.clearInterval(id);
  }, [settings.googleAutoSync]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const listeners = [
      listen<string>("pet://state", (event) => {
        const mood = event.payload;
        if (mood === "thinking" || mood === "speaking" || mood === "wave" || mood === "idle") {
          onPetMood(mood);
        }
      }),
      listen<string>("pet://changed", () => {
        void readSettings().then((fresh) => {
          lastSyncedSettings.current = JSON.stringify(fresh);
          setSettings(fresh);
          setPetState((current) => (current === "fallback" ? "fallback" : "loading"));
        });
      }),
      listen("settings://updated", () => {
        void readSettings().then((fresh) => {
          const serialized = JSON.stringify(fresh);
          if (serialized === lastSyncedSettings.current) return;
          lastSyncedSettings.current = serialized;
          setSettings(fresh);
        });
      }),
      listen("sentinel://updated", () => {
        void refreshSentinel();
      }),
      listen("notifications://updated", () => {
        void refreshNotifications();
      }),
      listen("pet://focus-composer", () => {
        setMenuOpen(false);
        setChatOpen(true);
        setChatFocusSignal((n) => n + 1);
      }),
    ];
    return () => {
      for (const p of listeners) void p.then((fn) => fn());
    };
  }, [onPetMood, refreshSentinel, refreshNotifications]);

  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    void invoke("update_hit_region", { menuOpen: menuOpen || chatOpen || isDragging }).catch(() => {});
  }, [menuOpen, chatOpen, isDragging]);

  useEffect(() => {
    if (settingsReady) {
      const serialized = JSON.stringify(settings);
      if (serialized !== lastSyncedSettings.current) {
        lastSyncedSettings.current = serialized;
        void writeSettings(settings);
      }
    }
    document.documentElement.style.setProperty("--pet-scale", String(settings.scale / 100));
    document.documentElement.style.setProperty("--pet-accent", activePet.accent);
  }, [settings, settingsReady, activePet.accent]);

  useEffect(() => {
    if (!settingsReady || !("__TAURI_INTERNALS__" in window)) return;
    const w = getCurrentWindow();
    void (async () => {
      await w.setSize(new LogicalSize((BASE_W * settings.scale) / 100, (BASE_H * settings.scale) / 100));
      if (settings.position && !positionRestored.current) {
        positionRestored.current = true;
        await w.setPosition(new LogicalPosition(settings.position.x, settings.position.y));
      } else {
        positionRestored.current = true;
      }
    })().catch((error) => {
      console.error("Could not resize/position pet window", error);
      void invoke("log_event", { message: `window_geometry_error: ${String(error)}` }).catch(() => {});
    });
  }, [settings.scale, settings.position, settingsReady]);

  // Windows WebView2 doesn't fire pointerup after native startDragging().
  // Track native move completion so dragging settles to land -> idle and saves position.
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    const w = getCurrentWindow();
    const unlisten = w.onMoved(() => {
      window.clearTimeout(moveSaveTimer.current);
      moveSaveTimer.current = window.setTimeout(() => {
        void (async () => {
          try {
            const [pos, scale] = await Promise.all([w.outerPosition(), w.scaleFactor()]);
            setSettings((s) => ({ ...s, position: { x: pos.x / scale, y: pos.y / scale } }));
            if (press.current?.dragging) {
              press.current = null;
              setIsDragging(false);
              onState("land");
              window.clearTimeout(landTimer.current);
              landTimer.current = window.setTimeout(() => onState("idle"), 500);
            }
          } catch (error) {
            console.error("Could not persist moved position", error);
          } finally {
            draggedLast.current = false;
          }
        })();
      }, 220);
    });
    return () => {
      window.clearTimeout(moveSaveTimer.current);
      window.clearTimeout(landTimer.current);
      void unlisten.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setMenuOpen(false);
        setChatOpen(false);
      }
      const tag = document.activeElement?.tagName;
      const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || (document.activeElement as HTMLElement | null)?.isContentEditable;
      if (e.key === "m" && !e.repeat && !e.altKey && !e.ctrlKey && !typing) {
        e.preventDefault();
        setChatOpen(false);
        setMenuOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, []);

  const greet = () => {
    const seq = ++touchSeq.current;
    reactionIndex.current = (reactionIndex.current + 1) % TOUCH_REACTIONS.length;
    const reaction = TOUCH_REACTIONS[reactionIndex.current];
    const petName = activePet.name === "None" ? "Buddy" : activePet.name;
    setGreeting(buildDynamicTouchFallback(petName, settings.aiProvider, sentinelBadge));
    onState(reaction);
    void invoke("log_event", { message: `pet_greet_${activePet.id}_${reaction}` }).catch(() => {});
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      if (touchSeq.current === seq) {
        setGreeting("");
        onState("idle");
      }
    }, 3200);
    if (settings.aiProvider !== "local") {
      void generateDynamicTouchGreeting(petName, settings).then((aiReply) => {
        if (aiReply && touchSeq.current === seq) {
          setGreeting(aiReply);
        }
      });
    }
  };

  const startPointer = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    press.current = { x: e.screenX, y: e.screenY, dragging: false };
    draggedLast.current = false;
  };

  const movePointer = async (e: React.PointerEvent) => {
    if (!press.current || press.current.dragging) return;
    if ((e.buttons & 1) !== 1) {
      press.current = null;
      return;
    }
    if (Math.hypot(e.screenX - press.current.x, e.screenY - press.current.y) > 8) {
      press.current.dragging = true;
      setIsDragging(true);
      onState("dragging");
      try {
        await invoke("start_pet_drag");
        draggedLast.current = true;
        void invoke("log_event", { message: "pet_drag_started" }).catch(() => {});
      } catch (error) {
        console.error("Window drag failed", error);
        void invoke("log_event", { message: `pet_drag_failed: ${String(error)}` }).catch(() => {});
        press.current = null;
        draggedLast.current = false;
        setIsDragging(false);
        onState("idle");
      }
    }
  };

  const endPointer = async () => {
    const wasDrag = press.current?.dragging;
    press.current = null;
    if (wasDrag) {
      setIsDragging(false);
      onState("land");
      if ("__TAURI_INTERNALS__" in window) {
        try {
          const [pos, scale] = await Promise.all([getCurrentWindow().outerPosition(), getCurrentWindow().scaleFactor()]);
          setSettings((s) => ({ ...s, position: { x: pos.x / scale, y: pos.y / scale } }));
        } catch (error) {
          console.error("Could not read position after drag", error);
        }
      }
      window.clearTimeout(landTimer.current);
      landTimer.current = window.setTimeout(() => {
        onState("idle");
        draggedLast.current = false;
      }, 450);
    }
  };

  const toggleStartup = async () => {
    const next = !settings.launchAtLogin;
    if (import.meta.env.VITE_E2E === "1") {
      setSettings((s) => ({ ...s, launchAtLogin: next }));
      return;
    }
    try {
      const api = await import("@tauri-apps/plugin-autostart");
      if (next) await api.enable();
      else await api.disable();
      setSettings((s) => ({ ...s, launchAtLogin: next }));
    } catch (e) {
      console.error("Startup setting failed", e);
    }
  };

  // Fix keyboard move bug: read actual outerPosition() when settings.position is null.
  const moveByKeyboard = async (e: React.KeyboardEvent) => {
    if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(e.key)) return;
    e.preventDefault();
    const delta = e.shiftKey ? 30 : 10;
    let current = settings.position;
    if (!current && "__TAURI_INTERNALS__" in window) {
      try {
        const [pos, scale] = await Promise.all([getCurrentWindow().outerPosition(), getCurrentWindow().scaleFactor()]);
        current = { x: pos.x / scale, y: pos.y / scale };
      } catch {
        current = { x: 40, y: 40 };
      }
    }
    const base = current ?? { x: 40, y: 40 };
    const next = {
      x: base.x + (e.key === "ArrowLeft" ? -delta : e.key === "ArrowRight" ? delta : 0),
      y: base.y + (e.key === "ArrowUp" ? -delta : e.key === "ArrowDown" ? delta : 0),
    };
    setSettings((s) => ({ ...s, position: next }));
    if ("__TAURI_INTERNALS__" in window) {
      void getCurrentWindow().setPosition(new LogicalPosition(next.x, next.y)).catch(() => {});
    }
  };

  const openPetsGallery = () => {
    setMenuOpen(false);
    setChatOpen(false);
    void invoke("open_mini_and_pets").catch(() => {});
  };

  const openFullWorkspace = () => {
    setMenuOpen(false);
    setChatOpen(false);
    void invoke("open_assistant").catch(() => {});
  };

  const toggleChat = () => {
    setMenuOpen(false);
    setChatOpen((v) => {
      const next = !v;
      if (next) setChatFocusSignal((n) => n + 1);
      return next;
    });
  };

  const triggerVoiceQuick = () => {
    setMenuOpen(false);
    setChatOpen(true);
    setChatFocusSignal((n) => n + 1);
    setVoiceSignal((n) => n + 1);
  };

  return (
    <main className={`desktop-pet ${activePet.id === "none" ? "is-mini-only" : ""}`} data-pet-id={activePet.id} aria-label="Terminal Buddy desktop pet">
      {chatOpen && (
        <MiniChatPopover
          settings={settings}
          focusSignal={chatFocusSignal}
          voiceSignal={voiceSignal}
          onClose={() => setChatOpen(false)}
          onExpand={openFullWorkspace}
          onPetMood={onPetMood}
        />
      )}

      {menuOpen && (
        <section className="pet-menu" aria-label="Pet preferences">
          <button className="open-assistant-button" onClick={openPetsGallery}>
            ◉ Mini &amp; Pets
          </button>
          <button onClick={openFullWorkspace}>✦ Full Workspace</button>
          <label>
            Size <output>{settings.scale}%</output>
            <input
              aria-label="Pet size"
              type="range"
              min="80"
              max="120"
              value={settings.scale}
              onChange={(e) => setSettings((s) => ({ ...s, scale: Number(e.target.value) }))}
            />
          </label>
          <label>
            Motion
            <select
              aria-label="Motion preference"
              value={settings.motion}
              onChange={(e) => setSettings((s) => ({ ...s, motion: e.target.value as PetSettings["motion"] }))}
            >
              <option value="system">System</option>
              <option value="full">Full</option>
              <option value="reduced">Reduced</option>
            </select>
          </label>
          <label className="check-row">
            <input type="checkbox" checked={settings.launchAtLogin} onChange={() => void toggleStartup()} />
            Start with Windows
          </label>
          <button onClick={() => void invoke("hide_companion")}>Hide mini</button>
          <button onClick={() => void invoke("quit_app")}>Quit</button>
        </section>
      )}

      {activeAlert && !chatOpen && (() => {
        const meta = notificationMeta(activeAlert.kind);
        return (
          <div
            className="pet-notif-banner"
            role="alert"
            style={{ "--notif-accent": meta.color } as React.CSSProperties}
          >
            <button
              type="button"
              className="pet-notif-content"
              onClick={() => void openAlertTarget(activeAlert)}
            >
              <span className="notif-icon-pill" style={{ background: meta.color }}>
                {meta.icon}
              </span>
              <div className="pet-notif-text">
                <div className="pet-notif-meta">
                  <span style={{ color: meta.color }}>{meta.label}</span>
                  {unreadAlerts > 1 && <em className="pet-notif-count">+{unreadAlerts - 1}</em>}
                  <small>{activeAlert.timeLabel ?? new Date(activeAlert.createdAt).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</small>
                </div>
                <strong>{activeAlert.title}</strong>
                <span>{activeAlert.body}</span>
              </div>
            </button>
            <button
              type="button"
              className="pet-notif-close"
              aria-label="Dismiss notification"
              onClick={() => void dismissActiveAlert(activeAlert.id)}
            >
              ×
            </button>
          </div>
        );
      })()}

      {sentinelBadge && !chatOpen && !activeAlert && (
        <button
          type="button"
          className="sentinel-pill"
          onClick={() => void invoke("open_assistant_with_tab", { tab: "goals" }).catch(() => {})}
        >
          ◎ {sentinelBadge}
        </button>
      )}

      {greeting && !chatOpen && !activeAlert && (
        <div className="greeting" role="status">
          {greeting}
        </div>
      )}

      {activePet.modelUrl && (
        <button
          className="pet-hitbox"
          onKeyDown={(e) => void moveByKeyboard(e)}
          onPointerDown={startPointer}
          onPointerMove={(e) => void movePointer(e)}
          onPointerUp={endPointer}
          onPointerCancel={endPointer}
          onClick={() => {
            if (!draggedLast.current) greet();
            draggedLast.current = false;
          }}
          aria-label={`Say hello to ${activePet.name}. Use arrow keys to move, Shift plus arrow for larger steps.`}
        >
          <PetCanvas
            petId={activePet.id}
            customPets={settings.customPets}
            state={petState}
            motion={settings.motion}
            onState={onState}
            onMetrics={onMetrics}
          />
        </button>
      )}

      <div className="capsule-dock" role="toolbar" aria-label="Companion dock">
        <button
          type="button"
          className={chatOpen ? "is-active" : ""}
          aria-label="Open quick chat"
          title="Quick chat"
          onClick={toggleChat}
        >
          ✎
        </button>
        <span className="dock-sep" aria-hidden="true" />
        <button
          type="button"
          aria-label="Quick voice command"
          title="Voice / Quick command"
          onClick={triggerVoiceQuick}
        >
          |ı|
        </button>
        <span className="dock-sep" aria-hidden="true" />
        <button
          type="button"
          className={menuOpen ? "is-active" : ""}
          aria-label="Open pet menu"
          aria-expanded={menuOpen}
          title="Menu"
          onClick={() => {
            setChatOpen(false);
            setMenuOpen((v) => !v);
          }}
        >
          ⌄
        </button>
      </div>

      {settings.showDiagnostics && (
        <output className="diagnostics" aria-label="Developer diagnostics">
          {Math.round(metrics.fps)} FPS · {metrics.frameMs.toFixed(0)} ms · {petState}
        </output>
      )}
    </main>
  );
}
