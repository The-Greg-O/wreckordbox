# Tokens

The proposed type, colour, spacing and density system. Values shown are the ones used in `screens/mock.html`, drawn with the Tokyo Night theme.

## Relation to upstream

Upstream's `src/styles/tokens.css` measures every size and colour against rekordbox. This design keeps the tokens that describe the music and replaces the ones that describe rekordbox's chrome.

| Kept from upstream (fixed in every theme) | Replaced (follow the Omarchy theme) |
| --- | --- |
| 3Band waveform colours (`--c-wave-*`) | Backgrounds (`--c-black`, `--c-top`, `--c-panel`, `--c-raised`, `--c-button`) |
| Phrase colours (`--c-phrase-*`) | Text (`--c-text`, `--c-text-dim`) |
| Hot cue and pad colours | Accent and selection (`--c-accent`, `--c-select`) |
| Playhead, beat and downbeat markers | Fonts and every size |
| Meter colours | |

Because the layout and sizes change, upstream interface fixes will not cherry-pick into the window (ADR 0007). The canvases that draw waveforms can stay close to upstream.

## Colour roles from the Omarchy theme

Read from the active theme's `colors.toml`; the window re-reads it when the theme changes.

| Role | Theme key | Tokyo Night |
| --- | --- | --- |
| Deepest ground (top bar, status line, waveform wells) | `darker_background` | `#0e0e14` |
| Panel (tree, player, target list) | `dark_background` | `#13141c` |
| Working area | `background` | `#1a1b26` |
| Hairlines, unset pips | `lighter_background` | `#24283b` |
| Selected row | `selection` | `#292e42` |
| Control borders | `muted` | `#414868` |
| Text | `foreground` | `#a9b1d6` |
| Secondary text, labels | `dark_foreground` | `#565f89` |
| Emphasised text | `bright_foreground` | `#c0caf5` |
| Accent (focus, active filter, deck marker) | `accent` | `#7aa2f7` |
| Text and glyphs on an accent fill | derived: whichever of `darker_background` and `bright_foreground` stands out more from the accent, or black or white where neither reaches 4.5:1 | `#0e0e14` |

The active view tab carries a two-colour line (`bright_magenta` to `bright_yellow`); the Stick load display uses the same pair. These are the only gradients.

The active theme's file is `~/.local/state/omarchy/current/theme/colors.toml`. In CSS each role is a `--role-*` custom property (`src/styles/tokens.css`, set by `src/lib/themeRoles.ts`).

### Fallbacks

- **No theme** (no Omarchy, macOS, Windows, the browser mock, or a file without both `background` and `foreground`): every role keeps upstream's colour, so the window looks as upstream's does.
- **A partial file:** a missing role is derived from the file's own `background` and `foreground` (darker grounds towards black; hairline, selection and borders a step towards the foreground; secondary text a step towards the background), never taken from upstream, so two palettes are not mixed. A selection colour too close to the text colour to read is replaced the same way.
- **A light theme:** the roles are the theme's, for the new views. Upstream's layout, until it is removed (wbx-77), keeps its dark grounds and text and takes only the accent and the font, because its icons are drawn for a dark ground; it stays readable, it does not turn light.
- **Lit controls in upstream's layout:** every lit state of the chrome (the AU, Q and MASTER buttons, the active player tab, the open side-rail box, Preferences' selections, the Track Filter's picked rows, tick boxes) is the accent under a theme, with the on-accent colour written on it. Under the pointer a lit control is the accent moved 15% away from its on-accent colour (`--role-accent-hover`, derived in `themeRoles.ts`), so its label stays readable; a greyed ticked box is the accent half over the box's grey; the running metronome's bars are the accent. Without a theme they keep upstream's measured blues.
- **Font:** where fontconfig cannot name a monospace family, upstream's face.

## Skins

A skin is a named, complete set of the colour roles above, with the active view tab's two line colours and three colours for the Theme waveform (`src/lib/skins.ts`). The preference `view.skin` holds the choice; `system`, the default, is no skin: the roles come from the Omarchy theme and the theme file as described above, or from the fallbacks. A named skin replaces every role, whatever the desktop theme is, in every window and at once; the desktop theme goes on being followed underneath and returns when `system` is chosen again. A skin never changes a colour that carries meaning, a face, a size, or the theme file's `waveform` choice.

