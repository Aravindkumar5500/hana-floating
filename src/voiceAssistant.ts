export type VoiceState = "idle" | "listening" | "processing" | "speaking" | "error";

export type SpeechRecognitionLike = {
  lang: string;
  interimResults: boolean;
  maxAlternatives: number;
  onresult: ((event: { results?: ArrayLike<ArrayLike<{ transcript?: string }>> }) => void) | null;
  onerror: ((event: { error?: string }) => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop?: () => void;
  abort?: () => void;
};

export type VoiceController = {
  stopListening: () => void;
};

export function isSpeechRecognitionSupported(): boolean {
  const win = window as unknown as {
    SpeechRecognition?: new () => SpeechRecognitionLike;
    webkitSpeechRecognition?: new () => SpeechRecognitionLike;
  };
  return Boolean(win.SpeechRecognition ?? win.webkitSpeechRecognition);
}

export function isSpeechSynthesisSupported(): boolean {
  return typeof window !== "undefined" && "speechSynthesis" in window && typeof SpeechSynthesisUtterance !== "undefined";
}

export function formatVoiceError(code?: string): string {
  switch (code) {
    case "not-allowed":
    case "service-not-allowed":
      return "Microphone permission denied. Allow microphone access to use voice input.";
    case "audio-capture":
      return "No microphone device was detected.";
    case "no-speech":
      return "No speech detected. Try speaking again.";
    case "network":
      return "Speech recognition service is unreachable.";
    case "aborted":
      return "Voice input cancelled.";
    default:
      return "Voice input could not be completed.";
  }
}

export function sanitizeTextForSpeech(text: string): string {
  return text
    .replace(/```[\s\S]*?```/g, "code block")
    .replace(/[*_`>#\[\]]/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

export async function requestMicrophonePermission(): Promise<{ granted: boolean; error?: string }> {
  if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia) {
    return { granted: true };
  }
  try {
    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    for (const track of stream.getTracks()) {
      track.stop();
    }
    return { granted: true };
  } catch (err) {
    const name = (err as { name?: string })?.name;
    if (name === "NotAllowedError" || name === "PermissionDeniedError") {
      return { granted: false, error: formatVoiceError("not-allowed") };
    }
    if (name === "NotFoundError" || name === "DevicesNotFoundError") {
      return { granted: false, error: formatVoiceError("audio-capture") };
    }
    return { granted: false, error: "Microphone access unavailable." };
  }
}

export async function startPushToTalk(options: {
  onStateChange: (state: VoiceState) => void;
  onTranscript: (transcript: string) => void;
  onError: (message: string) => void;
}): Promise<VoiceController | null> {
  const win = window as unknown as {
    SpeechRecognition?: new () => SpeechRecognitionLike;
    webkitSpeechRecognition?: new () => SpeechRecognitionLike;
  };
  const Ctor = win.SpeechRecognition ?? win.webkitSpeechRecognition;
  if (!Ctor) {
    options.onStateChange("error");
    options.onError("Voice dictation is unavailable in this WebView.");
    return null;
  }

  const perm = await requestMicrophonePermission();
  if (!perm.granted) {
    options.onStateChange("error");
    options.onError(perm.error ?? formatVoiceError("not-allowed"));
    return null;
  }

  const rec = new Ctor();
  rec.lang = "en-US";
  rec.interimResults = false;
  rec.maxAlternatives = 1;

  let settled = false;
  options.onStateChange("listening");

  rec.onresult = (event) => {
    const transcript = (event.results?.[0]?.[0]?.transcript ?? "").trim();
    if (transcript) {
      settled = true;
      options.onTranscript(transcript);
    }
  };

  rec.onerror = (event) => {
    settled = true;
    const code = event?.error;
    if (code === "aborted") {
      options.onStateChange("idle");
      return;
    }
    options.onStateChange("error");
    options.onError(formatVoiceError(code));
  };

  rec.onend = () => {
    if (!settled) {
      options.onStateChange("idle");
    }
  };

  try {
    rec.start();
  } catch {
    options.onStateChange("error");
    options.onError("Could not start microphone listening.");
    return null;
  }

  return {
    stopListening: () => {
      try {
        rec.stop?.();
        rec.abort?.();
      } catch {
        // Ignore stop errors on already-ended recognition.
      }
      options.onStateChange("idle");
    },
  };
}

export function speakResponse(
  text: string,
  callbacks?: {
    onStart?: () => void;
    onEnd?: () => void;
    onError?: () => void;
  },
): boolean {
  if (!isSpeechSynthesisSupported()) {
    return false;
  }
  const clean = sanitizeTextForSpeech(text);
  if (!clean) {
    return false;
  }
  try {
    window.speechSynthesis.cancel();
    const utterance = new SpeechSynthesisUtterance(clean);
    utterance.rate = 1.02;
    utterance.onstart = () => callbacks?.onStart?.();
    utterance.onend = () => callbacks?.onEnd?.();
    utterance.onerror = () => callbacks?.onError?.();
    window.speechSynthesis.speak(utterance);
    return true;
  } catch {
    callbacks?.onError?.();
    return false;
  }
}

export function stopSpeaking(): void {
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    try {
      window.speechSynthesis.cancel();
    } catch {
      // Ignore synthesis cancel errors.
    }
  }
}
