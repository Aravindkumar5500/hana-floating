// @vitest-environment jsdom
import { describe, expect, it, vi, afterEach } from "vitest";
import {
  formatVoiceError,
  sanitizeTextForSpeech,
  speakResponse,
  startPushToTalk,
  stopSpeaking,
  type VoiceState,
} from "./voiceAssistant";

describe("voiceAssistant", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    delete (window as unknown as Record<string, unknown>).SpeechRecognition;
    delete (window as unknown as Record<string, unknown>).webkitSpeechRecognition;
  });

  it("formats microphone permission and device errors safely", () => {
    expect(formatVoiceError("not-allowed")).toContain("Microphone permission denied");
    expect(formatVoiceError("audio-capture")).toContain("No microphone device");
    expect(sanitizeTextForSpeech("Hello **Hana** `run` #1")).toBe("Hello Hana run 1");
  });

  it("reports unsupported dictation cleanly when SpeechRecognition is missing", async () => {
    const states: VoiceState[] = [];
    const errors: string[] = [];
    const ctrl = await startPushToTalk({
      onStateChange: (s) => states.push(s),
      onTranscript: () => {},
      onError: (e) => errors.push(e),
    });
    expect(ctrl).toBeNull();
    expect(states).toContain("error");
    expect(errors[0]).toContain("unavailable");
  });

  it("captures transcript on push-to-talk and supports stopListening", async () => {
    const stopMock = vi.fn();
    class FakeRecognition {
      lang = "";
      interimResults = false;
      maxAlternatives = 1;
      onresult: ((e: { results?: ArrayLike<ArrayLike<{ transcript?: string }>> }) => void) | null = null;
      onerror: ((e: { error?: string }) => void) | null = null;
      onend: (() => void) | null = null;
      start() {
        this.onresult?.({ results: [[{ transcript: "check my goals" }]] });
      }
      stop = stopMock;
    }
    (window as unknown as Record<string, unknown>).SpeechRecognition = FakeRecognition;

    const states: VoiceState[] = [];
    const transcripts: string[] = [];
    const ctrl = await startPushToTalk({
      onStateChange: (s) => states.push(s),
      onTranscript: (t) => transcripts.push(t),
      onError: () => {},
    });
    expect(ctrl).not.toBeNull();
    expect(states).toContain("listening");
    expect(transcripts).toEqual(["check my goals"]);

    ctrl?.stopListening();
    expect(stopMock).toHaveBeenCalled();
    expect(states[states.length - 1]).toBe("idle");
  });

  it("speaks sanitized response and supports stopSpeaking", () => {
    const speakMock = vi.fn();
    const cancelMock = vi.fn();
    vi.stubGlobal("SpeechSynthesisUtterance", class {
      text: string;
      rate = 1;
      onstart: (() => void) | null = null;
      onend: (() => void) | null = null;
      onerror: (() => void) | null = null;
      constructor(text: string) {
        this.text = text;
      }
    });
    Object.defineProperty(window, "speechSynthesis", {
      configurable: true,
      value: { speak: speakMock, cancel: cancelMock },
    });

    const ok = speakResponse("Ready **Hana**!");
    expect(ok).toBe(true);
    expect(cancelMock).toHaveBeenCalled();
    expect(speakMock).toHaveBeenCalledTimes(1);

    stopSpeaking();
    expect(cancelMock).toHaveBeenCalledTimes(2);
  });
});