Skins are chosen in Preferences (View, Color, "Skin", each with a swatch drawn from its own roles) and from the command palette ("Skin: Midnight" and so on).

| Skin | Mood |
| --- | --- |
| Graphite | Refined neutral: cool greys with real steps between the grounds, a mint accent. The baseline. |
| Midnight | Deep navy with an ice-cyan accent; the tab line runs indigo to cyan. |
| Ember | Warm charcoal with a glowing orange accent; the tab line runs orange to amber. |
| Ultraviolet | Near-black with a violet accent and a neon tab line, violet to cyan. |
| Vinyl | The light skin: warm paper, ink text, an oxblood red accent. |
| Booth | True black and white, a lime accent, the largest contrast margins: for a bright or a very dim room. |

| Role | Graphite | Midnight | Ember | Ultraviolet | Vinyl | Booth |
| --- | --- | --- | --- | --- | --- | --- |
| Deepest ground | `#0b0c0e` | `#050916` | `#0e0907` | `#050308` | `#dfd5c0` | `#000000` |
| Panel | `#131518` | `#0a1022` | `#16100c` | `#0b0812` | `#ebe3d2` | `#0d0d0d` |
| Working area | `#1a1d21` | `#0f172e` | `#1d1612` | `#110d1b` | `#f4eee1` | `#000000` |
| Hairlines | `#2a2e34` | `#1b2646` | `#33261f` | `#231b38` | `#d6cab2` | `#333333` |
| Selected row | `#253b3a` | `#1a3760` | `#4a2c1c` | `#301c56` | `#e6bda6` | `#2a3d0c` |
| Control borders | `#4d545e` | `#3a4a80` | `#66503f` | `#52437f` | `#9a8d75` | `#8c8c8c` |
| Text | `#d6dae0` | `#ccd6f6` | `#eaddd0` | `#dcd3f0` | `#221d17` | `#ffffff` |
| Secondary text | `#9aa2ad` | `#95a2d3` | `#b5a08c` | `#9787ba` | `#5a5143` | `#c8c8c8` |
| Emphasised text | `#f5f7fa` | `#eef3ff` | `#fff6ea` | `#faf5ff` | `#0e0b08` | `#ffffff` |
| Accent | `#62e3c9` | `#a5f3fc` | `#ff6a2b` | `#c04bff` | `#b3261e` | `#c6ff00` |
| On accent | `#0b0c0e` | `#050916` | `#0e0907` | `#050308` | `#fff8ec` | `#000000` |
| Tab line, from | `#62e3c9` | `#5b7cfa` | `#ff6a2b` | `#c04bff` | `#b3261e` | `#c6ff00` |
| Tab line, to | `#d6dae0` | `#a5f3fc` | `#ffc247` | `#4df3ff` | `#8a5a00` | `#ffffff` |
| Theme waveform (low, mid, high) | `#5f7186` `#62e3c9` `#f5f7fa` | `#3d5bd9` `#58c7f3` `#e3fbff` | `#b23a1c` `#ffb347` `#fff1d6` | `#6d2fe0` `#d65cff` `#f6e4ff` | `#b3261e` `#e0a458` `#f4eee1` | `#737373` `#c6ff00` `#ffffff` |

### The contrast rule

Every skin keeps these, and `src/lib/skins.test.ts` computes them from the tables, so a new or edited skin cannot fall short (ratios are WCAG 2 contrast):

- Text and emphasised text at least 7:1 on the deepest ground, the panel and the working area; text at least 7:1 on a selected row.
- Secondary text at least 4.5:1 on each of those and on a selected row.
- A selected row at least 1.25:1 against the panel and the working area; the accent (focus ring, lit glyphs) at least 3:1 on every ground and on a selected row; the on-accent colour at least 4.5:1 on the accent.
- Hairlines between 1.12:1 and 2.2:1 against the panel and the working area (visible, but quiet); control borders at least 2:1 on the working area and fainter than text.
- The accent at least ΔE 15 (CIE76) from every Prep colour, Energy colour, key light, hot cue colour, the Mutant magenta and the tag hues, so it is never read as one of them.
- Both ends of the tab line at least 3:1 on the top bar; each Theme waveform band at least 3:1 on a black well, with low, mid and high at least ΔE 20 apart.
- The table's own values need no lifting by `legibleRoles` (the light skin included): what is drawn is what is written here.
- Booth: the working area is `#000000`, text at least 15:1 and secondary text at least 9:1 on it.

