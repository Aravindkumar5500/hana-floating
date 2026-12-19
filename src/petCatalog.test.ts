import { describe, expect, it } from "vitest";
import { PET_CATALOG, DEFAULT_PET_ID, getPetEntry, isBuiltinPetId } from "./petCatalog";

describe("pet catalog", () => {
  it("defaults to mochi with 5 builtin entries including none", () => {
    expect(DEFAULT_PET_ID).toBe("mochi");
    expect(PET_CATALOG.map((p) => p.id)).toEqual(["none", "mochi", "pip", "pebble", "spark"]);
    expect(getPetEntry("none").modelUrl).toBeNull();
    expect(getPetEntry("mochi").modelUrl).toBe("/models/pets/mochi.glb");
  });

  it("falls back to mochi for unknown IDs and finds custom pets", () => {
    expect(getPetEntry("missing-id").id).toBe("mochi");
    expect(isBuiltinPetId("pip")).toBe(true);
    expect(isBuiltinPetId("custom-luna")).toBe(false);
    const custom = {
      id: "custom-luna",
      name: "Luna",
      tagline: "Night buddy",
      description: "Custom",
      modelUrl: "/models/pets/mochi.glb",
      fallbackUrl: "/models/pets/mochi-fallback.png",
      accent: "#a78bfa",
      emoji: "✦",
      isCustom: true,
    };
    expect(getPetEntry("custom-luna", [custom]).name).toBe("Luna");
  });
});
