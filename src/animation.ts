export type NamedClip = { name: string };
export function findAnimationClip<T extends NamedClip>(clips: T[], requested: string): T | undefined {
  return clips.find((clip) => clip.name === requested || clip.name.endsWith(`|${requested}`) || clip.name.endsWith(`_${requested}`));
}
