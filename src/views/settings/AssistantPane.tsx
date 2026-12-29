/**
 * Preferences › Assistant: one click to an AI agent in a terminal that
 * works on this Library through the `wreckordbox` MCP tools.
 *
 * The pane finds the agent and `wreckordbox-mcp`, sets up a working folder
 * (the agent's MCP configuration and its rules, shown before anything is
 * written) and opens a terminal there with the starter prompt as the
 * agent's first message. It never edits the Library, never changes
 * Library Protection and starts nothing without a click.
 */
import { useCallback, useEffect, useId, useRef, useState } from "react";

import { getAssistant, type AssistantStatus, type Launched, type PlannedFile } from "@/ipc/assistant";
import { getBackend } from "@/ipc/client";
import { getSources, type SourcesView } from "@/ipc/sources";
import {
  AGENTS, DEFAULT_STARTER_PROMPT, chosenTerminal, describeAction, hasWork, homeShort, isSetUp, readiness, starterPrompt, wordCount,
} from "@/lib/assistant";
import { errorMessage } from "@/lib/errorMessage";
import type { AssistantAgent, AssistantTerminal } from "@/lib/preferences";
import { usePreferencesContext } from "@/store/usePreferences";
import styles from "./AssistantPane.module.css";
import layout from "./PaneLayout.module.css";
import { Button, Note, Radios, Section, Select, Toggle } from "./controls";

const AGENT_CHOICES: readonly { value: AssistantAgent; label: string }[] = [
  { value: "claude", label: "Claude Code" },
  { value: "claudeDesktop", label: "Claude desktop app" },
  { value: "codex", label: "Codex" },
  { value: "antigravity", label: "Antigravity" },
  { value: "grok", label: "Grok" },
  { value: "custom", label: "Custom command" },
];

function parentOf(path: string | null): string | null {
  if (!path) return null;
  const cut = path.lastIndexOf("/");
  return cut > 0 ? path.slice(0, cut) : null;
}

