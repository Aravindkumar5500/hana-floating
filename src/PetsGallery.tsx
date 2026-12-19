import { useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { PET_CATALOG, getPetEntry, type PetEntry } from "./petCatalog";
import type { PetSettings } from "./settings";

type Props = {
  settings: PetSettings;
  shortcutLabel: string;
  onSelectPet: (petId: string) => void;
  onAddCustomPet: (entry: PetEntry) => void;
  onHideMini: () => void;
};

export default function PetsGallery({ settings, shortcutLabel, onSelectPet, onAddCustomPet, onHideMini }: Props) {
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState("");
  const [newTagline, setNewTagline] = useState("Custom companion");
  const [newAccent, setNewAccent] = useState("#77d4e2");
  const [newModelUrl, setNewModelUrl] = useState("");
  const [status, setStatus] = useState("");

  const allPets = [...PET_CATALOG, ...settings.customPets];
  const active = getPetEntry(settings.activePet, settings.customPets);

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

  return (
    <div className="pets-gallery">
      <div className="pets-topbar">
        <div>
          <h2>Mini &amp; Pets</h2>
          <p>
            Show and focus your pet by pressing <kbd>{shortcutLabel}</kbd>
          </p>
        </div>
        <button type="button" className="subtle-button" onClick={onHideMini}>
          Hide mini
        </button>
      </div>

      <div className="pets-stage">
        <div className="pets-hero" style={{ "--pet-accent": active.accent } as React.CSSProperties}>
          {active.fallbackUrl ? (
            <img src={active.fallbackUrl} alt={active.name} className="pets-hero-img" />
          ) : (
            <div className="pets-hero-none">Mini Bar Only</div>
          )}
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

      <div className="pets-section-head">
        <h3>My pets</h3>
        <div className="pets-section-actions">
          <span className="pets-spec">Blender GLB · ≤ 25k tris · 8 clips</span>
          <button type="button" className="subtle-button" onClick={() => setCreating((v) => !v)}>
            {creating ? "Cancel" : "Create pet"}
          </button>
        </div>
      </div>

      {creating && (
        <form className="create-pet-form" onSubmit={handleCreate}>
          <label>
            Name
            <input value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="e.g. Luna" required />
          </label>
          <label>
            Tagline
            <input value={newTagline} onChange={(e) => setNewTagline(e.target.value)} placeholder="Focus buddy" />
          </label>
          <label>
            Accent
            <input type="color" value={newAccent} onChange={(e) => setNewAccent(e.target.value)} />
          </label>
          <div className="create-pet-actions">
            <button type="button" className="subtle-button" onClick={() => void pickGlb()}>
              {newModelUrl ? "Change .glb" : "Pick .glb (optional)"}
            </button>
            <button type="submit" className="primary-button">Save pet</button>
          </div>
        </form>
      )}

      {status && <p className="inline-status" role="status">{status}</p>}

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
            >
              <div className="pet-card-art">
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
