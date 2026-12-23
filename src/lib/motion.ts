import { type DependencyList, type RefObject } from "react";
import gsap from "gsap";
import { useGSAP } from "@gsap/react";

gsap.registerPlugin(useGSAP);

export { gsap, useGSAP };

export type MotionPreference = "system" | "full" | "reduced";

export const QUINCI_DURATION = {
  micro: 0.16,
  popover: 0.2,
  panel: 0.24,
  staggerItem: 0.26,
  staggerStep: 0.035,
} as const;

export const QUINCI_EASE = {
  out: "power2.out",
  popover: "power3.out",
} as const;

export function safeMatchMedia(query: string): MediaQueryList | null {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return null;
  }
  try {
    return window.matchMedia(query);
  } catch {
    return null;
  }
}

export function hasResizeObserver(): boolean {
  return typeof window !== "undefined" && typeof window.ResizeObserver === "function";
}

export function prefersReducedMotion(motionPref: MotionPreference = "system"): boolean {
  if (motionPref === "reduced") return true;
  if (motionPref === "full") return false;
  const mq = safeMatchMedia("(prefers-reduced-motion: reduce)");
  return Boolean(mq?.matches);
}

/**
 * Runs a GSAP entrance safely inside `gsap.matchMedia()` when `window.matchMedia` exists,
 * and falls back immediately to the resting visible state in jsdom / reduced-motion modes.
 */
export function safeGsapMatchMedia(
  motionPref: MotionPreference,
  animate: () => void,
  onReduced: () => void,
): (() => void) | undefined {
  if (prefersReducedMotion(motionPref) || typeof window === "undefined" || typeof window.matchMedia !== "function") {
    onReduced();
    return undefined;
  }
  const mm = gsap.matchMedia();
  mm.add(
    {
      reduce: "(prefers-reduced-motion: reduce)",
      allow: "(prefers-reduced-motion: no-preference)",
    },
    (context) => {
      if (context.conditions?.reduce) {
        onReduced();
      } else {
        animate();
      }
    },
  );
  return () => mm.revert();
}

export function useQuinciEntrance(
  scopeRef: RefObject<HTMLElement | null>,
  selector: string,
  deps: DependencyList = [],
  options: { motionPref?: MotionPreference; y?: number; duration?: number } = {},
) {
  const { motionPref = "system", y = 8, duration = QUINCI_DURATION.panel } = options;

  useGSAP(
    () => {
      const root = scopeRef.current;
      if (!root) return;
      const targets = selector ? root.querySelectorAll(selector) : [root];
      if (!targets || targets.length === 0) return;

      return safeGsapMatchMedia(
        motionPref,
        () => {
          gsap.fromTo(
            targets,
            { opacity: 0, y },
            {
              opacity: 1,
              y: 0,
              duration,
              ease: QUINCI_EASE.out,
              clearProps: "transform,opacity",
              overwrite: "auto",
            },
          );
        },
        () => {
          gsap.set(targets, { opacity: 1, y: 0, clearProps: "transform,opacity" });
        },
      );
    },
    { scope: scopeRef, dependencies: [...deps, motionPref] },
  );
}

export function useQuinciStagger(
  scopeRef: RefObject<HTMLElement | null>,
  selector: string,
  deps: DependencyList = [],
  options: { motionPref?: MotionPreference; y?: number; stagger?: number; duration?: number } = {},
) {
  const {
    motionPref = "system",
    y = 8,
    stagger = QUINCI_DURATION.staggerStep,
    duration = QUINCI_DURATION.staggerItem,
  } = options;

  useGSAP(
    () => {
      const root = scopeRef.current;
      if (!root) return;
      const targets = root.querySelectorAll(selector);
      if (!targets || targets.length === 0) return;

      return safeGsapMatchMedia(
        motionPref,
        () => {
          gsap.fromTo(
            targets,
            { opacity: 0, y },
            {
              opacity: 1,
              y: 0,
              duration,
              stagger,
              ease: QUINCI_EASE.out,
              clearProps: "transform,opacity",
              overwrite: "auto",
            },
          );
        },
        () => {
          gsap.set(targets, { opacity: 1, y: 0, clearProps: "transform,opacity" });
        },
      );
    },
    { scope: scopeRef, dependencies: [...deps, motionPref] },
  );
}

export function useQuinciPopoverMotion(
  scopeRef: RefObject<HTMLElement | null>,
  deps: DependencyList = [],
  motionPref: MotionPreference = "system",
) {
  useGSAP(
    () => {
      const el = scopeRef.current;
      if (!el) return;

      return safeGsapMatchMedia(
        motionPref,
        () => {
          gsap.fromTo(
            el,
            { opacity: 0, y: 8, scale: 0.97 },
            {
              opacity: 1,
              y: 0,
              scale: 1,
              duration: QUINCI_DURATION.popover,
              ease: QUINCI_EASE.popover,
              clearProps: "transform,opacity",
              overwrite: "auto",
            },
          );
        },
        () => {
          gsap.set(el, { opacity: 1, y: 0, scale: 1, clearProps: "transform,opacity" });
        },
      );
    },
    { scope: scopeRef, dependencies: [...deps, motionPref] },
  );
}
