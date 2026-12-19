import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { readChatMessages, readNotes, writeChatMessages, writeNotes, type ChatMessage } from "./assistantData";
import { providerLabel, runAssistantTurn } from "./aiClient";
import { buildDeterministicPlan, readMuseGoals, writeMuseGoals, type MuseGoal } from "./museAgent";
import {
  pushNotification,
  readDailyTasks,
  readMeetings,
  readNotifications,
  todayISO,
  writeDailyTasks,
  writeMeetings,
} from "./notifications";
import { getPetEntry } from "./petCatalog";
import type { PetSettings } from "./settings";

type Props = {
  settings: PetSettings;
  onClose: () => void;
  onExpand: () => void;
  onPetMood: (mood: "thinking" | "speaking" | "wave" | "idle") => void;
  focusSignal: number;
  voiceSignal?: number;
};

type SpeechRecognitionLike = {
  lang: string;
  interimResults: boolean;
  maxAlternatives: number;
  start: () => void;
  stop: () => void;
  onresult: ((e: { results: ArrayLike<ArrayLike<{ transcript: string }>> }) => void) | null;
  onerror: (() => void) | null;
  onend: (() => void) | null;
};

export default function MiniChatPopover({
  settings,
  onClose,
  onExpand,
  onPetMood,
  focusSignal,
  voiceSignal = 0,
}: Props) {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [listening, setListening] = useState(false);
  const [placeholder, setPlaceholder] = useState("Ask anything, save a note, or build a checklist…");
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const pet = getPetEntry(settings.activePet, settings.customPets);

  useEffect(() => {
    void readChatMessages().then(setMessages);
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
  }, [focusSignal]);

  useEffect(() => {
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [messages.length, busy]);

  const startVoice = useCallback(() => {
    const win = window as unknown as {
      SpeechRecognition?: new () => SpeechRecognitionLike;
      webkitSpeechRecognition?: new () => SpeechRecognitionLike;
    };
    const Ctor = win.SpeechRecognition ?? win.webkitSpeechRecognition;
    if (!Ctor) {
      setPlaceholder("Type your command here (dictation unavailable in WebView)…");
      inputRef.current?.focus();
      return;
    }
    const rec = new Ctor();
    rec.lang = "en-US";
    rec.interimResults = false;
    rec.maxAlternatives = 1;
    setListening(true);
    rec.onresult = (e) => {
      const heard = e.results?.[0]?.[0]?.transcript ?? "";
      if (heard) setDraft((prev) => (prev ? `${prev} ${heard}` : heard));
    };
    rec.onerror = () => {
      setListening(false);
      setPlaceholder("Type your command here…");
      inputRef.current?.focus();
    };
    rec.onend = () => {
      setListening(false);
      inputRef.current?.focus();
    };
    try {
      rec.start();
    } catch {
      setListening(false);
      inputRef.current?.focus();
    }
  }, []);

  useEffect(() => {
    if (voiceSignal > 0) startVoice();
  }, [voiceSignal, startVoice]);

  const send = async (raw: string) => {
    const text = raw.trim();
    if (!text || busy) return;
    setDraft("");
    setPlaceholder("Ask anything, save a note, or build a checklist…");
    const userMsg: ChatMessage = { id: crypto.randomUUID(), role: "user", text, createdAt: Date.now() };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    void writeChatMessages(nextHistory);
    setBusy(true);
    onPetMood("thinking");

    try {
      const notes = await readNotes();
      const result = await runAssistantTurn(text, { settings, notes, history: nextHistory });
      let replyText = result.reply;
      for (const action of result.actions) {
        if (action.type === "create_note") {
          const updated = [{ id: crypto.randomUUID(), title: action.title, body: action.body, updatedAt: Date.now() }, ...notes];
          await writeNotes(updated);
        } else if (action.type === "start_goal") {
          const existing = await readMuseGoals();
          const steps = buildDeterministicPlan(action.goal, false).map((s, idx) =>
            idx === 0 && s.requiresApproval ? { ...s, status: "awaiting_approval" as const } : s,
          );
          const goal: MuseGoal = {
            id: crypto.randomUUID(),
            title: action.goal,
            status: steps.some((s) => s.status === "awaiting_approval") ? "awaiting_approval" : "paused",
            steps,
            createdAt: Date.now(),
            updatedAt: Date.now(),
          };
          await writeMuseGoals([goal, ...existing]);
          if ("__TAURI_INTERNALS__" in window) {
            await invoke("notify_sentinel_changed").catch(() => {});
            await invoke("open_assistant_with_tab", { tab: "goals" }).catch(() => {});
          }
        } else if (action.type === "open_file_manager" && "__TAURI_INTERNALS__" in window) {
          await invoke("open_file_manager").catch((err) => { replyText += `\n(${String(err)})`; });
        } else if (action.type === "open_task_manager" && "__TAURI_INTERNALS__" in window) {
          await invoke("open_task_manager").catch((err) => { replyText += `\n(${String(err)})`; });
        } else if (action.type === "close_task_manager" && "__TAURI_INTERNALS__" in window) {
          await invoke("close_task_manager").catch((err) => { replyText = String(err); });
        } else if (action.type === "open_app" && "__TAURI_INTERNALS__" in window) {
          try {
            replyText = await invoke<string>("open_windows_app", { appKey: action.app });
          } catch (err) {
            replyText = String(err);
          }
        } else if (action.type === "close_app" && "__TAURI_INTERNALS__" in window) {
          try {
            replyText = await invoke<string>("close_windows_app", { appKey: action.app });
          } catch (err) {
            replyText = String(err);
          }
        } else if (action.type === "list_running_apps" && "__TAURI_INTERNALS__" in window) {
          try {
            const apps = await invoke<string[]>("list_running_apps");
            replyText = apps.length
              ? `Open windows (${apps.length}):\n${apps.slice(0, 12).map((a) => `• ${a}`).join("\n")}`
              : "No visible app windows found.";
          } catch (err) {
            replyText = String(err);
          }
        } else if (action.type === "add_meeting") {
          const existing = await readMeetings();
          await writeMeetings([
            ...existing,
            {
              id: crypto.randomUUID(),
              title: action.title,
              timeHHMM: action.timeHHMM,
              dateISO: todayISO(),
              notifiedSoon: false,
              notifiedStart: false,
              done: false,
            },
          ]);
        } else if (action.type === "add_task") {
          const existing = await readDailyTasks();
          await writeDailyTasks([
            { id: crypto.randomUUID(), title: action.title, priority: action.priority, done: false, createdAt: Date.now() },
            ...existing,
          ]);
        } else if (action.type === "show_today_plan") {
          const [meetings, tasks, notifs] = await Promise.all([readMeetings(), readDailyTasks(), readNotifications()]);
          const todayM = meetings.filter((m) => m.dateISO === todayISO() && !m.done);
          const openT = tasks.filter((t) => !t.done);
          const unreadN = notifs.filter((n) => !n.read && !n.dismissed);
          replyText = [
            `Today’s Plan (${todayISO()}):`,
            `• Meetings: ${todayM.length ? todayM.map((m) => `${m.timeHHMM} ${m.title}`).join(", ") : "none scheduled"}`,
            `• Tasks: ${openT.length ? openT.map((t) => `${t.priority === "high" ? "[HIGH] " : ""}${t.title}`).join(", ") : "none open"}`,
            `• Unread alerts: ${unreadN.length}`,
          ].join("\n");
        } else if (action.type === "test_alert") {
          await pushNotification({
            kind: action.kind,
            title:
              action.kind === "mail"
                ? "Sample email alert"
                : action.kind === "meeting"
                  ? "Meeting in 10 min"
                  : "Important message",
            body: "Mobile-style notification preview right above your pet.",
            timeLabel: "Now",
            targetTab: "inbox",
          });
        } else if (action.type === "check_system_stats" && "__TAURI_INTERNALS__" in window) {
          try {
            const stats = await invoke<string>("get_system_stats");
            replyText = `${replyText}\n${stats}`;
          } catch (err) {
            replyText = `${replyText}\n(${String(err)})`;
          }
        } else if (action.type === "open_tab" && "__TAURI_INTERNALS__" in window) {
          await invoke("open_assistant_with_tab", { tab: action.tab });
        }
      }
      const replyMsg: ChatMessage = {
        id: crypto.randomUUID(),
        role: "assistant",
        text: replyText,
        createdAt: Date.now(),
        provider: result.providerUsed,
      };
      const finalMsgs = [...nextHistory, replyMsg];
      setMessages(finalMsgs);
      void writeChatMessages(finalMsgs);
      onPetMood(result.mood);
      window.setTimeout(() => onPetMood("idle"), result.mood === "wave" ? 1600 : 2200);
    } catch (error) {
      const errMsg: ChatMessage = {
        id: crypto.randomUUID(),
        role: "assistant",
        text: `Something went wrong: ${String(error)}`,
        createdAt: Date.now(),
        provider: "local",
      };
      setMessages([...nextHistory, errMsg]);
      onPetMood("idle");
    } finally {
      setBusy(false);
    }
  };

  const visibleMessages = messages.slice(-6);

  return (
    <section className="mini-chat" aria-label="Quick chat popover">
      <header className="mini-chat-head">
        <div className="mini-chat-title">
          <span className="mini-chat-dot" style={{ background: pet.accent }} />
          <strong>{pet.name === "None" ? "Terminal Buddy" : pet.name}</strong>
          <button
            type="button"
            className="mini-provider-pill"
            onClick={() => void invoke("open_assistant_with_tab", { tab: "providers" }).catch(() => {})}
            title="Switch AI provider"
          >
            {providerLabel(settings.aiProvider)}
          </button>
        </div>
        <div className="mini-chat-actions">
          <button type="button" onClick={onExpand} title="Open full workspace" aria-label="Expand workspace">
            ↗
          </button>
          <button type="button" onClick={onClose} title="Close chat" aria-label="Close quick chat">
            ×
          </button>
        </div>
      </header>

      <div className="mini-chat-log" ref={listRef} aria-live="polite">
        {visibleMessages.map((msg) => (
          <div key={msg.id} className={`mini-bubble ${msg.role}`}>
            {msg.text.split("\n").map((line, i) => (
              <div key={i}>{line}</div>
            ))}
          </div>
        ))}
        {busy && <div className="mini-bubble assistant is-thinking">Thinking…</div>}
      </div>

      <div className="mini-chat-chips">
        <button type="button" onClick={() => setDraft("goal: ")}>Goal</button>
        <button type="button" onClick={() => setDraft("save a note: ")}>Note</button>
        <button type="button" onClick={() => void send("make a checklist: plan, build, test")}>Checklist</button>
        <button type="button" onClick={() => void send("open pet gallery")}>Pets</button>
      </div>

      <form
        className="mini-chat-form"
        onSubmit={(e) => {
          e.preventDefault();
          void send(draft);
        }}
      >
        <textarea
          ref={inputRef}
          rows={2}
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              void send(draft);
            }
          }}
          placeholder={placeholder}
          aria-label="Message your companion"
        />
        <div className="mini-chat-submit-col">
          <button type="button" className={listening ? "is-listening" : ""} onClick={startVoice} title="Voice input" aria-label="Voice input">
            ◎
          </button>
          <button type="submit" disabled={!draft.trim() || busy} aria-label="Send message">
            ↑
          </button>
        </div>
      </form>
    </section>
  );
}
