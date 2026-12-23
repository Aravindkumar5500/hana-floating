import { useState, useCallback, useRef, useEffect } from "react";
import {
  ArrowUp,
  Droplets,
  Mic,
  MicOff,
  PersonStanding,
  Sparkles,
  X,
  Zap,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Textarea } from "@/components/ui/textarea";
import { gsap, prefersReducedMotion, useGSAP, useQuinciPopoverMotion } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { aiEvents } from "../lib/aiEvents";

interface Props {
  onFocusRequest?: () => void;
  onWaterRequest?: () => void;
  onEyeRequest?: () => void;
}

const SUGGESTIONS = [
  { id: "cheer", label: "Cheer me up", query: "Give me some encouragement!", icon: Sparkles, color: "text-[var(--q-accent)]" },
  { id: "water", label: "Water break", query: "Can you remind me to drink water?", icon: Droplets, color: "text-[var(--q-info)]" },
  { id: "posture", label: "Posture check", query: "Check my posture please", icon: PersonStanding, color: "text-[var(--q-success)]" },
  { id: "focus", label: "Focus boost", query: "Help me stay focused", icon: Zap, color: "text-[var(--q-warning)]" },
] as const;

export function Composer({ onFocusRequest, onWaterRequest, onEyeRequest }: Props) {
  const [input, setInput] = useState("");
  const [isListening, setIsListening] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [statusText, setStatusText] = useState<string | null>(null);
  const cardRef = useRef<HTMLDivElement>(null);
  const timerRef = useRef<number | null>(null);

  useQuinciPopoverMotion(cardRef, []);
  const { contextSafe } = useGSAP({ scope: cardRef });

  const pulseFeedback = contextSafe(() => {
    if (prefersReducedMotion("system") || !cardRef.current) return;
    gsap.fromTo(
      cardRef.current,
      { scale: 0.992 },
      { scale: 1, duration: 0.18, ease: "power2.out", clearProps: "transform" },
    );
  });

  // Clear timers on unmount
  useEffect(() => {
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, []);

  const handleSend = useCallback(
    (textToSend?: string) => {
      const q = (textToSend ?? input).trim();
      if (!q || isProcessing) return;

      pulseFeedback();
      setInput("");
      setIsProcessing(true);
      setStatusText("Hana is thinking...");

      // 1. Dispatch user spoke and start thinking
      aiEvents.userSpoke(q);
      aiEvents.startThinking();

      if (timerRef.current) window.clearTimeout(timerRef.current);

      // Simulate natural assistant latency and response
      timerRef.current = window.setTimeout(() => {
        const lower = q.toLowerCase();

        if (lower.includes("water") || lower.includes("drink")) {
          onWaterRequest?.();
          aiEvents.triggerReminder("water", "Time for fresh water! 💧");
          setStatusText("Water break triggered");
          setIsProcessing(false);
        } else if (lower.includes("eye") || lower.includes("screen")) {
          onEyeRequest?.();
          aiEvents.triggerReminder("eyes", "Look into the distance 👀");
          setStatusText("Eye rest break");
          setIsProcessing(false);
        } else if (lower.includes("focus") || lower.includes("work")) {
          onFocusRequest?.();
          aiEvents.speak("Let's focus together! Quiet mode on 📖");
          setStatusText(null);
          timerRef.current = window.setTimeout(() => {
            aiEvents.responseComplete();
            setIsProcessing(false);
          }, 3500);
        } else if (lower.includes("posture") || lower.includes("sit")) {
          aiEvents.speak("Straighten your back, shoulders down, breathe deeply! 🌸");
          setStatusText(null);
          timerRef.current = window.setTimeout(() => {
            aiEvents.success("Feeling more aligned!");
            setIsProcessing(false);
          }, 4000);
        } else if (lower.includes("encourage") || lower.includes("cheer")) {
          aiEvents.speak("You're doing fantastic! Keep your chin up, I'm right here with you! ✨");
          setStatusText(null);
          timerRef.current = window.setTimeout(() => {
            aiEvents.success("Hana cheered for you!");
            setIsProcessing(false);
          }, 4200);
        } else if (lower.includes("error") || lower.includes("fail")) {
          aiEvents.error("Oh no, something went wrong!");
          setStatusText(null);
          timerRef.current = window.setTimeout(() => {
            aiEvents.responseComplete();
            setIsProcessing(false);
          }, 3000);
        } else {
          // General conversational response
          const replies = [
            `"${q}" — Got it! Always here by your side on your desktop! ✨`,
            `I heard: "${q}". Let's make today a productive and joyful day! 🌸`,
            `Noted! Remember to stay hydrated and take little breaks! ♡`,
          ];
          const chosen = replies[Math.floor(Math.random() * replies.length)];
          aiEvents.speak(chosen);
          setStatusText(null);
          timerRef.current = window.setTimeout(() => {
            aiEvents.responseComplete();
            setIsProcessing(false);
            setStatusText(null);
          }, 3800);
        }
      }, 750);
    },
    [input, isProcessing, onEyeRequest, onFocusRequest, onWaterRequest, pulseFeedback],
  );

  const toggleVoice = useCallback(() => {
    pulseFeedback();
    if (isListening) {
      setIsListening(false);
      setStatusText(null);
      aiEvents.stopListening();
    } else {
      setIsListening(true);
      setStatusText("Listening... (Speak or click again to send)");
      aiEvents.startListening();
    }
  }, [isListening, pulseFeedback]);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      handleSend();
    }
  };

  const handleCancel = useCallback(() => {
    if (timerRef.current) window.clearTimeout(timerRef.current);
    setIsListening(false);
    setIsProcessing(false);
    setStatusText(null);
    aiEvents.cancel();
  }, []);

  return (
    <Card
      ref={cardRef}
      className="composer-deck flex flex-col gap-2.5 rounded-2xl border-[var(--q-glass-border)] bg-[var(--q-glass-bg-strong)] p-3 shadow-[var(--q-shadow-md)] backdrop-blur-xl"
    >
      {statusText && (
        <div
          className="composer-status-bar flex items-center justify-between gap-2 rounded-lg border border-[var(--q-border)] bg-[var(--q-bg-surface-subtle)] px-2.5 py-1.5"
          role="status"
          aria-live="polite"
        >
          <div className="flex min-w-0 items-center gap-2">
            <span
              className={cn(
                "status-indicator-dot h-2 w-2 shrink-0 rounded-full",
                isListening ? "bg-[var(--q-danger)] animate-pulse" : "bg-[var(--q-accent)] animate-pulse",
              )}
              aria-hidden="true"
            />
            <span className="status-text truncate text-[11px] font-medium text-[var(--q-ink-secondary)]">
              {statusText}
            </span>
          </div>
          {(isProcessing || isListening) && (
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="status-cancel-btn h-5 w-5 rounded-md text-[var(--q-ink-muted)] hover:text-[var(--q-ink-primary)]"
              onClick={handleCancel}
              title="Cancel"
              aria-label="Cancel"
            >
              <X className="h-3 w-3" aria-hidden="true" />
            </Button>
          )}
        </div>
      )}

      <div className="composer-input-row flex items-end gap-2">
        <Button
          type="button"
          variant={isListening ? "destructive" : "outline"}
          size="icon"
          className={cn("composer-voice-btn h-9 w-9 shrink-0 rounded-xl", isListening && "active")}
          onClick={toggleVoice}
          title={isListening ? "Stop listening" : "Voice input"}
          aria-label={isListening ? "Stop listening" : "Voice input"}
        >
          {isListening ? (
            <MicOff className="h-4 w-4" aria-hidden="true" />
          ) : (
            <Mic className="h-4 w-4 text-[var(--q-ink-secondary)]" aria-hidden="true" />
          )}
        </Button>

        <Textarea
          rows={1}
          className="composer-input min-h-[38px] max-h-24 flex-1 resize-none rounded-xl border-[var(--q-border-strong)] bg-[var(--q-bg-surface)] px-3 py-2 text-xs text-[var(--q-ink-primary)]"
          placeholder="Ask Hana anything..."
          aria-label="Ask Hana anything"
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={handleKeyDown}
          disabled={isProcessing}
        />

        <Button
          type="button"
          size="icon"
          className="composer-send-btn h-9 w-9 shrink-0 rounded-xl"
          onClick={() => handleSend()}
          disabled={!input.trim() || isProcessing}
          title="Send message"
          aria-label="Send message"
        >
          <ArrowUp className="h-4 w-4" aria-hidden="true" />
        </Button>
      </div>

      <div className="composer-chips flex flex-wrap items-center gap-1.5">
        {SUGGESTIONS.map((s) => {
          const Icon = s.icon;
          return (
            <button
              key={s.id}
              type="button"
              className="composer-chip inline-flex items-center gap-1.5 rounded-full border border-[var(--q-border)] bg-[var(--q-bg-surface)] px-2.5 py-1 text-[11px] font-medium text-[var(--q-ink-secondary)] shadow-[var(--q-shadow-xs)] transition-colors hover:border-[var(--q-accent)] hover:bg-[var(--q-accent-soft)] hover:text-[var(--q-accent)] disabled:pointer-events-none disabled:opacity-45"
              onClick={() => handleSend(s.query)}
              disabled={isProcessing}
            >
              <Icon className={cn("h-3 w-3 shrink-0", s.color)} aria-hidden="true" />
              <span>{s.label}</span>
            </button>
          );
        })}
        <Badge variant="secondary" className="ml-auto hidden sm:inline-flex">
          Quick Events
        </Badge>
      </div>
    </Card>
  );
}
