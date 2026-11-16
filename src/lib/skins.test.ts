/**
 * Skins (wbx-k5r): every skin's own colours must stay readable, and its
 * accent must stay apart from the colours that carry meaning. Computed from
 * the skin tables, so a new or edited skin cannot regress them.
 */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

import { contrastRatio, legibleRoles } from "./legibleRoles";
import { SKIN_IDS, SKINS, skinned, type SkinId } from "./skins";
import { applyTheme, themeProperties, type Theme } from "./themeRoles";
import { themeWave, legibleOn, hexRgb, contrastRatio as rgbContrast } from "./waveTheme";

const tokens = readFileSync("src/styles/tokens.css", "utf8");
const token = (name: string): string => {
  const found = new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})`).exec(tokens);
  if (!found) throw new Error(`no ${name} in tokens.css`);
  return found[1]!.toLowerCase();
};

/** The fixed colours a skin's accent must not be mistaken for: Prep, Energy, key lights, hot cues, the Mutant magenta. */
const MEANING: Record<string, string> = {
  ...Object.fromEntries(["pink", "red", "orange", "yellow", "green", "aqua", "blue", "purple"].map((n) => [`prep ${n}`, token(`--c-comment-${n}`)])),
  ...Object.fromEntries([1, 2, 3, 4, 5].map((n) => [`energy ${n}`, token(`--c-energy-${n}`)])),
  ...Object.fromEntries(["hot", "teal", "orange", "blue", "yellow", "pink", "aqua", "lime", "purple"].map((n) => [`cue ${n}`, token(`--c-cue-${n}`)])),
  "key match": "#9ece6a",
  "key boost": "#e0af68",
  // The Mutant badge's magenta and the tag dimensions' hues (docs/design/screens/mock.html, IntakeTagPanel.module.css).
  mutant: "#bb9af7",
  "tag sky": "#7dcfff",
};

/** CIE L*a*b* (D65) of `#rrggbb`. */
function lab(hex: string): [number, number, number] {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const c = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  const f = (t: number) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116);
  const x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
  const y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
  const z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}
/** How far apart two colours look (CIE76 ΔE): about 2 is just noticeable, 15 and over is plainly another colour. */
function apart(one: string, other: string): number {
  const [a, b] = [lab(one), lab(other)];
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
}

/** The rule every skin keeps (docs/design/tokens.md, Skins). */
const RULE = {
  text: 7, // body text on the working area, panels and the deepest ground
  textOnSelection: 7, // body text on a selected row
  textDim: 4.5, // secondary text on every ground
  accent: 3, // focus rings and lit glyphs on every ground
  onAccent: 4.5, // a label on an accent fill
  selection: 1.25, // a selected row against the rows around it
  hairlineLeast: 1.12, // hairlines can be seen...
  hairlineMost: 2.2, // ...but stay quiet
  border: 2, // a control's border against the working area
  meaning: 15, // the accent's distance (ΔE) from every meaning colour
};

