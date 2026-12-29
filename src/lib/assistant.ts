/**
 * Preferences › Assistant, the parts that are not drawing: the agents it
 * knows, the starter prompt, and what the pane allows from what it found.
 */
import type { AssistantBackend, AssistantStatus, FileAction, PlannedFile } from "@/ipc/assistant";
import type { AssistantAgent, AssistantPreferences, AssistantTerminal } from "./preferences";

export interface AgentInfo {
  label: string;
  /** What to do when it is not found: one plain line. */
  install: string;
  /** Its official install page. */
  page: string | null;
  /** What to know before its first start in the folder, when there is something. */
  firstStart: string | null;
}

export const AGENTS: Record<AssistantAgent, AgentInfo> = {
  claude: {
    label: "Claude Code",
    install: "Claude Code is not installed. Install it with Anthropic's installer, run claude once in a terminal to sign in, then click Check again.",
    page: "https://docs.anthropic.com/en/docs/claude-code/setup",
    firstStart: "On its first start in this folder Claude Code asks whether to trust the folder and whether to use the wreckordbox server from .mcp.json: answer yes to both, or it cannot reach the Library.",
  },
  claudeDesktop: {
    label: "Claude desktop app",
    install: "The Claude desktop app is not installed. Install it, sign in, then click Check again.",
    page: "https://claude.com/download",
    firstStart: "Claude asks whether to use this folder: answer yes, then press Send. When it first asks to use a wreckordbox tool, allow it, or it cannot reach the Library.",
  },
  codex: {
    label: "Codex",
    install: "Codex is not installed. Install it (npm install -g @openai/codex, or brew install --cask codex on a Mac), run codex once in a terminal to sign in, then click Check again.",
    page: "https://github.com/openai/codex",
    firstStart: "Codex reads this folder's .codex/config.toml only for a folder you trust. On its first start here it asks whether to trust the folder: answer yes, or it cannot reach the Library.",
  },
  antigravity: {
    label: "Antigravity",
    install: "Antigravity's agy is not installed. Install the Antigravity command-line tool, run agy once in a terminal to sign in, then click Check again.",
    page: "https://antigravity.google/docs",
    firstStart: "Antigravity finds the wreckordbox tools in this folder's .agents/plugins. If they are not listed when you type /mcp in Antigravity, add them to Antigravity's own settings below.",
  },
  grok: {
    label: "Grok",
    install: "Grok is not installed. Install it (curl -fsSL https://x.ai/cli/install.sh | bash), run grok once in a terminal to sign in, then click Check again.",
    page: null,
    firstStart: null,
  },
  custom: {
    label: "Custom",
    install: "That command was not found on the PATH, in the usual install folders or by your login shell.",
    page: null,
    firstStart: null,
  },
};

/** The first message the agent is given, unless the DJ wrote their own. */
export const DEFAULT_STARTER_PROMPT = [
  "Hi! I'm a DJ and this is my wreckordbox Library.",
  "Using the wreckordbox tools, please tell me briefly what you can do with it,",
  "then read its summary: how many tracks and playlists, what is waiting in Intake,",
  "and whether Library Protection is on.",
  "Then suggest three useful first jobs for me, such as finding tracks missing Energy or tags,",
  "a warm-up set from one of my playlists, or checking for duplicates.",
  "Don't change anything until I pick one.",
].join(" ");

export function starterPrompt(preferences: AssistantPreferences): string {
  return preferences.prompt ?? DEFAULT_STARTER_PROMPT;
}

export function wordCount(text: string): number {
  return text.trim() === "" ? 0 : text.trim().split(/\s+/).length;
}

/** What a planned file's line says. */
export function describeAction(file: PlannedFile): string {
  const says: Record<FileAction, string> = {
    create: "will be written",
    merge: "is already there: the wreckordbox server will be added to it, everything else in it kept",
    unchanged: "is already set up",
    keep: "is already there and is left as it is",
  };
  return `${file.name} ${says[file.action]}`;
}

/** The folder is set up for the agent: every file Set up writes is there and says what it should. */
export function isSetUp(plan: readonly PlannedFile[] | null): boolean {
  return plan !== null && plan.length > 0 && !hasWork(plan);
}

/**
 * Why the folder is not ready, said so the DJ knows which of two things it
 * is: nothing has been set up there, or it was set up by another wreckordbox
 * (another build, or a window on another Library), so its settings point the
 * agent somewhere else (DJ, hands-on 2026-11-28: "Set up the folder first"
 * read as wrong for a folder that had been set up).
 */
