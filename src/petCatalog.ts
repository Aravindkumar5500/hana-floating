export type BuiltinPetId = "none" | "mochi" | "pip" | "pebble" | "spark";
export type PetId = BuiltinPetId | string;

export type PetEntry = {
  id: PetId;
  name: string;
  tagline: string;
  description: string;
  modelUrl: string | null;
  fallbackUrl: string | null;
  accent: string;
  emoji: string;
  isCustom?: boolean;
};

export const PET_CATALOG: PetEntry[] = [
  {
    id: "none",
    name: "None",
    tagline: "Mini bar only",
    description: "Lightweight floating capsule dock with zero 3D overhead.",
    modelUrl: null,
    fallbackUrl: null,
    accent: "#77d4e2",
    emoji: "◫",
  },
  {
    id: "mochi",
    name: "Mochi",
    tagline: "Cyber-cat companion",
    description: "Curious mint-eyed cat with headphones and a wagging tail.",
    modelUrl: "/models/pets/mochi.glb",
    fallbackUrl: "/models/pets/mochi-fallback.png",
    accent: "#5be7c4",
    emoji: "🐱",
  },
  {
    id: "pip",
    name: "Pip",
    tagline: "Warm fox spirit",
    description: "Cozy apricot fox with oversized ears and a fluffy tipped tail.",
    modelUrl: "/models/pets/pip.glb",
    fallbackUrl: "/models/pets/pip-fallback.png",
    accent: "#ff9d5c",
    emoji: "🦊",
  },
  {
    id: "pebble",
    name: "Pebble",
    tagline: "Desk penguin",
    description: "Calm slate-blue penguin wearing a tiny scarf for deep focus.",
    modelUrl: "/models/pets/pebble.glb",
    fallbackUrl: "/models/pets/pebble-fallback.png",
    accent: "#6ec3f5",
    emoji: "🐧",
  },
  {
    id: "spark",
    name: "Spark",
    tagline: "Mini dragon",
    description: "Playful emerald-teal hatchling with tiny wings and sunny horns.",
    modelUrl: "/models/pets/spark.glb",
    fallbackUrl: "/models/pets/spark-fallback.png",
    accent: "#72e39a",
    emoji: "🐉",
  },
];

export const DEFAULT_PET_ID: BuiltinPetId = "mochi";

export function getPetEntry(id: string | null | undefined, customPets: PetEntry[] = []): PetEntry {
  const all = [...PET_CATALOG, ...customPets];
  return all.find((entry) => entry.id === id) ?? PET_CATALOG[1];
}

export function isBuiltinPetId(id: string): id is BuiltinPetId {
  return PET_CATALOG.some((entry) => entry.id === id);
}
