import type { Recipe } from "./setPlan";

/** A centred time window, clipped at each track's edges; never blends adjacent tracks. */
export function smoothIntensity(values: readonly number[], stepSeconds = 1): number[] {
  const window = Math.max(1, Math.round(20 / stepSeconds));
  const before = Math.floor((window - 1) / 2), after = Math.floor(window / 2);
  const sums = [0];
  for (const v of values) sums.push(sums[sums.length - 1]! + v);
  return values.map((_, i) => {
    const start = Math.max(0, i - before), end = Math.min(values.length, i + after + 1);
    return (sums[end]! - sums[start]!) / (end - start);
  });
}

export function meanScale(values: readonly (number | null | undefined)[]) {
  const known = values.filter((v): v is number => v != null && Number.isFinite(v));
  if (!known.length) return { low: 0, high: 1 };
  return {
    low: Math.max(0, Math.floor((Math.min(...known) - 0.02) * 20) / 20),
    high: Math.min(1, Math.ceil((Math.max(...known) + 0.02) * 20) / 20),
  };
}

export function recipeTarget(shape: NonNullable<Recipe["intensity"]>["shape"], at: number): number | null {
  if (!shape?.length) return null;
  const points = [...shape].sort((a, b) => a.at - b.at);
  if (at <= points[0]!.at) return points[0]!.intensity;
  for (let i = 1; i < points.length; i++) {
    const a = points[i - 1]!, b = points[i]!;
    if (at <= b.at) return a.intensity + (b.intensity - a.intensity) * (at - a.at) / (b.at - a.at);
  }
  return points.at(-1)!.intensity;
}
