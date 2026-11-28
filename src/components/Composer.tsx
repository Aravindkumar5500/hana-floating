import { useState, useCallback, useRef, useEffect } from "react";
import { aiEvents, type AIEvent } from "../lib/aiEvents";

interface Props {
  onFocusRequest?: () => void;
  onWaterRequest?: () => void;
  onEyeRequest?: () => void;
}

const SUGGESTIONS = [
  { label: "✨ Cheer me up", query: "Give me some encouragement!" },
  { label: "💧 Water break", query: "Can you remind me to drink water?" },
  { label: "🧘 Posture check", query: "Check my posture please" },
  { label: "⚡ Focus boost", query: "Help me stay focused" },
];

export function Composer({ onFocusRequest, onWaterRequest, onEyeRequest }: Props) {
  const [input, setInput] = useState("");
  const [isListening, setIsListening] = useState(false);
  const [isProcessing, setIsProcessing] = useState(false);
  const [statusText, setStatusText] = useState<string | null>(null);
  const timerRef = useRef<number | null>(null);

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
          setStatusText("Water break triggered 💧");
          setIsProcessing(false);
        } else if (lower.includes("eye") || lower.includes("screen")) {
          onEyeRequest?.();
          aiEvents.triggerReminder("eyes", "Look into the distance 👀");
          setStatusText("Eye rest break 👀");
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
    [input, isProcessing, onEyeRequest, onFocusRequest, onWaterRequest],
  );

  const toggleVoice = useCallback(() => {
    if (isListening) {
      setIsListening(false);
      setStatusText(null);
      aiEvents.stopListening();
    } else {
      setIsListening(true);
      setStatusText("Listening... (Speak or click again to send)");
      aiEvents.startListening();
    }
  }, [isListening]);

  const handleKeyDown = (e: React.KeyboardEvent<HTMLInputElement>) => {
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
    <div className="composer-deck">
      {statusText && (
        <div className="composer-status-bar">
          <span className="status-indicator-dot" />
          <span className="status-text">{statusText}</span>
          {(isProcessing || isListening) && (
            <button className="status-cancel-btn" onClick={handleCancel} title="Cancel">
              ✕
            </button>
          )}
        </div>
      )}

      <div className="composer-input-row">
        <button
          type="button"
          className={`composer-voice-btn ${isListening ? "active" : ""}`}
          onClick={toggleVoice}
          title={isListening ? "Stop listening" : "Voice input"}
        >
          {isListening ? "🎙️" : "🎤"}
        </button>

        <input
          type="text"
          className="composer-input"
          placeholder="Ask Hana anything..."
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={handleKeyDown}
          disabled={isProcessing}
        />

        <button
          type="button"
          className="composer-send-btn"
          onClick={() => handleSend()}
          disabled={!input.trim() || isProcessing}
          title="Send message"
        >
          ➔
        </button>
      </div>

      <div className="composer-chips">
        {SUGGESTIONS.map((s) => (
          <button
            key={s.label}
            type="button"
            className="composer-chip"
            onClick={() => handleSend(s.query)}
            disabled={isProcessing}
          >
            {s.label}
          </button>
        ))}
      </div>
    </div>
  );
}
