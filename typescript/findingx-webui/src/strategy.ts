export type Profile = "powersave" | "balance" | "performance" | "gaming" | "fast";

export interface StrategyOverride {
  PROFILE?: Profile;
  LEVEL?: 1 | 2 | 3 | 4;
  TARGET_FPS?: number;
  ENABLE_GPU_POLICY?: 0 | 1;
  SCENE_AUTO?: 0 | 1;
}

export function validateStrategy(input: StrategyOverride): string[] {
  const errors: string[] = [];
  if (input.LEVEL !== undefined && ![1, 2, 3, 4].includes(input.LEVEL)) {
    errors.push("LEVEL must be 1..4");
  }
  if (input.TARGET_FPS !== undefined && (input.TARGET_FPS < 0 || input.TARGET_FPS > 240)) {
    errors.push("TARGET_FPS must be 0..240");
  }
  return errors;
}

export function serializeStrategy(input: StrategyOverride): string {
  const errors = validateStrategy(input);
  if (errors.length) throw new Error(errors.join("; "));
  return Object.entries(input)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}
