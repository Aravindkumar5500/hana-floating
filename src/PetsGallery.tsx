import { useCallback, useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { Box, Cpu, ExternalLink, EyeOff, Plus, Sparkles, Upload, X } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { gsap, prefersReducedMotion, useQuinciStagger } from "@/lib/motion";
import type { McpServerView } from "./mcpClient";
import PetCanvas from "./PetCanvas";
import { PET_CATALOG, getPetEntry, type PetEntry } from "./petCatalog";
import type { PetState } from "./petState";
import type { PetSettings } from "./settings";

type Props = {
  settings: PetSettings;
  shortcutLabel: string;
  onSelectPet: (petId: string) => void;
  onAddCustomPet: (entry: PetEntry) => void;
  onHideMini: () => void;
  blenderMcpState?: McpServerView["state"] | "unconfigured";
  blenderInstalled?: boolean;
  onOpenConnections?: () => void;
};

function canMount3DPreview(): boolean {
  if (typeof window === "undefined") return false;
  if (typeof window.ResizeObserver !== "function") return false;
  if (typeof window.matchMedia !== "function") return false;
  if (typeof navigator !== "undefined" && /jsdom/i.test(navigator.userAgent)) return false;
  try {
    const canvas = document.createElement("canvas");
    return Boolean(canvas.getContext("webgl2") || canvas.getContext("webgl"));
  } catch {
    return false;
  }
}

function blenderStatusMeta(state?: McpServerView["state"] | "unconfigured"): {
  label: string;
  variant: "success" | "warning" | "destructive" | "secondary";
} {
  switch (state) {
    case "connected":
      return { label: "MCP Connected", variant: "success" };
    case "error":
      return { label: "MCP Error", variant: "destructive" };
    case "disconnected":
      return { label: "MCP Disconnected", variant: "warning" };
    default:
      return { label: "MCP Unconfigured", variant: "secondary" };
  }
}

export default function PetsGallery({
  settings,
  shortcutLabel,
  onSelectPet,
  onAddCustomPet,
  onHideMini,
  blenderMcpState = "unconfigured",
  blenderInstalled = false,
  onOpenConnections,
}: Props) {
  const containerRef = useRef<HTMLDivElement>(null);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");
  const [newTagline, setNewTagline] = useState("Custom companion");
  const [newAccent, setNewAccent] = useState("#4F46E5");
  const [newModelUrl, setNewModelUrl] = useState("");
  const [status, setStatus] = useState("");
  const [previewState, setPreviewState] = useState<PetState>("loading");
  const [supports3D] = useState(() => canMount3DPreview());

  const allPets = [...PET_CATALOG, ...settings.customPets];
  const active = getPetEntry(settings.activePet, settings.customPets);
  const blenderMeta = blenderStatusMeta(blenderMcpState);

  useQuinciStagger(containerRef, ".pet-card", [allPets.length], { motionPref: settings.motion });

  useEffect(() => {
    setPreviewState(active.modelUrl ? "loading" : "idle");
  }, [active.id, active.modelUrl]);

  const handlePreviewState = useCallback((next: PetState) => {
    setPreviewState(next);
  }, []);

  const handleCardHover = (el: HTMLButtonElement | null, activeHover: boolean) => {
    if (!el || prefersReducedMotion(settings.motion)) return;
    gsap.to(el, {
      y: activeHover ? -3 : 0,
      duration: 0.16,
      ease: "power2.out",
      overwrite: "auto",
    });
  };

  const pickGlb = async () => {
    if (!("__TAURI_INTERNALS__" in window)) {
      setStatus("GLB file picker works in the desktop Tauri app.");
      return;
    }
    const picked = await open({
      multiple: false,
      title: "Select a custom GLB pet model",
      filters: [{ name: "glTF Binary", extensions: ["glb"] }],
    });
    if (typeof picked === "string") {
      setNewModelUrl(picked);
      setStatus("Loaded model path. Click Save pet to add it to your shelf.");
    }
  };

  const handleCreate = (e: React.FormEvent) => {
    e.preventDefault();
    const cleanName = newName.trim();
    if (!cleanName) return;
    const id = `custom-${cleanName.toLowerCase().replace(/[^a-z0-9]+/g, "-")}-${Date.now().toString(36)}`;
    const entry: PetEntry = {
      id,
      name: cleanName,
      tagline: newTagline.trim() || "Custom companion",
      description: newModelUrl
        ? `Custom GLB model (${newModelUrl.split(/[\\/]/).pop()}).`
        : "Custom mini mascot using Mochi’s 3D rig and your accent color.",
      modelUrl: newModelUrl ? convertFileSrc(newModelUrl) : "/models/pets/mochi.glb",
      fallbackUrl: "/models/pets/mochi-fallback.png",
      accent: newAccent,
      emoji: "✦",
      isCustom: true,
    };
    onAddCustomPet(entry);
    onSelectPet(entry.id);
    setCreating(false);
    setNewName("");
    setNewModelUrl("");
    setStatus(`Added “${entry.name}” to My pets.`);
  };

  const showLiveCanvas = Boolean(active.modelUrl) && supports3D && previewState !== "fallback";

  return (
    <div ref={containerRef} className="pets-gallery">
      <div className="pets-topbar">
        <div>
          <h2>Mini &amp; Pets</h2>
          <p>
            Show and focus your pet by pressing <kbd>{shortcutLabel}</kbd>
          </p>
        </div>
        <Button type="button" variant="subtle" onClick={onHideMini}>
          <EyeOff className="h-3.5 w-3.5" aria-hidden="true" />
          Hide mini
        </Button>
      </div>

      <div
        className="pets-stage relative overflow-hidden"
        style={{ "--pet-accent": active.accent } as React.CSSProperties}
      >
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-0 opacity-80"
          style={{
            background: `radial-gradient(circle at 50% 34%, color-mix(in srgb, ${active.accent} 22%, transparent), transparent 62%)`,
          }}
        />
        <div className="pets-hero relative z-10 w-full">
          <div className="flex w-full items-center justify-between px-1">
            <span className="pets-spec inline-flex items-center gap-1.5">
              <Box className="h-3 w-3 text-[var(--q-accent)]" aria-hidden="true" />
              Blender GLB · ≤ 25k tris · 8 clips
            </span>
            <Badge variant="outline" className="text-[10px] font-medium text-[var(--q-ink-secondary)]">
              {active.modelUrl ? (showLiveCanvas ? "Live 3D Stage" : "3D Preview") : "Dock Only"}
            </Badge>
          </div>

          <div className="relative grid h-[156px] w-[164px] place-items-center">
            {active.modelUrl ? (
              showLiveCanvas ? (
                <div className="h-[152px] w-[152px]">
                  <PetCanvas
                    petId={active.id}
                    customPets={settings.customPets}
                    state={previewState}
                    motion={settings.motion}
                    onState={handlePreviewState}
                  />
                </div>
              ) : active.fallbackUrl ? (
                <img src={active.fallbackUrl} alt={active.name} className="pets-hero-img" />
              ) : null
            ) : (
              <div className="pets-hero-none">Mini Bar Only</div>
            )}
          </div>

          <div className="capsule-dock is-preview" aria-hidden="true">
            <span>✎</span>
            <span>|ı|</span>
            <span>⌄</span>
          </div>
          <small className="pets-hero-meta">
            Active: <strong>{active.name}</strong> · {active.tagline}
          </small>
        </div>
      </div>

      <Card className="flex flex-wrap items-center justify-between gap-3 border-[var(--q-border)] bg-[var(--q-bg-surface)] px-4 py-3 shadow-[var(--q-shadow-xs)]">
        <div className="flex min-w-0 flex-1 items-center gap-3">
          <span className="grid h-8 w-8 shrink-0 place-items-center rounded-lg bg-[var(--q-accent-soft)] text-[var(--q-accent)]">
            <Cpu className="h-4 w-4" aria-hidden="true" />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <strong className="text-xs font-semibold text-[var(--q-ink-primary)]">Blender 3D Pipeline</strong>
              <Badge variant={blenderInstalled ? "success" : "secondary"}>
                {blenderInstalled ? "Blender Detected" : "Local GLB Ready"}
              </Badge>
              <Badge variant={blenderMeta.variant}>{blenderMeta.label}</Badge>
            </div>
            <p className="m-0 mt-0.5 text-[11px] text-[var(--q-ink-secondary)]">
              Import custom Blender-exported <code>.glb</code> mascots below or manage the Blender MCP bridge in Connections &amp; AI.
            </p>
          </div>
        </div>
        {onOpenConnections && (
          <Button type="button" variant="subtle" size="sm" onClick={() => onOpenConnections?.()}>
            <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
            Configure Blender MCP
          </Button>
        )}
      </Card>

      <div className="pets-section-head">
        <h3>My pets</h3>
        <div className="pets-section-actions">
          <Button type="button" variant="subtle" size="sm" onClick={() => setCreating((v) => !v)}>
            {creating ? (
              <>
                <X className="h-3.5 w-3.5" aria-hidden="true" />
                Cancel
              </>
            ) : (
              <>
                <Plus className="h-3.5 w-3.5" aria-hidden="true" />
                Create pet
              </>
            )}
          </Button>
        </div>
      </div>

      {creating && (
        <form className="create-pet-form" onSubmit={handleCreate}>
          <label>
            Name
            <Input value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="e.g. Luna" required />
          </label>
          <label>
            Tagline
            <Input value={newTagline} onChange={(e) => setNewTagline(e.target.value)} placeholder="Focus buddy" />
          </label>
          <label>
            Accent
            <input type="color" value={newAccent} onChange={(e) => setNewAccent(e.target.value)} />
          </label>
          <div className="create-pet-actions">
            <Button type="button" variant="subtle" onClick={() => void pickGlb()}>
              <Upload className="h-3.5 w-3.5" aria-hidden="true" />
              {newModelUrl ? "Change .glb" : "Pick .glb (optional)"}
            </Button>
            <Button type="submit">
              <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
              Save pet
            </Button>
          </div>
        </form>
      )}

      {status && (
        <p className="inline-status" role="status">
          {status}
        </p>
      )}

      <div className="pets-grid" role="group" aria-label="Available pets">
        {allPets.map((pet) => {
          const selected = active.id === pet.id;
          return (
            <button
              key={pet.id}
              type="button"
              aria-pressed={selected}
              className={`pet-card ${selected ? "selected" : ""}`}
              style={{ "--pet-accent": pet.accent } as React.CSSProperties}
              onClick={() => onSelectPet(pet.id)}
              onMouseEnter={(e) => handleCardHover(e.currentTarget, true)}
              onMouseLeave={(e) => handleCardHover(e.currentTarget, false)}
            >
              <div
                className="pet-card-art rounded-xl"
                style={{
                  background: `radial-gradient(circle at 50% 50%, color-mix(in srgb, ${pet.accent} 14%, transparent), transparent 72%)`,
                }}
              >
                {pet.fallbackUrl ? (
                  <img src={pet.fallbackUrl} alt={pet.name} />
                ) : (
                  <div className="capsule-dock is-mini" aria-hidden="true">
                    <span>✎</span>
                    <span>|ı|</span>
                    <span>⌄</span>
                  </div>
                )}
              </div>
              <strong>{pet.name}</strong>
              <p>{pet.description}</p>
              {selected && <span className="pet-card-badge">Active</span>}
            </button>
          );
        })}
      </div>
    </div>
  );
}