describe.each(SKIN_IDS)("the %s skin", (id) => {
  const { roles } = SKINS[id];
  const grounds = [roles.ground, roles.panel, roles.working];

  it("gives every role as a colour", () => {
    for (const [role, value] of Object.entries(roles)) {
      if (role === "mode") continue;
      expect(value, role).toMatch(/^#[0-9a-f]{6}$/);
    }
    for (const band of Object.values(SKINS[id].wave)) expect(band).toMatch(/^#[0-9a-f]{6}$/);
  });

  it("body and emphasised text read at 7:1 on every ground and on a selected row", () => {
    for (const ground of grounds) {
      expect(contrastRatio(roles.text, ground), `text on ${ground}`).toBeGreaterThanOrEqual(RULE.text);
      expect(contrastRatio(roles.textBright, ground), `bright on ${ground}`).toBeGreaterThanOrEqual(RULE.text);
    }
    expect(contrastRatio(roles.text, roles.selection)).toBeGreaterThanOrEqual(RULE.textOnSelection);
  });

  it("secondary text reads at 4.5:1 on every ground and on a selected row", () => {
    for (const ground of [...grounds, roles.selection]) {
      expect(contrastRatio(roles.textDim, ground), `dim on ${ground}`).toBeGreaterThanOrEqual(RULE.textDim);
    }
  });

  it("a selected row and the focus ring are clearly visible", () => {
    for (const ground of [roles.panel, roles.working]) {
      expect(contrastRatio(roles.selection, ground), `selection on ${ground}`).toBeGreaterThanOrEqual(RULE.selection);
    }
    for (const ground of [...grounds, roles.selection]) {
      expect(contrastRatio(roles.accent, ground), `accent on ${ground}`).toBeGreaterThanOrEqual(RULE.accent);
    }
    expect(contrastRatio(roles.onAccent, roles.accent)).toBeGreaterThanOrEqual(RULE.onAccent);
  });

  it("hairlines are visible but quiet, and control borders plainer", () => {
    for (const ground of [roles.panel, roles.working]) {
      const hairline = contrastRatio(roles.hairline, ground);
      expect(hairline, `hairline on ${ground}`).toBeGreaterThanOrEqual(RULE.hairlineLeast);
      expect(hairline, `hairline on ${ground}`).toBeLessThanOrEqual(RULE.hairlineMost);
    }
    expect(contrastRatio(roles.border, roles.working)).toBeGreaterThanOrEqual(RULE.border);
    expect(contrastRatio(roles.border, roles.working)).toBeLessThan(contrastRatio(roles.text, roles.working));
  });

  it("the accent cannot be mistaken for a colour that carries meaning", () => {
    for (const [name, colour] of Object.entries(MEANING)) {
      expect(apart(roles.accent, colour), `accent against ${name} ${colour}`).toBeGreaterThanOrEqual(RULE.meaning);
    }
  });

  it("the tab line's two ends can be seen on the top bar", () => {
    for (const end of [roles.tabFrom, roles.tabTo]) {
      expect(contrastRatio(end, roles.panel), end).toBeGreaterThanOrEqual(3);
    }
  });

  it("needs no lifting to be legible: what is shown is the table's own", () => {
    expect(legibleRoles(roles)).toBe(roles);
    const properties = themeProperties(skinned({ roles: null, font: null }, id));
    expect(properties["--role-working"]).toBe(roles.working);
    expect(properties["--role-text-dim"]).toBe(roles.textDim);
  });

  it("its waveform bands stand out from the well and from each other", () => {
    const wave = themeWave(skinned({ roles: null, font: null }, id));
    const well = hexRgb("#000000");
    for (const band of Object.values(wave)) {
      expect(legibleOn(band, well), band).toBe(band);
      expect(rgbContrast(hexRgb(band), well)).toBeGreaterThanOrEqual(3);
    }
    expect(apart(wave.low, wave.mid)).toBeGreaterThanOrEqual(20);
    expect(apart(wave.mid, wave.high)).toBeGreaterThanOrEqual(20);
  });
});

describe("the skins as a set", () => {
  it("has a light skin, and Booth is the high-contrast one", () => {
    expect(SKIN_IDS.some((id) => SKINS[id].roles.mode === "light")).toBe(true);
    const booth = SKINS.booth.roles;
    expect(booth.working).toBe("#000000");
    expect(contrastRatio(booth.text, booth.working)).toBeGreaterThanOrEqual(15);
    expect(contrastRatio(booth.textDim, booth.working)).toBeGreaterThanOrEqual(9);
  });

  it("each has its own name, and no two share an accent or a working ground", () => {
    const unique = (pick: (id: SkinId) => string) => new Set(SKIN_IDS.map(pick)).size;
    expect(unique((id) => SKINS[id].name)).toBe(SKIN_IDS.length);
    expect(unique((id) => SKINS[id].roles.accent)).toBe(SKIN_IDS.length);
    expect(unique((id) => SKINS[id].roles.working)).toBe(SKIN_IDS.length);
  });
});

describe("skinned", () => {
  const omarchy: Theme = {
    roles: {
      mode: "dark", ground: "#0e0e14", panel: "#13141c", working: "#1a1b26", hairline: "#24283b",
      selection: "#292e42", border: "#414868", text: "#a9b1d6", textDim: "#565f89", textBright: "#c0caf5",
      accent: "#7aa2f7", onAccent: "#0e0e14", tabFrom: "#bb9af7", tabTo: "#ff9e64",
    },
    font: "JetBrainsMono Nerd Font",
    interfaceFontSize: 14,
    waveform: "rgb",
    wave: { low: "#111111", mid: "#222222", high: "#333333" },
    problems: [{ line: 3, message: "unknown key" }],
  };

  it("system leaves the theme exactly as the app shell reported it", () => {
    expect(skinned(omarchy, "system")).toBe(omarchy);
  });

  it("a named skin replaces the roles and the Theme waveform's colours, and keeps the faces, sizes, waveform choice and problems", () => {
    const shown = skinned(omarchy, "midnight");
    expect(shown.roles).toEqual(SKINS.midnight.roles);
    expect(shown.wave).toEqual(SKINS.midnight.wave);
    expect(shown.skin).toBe("midnight");
    expect(shown.font).toBe(omarchy.font);
    expect(shown.interfaceFontSize).toBe(14);
    expect(shown.waveform).toBe("rgb");
    expect(shown.problems).toEqual(omarchy.problems);
  });

  it("applies with no theme at all, marks the root with the skin and its mode, and unmarks it for system", () => {
    const set = new Map<string, string>();
    const attributes = new Map<string, string>();
    const root = {
      style: { setProperty: (n: string, v: string) => void set.set(n, v), removeProperty: (n: string) => void set.delete(n) },
      setAttribute: (n: string, v: string) => void attributes.set(n, v),
      removeAttribute: (n: string) => void attributes.delete(n),
    };
    applyTheme(skinned({ roles: null, font: null }, "vinyl"), root);
    expect(set.get("--role-working")).toBe(SKINS.vinyl.roles.working);
    expect(attributes.get("data-skin")).toBe("vinyl");
    expect(attributes.get("data-theme-mode")).toBe("light");
    // A light skin gives the shell its accent to write with.
    expect(set.get("--role-accent-ink")).toMatch(/^#[0-9a-f]{6}$/);

    applyTheme(skinned({ roles: null, font: null }, "system"), root);
    expect(set.has("--role-working")).toBe(false);
    expect(attributes.has("data-skin")).toBe(false);
    expect(attributes.has("data-theme-mode")).toBe(false);
  });
});
