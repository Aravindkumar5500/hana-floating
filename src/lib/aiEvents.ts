/**
 * Structured event bus for AI Assistant & Character Engine communication.
 *
 * The AI runtime and user input publish events here. The character engine
 * consumes these events and updates animation states cleanly without
 * direct manipulation of animation frames.
 */

export type AIEventType =
  | "user_speaking"
  | "user_spoke"
  | "model_generating"
  | "model_response"
  | "response_complete"
  | "task_success"
  | "request_unclear"
  | "reminder_triggered"
  | "assistant_error"
  | "sleep_mode"
  | "cancel";

export interface AIEvent {
  type: AIEventType;
  payload?: {
    text?: string;
    error?: string;
    kind?: "water" | "eyes";
  };
  timestamp: number;
}

type AIEventListener = (event: AIEvent) => void;

class AIEventBus {
  private listeners = new Set<AIEventListener>();

  subscribe(listener: AIEventListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  emit(type: AIEventType, payload?: AIEvent["payload"]): void {
    const event: AIEvent = {
      type,
      payload,
      timestamp: Date.now(),
    };
    for (const listener of this.listeners) {
      try {
        listener(event);
      } catch (err) {
        console.error("[AIEventBus] Listener error:", err);
      }
    }
  }

  // Convenient helper methods
  startListening(): void {
    this.emit("user_speaking");
  }

  stopListening(): void {
    this.emit("user_spoke");
  }

  userSpoke(text?: string): void {
    this.emit("user_spoke", { text });
  }

  startThinking(): void {
    this.emit("model_generating");
  }

  speak(text: string): void {
    this.emit("model_response", { text });
  }

  finishSpeaking(): void {
    this.emit("response_complete");
  }

  responseComplete(): void {
    this.emit("response_complete");
  }

  triggerReminder(kind: "water" | "eyes", text: string): void {
    this.emit("reminder_triggered", { kind, text });
  }

  success(text?: string): void {
    this.emit("task_success", { text });
  }

  confused(text?: string): void {
    this.emit("request_unclear", { text });
  }

  error(error: string): void {
    this.emit("assistant_error", { error });
  }

  sleep(): void {
    this.emit("sleep_mode");
  }

  cancel(): void {
    this.emit("cancel");
  }
}

export const aiEvents = new AIEventBus();
