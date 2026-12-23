import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  ArrowUp,
  ArrowUpRight,
  Bell,
  CheckSquare,
  Mic,
  Square,
  StickyNote,
  Target,
  VolumeX,
  X,
} from "lucide-react";
import { readChatMessages, readNotes, writeChatMessages, writeNotes, type ChatMessage } from "./assistantData";
import {
  assistantModeLabel,
  cancelAgentRun,
  createAndPlanGoal,
  createClientRunId,
  sanitizeUserError,
  sendAgentMessage,
  startGoal,
  subscribeAgentStream,
} from "./agentClient";
import ApprovalCard from "./components/ApprovalCard";
import { useExecutionSafety } from "./executionSafety";
import { useQuinciPopoverMotion } from "@/lib/motion";
import { createProactiveReminder } from "./proactive";
import { getPetEntry } from "./petCatalog";
import type { PetSettings } from "./settings";
import {
  speakResponse,
  startPushToTalk,
  stopSpeaking,
  type VoiceController,
  type VoiceState,
} from "./voiceAssistant";

function cleanNoteSegment(raw: string): string {
  const trimmed = raw.trim().replace(/^[:\-–—]+\s*/, "").trim();
  if (!trimmed || /^[\p{P}\p{S}\s]+$/u.test(trimmed)) {
    return "";
  }
  return trimmed;
}

function sanitizeQuickNote(rawTitle: string, rawBody: string): { title: string; body: string } {
  const cleanedBody = cleanNoteSegment(rawBody);
  const cleanedTitle = cleanNoteSegment(rawTitle);
  if (!cleanedTitle && !cleanedBody) {
    return { title: "Untitled note", body: "" };
  }
  if (!cleanedTitle) {
    const firstLine = cleanedBody.split(/\r?\n/, 1)[0]?.trim() ?? "";
    return {
      title: firstLine ? firstLine.slice(0, 48) : "Untitled note",
      body: cleanedBody,
    };
  }
  return {
    title: cleanedTitle,
    body: cleanedBody,
  };
}