export function needsSetUp(plan: readonly PlannedFile[] | null): string {
  return plan !== null && plan.some((file) => file.action === "merge")
    ? "This folder is set up for another wreckordbox (a different build or Library). Press Set up folder to point it at this one."
    : "Set up the folder first.";
}

/** Whether Set up has anything to write. */
export function hasWork(plan: readonly PlannedFile[]): boolean {
  return plan.some((file) => file.action === "create" || file.action === "merge");
}

export interface PaneReadiness {
  /** Why Set up folder is unavailable, or null when it is available. */
  setUpBlocked: string | null;
  /** Why Open in terminal is unavailable, or null when it is available. */
  openBlocked: string | null;
}

/** The terminal Open in terminal uses: the chosen one when this computer offers it, else the first offered. */
export function chosenTerminal(status: AssistantStatus | null, preferences: AssistantPreferences): AssistantTerminal {
  const terminals = status?.terminals ?? [];
  return terminals.some((t) => t.id === preferences.terminal) ? preferences.terminal : terminals[0]?.id ?? "auto";
}

/** Why the chosen terminal cannot be opened, or null when it can. */
function terminalBlocked(status: AssistantStatus, preferences: AssistantPreferences): string | null {
  const terminal = chosenTerminal(status, preferences);
  const choice = status.terminals.find((t) => t.id === terminal);
  const customTerminal = terminal === "custom" && preferences.terminalCommand.trim() === "";
  const missingTerminal = choice && !choice.found
    ? terminal === "auto" ? "No terminal was found. Choose one, or type a Terminal command." : `${choice.label} was not found. Choose another terminal.`
    : null;
  return missingTerminal ?? (customTerminal ? "Type the terminal command first." : null);
}

export function readiness(status: AssistantStatus | null, plan: readonly PlannedFile[] | null, preferences: AssistantPreferences): PaneReadiness {
  if (status === null) return { setUpBlocked: "Looking…", openBlocked: "Looking…" };
  const setUpBlocked = status.mcpPath === null
    ? "wreckordbox-mcp was not found, so the agent would have no way to reach the Library."
    : status.folderProblem;
  const openBlocked = setUpBlocked
    ?? (status.agentPath === null ? `${preferences.agent === "custom" ? "The command" : AGENTS[preferences.agent].label} was not found.` : null)
    ?? (isSetUp(plan) ? null : needsSetUp(plan))
    // The desktop app needs no terminal.
    ?? (preferences.agent === "claudeDesktop" ? null : terminalBlocked(status, preferences));
  return { setUpBlocked, openBlocked };
}

/** The guide for a DJ who has just installed wreckordbox. */
export const GETTING_STARTED_PAGE = "https://github.com/The-Greg-O/wreckordbox/blob/main/docs/user/getting-started.md";

/**
 * Opens the chosen agent in one step, writing its folder's files first when
 * they are not there. A file the folder already has is never changed here:
 * answers why it was not opened, with `review` when Preferences › Assistant
 * has a change to show. `null` when it opened.
 */
export async function openAgent(
  assistant: AssistantBackend, preferences: AssistantPreferences, prompt: string,
): Promise<{ text: string; review: boolean } | null> {
  const { agent, customCommand, folder } = preferences;
  const status = await assistant.status({ agent, customCommand, folder, fresh: false });
  let plan = status.mcpPath !== null && status.folderProblem === null ? await assistant.plan(agent, folder) : null;
  if (plan !== null && status.agentPath !== null && hasWork(plan)) {
    if (plan.some((file) => file.action === "merge")) {
      return { text: "The assistant's folder already holds other settings, so nothing was written.", review: true };
    }
    await assistant.setUp(agent, folder, plan);
    plan = await assistant.plan(agent, folder);
  }
  const { openBlocked } = readiness(status, plan, preferences);
  if (openBlocked !== null) return { text: openBlocked, review: false };
  await assistant.launch({
    agent, customCommand, folder, prompt, terminal: chosenTerminal(status, preferences),
    terminalCommand: preferences.terminalCommand, passSourcesKeys: preferences.passSourcesKeys,
  });
  return null;
}

/** `path` with the home folder shown as `~`. */
export function homeShort(path: string, home: string | null): string {
  if (home && (path === home || path.startsWith(`${home}/`))) return `~${path.slice(home.length)}`;
  return path;
}
