import { useState } from "react";

import { useTranslation } from "@/i18n";
import { getBackend } from "@/ipc/client";
import { errorMessage } from "@/lib/errorMessage";
import type { IntakeColours } from "@/lib/intakeEdits";
import styles from "./IntakeBeforeCopy.module.css";

/**
 * The tracks the Library already held when wreckordbox first copied it: a
 * collection prepared in rekordbox is not work waiting to be done, so they
 * are set aside from Intake. Says how many, and takes them in or out.
 */
export function IntakeBeforeCopy({ setAside, broughtIn, colours }: { setAside: number; broughtIn: number; colours: IntakeColours | null }) {
  const t = useTranslation();
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  const count = setAside || broughtIn;
  if (count === 0) return null;
  const include = async (wanted: boolean) => {
    setSaving(true);
    setFailed(null);
    try {
      await (await getBackend()).intakeConfigure(colours?.clean?.id ?? 0, colours?.problem?.id ?? 0, wanted);
    } catch (error) {
      setFailed(errorMessage(error));
    } finally {
      setSaving(false);
    }
  };
  const tracks = t("{count} tracks you already had", { count: count.toLocaleString("en-US") });
  return (
    <div className={styles.line} data-testid="intake-before-copy">
      <span>{tracks} {setAside > 0 ? t("are set aside.") : t("are in Intake.")}</span>
      <button type="button" className={styles.change} disabled={saving || colours === null} onClick={() => { void include(setAside > 0); }}>
        {setAside > 0 ? t("Prepare them too") : t("Set them aside")}
      </button>
      {failed !== null ? <span role="alert" className={styles.failed}>{failed}</span> : null}
    </div>
  );
}
