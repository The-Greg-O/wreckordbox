/**
 * Preferences › Assistant's commands (`src-tauri/src/assistant/`): where
 * the agent and `wreckordbox-mcp` are, what Set up folder would write, and
 * Open in terminal. Kept apart from the main backend: none of it reads or
 * changes the Library.
 *
 * The browser bundle (mock and tests) gets an in-memory stand-in that
 * starts nothing.
 */
import type { AssistantAgent, AssistantTerminal } from "@/lib/preferences";
import { tauriInvoke } from "./invoke";

export interface AssistantStatus {
  platform: "macos" | "linux";
  agentCommand: string;
  agentPath: string | null;
  mcpPath: string | null;
  folder: string;
  defaultFolder: string | null;
  folderProblem: string | null;
  hostsService: boolean;
  env: { name: string; value: string }[];
  terminals: { id: AssistantTerminal; label: string; found: boolean }[];
}

export type FileAction = "create" | "merge" | "unchanged" | "keep";

export interface PlannedFile {
  name: string;
  action: FileAction;
  before: string | null;
  after: string;
}

export interface Launched {
  argv: string[];
  script: string;
}

export interface AssistantChoice {
  agent: AssistantAgent;
  customCommand: string;
  /** Empty for the default folder. */
  folder: string;
}

export interface AssistantBackend {
  status(choice: AssistantChoice): Promise<AssistantStatus>;
  plan(agent: AssistantAgent, folder: string): Promise<PlannedFile[]>;
  setUp(agent: AssistantAgent, folder: string, seen: PlannedFile[]): Promise<PlannedFile[]>;
  launch(choice: AssistantChoice & { prompt: string; terminal: AssistantTerminal; terminalCommand: string }): Promise<Launched>;
  /** A folder picked in the system's panel, or null when cancelled. */
  pickFolder(start: string | null): Promise<string | null>;
  /** An install page, in the browser. */
  openPage(url: string): Promise<void>;
}

const orNull = (folder: string) => folder.trim() === "" ? null : folder;

function tauriAssistant(): AssistantBackend {
  return {
    status: async ({ agent, customCommand, folder }) =>
      (await tauriInvoke())<AssistantStatus>("assistant_status", { agent, customCommand, folder: orNull(folder) }),
    plan: async (agent, folder) => (await tauriInvoke())<PlannedFile[]>("assistant_plan", { agent, folder: orNull(folder) }),
    setUp: async (agent, folder, seen) => (await tauriInvoke())<PlannedFile[]>("assistant_set_up", {
      agent, folder: orNull(folder), seen: seen.map(({ name, before }) => ({ name, before })),
    }),
    launch: async ({ agent, customCommand, folder, prompt, terminal, terminalCommand }) =>
      (await tauriInvoke())<Launched>("assistant_launch", {
        agent, customCommand, folder: orNull(folder), prompt, terminal, terminalCommand,
      }),
    pickFolder: async (start) => {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const picked = await open({ directory: true, multiple: false, title: "Choose the assistant's working folder", ...(start ? { defaultPath: start } : {}) });
      return typeof picked === "string" ? picked : null;
    },
    openPage: async (url) => {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    },
  };
}

/** The stand-in for the browser bundle: a Mac with Claude Code installed. */
export function createMockAssistant(options: { agentFound?: boolean; mcpFound?: boolean; hostsService?: boolean } = {}): AssistantBackend & { launched: Launched[] } {
  const home = "/Users/dj";
  const files = new Map<string, Map<string, string>>();
  const launched: Launched[] = [];
  const folderOf = (folder: string) => folder.trim() === "" ? `${home}/wreckordbox-assistant` : folder;
  const mcp = `/Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp`;
  const configName = (agent: AssistantAgent) => agent === "codex" ? ".codex/config.toml" : ".mcp.json";
  const planFor = (agent: AssistantAgent, folder: string): PlannedFile[] => {
    const there = files.get(folderOf(folder)) ?? new Map<string, string>();
    const config = agent === "codex"
      ? `[mcp_servers.wreckordbox]\ncommand = "${mcp}"\nargs = []\n`
      : `${JSON.stringify({ mcpServers: { wreckordbox: { type: "stdio", command: mcp, args: [], env: {} } } }, null, 2)}\n`;
    const names: [string, string][] = [[configName(agent), config], ["AGENTS.md", "# Helping a DJ with their wreckordbox Library\n"]];
    if (agent === "claude") names.push(["CLAUDE.md", "@AGENTS.md\n"]);
    return names.map(([name, after]) => {
      const before = there.get(name) ?? null;
      const action: FileAction = before === null ? "create" : before === after ? "unchanged" : name.endsWith(".md") ? "keep" : "merge";
      return { name, action, before, after: action === "keep" ? before ?? after : after };
    });
  };
  return {
    launched,
    status: ({ agent, customCommand, folder }) => {
      const command = agent === "claude" ? "claude" : agent === "codex" ? "codex" : customCommand.trim();
      const found = (options.agentFound ?? true) && command !== "";
      return Promise.resolve({
        platform: "macos",
        agentCommand: command,
        agentPath: found ? `/opt/homebrew/bin/${command.split(/\s+/)[0]}` : null,
        mcpPath: options.mcpFound === false ? null : mcp,
        folder: folderOf(folder),
        defaultFolder: `${home}/wreckordbox-assistant`,
        folderProblem: folderOf(folder).includes("/Pioneer/") ? "That folder is inside the Library. Choose one outside it: the agent's files never go in the Library." : null,
        hostsService: options.hostsService ?? true,
        env: [],
        terminals: [
          { id: "mac-terminal", label: "Terminal", found: true },
          { id: "iterm", label: "iTerm", found: false },
          { id: "custom", label: "Terminal command", found: true },
        ],
      });
    },
    plan: (agent, folder) => Promise.resolve(planFor(agent, folder)),
    setUp: (agent, folder, seen) => {
      const planned = planFor(agent, folder);
      if (planned.some((file) => seen.find((s) => s.name === file.name)?.before !== file.before)) {
        return Promise.reject(new Error("A file changed since it was shown. Nothing was written; look at what Set up will do again."));
      }
      const there = files.get(folderOf(folder)) ?? new Map<string, string>();
      for (const file of planned) there.set(file.name, file.after);
      files.set(folderOf(folder), there);
      return Promise.resolve(planned);
    },
    launch: ({ folder }) => {
      const script = `${folderOf(folder)}/.wreckordbox/start-assistant.command`;
      const done = { argv: ["/usr/bin/open", "-a", "Terminal", script], script };
      launched.push(done);
      return Promise.resolve(done);
    },
    pickFolder: () => Promise.resolve(null),
    openPage: () => Promise.resolve(),
  };
}

let assistant: AssistantBackend | null = null;

export function getAssistant(): AssistantBackend {
  const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
  assistant ??= isTauri ? tauriAssistant() : createMockAssistant();
  return assistant;
}

/** Test seam. */
export function __setAssistant(next: AssistantBackend | null): void {
  assistant = next;
}
