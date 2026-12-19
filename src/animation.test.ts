import { describe, expect, it } from "vitest";
import { findAnimationClip } from "./animation";

describe("GLTF animation lookup", () => {
  const clips = [{ name: "BuddyRoot|Idle" }, { name: "BuddyRoot_Wave" }];
  it("resolves exact and namespaced action names", () => { expect(findAnimationClip(clips, "Idle")?.name).toBe("BuddyRoot|Idle"); expect(findAnimationClip(clips, "Wave")?.name).toBe("BuddyRoot_Wave"); });
  it("handles missing actions without throwing", () => expect(findAnimationClip(clips, "Land")).toBeUndefined());
});
