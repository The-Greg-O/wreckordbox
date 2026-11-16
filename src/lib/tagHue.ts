/** Stable dimension colour, shared by Intake rules and the Library's dots.
 * Theme roles keep these marks legible when a skin changes. */
export function tagHue(dimension: string): string {
  let hash = 0;
  for (const letter of dimension) hash = (hash * 31 + letter.charCodeAt(0)) >>> 0;
  return [
    "var(--role-accent)", "var(--role-tab-from)", "var(--role-tab-to)",
    "color-mix(in srgb, var(--role-accent) 65%, var(--role-text-bright))",
    "color-mix(in srgb, var(--role-tab-from) 65%, var(--role-text-bright))",
    "color-mix(in srgb, var(--role-tab-to) 65%, var(--role-text-bright))",
  ][hash % 6]!;
}
