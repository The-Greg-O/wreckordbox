import { useCallback, useEffect, useRef, useState } from "react";
import { setConfirmHandler, type ConfirmLabels } from "@/ipc/confirmHost";
import { useTranslation } from "@/i18n";
import styles from "./ConfirmDialog.module.css";

interface Request {
  message: string;
  labels: ConfirmLabels | undefined;
  settle: (answer: boolean) => void;
}

/**
 * Asks the yes/no questions the backend's `confirm` is given, in the app's own
 * window instead of the operating system's. Mounted once; questions asked
 * while one is open wait their turn.
 */
export function ConfirmHost() {
  const t = useTranslation();
  const [queue, setQueue] = useState<readonly Request[]>([]);
  const no = useRef<HTMLButtonElement>(null);
  const current = queue[0];

  useEffect(() => setConfirmHandler((message, labels) => new Promise<boolean>((resolve) => {
    setQueue((waiting) => [...waiting, { message, labels, settle: resolve }]);
  })), []);

  const answer = useCallback((yes: boolean) => {
    current?.settle(yes);
    setQueue((waiting) => waiting.slice(1));
  }, [current]);

  // No is the focused button: a question about removing things should not be
  // answered yes by a stray Enter. The focused button is the only one drawn
  // with the outline, so what Enter does is what the dialog shows (round 3
  // of the user tests: Yes wore the accent while No held the focus, and
  // Enter "on" Yes cancelled).
  useEffect(() => { if (current) no.current?.focus(); }, [current]);

  useEffect(() => {
    if (!current) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      answer(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [current, answer]);

  if (!current) return null;
  const title = current.labels?.title ?? "wreckordbox";
  return (
    <div className={styles.backdrop} role="presentation">
      <div className={styles.window} role="alertdialog" aria-modal="true" aria-label={title}
        data-own-activation=""
        onKeyDown={(event) => {
          event.stopPropagation();
          if (event.key === "Escape") { event.preventDefault(); answer(false); return; }
          // Tab and the arrows move between the two buttons and never leave the dialog.
          if (event.key === "Tab" || event.key === "ArrowLeft" || event.key === "ArrowRight") {
            const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>("button")];
            const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
            const back = event.key === "ArrowLeft" || (event.key === "Tab" && event.shiftKey);
            event.preventDefault();
            buttons[(at + (back ? buttons.length - 1 : 1)) % buttons.length]?.focus();
          }
        }}
        aria-describedby="confirm-message">
        <div className={styles.title}>{title}</div>
        <p id="confirm-message" className={styles.message}>{current.message}</p>
        <div className={styles.buttons} data-confirm-buttons="">
          <button ref={no} type="button" className={styles.button} onClick={() => answer(false)}>
            {current.labels?.no ?? t("No")}
          </button>
          <button type="button" className={`${styles.button} ${styles.primary}`} onClick={() => answer(true)}>
            {current.labels?.yes ?? t("Yes")}
          </button>
        </div>
      </div>
    </div>
  );
}
