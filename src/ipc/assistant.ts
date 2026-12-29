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
  /** Antigravity: the command that adds the server to its own settings, for every folder. */
  register: { argv: string[]; shown: string; changes: string } | null;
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
  /** Check again: ask the login shell afresh. */
  fresh?: boolean;
}

export interface AssistantBackend {
  status(choice: AssistantChoice): Promise<AssistantStatus>;
  plan(agent: AssistantAgent, folder: string): Promise<PlannedFile[]>;
  setUp(agent: AssistantAgent, folder: string, seen: PlannedFile[]): Promise<PlannedFile[]>;
  launch(choice: AssistantChoice & { prompt: string; terminal: AssistantTerminal; terminalCommand: string; passSourcesKeys?: boolean }): Promise<Launched>;
  /** Runs `status.register`'s command (Antigravity's own settings), on the DJ's click only. Answers what it printed. */
  register(agent: AssistantAgent): Promise<string>;
  /** A folder picked in the system's panel, or null when cancelled. */
  pickFolder(start: string | null): Promise<string | null>;
  /** An install page, in the browser. */
  openPage(url: string): Promise<void>;
}

const orNull = (folder: string) => folder.trim() === "" ? null : folder;

function tauriAssistant(): AssistantBackend {
  return {
    status: async ({ agent, customCommand, folder, fresh }) =>
      (await tauriInvoke())<AssistantStatus>("assistant_status", { agent, customCommand, folder: orNull(folder), fresh: fresh ?? false }),
    plan: async (agent, folder) => (await tauriInvoke())<PlannedFile[]>("assistant_plan", { agent, folder: orNull(folder) }),
    setUp: async (agent, folder, seen) => (await tauriInvoke())<PlannedFile[]>("assistant_set_up", {
      agent, folder: orNull(folder), seen: seen.map(({ name, before }) => ({ name, before })),
    }),
    launch: async ({ agent, customCommand, folder, prompt, terminal, terminalCommand, passSourcesKeys }) =>
      (await tauriInvoke())<Launched>("assistant_launch", {
        agent, customCommand, folder: orNull(folder), prompt, terminal, terminalCommand, passSourcesKeys: passSourcesKeys ?? false,
      }),
    register: async (agent) => (await tauriInvoke())<string>("assistant_register", { agent }),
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
export function createMockAssistant(options: { agentFound?: boolean; mcpFound?: boolean; hostsService?: boolean; itermFound?: boolean } = {}): AssistantBackend & { launched: Launched[]; registered: AssistantAgent[] } {
  const home = "/Users/dj";
  const files = new Map<string, Map<string, string>>();
  const launched: Launched[] = [];
  const registered: AssistantAgent[] = [];
  const folderOf = (folder: string) => folder.trim() === "" ? `${home}/wreckordbox-assistant` : folder;
  const mcp = `/Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp`;
  const configs = (agent: AssistantAgent): [string, string][] => {
    const toml = (enabled: boolean) => `[mcp_servers.wreckordbox]\nargs = []\ncommand = "${mcp}"\n${enabled ? "enabled = true\n" : ""}`;
    const json = (entry: object) => `${JSON.stringify({ mcpServers: { wreckordbox: entry } }, null, 2)}\n`;
    switch (agent) {
      case "codex": return [[".codex/config.toml", toml(false)]];
      case "grok": return [[".grok/config.toml", toml(true)]];
      case "antigravity": return [
        [".agents/plugins/wreckordbox/plugin.json", `${JSON.stringify({ name: "wreckordbox", version: "1.0.0" }, null, 2)}\n`],
        [".agents/plugins/wreckordbox/mcp_config.json", json({ args: [], command: mcp, env: {} })],
      ];
      default: return [[".mcp.json", json({ type: "stdio", command: mcp, args: [], env: {} })]];
    }
  };
  const planFor = (agent: AssistantAgent, folder: string): PlannedFile[] => {
    const there = files.get(folderOf(folder)) ?? new Map<string, string>();
    const names: [string, string][] = [...configs(agent), ["AGENTS.md", "# Helping a DJ with their wreckordbox Library\n"]];
    if (agent === "claude" || agent === "claudeDesktop") names.push(["CLAUDE.md", "@AGENTS.md\n"]);
    return names.map(([name, after]) => {
      const before = there.get(name) ?? null;
      const action: FileAction = before === null ? "create" : before === after ? "unchanged" : name.endsWith(".md") ? "keep" : "merge";
      return { name, action, before, after: action === "keep" ? before ?? after : after };
    });
  };
  const commands: Record<AssistantAgent, string> = { claude: "claude", claudeDesktop: "claude-desktop", codex: "codex", antigravity: "agy", grok: "grok", custom: "" };
  return {
    launched,
    registered,
    status: ({ agent, customCommand, folder }) => {
      const command = agent === "custom" ? customCommand.trim() : commands[agent];
      const found = (options.agentFound ?? true) && command !== "";
      return Promise.resolve({
        platform: "macos",
        agentCommand: command,
        agentPath: found && agent === "claudeDesktop" ? "/Applications/Claude.app" : found ? `/opt/homebrew/bin/${command.split(/\s+/)[0]}` : null,
        mcpPath: options.mcpFound === false ? null : mcp,
        folder: folderOf(folder),
        defaultFolder: `${home}/wreckordbox-assistant`,
        folderProblem: folderOf(folder).includes("/Pioneer/") ? "That folder is inside the Library. Choose one outside it: the agent's files never go in the Library." : null,
        hostsService: options.hostsService ?? true,
        env: [],
        terminals: [
          { id: "mac-terminal", label: "Terminal", found: true },
          { id: "iterm", label: "iTerm", found: options.itermFound ?? false },
          { id: "custom", label: "Terminal command", found: true },
        ],
        register: agent === "antigravity" && found && options.mcpFound !== false
          ? { argv: [`/opt/homebrew/bin/agy`, "mcp", "add", "wreckordbox", "--", mcp], shown: `/opt/homebrew/bin/agy mcp add wreckordbox -- ${mcp}`, changes: "~/.gemini/config/mcp_config.json" }
          : null,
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
    launch: ({ agent, folder, prompt }) => {
      if (agent === "claudeDesktop") {
        const opened = { argv: ["/usr/bin/open", `claude://code/new?folder=${encodeURIComponent(folderOf(folder))}&q=${encodeURIComponent(prompt)}`], script: "" };
        launched.push(opened);
        return Promise.resolve(opened);
      }
      const script = `${folderOf(folder)}/.wreckordbox/start-assistant.command`;
      const done = { argv: ["/usr/bin/open", "-a", "Terminal", script], script };
      launched.push(done);
      return Promise.resolve(done);
    },
    register: (agent) => {
      registered.push(agent);
      return Promise.resolve('Added MCP server "wreckordbox" (stdio)');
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
