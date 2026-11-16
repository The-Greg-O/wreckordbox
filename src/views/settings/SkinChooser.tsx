/**
 * Preferences > View > Color > Skin (wbx-k5r): the window's skin, each with
 * a small swatch drawn from its own roles (`lib/skins.ts`), applied the
 * moment it is chosen (`followTheme` hears the stored preference change in
 * every window). Native radios underneath, so the arrow keys move as in any
 * radio group.
 */
import { useId, type CSSProperties } from "react";

import { useTranslation } from "@/i18n";
import { SKIN_CHOICES, SKINS, type SkinChoice } from "@/lib/skins";
import styles from "./SkinChooser.module.css";

/** What `system` is called, and what it does. */
export const SYSTEM_SKIN = { name: "System", mood: "Follows the desktop theme" };

const described = (choice: SkinChoice) => (choice === "system" ? SYSTEM_SKIN : SKINS[choice]);

/** A skin's roles as the swatch's own custom properties. */
function swatchColours(choice: SkinChoice): CSSProperties | undefined {
  if (choice === "system") return undefined;
  const { roles } = SKINS[choice];
  return {
    "--sw-ground": roles.ground, "--sw-panel": roles.panel, "--sw-working": roles.working,
    "--sw-hairline": roles.hairline, "--sw-selection": roles.selection, "--sw-text": roles.text,
    "--sw-dim": roles.textDim, "--sw-accent": roles.accent, "--sw-from": roles.tabFrom, "--sw-to": roles.tabTo,
  } as CSSProperties;
}

export function SkinChooser({ value, onChange }: { value: SkinChoice; onChange: (skin: SkinChoice) => void }) {
  const t = useTranslation();
  const name = useId();
  return (
    <div role="radiogroup" aria-label={t("Skin")} className={styles.skins} data-own-activation="">
      {SKIN_CHOICES.map((choice) => {
        const { name: label, mood } = described(choice);
        return (
          <label key={choice} className={styles.skin} data-skin-choice={choice} data-checked={value === choice || undefined}>
            <input
              type="radio"
              className={styles.input}
              name={name}
              value={choice}
              checked={value === choice}
              aria-label={t(label)}
              onChange={() => onChange(choice)}
            />
            {/* A miniature of the frame: top bar with the tab line, tree, list with a selected row. */}
            <span className={styles.swatch} data-system={choice === "system" || undefined} style={swatchColours(choice)} aria-hidden>
              <i className={styles.bar} />
              <i className={styles.tree} />
              <i className={styles.list}><b /><b /><b data-selected="" /><b /></i>
            </span>
            <span className={styles.words}>
              <span className={styles.name}>{t(label)}</span>
              <span className={styles.mood}>{t(mood)}</span>
            </span>
          </label>
        );
      })}
    </div>
  );
}
