import { useState } from "react";
import { getBackend } from "@/ipc/client";
import { useTranslation } from "@/i18n";
import { useIntakeColours } from "./useIntakeColours";
import styles from "./IntakeColourSettings.module.css";

/** Shared by Intake and Preferences; the service stores this intent, never browser storage. */
export function IntakeColourSettings() {
  const t = useTranslation();
  const { colours, failed, retry } = useIntakeColours();
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const save = async (done: number, problem: number) => {
    setSaving(true);
    setMessage(null);
    try {
      await (await getBackend()).intakeConfigure(done, problem);
      retry();
      setMessage(t("Intake colour choices saved."));
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally { setSaving(false); }
  };
  return <div className={styles.settings} data-testid="intake-colour-settings" data-own-activation>
    <p>{t("Choose which of your colour labels means done and which means Problem to enable marking tracks; their names stay the same.")}</p>
    {colours ? <div className={styles.choices}>
      {(["done", "problem"] as const).map((meaning) => <label key={meaning}>
        {t(meaning === "done" ? "Done colour" : "Problem colour")}
        <select data-colour-meaning={meaning} aria-label={t(meaning === "done" ? "Done colour" : "Problem colour")} disabled={saving}
          value={(meaning === "done" ? colours.clean : colours.problem)?.id ?? 0}
          onChange={(e) => { void save(meaning === "done" ? Number(e.target.value) : colours.clean?.id ?? 0,
            meaning === "problem" ? Number(e.target.value) : colours.problem?.id ?? 0); }}>
          <option value={0}>{t((meaning === "done" ? colours.clean : colours.problem) === null ? "Choose a colour…" : meaning === "done" ? "Default: Clean" : "Default: Problem")}</option>
          {colours.labels.map((colour) => <option key={colour.id} value={colour.id}>
            {colour.label === colour.colour ? colour.colour : `${colour.label} (${colour.colour})`}
          </option>)}
        </select>
      </label>)}
    </div> : <p>{failed ?? t("Reading the Prep colours…")}{failed ? <button onClick={retry}>{t("Retry")}</button> : null}</p>}
    {message ? <p role="status">{message}</p> : null}
  </div>;
}