type Props = {
  settings: PetSettings;
  onClose: () => void;
  onExpand: () => void;
  onPetMood: (mood: "thinking" | "speaking" | "wave" | "idle") => void;
  focusSignal: number;
  voiceSignal?: number;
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
  const [streamStatus, setStreamStatus] = useState("");
  const [streamingText, setStreamingText] = useState("");
  const [voiceState, setVoiceState] = useState<VoiceState>("idle");
  const [voiceNote, setVoiceNote] = useState("");
  const [placeholder, setPlaceholder] = useState("Ask Hana anything, save a note, or build a checklist…");
  const popoverRef = useRef<HTMLElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const activeRunIdRef = useRef<string | null>(null);
  const seenTerminalRunsRef = useRef<Set<string>>(new Set());
  const voiceCtrlRef = useRef<VoiceController | null>(null);
  const voiceTriggeredSendRef = useRef(false);
  const pet = getPetEntry(settings.activePet, settings.customPets);
  const { pendingApproval, executionStatus, resolving, approve, deny, cancel } = useExecutionSafety();

  useQuinciPopoverMotion(popoverRef, [], settings.motion);

  useEffect(() => {
    void readChatMessages().then(setMessages);
  }, []);

  useEffect(() => {
    let mounted = true;
    const unlistenPromise = subscribeAgentStream((event) => {
      if (!mounted || activeRunIdRef.current !== event.runId) return;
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
    return () => {
      mounted = false;
      void unlistenPromise.then((fn) => fn());
    };
  }, []);

  useEffect(() => {
    inputRef.current?.focus();
  }, [focusSignal]);

  useEffect(() => {
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [messages.length, busy, streamingText]);

  useEffect(() => {
    return () => {
      voiceCtrlRef.current?.stopListening();
      stopSpeaking();
    };
  }, []);

  const startVoice = useCallback(async () => {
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
      onStateChange: (next) => {
        setVoiceState(next);
        if (next === "listening") onPetMood("thinking");
      },
      onTranscript: (heard) => {
        voiceTriggeredSendRef.current = true;
        setVoiceState("processing");
        setDraft((prev) => (prev ? `${prev} ${heard}` : heard));
        inputRef.current?.focus();
      },
      onError: (msg) => {
        setVoiceNote(msg);
        setPlaceholder("Type your command here…");
        inputRef.current?.focus();
      },
    });
    voiceCtrlRef.current = ctrl;
  }, [voiceState, onPetMood]);

  useEffect(() => {
    if (voiceSignal > 0) {
      void startVoice();
    }
  }, [voiceSignal, startVoice]);

  const cancelActive = async () => {
    const runId = activeRunIdRef.current;
    if (!runId) return;
    setStreamStatus("Cancelling…");
    try {
      await cancelAgentRun(runId);
    } catch {
      // Run may have already finished.
    }
  };

  const send = async (raw: string) => {
    const text = raw.trim();
    if (!text || busy) return;
    const runId = createClientRunId();
    activeRunIdRef.current = runId;
    setDraft("");
    setPlaceholder("Ask anything, save a note, or build a checklist…");
    setStreamStatus("Thinking…");
    setStreamingText("");

    const userMsg: ChatMessage = { id: crypto.randomUUID(), role: "user", text, createdAt: Date.now() };
    const nextHistory = [...messages, userMsg];
    setMessages(nextHistory);
    void writeChatMessages(nextHistory);
    setBusy(true);
    onPetMood("thinking");

    try {
      const turn = await sendAgentMessage({ runId, prompt: text, settings });
      if (activeRunIdRef.current !== runId) return;

      let replyText = turn.reply;
      if (turn.intent.kind === "note") {
        const sanitized = sanitizeQuickNote(turn.intent.title, turn.intent.body);
        const notes = await readNotes();
        const updated = [
          { id: crypto.randomUUID(), title: sanitized.title, body: sanitized.body, updatedAt: Date.now() },
          ...notes,
        ];
        await writeNotes(updated);
        replyText = `Saved note “${sanitized.title}”.`;
      } else if (turn.intent.kind === "goal") {
        const goalObjective = turn.intent.goal.trim();
        if (!goalObjective) {
          replyText = turn.reply;
        } else {
          const created = await createAndPlanGoal({ objective: goalObjective, settings });
          let activeGoal = created;
          if ("__TAURI_INTERNALS__" in window) {
            activeGoal = await startGoal(created.id).catch(() => created);
            await invoke("open_assistant_with_tab", { tab: "goals" }).catch(() => {});
          }
          const stepLines = activeGoal.steps
            .map((s, idx) => `${idx + 1}. ${s.title} (${s.status})`)
            .join("\n");
          replyText = stepLines
            ? `Goal created: “${activeGoal.objective}”\n${stepLines}`
            : `Goal created: “${activeGoal.objective}”. Opening Goals & Plans.`;
        }
      } else if (turn.intent.kind === "reminder" && "__TAURI_INTERNALS__" in window) {
        await createProactiveReminder({
          title: turn.intent.message,
          description: "Scheduled from quick chat",
          scheduledAtMs: Date.now() + turn.intent.minutes * 60_000,
        });
        replyText = `Scheduled reminder in ${turn.intent.minutes} min: ${turn.intent.message}.`;
      } else if (turn.intent.kind === "file_search" && "__TAURI_INTERNALS__" in window) {
        await invoke("open_assistant_with_tab", { tab: "files" }).catch(() => {});
      }

      const replyMsg: ChatMessage = {
        id: crypto.randomUUID(),
        role: "assistant",
        text: replyText,
        createdAt: Date.now(),
      };
      const finalMsgs = [...nextHistory, replyMsg];
      setMessages(finalMsgs);
      void writeChatMessages(finalMsgs);
      onPetMood("speaking");
      if (voiceTriggeredSendRef.current) {
        voiceTriggeredSendRef.current = false;
        const spoke = speakResponse(replyText, {
          onStart: () => setVoiceState("speaking"),
          onEnd: () => {
            setVoiceState("idle");
            onPetMood("idle");
          },
          onError: () => {
            setVoiceState("idle");
            onPetMood("idle");
          },
        });
        if (!spoke) {
          setVoiceState("idle");
          window.setTimeout(() => onPetMood("idle"), 2000);
        }
      } else {
        window.setTimeout(() => onPetMood("idle"), 2000);
      }
    } catch (error) {
      if (activeRunIdRef.current !== runId) return;
      const errMsg: ChatMessage = {
        id: crypto.randomUUID(),
        role: "assistant",
        text: sanitizeUserError(error),
        createdAt: Date.now(),
      };
      const finalMsgs = [...nextHistory, errMsg];
      setMessages(finalMsgs);
      void writeChatMessages(finalMsgs);
      onPetMood("idle");
    } finally {
      if (activeRunIdRef.current === runId) {
        activeRunIdRef.current = null;
        setBusy(false);
        setStreamStatus("");
        setStreamingText("");
      }
    }
  };

  const visibleMessages = messages.slice(-6);

  return (
    <section ref={popoverRef} className="mini-chat" aria-label="Quick chat popover">
      <header className="mini-chat-head">
        <div className="mini-chat-title">
          <span className="mini-chat-dot shadow-xs" style={{ background: pet.accent }} />
          <strong>Hana</strong>
          <button
            type="button"
            className="mini-provider-pill"
            onClick={() => void invoke("open_assistant_with_tab", { tab: "providers" }).catch(() => {})}
            title="AI settings"
          >
            {assistantModeLabel(settings.aiProvider)}
          </button>
        </div>
        <div className="mini-chat-actions">
          <button type="button" onClick={onExpand} title="Open full workspace" aria-label="Expand workspace">
            <ArrowUpRight className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          <button type="button" onClick={onClose} title="Close chat" aria-label="Close quick chat">
            <X className="h-3.5 w-3.5" aria-hidden="true" />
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
        {busy && (
          <div className="mini-bubble assistant is-thinking">
            {streamingText || streamStatus || "Thinking…"}
          </div>
        )}
      </div>

      <ApprovalCard
        compact
        approval={pendingApproval}
        status={executionStatus}
        resolving={resolving}
        onApprove={(id) => void approve(id)}
        onDeny={(id) => void deny(id)}
        onCancel={(id) => void cancel(id)}
      />

      <div className="mini-chat-chips">
        <button type="button" className="inline-flex items-center gap-1" onClick={() => setDraft("goal: ")}>
          <Target className="h-3 w-3 text-[var(--q-accent)]" aria-hidden="true" />
          <span>Goal</span>
        </button>
        <button type="button" className="inline-flex items-center gap-1" onClick={() => setDraft("save a note: ")}>
          <StickyNote className="h-3 w-3 text-[var(--q-warning)]" aria-hidden="true" />
          <span>Note</span>
        </button>
        <button
          type="button"
          className="inline-flex items-center gap-1"
          onClick={() => void send("make a checklist: plan, build, test")}
        >
          <CheckSquare className="h-3 w-3 text-[var(--q-success)]" aria-hidden="true" />
          <span>Checklist</span>
        </button>
        <button
          type="button"
          className="inline-flex items-center gap-1"
          onClick={() => setDraft("remind me in 15 min to ")}
        >
          <Bell className="h-3 w-3 text-[var(--q-info)]" aria-hidden="true" />
          <span>Remind</span>
        </button>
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
          <button
            type="button"
            className={voiceState === "listening" ? "is-listening" : ""}
            onClick={() => void startVoice()}
            title={voiceState === "listening" ? "Stop listening" : "Voice input"}
            aria-label="Voice input"
          >
            <Mic className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
          {voiceState === "speaking" && (
            <button
              type="button"
              className="is-speaking"
              onClick={() => {
                stopSpeaking();
                setVoiceState("idle");
                onPetMood("idle");
              }}
              title="Stop speaking"
              aria-label="Stop speaking"
            >
              <VolumeX className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
          {busy ? (
            <button type="button" onClick={() => void cancelActive()} title="Cancel request" aria-label="Cancel request">
              <Square className="h-3 w-3 fill-current" aria-hidden="true" />
            </button>
          ) : (
            <button type="submit" disabled={!draft.trim()} aria-label="Send message">
              <ArrowUp className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
        </div>
      </form>
      {(voiceState !== "idle" || voiceNote) && (
        <div className="voice-status-bar" role="status" aria-live="polite">
          <span className="inline-flex items-center gap-1.5">
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                voiceState === "listening"
                  ? "bg-[var(--q-danger)] animate-pulse"
                  : voiceState === "speaking"
                    ? "bg-[var(--q-success)] animate-pulse"
                    : "bg-[var(--q-warning)]"
              }`}
              aria-hidden="true"
            />
            {voiceState === "listening"
              ? "Listening…"
              : voiceState === "processing"
                ? "Processing voice…"
                : voiceState === "speaking"
                  ? "Speaking…"
                  : voiceNote || "Voice ready"}
          </span>
        </div>
      )}
    </section>
  );
}
