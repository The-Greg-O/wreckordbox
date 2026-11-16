import { useEffect, useState } from "react";
import { useTranslation } from "@/i18n";
import styles from "./TrackMedia.module.css";

export interface MediaChoice { artwork: boolean; preview: boolean }
export function useMediaColumns(context: "target" | "intake") {
  const key = `rbl.columns.media.${context}`;
  const [choice, setChoice] = useState<MediaChoice>(() => {
    try {
      const raw: unknown = JSON.parse(localStorage.getItem(key) ?? "{}");
      if (!raw || typeof raw !== "object") return { artwork: false, preview: false };
      return { artwork: "artwork" in raw && raw.artwork === true, preview: "preview" in raw && raw.preview === true };
    } catch { return { artwork: false, preview: false }; }
  });
  useEffect(() => { try { localStorage.setItem(key, JSON.stringify(choice)); } catch { /* Session still works. */ } }, [key, choice]);
  return { choice, toggle: (column: keyof MediaChoice) => setChoice((old) => ({ ...old, [column]: !old[column] })) };
}
export function MediaColumns({ choice, toggle }: ReturnType<typeof useMediaColumns>) {
  const t = useTranslation();
  return <details className={styles.menu} data-media-columns>
    <summary aria-label={t("Columns")}>{t("Columns")}</summary>
    <div role="menu" aria-label={t("Columns")} className={styles.options}>
      {([ ["artwork", "Artwork"], ["preview", "Preview waveform"] ] as const).map(([key, label]) =>
        <button key={key} role="menuitemcheckbox" aria-checked={choice[key]} onClick={() => toggle(key)}>
          {choice[key] ? "✓ " : "　"}{t(label)}
        </button>)}
    </div>
  </details>;
}