export function AssistantPane({ onOpenProtection }: { onOpenProtection?: () => void } = {}) {
  const { preferences, update } = usePreferencesContext();
  const prefs = preferences.assistant;
  const set = useCallback((change: Partial<typeof prefs>) => update("assistant", change), [update]);
  const id = useId();
  const [status, setStatus] = useState<AssistantStatus | null>(null);
  const [plan, setPlan] = useState<PlannedFile[] | null>(null);
  // The plan the DJ is looking at before Write these files.
  const [review, setReview] = useState<PlannedFile[] | null>(null);
  const [message, setMessage] = useState<{ where: "status" | "setUp" | "register" | "open"; text: string; failed: boolean } | null>(null);
  const [launched, setLaunched] = useState<Launched | null>(null);
  const [busy, setBusy] = useState(false);
  const [protection, setProtection] = useState<boolean | null>(null);
  const [sourcesView, setSourcesView] = useState<SourcesView | null>(null);
  const [proposeOnly, setProposeOnly] = useState(false);
  const [savingProposeOnly, setSavingProposeOnly] = useState(false);
  const [proposeOnlyFailure, setProposeOnlyFailure] = useState<string | null>(null);
  const proposeOnlyRevision = useRef(-1);
  const setRef = useRef(set);
  setRef.current = set;
  const asked = useRef(0);

  const look = useCallback(async (fresh = false) => {
    const turn = ++asked.current;
    setStatus(null);
    const assistant = getAssistant();
    try {
      const found = await assistant.status({ agent: prefs.agent, customCommand: prefs.customCommand, folder: prefs.folder, fresh });
      if (turn !== asked.current) return;
      setStatus(found);
      const planned = found.mcpPath !== null && found.folderProblem === null
        ? await assistant.plan(prefs.agent, prefs.folder).catch(() => null)
        : null;
      if (turn === asked.current) setPlan(planned);
    } catch (error) {
      if (turn === asked.current) setMessage({ where: "status", text: errorMessage(error), failed: true });
    }
  }, [prefs.agent, prefs.customCommand, prefs.folder]);

  // Typed commands are looked up once the typing stops.
  useEffect(() => {
    const timer = setTimeout(() => void look(), prefs.agent === "custom" ? 400 : 0);
    return () => clearTimeout(timer);
  }, [look, prefs.agent]);

  // What Set up showed was for that folder and agent only (Reset to defaults changes both).
  useEffect(() => { setReview(null); }, [prefs.folder, prefs.agent]);

  useEffect(() => {
    let live = true;
    let stopProtection: (() => void) | undefined;
    let stopProposeOnly: (() => void) | undefined;
    const applyProposeOnly = (now: { proposeOnly: boolean; revision: number }) => {
      if (!live || now.revision < proposeOnlyRevision.current) return;
      proposeOnlyRevision.current = now.revision;
      setProposeOnly(now.proposeOnly);
      setRef.current({ proposeOnly: now.proposeOnly });
    };
    void getBackend().then(async (backend) => {
      const offProtection = await backend.onLibraryProtectionChanged((now) => { if (live) setProtection(now.protectLibrary); });
      if (!live) { offProtection(); return; }
      stopProtection = offProtection;
      const offProposeOnly = await backend.onAssistantsProposeOnlyChanged(applyProposeOnly);
      if (!live) { offProposeOnly(); return; }
      stopProposeOnly = offProposeOnly;
      const [prot, prop] = await Promise.all([
        backend.libraryProtection(),
        backend.assistantsProposeOnly(),
      ]);
      if (live) setProtection(prot.protectLibrary);
      applyProposeOnly(prop);
    }).catch(() => undefined);
    return () => { live = false; stopProtection?.(); stopProposeOnly?.(); };
  }, []);

  useEffect(() => {
    let live = true;
    void getSources().read(null).then((next) => {
      if (live) setSourcesView(next);
    }).catch(() => undefined);
    return () => { live = false; };
  }, []);
  const setProposeOnlySwitch = async (on: boolean) => {
    setProposeOnlyFailure(null);
    setSavingProposeOnly(true);
    try {
      const backend = await getBackend();
      const now = await backend.setAssistantsProposeOnly(on);
      proposeOnlyRevision.current = Math.max(proposeOnlyRevision.current, now.revision);
      setProposeOnly(now.proposeOnly);
      set({ proposeOnly: now.proposeOnly });
    } catch (error) {
      setProposeOnlyFailure(errorMessage(error));
      const backend = await getBackend().catch(() => null);
      const now = await backend?.assistantsProposeOnly().catch(() => null);
      if (now) {
        proposeOnlyRevision.current = Math.max(proposeOnlyRevision.current, now.revision);
        setProposeOnly(now.proposeOnly);
        set({ proposeOnly: now.proposeOnly });
      }
    } finally {
      setSavingProposeOnly(false);
    }
  };

  const ready = readiness(status, plan, prefs);
  const agent = AGENTS[prefs.agent];
  const home = parentOf(status?.defaultFolder ?? null);
  const prompt = starterPrompt(prefs);
  const terminals = status?.terminals ?? [];
  const desktop = prefs.agent === "claudeDesktop";
  const terminal: AssistantTerminal = chosenTerminal(status, prefs);

  const startSetUp = async () => {
    setMessage(null);
    setBusy(true);
    try {
      const planned = await getAssistant().plan(prefs.agent, prefs.folder);
      setPlan(planned);
      if (hasWork(planned)) setReview(planned);
      else setMessage({ where: "setUp", text: "The folder is already set up. Nothing was written.", failed: false });
    } catch (error) {
      setMessage({ where: "setUp", text: errorMessage(error), failed: true });
    } finally {
      setBusy(false);
    }
  };

  const write = async () => {
    if (!review) return;
    setBusy(true);
    try {
      const done = await getAssistant().setUp(prefs.agent, prefs.folder, review);
      const written = done.filter((f) => f.action === "create" || f.action === "merge").map((f) => f.name);
      const kept = done.filter((f) => f.action === "keep").map((f) => f.name);
      const keptLine = kept.map((name) => ` ${name} was already there and is left as it is.`).join("");
      setMessage({ where: "setUp", text: `Set up: ${written.length > 0 ? `wrote ${written.join(", ")}.` : "nothing to write."}${keptLine}`, failed: false });
      setReview(null);
      await look();
    } catch (error) {
      setMessage({ where: "setUp", text: errorMessage(error), failed: true });
      setReview(null);
    } finally {
      setBusy(false);
    }
  };

  const register = async () => {
    setMessage(null);
    setBusy(true);
    try {
      const said = await getAssistant().register(prefs.agent);
      setMessage({ where: "register", text: said === "" ? "Added to Antigravity's settings." : said, failed: false });
    } catch (error) {
      setMessage({ where: "register", text: errorMessage(error), failed: true });
    } finally {
      setBusy(false);
    }
  };

  const open = async () => {
    setMessage(null);
    setBusy(true);
    try {
      const done = await getAssistant().launch({
        agent: prefs.agent, customCommand: prefs.customCommand, folder: prefs.folder, prompt,
        terminal, terminalCommand: prefs.terminalCommand, passSourcesKeys: prefs.passSourcesKeys,
      });
      setLaunched(done);
    } catch (error) {
      setMessage({ where: "open", text: errorMessage(error), failed: true });
    } finally {
      setBusy(false);
    }
  };

  const chooseFolder = async () => {
    const picked = await getAssistant().pickFolder(status?.folder ?? null).catch(() => null);
    if (picked !== null) { set({ folder: picked }); setReview(null); setLaunched(null); }
  };

  return <>
    <Section title="Assistant">
      <p className={layout.help}>
        Work on your Library together with an AI agent. It runs in a terminal window and reaches this Library only
        through the wreckordbox tools, under the same rules as every other change. Nothing is sent anywhere by
        wreckordbox itself; the agent uses its own account.
      </p>
      <div className={styles.facts} data-testid="assistant-library-lines">
        {status && !status.hostsService ? (
          <p className={styles.caution}>This window is not hosting the Library service. The agent will work through whichever program has the Library, and this window may not show its changes until it is reopened.</p>
        ) : null}
        {protection === true ? (
          <p className={styles.fact}>Library Protection is on: the agent can read the Library, and every change it tries is refused until you turn Protection off.</p>
        ) : protection === false ? (
          <p className={styles.caution}>Library Protection is off: the agent can change the Library once you agree to a change. Turn Protection on to let it only read.</p>
        ) : null}
        {onOpenProtection && <button type="button" onClick={onOpenProtection}>Open Preferences</button>}
      </div>
      <Toggle
        label="Assistants may only propose"
        checked={proposeOnly}
        disabled={savingProposeOnly}
        onChange={(on) => { void setProposeOnlySwitch(on); }}
      />
      <p className={layout.help}>
        Refuse direct Library edits from assistants so they record Facts for Review instead. Your own edits and tools are unaffected.
      </p>
      {proposeOnlyFailure ? <Note failed>{proposeOnlyFailure}</Note> : null}
    </Section>

    <Section title="Agent">
      <Radios
        label="Agent"
        value={prefs.agent}
        choices={AGENT_CHOICES}
        onChange={(next) => { set({ agent: next }); setStatus(null); setPlan(null); setReview(null); setLaunched(null); setMessage(null); }}
      />
      {prefs.agent === "custom" ? (
        <label className={styles.field}>
          <span>Command</span>
          <input
            type="text"
            spellCheck={false}
            value={prefs.customCommand}
            placeholder="for example: my-agent --flag"
            aria-label="Custom agent command"
            onChange={(event) => { set({ customCommand: event.target.value }); setStatus(null); }}
          />
        </label>
      ) : null}
      <div className={styles.found} role="status" data-testid="assistant-agent-found">
        {status === null ? <span className={styles.dim}>Looking for {prefs.agent === "custom" ? "the command" : agent.label}…</span>
          : status.agentPath !== null ? <span>Found: <code>{status.agentPath}</code></span>
          : prefs.agent === "custom" && status.agentCommand === "" ? <span className={styles.dim}>Type the command that starts your agent. It is given the starter prompt as its last argument.</span>
          : <span className={styles.missing}>
            {agent.install}
            {agent.page ? <> <button type="button" className={styles.link} onClick={() => void getAssistant().openPage(agent.page!)}>Install page</button></> : null}
          </span>}
        <Button className={styles.small} onClick={() => void look(true)} disabled={status === null}>Check again</Button>
      </div>
      {message?.where === "status" ? <Note failed>{message.text}</Note> : null}
    </Section>

    <Section title="Working folder">
      <p className={layout.help}>The agent runs in this folder and keeps its files here, never in the Library.</p>
      <div className={styles.pathRow}>
        <code className={styles.path} data-testid="assistant-folder">{status ? homeShort(status.folder, home) : "…"}</code>
        <Button onClick={() => void chooseFolder()}>Choose…</Button>
        {prefs.folder !== "" ? <Button onClick={() => { set({ folder: "" }); setReview(null); }}>Use the default</Button> : null}
      </div>
      {status?.folderProblem ? <Note failed>{status.folderProblem}</Note> : null}
      <p className={styles.server} data-testid="assistant-mcp">
        {status === null ? null : status.mcpPath !== null
          ? <>Library tools: <code>{status.mcpPath}</code></>
          : <span className={styles.missing}>wreckordbox-mcp was not found beside the app or on the PATH, so the agent would have no way to reach the Library. Set up is not available.</span>}
      </p>
      {status && status.env.length > 0 ? (
        <p className={styles.server}>Also given to it, to reach the same Library as this window: {status.env.map((v) => <code key={v.name} title={v.value}>{v.name}</code>)}</p>
      ) : null}
      {review ? (
        <div className={styles.review} role="group" aria-label="What Set up will do">
          <p className={styles.reviewTitle}>Set up will do this in {status ? homeShort(status.folder, home) : "the folder"}:</p>
          <ul className={styles.files}>
            {review.map((file) => (
              <li key={file.name} data-action={file.action}>
                {describeAction(file)}
                {file.action === "merge" ? (
                  <details className={styles.diff}>
                    <summary>Show the change</summary>
                    <div className={styles.diffPair}>
                      <div><span>Now</span><pre>{file.before}</pre></div>
                      <div><span>After</span><pre>{file.after}</pre></div>
                    </div>
                  </details>
                ) : null}
              </li>
            ))}
          </ul>
          <p className={styles.dim}>This writes only these files, in this folder. It is not a change to the Library.</p>
          <div className={styles.actions}>
            <Button className={styles.primary} onClick={() => void write()} disabled={busy}>
              {review.some((f) => f.action === "merge") ? "Merge and write" : "Write these files"}
            </Button>
            <Button onClick={() => setReview(null)} disabled={busy}>Cancel</Button>
          </div>
        </div>
      ) : (
        <div className={styles.actions}>
          <Button onClick={() => void startSetUp()} disabled={busy || ready.setUpBlocked !== null}>
            {isSetUp(plan) ? "Set up folder again" : "Set up folder"}
          </Button>
          {isSetUp(plan) ? <span className={styles.ok} data-testid="assistant-set-up">Set up for {agent.label === "Custom" ? "your agent" : agent.label}.</span> : null}
        </div>
      )}
      {message?.where === "setUp" ? <Note failed={message.failed}>{message.text}</Note> : null}
      {agent.firstStart ? <p className={styles.dim} data-testid="assistant-first-start">{agent.firstStart}</p> : null}
      {status?.register ? (
        <div className={styles.register} role="group" aria-label="Antigravity's own settings">
          <p className={styles.dim}>
            Adding the tools to Antigravity's own settings makes them available in every folder, and changes your
            Antigravity configuration (<code>{status.register.changes}</code>), not just this folder. Nothing runs until you click.
          </p>
          <code className={styles.command} data-testid="assistant-register-command">{status.register.shown}</code>
          <div className={styles.actions}>
            <Button onClick={() => void register()} disabled={busy}>Add to Antigravity's settings for every folder</Button>
          </div>
          {message?.where === "register" ? <Note failed={message.failed}>{message.text}</Note> : null}
        </div>
      ) : null}
    </Section>

    <Section title="Starter prompt">
      <p className={layout.help}>The agent's first message. It asks for a look round before anything changes.</p>
      <textarea
        id={`${id}-prompt`}
        className={styles.prompt}
        aria-label="Starter prompt"
        rows={6}
        value={prompt}
        onChange={(event) => set({ prompt: event.target.value === DEFAULT_STARTER_PROMPT ? null : event.target.value })}
      />
      <div className={styles.promptFoot}>
        <span className={styles.dim}>{wordCount(prompt)} words</span>
        {prefs.prompt !== null ? <button type="button" className={styles.link} onClick={() => set({ prompt: null })}>Use the default prompt</button> : null}
      </div>
    </Section>

    <Section title="Sources keys">
      <Toggle
        label="Give the assistant my Sources keys"
        checked={prefs.passSourcesKeys}
        onChange={(passSourcesKeys) => set({ passSourcesKeys })}
      />
      <p className={layout.help}>
        {desktop ? "The Claude desktop app is never given these: open Claude Code in a terminal for that. " : null}Off by default. When on, wreckordbox sets these environment variables on the assistant process it launches.
        They are never written into <code>.mcp.json</code>, <code>AGENTS.md</code> or any file in the working folder.
      </p>
      <div className={styles.server} data-testid="assistant-sources-vars">
        {(() => {
          const allFields = (sourcesView?.sources ?? []).flatMap((s) => s.fields);
          const setFields = allFields.filter((f) => f.isSet);
          if (allFields.length === 0) return null;
          return <>
            <p className={styles.dim}>
              Variables that can be given:{" "}
              {allFields.map((f) => <code key={f.envVar}>{f.envVar}</code>)}
            </p>
            <p className={styles.dim}>
              {setFields.length > 0
                ? <>Currently saved in Preferences › Sources (will be given when on): {setFields.map((f) => <code key={f.envVar}>{f.envVar}</code>)}</>
                : "None of these are saved yet. Add them in Preferences › Sources."}
            </p>
          </>;
        })()}
      </div>
    </Section>

    <Section title={desktop ? "Open" : "Terminal"}>
      {desktop ? <p className={layout.help}>The Claude desktop app opens a new Code session on the folder, with the starter prompt ready to send.</p> : <>
      <Select
        label="Terminal"
        caption="Open in"
        value={terminal}
        choices={terminals.map((t) => ({ value: t.id, label: t.found ? t.label : `${t.label} (not found)` }))}
        onChange={(next) => set({ terminal: next })}
      />
      {terminal === "custom" ? (
        <label className={styles.field}>
          <span>Terminal command</span>
          <input
            type="text"
            spellCheck={false}
            value={prefs.terminalCommand}
            placeholder="for example: wezterm start -- {}"
            aria-label="Terminal command"
            onChange={(event) => set({ terminalCommand: event.target.value })}
          />
        </label>
      ) : null}
      {terminal === "custom" ? <p className={styles.dim}>{"{}"} stands for the launcher wreckordbox writes in the folder; without it, the launcher goes at the end.</p> : null}
      </>}
      <div className={styles.actions}>
        <Button className={styles.primary} onClick={() => void open()} disabled={busy || ready.openBlocked !== null}>{desktop ? "Open in Claude" : "Open in terminal"}</Button>
        {ready.openBlocked !== null && status !== null ? <span className={styles.dim} data-testid="assistant-open-blocked">{ready.openBlocked}</span> : null}
      </div>
      {launched ? (
        <p className={styles.ok} role="status" data-testid="assistant-launched">
          {desktop ? "Opened the Claude desktop app" : <>Opened a terminal running {prefs.agent === "custom" ? "your agent" : agent.label}</>} in {status ? homeShort(status.folder, home) : "the folder"}.
        </p>
      ) : null}
      {message?.where === "open" ? <Note failed={message.failed}>{message.text}</Note> : null}
    </Section>
  </>;
}
