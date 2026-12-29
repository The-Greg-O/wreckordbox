/** Synthetic, code-drawn sleeves for browser fixtures; never bundled in production. */
export function mockArtworkUrl(track: string): string {
  const id = Number(track) || 0;
  const hue = id * 47 % 360;
  return `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80" viewBox="0 0 80 80"><rect width="80" height="80" fill="hsl(${hue} 16% 19%)"/><circle cx="${20 + id % 41}" cy="30" r="24" fill="hsl(${hue} 26% 49%)"/><path d="M0 70 L80 ${id % 50} L80 80 L0 80Z" fill="hsl(${(hue + 55) % 360} 20% 65%)"/></svg>`)}`;
}
