export type PetState =
  | "loading"
  | "startup"
  | "idle"
  | "wave"
  | "thinking"
  | "speaking"
  | "dragging"
  | "land"
  | "fallback";

export type PetEvent =
  | "LOADED"
  | "LOAD_FAILED"
  | "GREET"
  | "THINK_START"
  | "SPEAK_START"
  | "STOP_ACTION"
  | "DRAG_START"
  | "DRAG_END"
  | "TIMEOUT";

export function transition(state: PetState, event: PetEvent): PetState {
  if (state === "fallback") return "fallback";
  if (event === "LOAD_FAILED") return "fallback";
  if (event === "DRAG_START") return "dragging";
  if (event === "DRAG_END") return "land";
  if (state === "loading" && event === "LOADED") return "startup";
  if (event === "STOP_ACTION" && state !== "dragging") return "idle";
  if (event === "THINK_START" && state !== "dragging") return "thinking";
  if (event === "SPEAK_START" && state !== "dragging") return "speaking";
  if (event === "GREET" && state !== "dragging") return "wave";
  if (state === "startup" && event === "TIMEOUT") return "idle";
  if (state === "land" && event === "TIMEOUT") return "idle";
  if (state === "wave" && event === "TIMEOUT") return "idle";
  if (state === "speaking" && event === "TIMEOUT") return "idle";
  return state;
}

export function petStateToClip(state: PetState): string {
  switch (state) {
    case "startup": return "Startup";
    case "idle": return "Idle";
    case "wave": return "Wave";
    case "thinking": return "Thinking";
    case "speaking": return "Speaking";
    case "dragging": return "Drag";
    case "land": return "Land";
    default: return "";
  }
}

export const REQUIRED_CLIPS = [
  "Startup",
  "Idle",
  "Blink",
  "Wave",
  "Thinking",
  "Speaking",
  "Drag",
  "Land",
] as const;

export const LOOP_ONCE_CLIPS = new Set(["Startup", "Wave", "Land"]);
