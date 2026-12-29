import { useEffect, useRef, useState } from "react";
import { useTranslation } from "@/i18n";
import { getBackend } from "@/ipc/client";
import type { Backend, LibraryCopyProgress, LibraryProblem } from "@/ipc/types";
import { errorMessage } from "@/lib/errorMessage";
import { copySize } from "@/lib/libraryCopy";
import styles from "./Welcome.module.css";

/** The first start's question: a rekordbox Library to copy, or none at all. */
export type WelcomeProblem =
  | Extract<LibraryProblem, { kind: "welcome" }>
  | Extract<LibraryProblem, { kind: "missing" }>
  | Extract<LibraryProblem, { kind: "copyMissing" }>;

/**
 * Whether `problem` is one the welcome asks: the first start's, or the
 * chosen copy of the Library gone missing.
 */
export function isWelcome(problem: LibraryProblem): problem is WelcomeProblem {
  return problem.kind === "welcome" || problem.kind === "copyMissing"
    || (problem.kind === "missing" && problem.firstRun === true);
}

type Step =
  | { at: "choose" }
  | { at: "copying"; progress: LibraryCopyProgress | null; cancelling: boolean }
  | { at: "done" };

/**
 * The first start (wbx-689): what wreckordbox is, and which Library to work
 * on. "Make a copy of my Library and start" copies the rekordbox Library
 * (the size and where the copy goes are shown, then its progress) and opens
 * the copy; "Ask Claude" is offered next. "Open my real Library
 * instead" opens it with Library Protection on. With no rekordbox Library,
 * it says so and offers to make one, as the window does without it. When
 * the chosen copy is not there whole, it says so and asks: open the real
 * Library (protected), make a new copy, or quit. Nothing was opened.
 *
 * Nothing else in the window works before this is answered, so Escape does
 * nothing.
 */