Measured: text on the working area is 12.1 (Graphite), 12.3, 13.4, 13.3, 14.5 and 21.0 (Booth); the least secondary-text ratio on any ground is 4.6, 4.8, 5.0, 4.6, 4.5 and 7.1. `e2e/skins.spec.ts` also audits every view under every skin with `lightAudit.ts`: each visible text and icon against the ground actually painted behind it.

### What a skin adds to the shell

While a skin is chosen the root element carries `data-skin="<id>"`, and a few rules keyed on it draw the shell's finer points (`src/styles/shell-skin.css`, and `:root[data-skin]` rules in the shell's stylesheets). They are made from role tokens only, apply to every skin, and change no size:

- The fixed dark-design chrome the shell's parts still use takes the role that does its job: fields are wells on the deepest ground, placeholders and unlit icons the secondary ink, scrollbars, outlines, menus and the window's title strip the skin's.
- The frame's areas are parted by hairlines; the player strip's lower edge is the hairline warmed by the accent; the active view tab is lit from its line.
- A selected row carries a fine accent-tinted line above and below its fill; a row under the pointer is a quiet tint of the selection; the selected place in the tree is written in the emphasised ink.
- Native tick boxes are tinted with the accent.

With `system` none of this applies and the window is drawn exactly as before skins. Under the light skin, waveform wells stay dark and meaning colours get their edges, as for any light theme. Upstream's layout, until it is removed, takes a skin as it takes a desktop theme: the roles for a dark skin, only the accent and face for the light one.

## Fixed colours (meaning, not theme)

- **Prep colour:** rekordbox's own label colours, shown as a 3 px stripe at the row's left edge.
- **Energy:** five pips coloured by level, cool to hot (1 blue, 2 cyan, 3 green, 4 orange, 5 red). Unset pips are a fixed slate (`--c-energy-0`). In upstream's layout, until it is removed, Energy is five stars in the same colours: lit stars in the track's level colour, unlit ones in the unset colour, never the theme's text colour.
- **Key lights:** green fill (`--c-key-match: #9ece6a`) with `=` for a key that mixes with the loaded track; yellow fill (`--c-key-boost: #e0af68`) with `↑` for an energy-boost move; no fill otherwise. Lit text and marks use `--c-key-text: #0e0e14`. These fixed component tokens do not follow theme roles. Each lit badge names the key and relationship for assistive technology.
- **Tag dimensions:** one hue per dimension for set tags; an unset tag is outlined in the hairline colour; a suggested tag has a dashed yellow outline.
- **Warnings:** what needs the DJ's attention (a missing value, a blocked edit, a failed write, a suggested tag's outline) is `--role-warn`: the key lights' amber (`#e0af68`) on a dark ground and a darker amber (`#7a4f00`) on a light one, in every theme and skin. It is never the tab line's colour, which a skin may set to the text colour.
- **Mutant:** magenta badge and banner. Magenta is used for nothing else in a list.
- **Waveform themes:** 3Band (upstream's measured colours, the default), RGB, Blue, and Theme (drawn from the Omarchy theme's blue, magenta and bright foreground, or from the skin's own three colours). Cue, playhead and phrase colours do not change with the waveform theme.

## Type

- One family: the Omarchy system monospace font (JetBrains Mono Nerd Font unless the DJ changes it), read from the system, not bundled.
- Sizes at 100% scale: 12 px for lists and controls, 13 px bold for a list's title, 10.5 px uppercase with 0.08 em tracking for labels and column headings, 11 px for the status line.
- Numbers are tabular everywhere.

## Density and spacing

- List row: 24 px. Column heading row: 22 px. Set plan transition line: 19 px. Intake queue row: three lines, about 58 px.
- Top bar 30 px, compact player about 58 px including the phrase strip, status line 22 px.
- Tree 186 px wide; compact target list 336 px wide.
- Spacing steps: 2, 4, 6, 8, 10, 14 px. Corners 2 px. Borders 1 px.
- All of it multiplies by the whole-interface scale. Canvases redraw at device resolution at every scale.

## Breakpoints

By the window's own width, not the screen's: at 800 px and below the tree, the second list, and the artist, MyTags and date-added columns give way and the tag grid goes from three columns to two.
