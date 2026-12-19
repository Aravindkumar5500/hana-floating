import { useEffect, useRef } from "react";
import * as THREE from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";
import { invoke } from "@tauri-apps/api/core";
import { getPetEntry, type PetEntry } from "./petCatalog";
import { LOOP_ONCE_CLIPS, REQUIRED_CLIPS, petStateToClip, type PetState } from "./petState";
import { shouldReduceMotion, type MotionMode } from "./settings";
import { findAnimationClip } from "./animation";

type Props = {
  petId: string;
  customPets?: PetEntry[];
  state: PetState;
  motion: MotionMode;
  onState: (state: PetState) => void;
  onMetrics?: (fps: number, frameMs: number, loadMs: number) => void;
};

export default function PetCanvas({ petId, customPets = [], state, motion, onState, onMetrics }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const stateRef = useRef(state);
  stateRef.current = state;
  const motionRef = useRef(motion);
  motionRef.current = motion;
  const playRef = useRef<((name: string) => void) | null>(null);
  const entry = getPetEntry(petId, customPets);

  // Skip WebGL entirely in mini-bar-only mode ("none").
  useEffect(() => {
    if (!entry.modelUrl) return;
    const canvas = canvasRef.current;
    if (!canvas) return;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({
        canvas,
        alpha: true,
        antialias: true,
        powerPreference: "low-power",
      });
    } catch (error) {
      console.error("WebGL initialization failed", error);
      void invoke("log_event", { message: "webgl_initialization_failed" }).catch(() => {});
      onState("fallback");
      return;
    }

    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 1.25));
    renderer.outputColorSpace = THREE.SRGBColorSpace;
    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(32, 1, 0.1, 100);
    camera.position.set(-1.15, 0.25, 5.2);
    camera.lookAt(0, 0.12, 0);

    scene.add(new THREE.HemisphereLight(0xf3f9ff, 0x3b4d68, 2.2));
    const key = new THREE.DirectionalLight(0xfff6ea, 2.1);
    key.position.set(-2.8, 4.4, 4.6);
    scene.add(key);
    const fill = new THREE.DirectionalLight(0x88d4ff, 1.15);
    fill.position.set(3.0, 0.6, 3.8);
    scene.add(fill);
    const rim = new THREE.DirectionalLight(0x7be8d8, 0.9);
    rim.position.set(0.4, 2.8, -3.5);
    scene.add(rim);

    const clock = new THREE.Clock();
    let mixer: THREE.AnimationMixer | undefined;
    let clips: THREE.AnimationClip[] = [];
    let active: THREE.AnimationAction | undefined;
    let startupTimer = 0;
    let last = 0;
    let frameCount = 0;
    let metricStart = performance.now();
    let loadMs = 0;
    let raf = 0;
    let disposed = false;

    const play = (name: string) => {
      if (!mixer) return;
      if (name === "Stop") {
        mixer.stopAllAction();
        active = undefined;
        mixer.update(0);
        return;
      }
      const clip = findAnimationClip(clips, name);
      if (!clip) {
        if (name !== "Idle") play("Idle");
        return;
      }
      const next = mixer.clipAction(clip);
      const isOnce = LOOP_ONCE_CLIPS.has(name);
      next.reset();
      next.setLoop(isOnce ? THREE.LoopOnce : THREE.LoopRepeat, isOnce ? 1 : Infinity);
      next.clampWhenFinished = isOnce;
      next.fadeIn(0.18).play();
      if (active && active !== next) active.fadeOut(0.18);
      active = next;
    };
    playRef.current = play;

    const onFinished = (ev: { action: THREE.AnimationAction }) => {
      if (disposed || ev.action !== active) return;
      const current = stateRef.current;
      if (current === "startup" || current === "wave" || current === "land") {
        onState("idle");
        play("Idle");
      }
    };

    const resize = () => {
      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      if (w === 0 || h === 0) return;
      renderer.setSize(w, h, false);
      camera.aspect = w / Math.max(1, h);
      camera.updateProjectionMatrix();
    };
    const ro = new ResizeObserver(resize);
    ro.observe(canvas);
    resize();

    const started = performance.now();
    new GLTFLoader().load(
      entry.modelUrl,
      (gltf) => {
        if (disposed) return;
        loadMs = performance.now() - started;
        void invoke("log_event", { message: `model_loaded_${entry.id}_${Math.round(loadMs)}ms` }).catch(() => {});
        scene.add(gltf.scene);
        mixer = new THREE.AnimationMixer(gltf.scene);
        mixer.addEventListener("finished", onFinished);
        clips = gltf.animations;
        const missing = REQUIRED_CLIPS.filter((name) => !findAnimationClip(clips, name));
        if (missing.length) console.warn(`Model [${entry.id}] missing clips:`, missing);
        onState("startup");
        const reduced = shouldReduceMotion(motionRef.current, matchMedia("(prefers-reduced-motion: reduce)").matches);
        if (reduced) {
          onState("idle");
        } else {
          play("Startup");
          startupTimer = window.setTimeout(() => {
            if (!disposed && stateRef.current === "startup") {
              onState("idle");
              play("Idle");
            }
          }, 1250);
        }
      },
      undefined,
      (error) => {
        if (disposed) return;
        console.error(`3D pet model failed to load (${entry.id})`, error);
        void invoke("log_event", { message: `model_load_failed_${entry.id}` }).catch(() => {});
        onState("fallback");
      },
    );

    const contextLost = (e: Event) => {
      e.preventDefault();
      console.error("WebGL context lost");
      void invoke("log_event", { message: "webgl_context_lost" }).catch(() => {});
      onState("fallback");
    };
    canvas.addEventListener("webglcontextlost", contextLost);

    const tick = (now: number) => {
      if (disposed || document.hidden) return;
      raf = requestAnimationFrame(tick);
      const busy = ["wave", "thinking", "speaking", "dragging", "land", "startup"].includes(stateRef.current);
      // Run full VSync (~60 FPS) during active animations; throttle calm idle to ~30 FPS.
      if (!busy && now - last < 31) return;
      const dt = Math.min(clock.getDelta(), 0.05);
      last = now;
      mixer?.update(dt);
      renderer.render(scene, camera);
      frameCount++;
      if (now - metricStart >= 1000) {
        const elapsed = now - metricStart;
        onMetrics?.((frameCount * 1000) / elapsed, elapsed / Math.max(frameCount, 1), loadMs);
        frameCount = 0;
        metricStart = now;
      }
    };

    const visibilityChanged = () => {
      cancelAnimationFrame(raf);
      if (!document.hidden && !disposed) {
        clock.getDelta();
        raf = requestAnimationFrame(tick);
      }
    };
    document.addEventListener("visibilitychange", visibilityChanged);
    raf = requestAnimationFrame(tick);

    return () => {
      disposed = true;
      playRef.current = null;
      window.clearTimeout(startupTimer);
      cancelAnimationFrame(raf);
      document.removeEventListener("visibilitychange", visibilityChanged);
      ro.disconnect();
      canvas.removeEventListener("webglcontextlost", contextLost);
      if (mixer) {
        mixer.removeEventListener("finished", onFinished);
        mixer.stopAllAction();
      }
      renderer.dispose();
    };
  }, [entry.id, entry.modelUrl, onState, onMetrics]);

  // Sync Three.js clips to pet state and run a clean recurring blink loop while idle.
  useEffect(() => {
    if (!entry.modelUrl) return;
    const reduced = shouldReduceMotion(motion, matchMedia("(prefers-reduced-motion: reduce)").matches);
    if (reduced || state === "fallback") {
      playRef.current?.("Stop");
      return;
    }
    const clipName = petStateToClip(state);
    if (clipName) playRef.current?.(clipName);

    if (state !== "idle") return;
    let cancelled = false;
    let blinkTimer = 0;
    let resumeTimer = 0;

    const scheduleNextBlink = () => {
      if (cancelled) return;
      blinkTimer = window.setTimeout(() => {
        if (cancelled || stateRef.current !== "idle") return;
        playRef.current?.("Blink");
        resumeTimer = window.setTimeout(() => {
          if (cancelled || stateRef.current !== "idle") return;
          playRef.current?.("Idle");
          scheduleNextBlink();
        }, 280);
      }, 4200 + Math.random() * 2800);
    };
    scheduleNextBlink();

    return () => {
      cancelled = true;
      window.clearTimeout(blinkTimer);
      window.clearTimeout(resumeTimer);
    };
  }, [state, motion, entry.modelUrl]);

  if (!entry.modelUrl) {
    return null;
  }

  const renderMode = state === "fallback" ? "is-fallback" : state === "loading" ? "is-loading" : "is-live";
  return (
    <div className={`pet-render ${renderMode}`}>
      {entry.fallbackUrl && <img className="pet-fallback" src={entry.fallbackUrl} alt="" />}
      <canvas ref={canvasRef} aria-hidden="true" />
    </div>
  );
}
