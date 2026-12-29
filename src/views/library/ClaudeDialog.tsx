import { useCallback, useEffect, useRef, useState } from "react";

import { useTranslation } from "@/i18n";
import { getAssistant, type AssistantStatus } from "@/ipc/assistant";
import { AGENTS, GETTING_STARTED_PAGE, homeShort, openAgent, starterPrompt } from "@/lib/assistant";
import { errorMessage } from "@/lib/errorMessage";
import { useLibraryCopy } from "@/store/libraryCopy";
import { usePreferencesContext } from "@/store/usePreferences";
import styles from "./ClaudeDialog.module.css";
import shared from "./Welcome.module.css";

type ClaudeAgent = "claudeDesktop" | "claude";

const CHOICES: readonly { agent: ClaudeAgent; label: string; says: string }[] = [
  { agent: "claudeDesktop", label: "Claude desktop app", says: "Opens a new session in the app, with your Library connected." },
  { agent: "claude", label: "Claude Code", says: "Opens Claude in a terminal, with your Library connected." },
];

/** What the DJ does in Claude once it opens, in order. */
const STEPS: Record<ClaudeAgent, readonly string[]> = {
  claudeDesktop: [
    "Claude asks whether to use the wreckordbox-assistant folder: say yes.",
    "Your first message is already written: press Send.",
    "Allow the wreckordbox tools when Claude asks to use them.",
  ],
  claude: [
    "Claude asks whether to trust the folder: say yes.",
    "It asks whether to use the wreckordbox server: say yes.",
    "Your first message is sent for you.",
  ],
};

const EXAMPLES: readonly string[] = [
  "Which of my tracks have no genre?",
  "Build a one-hour warm-up from my newest playlist.",
  "Find tracks I have twice.",
];

/**
 * "Ask Claude": from the top bar, and the first start's next step. One
 * click sets up the assistant's folder and opens Claude on it, in the
 * desktop app or a terminal. A folder that already holds other settings is
 * never changed from here: Preferences › Assistant shows what would change.
 */
export function ClaudeDialog({ protectedLibrary, onPreferences, onClose }: {
  protectedLibrary: boolean;
  onPreferences: () => void;
  onClose: () => void;
}) {
  const t = useTranslation();
  const { preferences, update } = usePreferencesContext();
  const prefs = preferences.assistant;
  const onCopy = useLibraryCopy()?.copyOpen ?? false;
  const dialog = useRef<HTMLDialogElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const [found, setFound] = useState<Partial<Record<ClaudeAgent, AssistantStatus>>>({});
  const [busy, setBusy] = useState<ClaudeAgent | null>(null);
  const [opened, setOpened] = useState<ClaudeAgent | null>(null);
  const [problem, setProblem] = useState<{ text: string; review: boolean } | null>(null);
  const { folder } = prefs;

  useEffect(() => {
    const element = dialog.current;
    element?.showModal();
    // Not on "more options", the first button ready while the apps are looked for.
    title.current?.focus();
    return () => element?.close();
  }, []);
  const look = useCallback((fresh: boolean) => {
    setProblem(null);
    for (const { agent } of CHOICES) {
      getAssistant().status({ agent, customCommand: "", folder, fresh })
        .then((status) => setFound((now) => ({ ...now, [agent]: status })), (error: unknown) => setProblem({ text: errorMessage(error), review: false }));
    }
  }, [folder]);
  useEffect(() => look(false), [look]);

  const open = async (agent: ClaudeAgent) => {
    setBusy(agent);
    setProblem(null);
    try {
      const chosen = { ...prefs, agent };
      const blocked = await openAgent(getAssistant(), chosen, starterPrompt(chosen));
      if (blocked === null) {
        update("assistant", { agent });
        setOpened(agent);
      } else {
        if (blocked.review) update("assistant", { agent });
        setProblem(blocked);
      }
    } catch (error) {
      setProblem({ text: errorMessage(error), review: false });
    } finally {
      setBusy(null);
    }
  };

  const status = found.claudeDesktop ?? found.claude;
  const home = status?.defaultFolder?.replace(/\/[^/]*$/, "") ?? null;
  const noneFound = CHOICES.every(({ agent }) => found[agent] !== undefined && found[agent]?.agentPath === null);

  return (
    <dialog ref={dialog} className={shared.dialog} aria-labelledby="claude-title" data-testid="claude-dialog"
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onKeyDown={(event) => event.stopPropagation()}>
      <h2 id="claude-title" ref={title} tabIndex={-1} className={`${shared.title} ${styles.title}`}>{opened ? t("Claude is opening") : t("Ask Claude")}</h2>
      {opened ? <>
        <ol className={styles.steps}>
          {STEPS[opened].map((step) => <li key={step}>{t(step)}</li>)}
        </ol>
        <p className={shared.text}>{t("Then ask for what you want, in your own words:")}</p>
        <ul className={styles.examples}>
          {EXAMPLES.map((example) => <li key={example}>{t(example)}</li>)}
        </ul>
        <p className={shared.note}>{t("What Claude changes shows here as it happens. To take it back, ask Claude to undo it.")}</p>
        <div className={shared.actions}>
          <button type="button" className={shared.primary} autoFocus onClick={onClose}>{t("Done")}</button>
          <button type="button" className={shared.quiet} onClick={() => { void getAssistant().openPage(GETTING_STARTED_PAGE); }}>{t("Getting started guide")}</button>
        </div>
      </> : <>
        <p className={shared.lead}>{t("Claude can search, tag and sort your tracks and build playlists. It asks before it changes anything.")}</p>
        <p className={shared.text} data-testid="claude-library">
          {onCopy ? t("It works on the copy of your Library.") : t("It works on your real Library.")}
          {protectedLibrary ? ` ${t("Library Protection is on, so it can look but not change anything.")}` : null}
        </p>
        <div className={styles.choices}>
          {CHOICES.map(({ agent, label, says }) => {
            const here = found[agent];
            const missing = here !== undefined && here.agentPath === null;
            const page = AGENTS[agent].page;
            return (
              <div key={agent} className={styles.choice} data-testid={`claude-choice-${agent}`}>
                <h3>{t(label)}</h3>
                <p>{missing ? t("Not installed on this computer.") : t(says)}</p>
                {missing && page !== null
                  ? <button type="button" className={shared.quiet} onClick={() => { void getAssistant().openPage(page); }}>{t("Get it")}</button>
                  : <button type="button" className={shared.primary} disabled={here === undefined || busy !== null} onClick={() => { void open(agent); }}>
                    {busy === agent ? t("Opening…") : t("Open")}
                  </button>}
              </div>
            );
          })}
        </div>
        {problem !== null ? <p className={shared.error} role="alert">{t(problem.text)}</p> : null}
        {status ? <p className={shared.note}>
          {t("Opening writes Claude's instructions to {folder}, outside your Library.", { folder: homeShort(status.folder, home) })}
        </p> : null}
        <div className={shared.actions}>
          {problem?.review ? <button type="button" className={shared.primary} onClick={() => { onClose(); onPreferences(); }}>{t("See what would change")}</button> : null}
          {noneFound ? <button type="button" className={shared.quiet} onClick={() => look(true)}>{t("Check again")}</button> : null}
          <button type="button" className={shared.quiet} onClick={() => { onClose(); onPreferences(); }}>{t("Another assistant, or more options")}</button>
          <button type="button" className={shared.quiet} onClick={onClose}>{t("Close")}</button>
        </div>
      </>}
    </dialog>
  );
}
