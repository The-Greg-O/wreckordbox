import { describe, expect, it } from "vitest";

import type { AssistantStatus, PlannedFile } from "@/ipc/assistant";
import { DEFAULT_STARTER_PROMPT, describeAction, hasWork, homeShort, isSetUp, readiness, starterPrompt, wordCount } from "./assistant";
import { DEFAULT_PREFERENCES, sanitisePreferences } from "./preferences";

const status = (change: Partial<AssistantStatus> = {}): AssistantStatus => ({
  platform: "linux", agentCommand: "claude", agentPath: "/usr/bin/claude", mcpPath: "/opt/wbx/wreckordbox-mcp",
  folder: "/home/dj/wreckordbox-assistant", defaultFolder: "/home/dj/wreckordbox-assistant", folderProblem: null,
  hostsService: true, env: [], terminals: [{ id: "auto", label: "Automatic", found: true }, { id: "custom", label: "Terminal command", found: true }], register: null, ...change,
});
const file = (name: string, action: PlannedFile["action"]): PlannedFile => ({ name, action, before: null, after: "" });
const prefs = DEFAULT_PREFERENCES.assistant;

describe("the starter prompt", () => {
  it("is short, asks for a summary and three jobs, and asks the agent to change nothing yet", () => {
    expect(wordCount(DEFAULT_STARTER_PROMPT)).toBeLessThanOrEqual(80);
    for (const part of ["wreckordbox tools", "Intake", "Library Protection", "three", "Energy", "duplicates", "Don't change anything"]) {
      expect(DEFAULT_STARTER_PROMPT).toContain(part);
    }
    expect(starterPrompt(prefs)).toBe(DEFAULT_STARTER_PROMPT);
    expect(starterPrompt({ ...prefs, prompt: "" })).toBe("");
  });
});

describe("readiness", () => {
  const setUp = [file(".mcp.json", "unchanged"), file("AGENTS.md", "keep")];
  it("opens only once the agent is found and the folder is set up", () => {
    expect(readiness(status(), setUp, prefs)).toEqual({ setUpBlocked: null, openBlocked: null });
    expect(readiness(status(), [file(".mcp.json", "create")], prefs).openBlocked).toBe("Set up the folder first.");
    expect(readiness(status({ agentPath: null }), setUp, prefs).openBlocked).toBe("Claude Code was not found.");
    expect(readiness(null, null, prefs).openBlocked).toBe("Looking…");
  });
  it("is not set up while any file Set up writes is missing, not only the first", () => {
    const noClaudeMd = [file(".mcp.json", "unchanged"), file("AGENTS.md", "unchanged"), file("CLAUDE.md", "create")];
    expect(isSetUp(noClaudeMd)).toBe(false);
    expect(readiness(status(), noClaudeMd, prefs).openBlocked).toBe("Set up the folder first.");
    expect(isSetUp([file(".mcp.json", "unchanged"), file("AGENTS.md", "create")])).toBe(false);
    expect(isSetUp([file(".mcp.json", "unchanged"), file("AGENTS.md", "keep"), file("CLAUDE.md", "unchanged")])).toBe(true);
  });
  it("does not open in a terminal that was not found", () => {
    const mac = status({ platform: "macos", terminals: [{ id: "mac-terminal", label: "Terminal", found: true }, { id: "iterm", label: "iTerm", found: false }] });
    expect(readiness(mac, setUp, { ...prefs, terminal: "iterm" }).openBlocked).toBe("iTerm was not found. Choose another terminal.");
    expect(readiness(mac, setUp, { ...prefs, terminal: "mac-terminal" }).openBlocked).toBeNull();
  });
  it("blocks both when the server is missing or the folder is refused", () => {
    expect(readiness(status({ mcpPath: null }), setUp, prefs).setUpBlocked).toContain("wreckordbox-mcp was not found");
    const refused = readiness(status({ folderProblem: "inside the Library" }), setUp, prefs);
    expect(refused).toEqual({ setUpBlocked: "inside the Library", openBlocked: "inside the Library" });
  });
  it("wants a terminal command for the custom terminal", () => {
    expect(readiness(status(), setUp, { ...prefs, terminal: "custom" }).openBlocked).toBe("Type the terminal command first.");
    expect(readiness(status(), setUp, { ...prefs, terminal: "custom", terminalCommand: "wezterm start" }).openBlocked).toBeNull();
  });
});

describe("the plan's words", () => {
  it("says what happens to each file", () => {
    expect(describeAction(file(".mcp.json", "create"))).toBe(".mcp.json will be written");
    expect(describeAction(file("AGENTS.md", "keep"))).toBe("AGENTS.md is already there and is left as it is");
    expect(hasWork([file("a", "keep"), file("b", "unchanged")])).toBe(false);
    expect(hasWork([file("a", "merge")])).toBe(true);
    expect(isSetUp(null)).toBe(false);
    expect(isSetUp([file(".mcp.json", "merge")])).toBe(false);
  });
  it("shows the home folder as ~", () => {
    expect(homeShort("/home/dj/wreckordbox-assistant", "/home/dj")).toBe("~/wreckordbox-assistant");
    expect(homeShort("/home/djx/a", "/home/dj")).toBe("/home/djx/a");
    expect(homeShort("/srv/a", null)).toBe("/srv/a");
  });
});

describe("stored Assistant preferences", () => {
  it("default to Claude Code, the default folder and prompt, and an automatic terminal", () => {
    expect(sanitisePreferences({}).assistant).toEqual(prefs);
    expect(prefs).toEqual({ proposeOnly: false, passSourcesKeys: false, agent: "claude", customCommand: "", folder: "", prompt: null, terminal: "auto", terminalCommand: "" });
  });
  it("keep what was chosen and drop what is not a choice", () => {
    const kept = sanitisePreferences({ assistant: { agent: "codex", folder: "/a b/ñ", prompt: "hi\n\"x\"", terminal: "ghostty", terminalCommand: "t {}" } }).assistant;
    expect(kept).toEqual({ proposeOnly: false, passSourcesKeys: false, agent: "codex", customCommand: "", folder: "/a b/ñ", prompt: "hi\n\"x\"", terminal: "ghostty", terminalCommand: "t {}" });
    const odd = sanitisePreferences({ assistant: { agent: "rm", folder: 3, prompt: 4, terminal: "evil" } }).assistant;
    expect(odd).toEqual(prefs);
  });
});

describe("needsSetUp", () => {
  it("tells a folder never set up from one set up for another wreckordbox", async () => {
    const { needsSetUp } = await import("./assistant");
    expect(needsSetUp(null)).toBe("Set up the folder first.");
    expect(needsSetUp([{ name: ".mcp.json", action: "create" } as never])).toBe("Set up the folder first.");
    expect(needsSetUp([{ name: ".mcp.json", action: "merge" } as never])).toContain("another wreckordbox");
  });
});