export function Welcome({ problem, onCreate, onQuit, onAskClaude, onClose }: {
  problem: WelcomeProblem;
  /** Makes a new, empty Library (no rekordbox Library at all). */
  onCreate: () => Promise<void>;
  onQuit: () => void;
  /** The next step once the copy is open: "Ask Claude". */
  onAskClaude: () => void;
  /** The welcome is done: the Library is opening. */
  onClose: () => void;
}) {
  const t = useTranslation();
  const [step, setStep] = useState<Step>({ at: "choose" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const dialog = useRef<HTMLDialogElement>(null);
  const [backend, setBackend] = useState<Backend | null>(null);
  useEffect(() => {
    void getBackend().then(setBackend);
  }, []);
  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    return () => element?.close();
  }, []);

  const copy = () => {
    if (!backend) return;
    setError("");
    setStep({ at: "copying", progress: null, cancelling: false });
    const stop = backend.onLibraryCopyProgress((progress) => {
      setStep((now) => (now.at === "copying" ? { ...now, progress } : now));
    });
    backend.makeLibraryCopy().then(() => {
      stop();
      setStep({ at: "done" });
    }, (e: unknown) => {
      stop();
      setStep({ at: "choose" });
      setError(errorMessage(e));
    });
  };
  const cancel = () => {
    setStep((now) => (now.at === "copying" ? { ...now, cancelling: true } : now));
    void backend?.cancelLibraryCopy();
  };
  const run = (action: () => Promise<void>, close: boolean) => {
    setBusy(true);
    setError("");
    action().then(() => {
      setBusy(false);
      if (close) onClose();
    }, (e: unknown) => {
      setBusy(false);
      setError(errorMessage(e));
    });
  };

  const intro = <p className={styles.lead}>
    {t("wreckordbox works on your rekordbox Library: sort, tag and prepare your tracks with an assistant, and load them onto a stick.")}
  </p>;

  let body;
  if (problem.kind === "missing") {
    body = <>
      {intro}
      <p className={styles.text}>{t("There is no rekordbox Library on this computer, so there is nothing to copy.")}</p>
      <p className={styles.text}>{t("Would you like to create a new database?")}</p>
      <p className={styles.path} title={problem.masterDb}>{problem.masterDb}</p>
      <div className={styles.actions}>
        <button type="button" className={styles.primary} disabled={busy} autoFocus
          onClick={() => run(onCreate, true)}>{busy ? t("Creating…") : t("Create")}</button>
        <button type="button" className={styles.quiet} disabled={busy} onClick={onQuit}>{t("Quit")}</button>
      </div>
    </>;
  } else if (problem.kind === "copyMissing" && step.at === "choose") {
    body = <>
      <p className={styles.lead}>{t("The copy of your Library is not there")}</p>
      <p className={styles.text}>{t("wreckordbox was set to work on the copy of your Library, and that copy is missing or incomplete, so nothing was opened. Your real Library was not opened in its place.")}</p>
      <p className={styles.path} title={problem.copyDir}>{problem.copyDir}</p>
      <ul className={styles.points}>
        <li>{t("Open my real Library: it opens with Library Protection on, so nothing in it is changed until you turn Protection off.")}</li>
        <li>{t("Make a new copy: your real Library is copied again. Anything left of the old copy is kept beside it.")}</li>
      </ul>
      {error ? <p className={styles.error} role="alert">{error}</p> : null}
      <div className={styles.actions}>
        <button type="button" className={styles.primary} disabled={busy} autoFocus
          onClick={() => run(async () => { await backend?.openRealLibrary(); }, true)}>
          {t("Open my real Library (protected)")}
        </button>
        <button type="button" className={styles.quiet} disabled={busy} onClick={copy}>{t("Make a new copy")}</button>
        <button type="button" className={styles.quiet} disabled={busy} onClick={onQuit}>{t("Quit")}</button>
      </div>
    </>;
  } else if (step.at === "done") {
    body = <>
      <p className={styles.lead}>{t("Your copy is open. Library Protection is off on it, so you can try things.")}</p>
      <p className={styles.text}>{t("Next: ask Claude to look at it with you. It works on the copy you have open.")}</p>
      <div className={styles.actions}>
        <button type="button" className={styles.primary} autoFocus
          onClick={() => { onClose(); onAskClaude(); }}>{t("Ask Claude")}</button>
        <button type="button" className={styles.quiet} onClick={onClose}>{t("Not now")}</button>
      </div>
    </>;
  } else if (step.at === "copying") {
    const { progress } = step;
    const fraction = progress && progress.totalBytes > 0 ? Math.min(1, progress.copiedBytes / progress.totalBytes) : 0;
    const done = progress ? copySize(progress.copiedBytes) : null;
    const total = progress ? copySize(progress.totalBytes) : null;
    body = <>
      <p className={styles.lead}>{t("Copying your Library…")}</p>
      <div className={styles.bar} role="progressbar" aria-label={t("Copying your Library")}
        aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(fraction * 100)}>
        <span style={{ width: `${fraction * 100}%` }} />
      </div>
      <p className={styles.text} data-testid="welcome-progress">
        {done && total ? t("{done} of {total}", { done, total }) : t("Measuring…")}
      </p>
      <p className={styles.note}>{t("Your real Library is only read. If you cancel, nothing of the copy is kept.")}</p>
      <div className={styles.actions}>
        <button type="button" className={styles.quiet} disabled={step.cancelling} onClick={cancel}>
          {step.cancelling ? t("Cancelling…") : t("Cancel")}
        </button>
      </div>
    </>;
  } else if (problem.kind === "welcome") {
    const size = copySize(problem.sizeBytes);
    const folder = problem.masterDb.replace(/[\\/]master\.db$/, "");
    body = <>
      {intro}
      <p className={styles.text}>{t("To start, wreckordbox can make a copy of your Library and work on that:")}</p>
      <dl className={styles.facts}>
        <dt>{t("Your Library")}</dt>
        <dd title={folder}>{size ? t("{size}, in {folder}", { size, folder }) : folder}</dd>
        <dt>{t("The copy goes to")}</dt>
        <dd title={problem.copyDir}>{problem.copyDir}</dd>
      </dl>
      <ul className={styles.points}>
        <li>{t("Library Protection is off on the copy, so you and an assistant can try things.")}</li>
        <li>{t("Nothing outside the copy is written: your real Library and your audio files stay as they are.")}</li>
        <li>{t("What you do in the copy does not appear in rekordbox.")}</li>
        <li>{t("For Stick loads, use a spare stick.")}</li>
        <li>{t("Quit rekordbox before copying. rekordboxAgent, its helper in the menu bar, can stay open. You can switch to your real Library later in Preferences.")}</li>
      </ul>
      {error ? <p className={styles.error} role="alert">{error}</p> : null}
      <div className={styles.actions}>
        <button type="button" className={styles.primary} disabled={busy} autoFocus onClick={copy}>
          {t("Make a copy of my Library and start")}
        </button>
        <button type="button" className={styles.quiet} disabled={busy}
          onClick={() => run(async () => { await backend?.openRealLibrary(); }, true)}>
          {t("Open my real Library instead (protected)")}
        </button>
      </div>
    </>;
  }

  return (
    <dialog ref={dialog} className={styles.dialog} aria-labelledby="welcome-title" data-testid="welcome"
      onCancel={(event) => event.preventDefault()}
      onKeyDown={(event) => event.stopPropagation()}>
      <h2 id="welcome-title" className={styles.title}>
        {problem.kind === "copyMissing" ? t("Your copy of the Library") : t("Welcome to wreckordbox")}
      </h2>
      {problem.kind === "missing" && error ? <p className={styles.error} role="alert">{error}</p> : null}
      {body}
    </dialog>
  );
}
