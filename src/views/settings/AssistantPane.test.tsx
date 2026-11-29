/** @vitest-environment jsdom */
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { __setAssistant, createMockAssistant, type AssistantBackend } from "@/ipc/assistant";
import { __setBackend } from "@/ipc/client";
import { __setSources, createMockSources } from "@/ipc/sources";
import type { Backend } from "@/ipc/types";
import { DEFAULT_STARTER_PROMPT } from "@/lib/assistant";
import { DEFAULT_PREFERENCES, type Preferences } from "@/lib/preferences";
import { PreferencesProvider } from "@/store/usePreferences";
import { AssistantPane } from "./AssistantPane";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

let host: HTMLDivElement;
let root: Root;
let current: Preferences;

function backendWith(
  protectLibrary: boolean,
  options: {
    proposeOnly?: boolean;
    setAssistantsProposeOnly?: (on: boolean) => Promise<{ proposeOnly: boolean; revision: number }>;
  } = {},
): Backend {
  let state = { proposeOnly: options.proposeOnly ?? false, revision: 1 };
  const listeners = new Set<(now: { proposeOnly: boolean; revision: number }) => void>();
  return {
    libraryProtection: () => Promise.resolve({ protectLibrary, revision: 1 }),
    onLibraryProtectionChanged: () => Promise.resolve(() => undefined),
    assistantsProposeOnly: () => Promise.resolve(state),
    setAssistantsProposeOnly: options.setAssistantsProposeOnly ?? ((on: boolean) => {
      state = { proposeOnly: on, revision: state.revision + 1 };
      listeners.forEach((listener) => listener(state));
      return Promise.resolve(state);
    }),
    onAssistantsProposeOnlyChanged: (listener: (now: { proposeOnly: boolean; revision: number }) => void) => {
      listeners.add(listener);
      return Promise.resolve(() => { listeners.delete(listener); });
    },
  } as unknown as Backend;
}

function Harness({ initial }: { initial: Preferences }) {
  const [preferences, setPreferences] = useState(initial);
  current = preferences;
  return (
    <PreferencesProvider value={{
      preferences,
      update: (pane, change) => setPreferences((p) => ({ ...p, [pane]: { ...p[pane], ...change } })),
      reset: vi.fn(),
    }}>
      <AssistantPane />
    </PreferencesProvider>
  );
}

async function show(assistant: AssistantBackend, options: { protectLibrary?: boolean; prefs?: Partial<Preferences["assistant"]> } = {}) {
  __setAssistant(assistant);
  __setBackend(backendWith(options.protectLibrary ?? true));
  const initial = { ...DEFAULT_PREFERENCES, assistant: { ...DEFAULT_PREFERENCES.assistant, ...options.prefs } };
  act(() => root.render(<Harness initial={initial} />));
  await settle();
}

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
}

const button = (name: string) => [...host.querySelectorAll("button")].find((b) => b.textContent === name);
const byTest = (id: string) => host.querySelector(`[data-testid="${id}"]`);

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setAssistant(null);
  __setBackend(null);
  __setSources(null);
});

it("finds Claude Code, sets the folder up after showing what it writes, then opens the terminal", async () => {
  const assistant = createMockAssistant();
  await show(assistant);
  expect(byTest("assistant-agent-found")?.textContent).toContain("Found: /opt/homebrew/bin/claude");
  expect(byTest("assistant-folder")?.textContent).toBe("~/wreckordbox-assistant");
  expect(byTest("assistant-mcp")?.textContent).toContain("Contents/MacOS/wreckordbox-mcp");
  expect(button("Open in terminal")?.disabled).toBe(true);
  expect(byTest("assistant-open-blocked")?.textContent).toBe("Set up the folder first.");

  act(() => button("Set up folder")?.click());
  await settle();
  const review = host.querySelector('[aria-label="What Set up will do"]');
  expect([...review!.querySelectorAll("li")].map((li) => li.textContent)).toEqual([
    ".mcp.json will be written", "AGENTS.md will be written", "CLAUDE.md will be written",
  ]);
  expect(review?.textContent).toContain("It is not a change to the Library.");

  act(() => button("Write these files")?.click());
  await settle();
  expect(host.textContent).toContain("Set up: wrote .mcp.json, AGENTS.md, CLAUDE.md.");
  expect(byTest("assistant-set-up")?.textContent).toBe("Set up for Claude Code.");
  expect(button("Open in terminal")?.disabled).toBe(false);

  act(() => button("Open in terminal")?.click());
  await settle();
  expect(byTest("assistant-launched")?.textContent).toBe("Opened a terminal running Claude Code in ~/wreckordbox-assistant.");
  expect(assistant.launched[0]?.argv.slice(0, 3)).toEqual(["/usr/bin/open", "-a", "Terminal"]);
});

it("says plainly how to install an agent that is not found, and opens its install page only on a click", async () => {
  const assistant = createMockAssistant({ agentFound: false });
  const openPage = vi.spyOn(assistant, "openPage");
  await show(assistant, { prefs: { agent: "codex" } });
  expect(byTest("assistant-agent-found")?.textContent).toContain("Codex is not installed.");
  expect(openPage).not.toHaveBeenCalled();
  act(() => button("Install page")?.click());
  expect(openPage).toHaveBeenCalledWith("https://github.com/openai/codex");
});

it("disables Set up when wreckordbox-mcp is not found", async () => {
  await show(createMockAssistant({ mcpFound: false }));
  expect(byTest("assistant-mcp")?.textContent).toContain("wreckordbox-mcp was not found");
  expect(button("Set up folder")?.disabled).toBe(true);
  expect(button("Open in terminal")?.disabled).toBe(true);
});

it("refuses a folder inside the Library", async () => {
  await show(createMockAssistant(), { prefs: { folder: "/Users/dj/Library/Pioneer/rekordbox/agent" } });
  expect(host.textContent).toContain("That folder is inside the Library.");
  expect(button("Set up folder")?.disabled).toBe(true);
  expect(button("Use the default")).toBeDefined();
});

it("says what it means when this window does not host the service and Library Protection is off", async () => {
  await show(createMockAssistant({ hostsService: false }), { protectLibrary: false });
  const lines = byTest("assistant-library-lines")?.textContent ?? "";
  expect(lines).toContain("This window is not hosting the Library service.");
  expect(lines).toContain("Library Protection is off: the agent can change the Library once you agree to a change.");
});

it("says Library Protection is on and the service is hosted here without a warning", async () => {
  await show(createMockAssistant());
  const lines = byTest("assistant-library-lines")?.textContent ?? "";
  expect(lines).not.toContain("not hosting");
  expect(lines).toContain("Library Protection is on");
});

it("shows the change before merging into an existing .mcp.json, and keeps existing notes", async () => {
  const assistant = createMockAssistant();
  const plan = await assistant.plan("claude", "");
  await assistant.setUp("claude", "", plan);
  // Somebody else's server, and their own AGENTS.md, since.
  const merged = vi.spyOn(assistant, "plan").mockResolvedValue([
    { name: ".mcp.json", action: "merge", before: '{"mcpServers":{"other":{}}}', after: '{"mcpServers":{"other":{},"wreckordbox":{}}}' },
    { name: "AGENTS.md", action: "keep", before: "mine", after: "mine" },
    { name: "CLAUDE.md", action: "unchanged", before: "@AGENTS.md\n", after: "@AGENTS.md\n" },
  ]);
  await show(assistant);
  act(() => button("Set up folder")?.click());
  await settle();
  const review = host.querySelector('[aria-label="What Set up will do"]');
  expect(review?.textContent).toContain(".mcp.json is already there: the wreckordbox server will be added to it, everything else in it kept");
  expect(review?.textContent).toContain("AGENTS.md is already there and is left as it is");
  expect(review?.querySelector("details summary")?.textContent).toBe("Show the change");
  expect(review?.querySelector("pre")?.textContent).toBe('{"mcpServers":{"other":{}}}');
  expect(button("Merge and write")).toBeDefined();
  act(() => button("Cancel")?.click());
  expect(host.querySelector('[aria-label="What Set up will do"]')).toBeNull();
  merged.mockRestore();
});

it("remembers the agent, the custom command and an edited prompt, and goes back to the default prompt", async () => {
  await show(createMockAssistant());
  const prompt = host.querySelector<HTMLTextAreaElement>('textarea[aria-label="Starter prompt"]')!;
  expect(prompt.value).toBe(DEFAULT_STARTER_PROMPT);
  act(() => {
    // React's own value setter, so the change is seen as typed.
    // eslint-disable-next-line @typescript-eslint/unbound-method
    const setter = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
    setter.call(prompt, "Say \"hi\"\nthen wait");
    prompt.dispatchEvent(new Event("input", { bubbles: true }));
  });
  expect(current.assistant.prompt).toBe("Say \"hi\"\nthen wait");
  act(() => button("Use the default prompt")?.click());
  expect(current.assistant.prompt).toBeNull();

  const custom = host.querySelector<HTMLInputElement>('input[type="radio"][value="custom"]')!;
  act(() => custom.click());
  // A typed command is looked up once the typing stops.
  await act(async () => { await new Promise((r) => setTimeout(r, 450)); });
  await settle();
  expect(current.assistant.agent).toBe("custom");
  expect(byTest("assistant-agent-found")?.textContent).toContain("Type the command that starts your agent.");
});

it("asks for a terminal command when the custom terminal is chosen", async () => {
  await show(createMockAssistant(), { prefs: { terminal: "custom" } });
  expect(host.querySelector('input[aria-label="Terminal command"]')).not.toBeNull();
  expect(host.textContent).toContain("stands for the launcher");
});

it("asks afresh when Check again is clicked, so an agent installed since is found", async () => {
  const assistant = createMockAssistant();
  const status = vi.spyOn(assistant, "status");
  await show(assistant);
  expect(status.mock.calls.at(-1)?.[0].fresh).toBe(false);
  act(() => button("Check again")?.click());
  await settle();
  expect(status.mock.calls.at(-1)?.[0].fresh).toBe(true);
});

it("tells a Codex user to trust the folder on its first start", async () => {
  await show(createMockAssistant(), { prefs: { agent: "codex" } });
  expect(byTest("assistant-first-start")?.textContent).toContain("only for a folder you trust");
});

it("sets up Antigravity's workspace plugin, and adds it to Antigravity's own settings only on the button that says so", async () => {
  const assistant = createMockAssistant();
  await show(assistant, { prefs: { agent: "antigravity" } });
  expect(byTest("assistant-agent-found")?.textContent).toContain("/opt/homebrew/bin/agy");
  act(() => button("Set up folder")?.click());
  await settle();
  const review = host.querySelector('[aria-label="What Set up will do"]');
  expect([...review!.querySelectorAll("li")].map((li) => li.textContent)).toEqual([
    ".agents/plugins/wreckordbox/plugin.json will be written",
    ".agents/plugins/wreckordbox/mcp_config.json will be written",
    "AGENTS.md will be written",
  ]);
  const settings = host.querySelector('[aria-label="Antigravity\'s own settings"]');
  expect(settings?.textContent).toContain("every folder");
  expect(settings?.textContent).toContain("~/.gemini/config/mcp_config.json");
  expect(byTest("assistant-register-command")?.textContent).toBe("/opt/homebrew/bin/agy mcp add wreckordbox -- /Applications/wreckordbox.app/Contents/MacOS/wreckordbox-mcp");
  expect(assistant.registered).toEqual([]);
  act(() => button("Add to Antigravity's settings for every folder")?.click());
  await settle();
  expect(assistant.registered).toEqual(["antigravity"]);
  expect(host.textContent).toContain('Added MCP server "wreckordbox" (stdio)');
});

it("sets up Grok's project config and offers no global change", async () => {
  await show(createMockAssistant(), { prefs: { agent: "grok" } });
  act(() => button("Set up folder")?.click());
  await settle();
  const review = host.querySelector('[aria-label="What Set up will do"]');
  expect(review?.querySelector("li")?.textContent).toBe(".grok/config.toml will be written");
  expect(host.querySelector('[aria-label="Antigravity\'s own settings"]')).toBeNull();
});

it("does not open in iTerm when iTerm is not installed", async () => {
  const assistant = createMockAssistant();
  await show(assistant, { prefs: { terminal: "iterm" } });
  act(() => button("Set up folder")?.click());
  await settle();
  act(() => button("Write these files")?.click());
  await settle();
  expect(button("Open in terminal")?.disabled).toBe(true);
  expect(byTest("assistant-open-blocked")?.textContent).toBe("iTerm was not found. Choose another terminal.");
});

it("offers the Sources keys switch (default off), lists the variables, and passes the choice to launch", async () => {
  __setSources(createMockSources({
    values: { discogs: { token: "discogs-secret-token-9999" } },
  }));
  const assistant = createMockAssistant();
  const launchSpy = vi.spyOn(assistant, "launch");
  await show(assistant);

  const varsText = byTest("assistant-sources-vars")?.textContent ?? "";
  expect(varsText).toContain("WRECKORDBOX_MUSICBRAINZ_CONTACT");
  expect(varsText).toContain("WRECKORDBOX_ACOUSTID_KEY");
  expect(varsText).toContain("WRECKORDBOX_ACOUSTID_USER_KEY");
  expect(varsText).toContain("WRECKORDBOX_DISCOGS_TOKEN");
  expect(varsText).not.toContain("discogs-secret-token-9999");

  // The pane has more than one switch: take the one labelled for Sources keys.
  const toggle = [...host.querySelectorAll<HTMLLabelElement>("label")]
    .find((label) => label.textContent?.includes("Give the assistant my Sources keys"))
    ?.querySelector<HTMLInputElement>('input[role="switch"]');
  expect(toggle).toBeTruthy();
  if (!toggle) throw new Error("no Sources keys switch");
  expect(toggle.checked).toBe(false);
  expect(current.assistant.passSourcesKeys).toBe(false);

  // Set up folder so Open in terminal is enabled.
  act(() => button("Set up folder")?.click());
  await settle();
  act(() => button("Write these files")?.click());
  await settle();

  act(() => button("Open in terminal")?.click());
  await settle();
  expect(launchSpy).toHaveBeenLastCalledWith(expect.objectContaining({ passSourcesKeys: false }));

  // Turn the switch on and launch again.
  act(() => toggle.click());
  await settle();
  expect(current.assistant.passSourcesKeys).toBe(true);
  act(() => button("Open in terminal")?.click());
  await settle();
  expect(launchSpy).toHaveBeenLastCalledWith(expect.objectContaining({ passSourcesKeys: true }));
});

it("reads and toggles Assistants may only propose through the backend", async () => {
  const setProposeOnly = vi.fn((on: boolean) => Promise.resolve({ proposeOnly: on, revision: 2 }));
  __setAssistant(createMockAssistant());
  __setBackend(backendWith(false, { proposeOnly: false, setAssistantsProposeOnly: setProposeOnly }));
  act(() => root.render(<Harness initial={DEFAULT_PREFERENCES} />));
  await settle();

  const toggle = host.querySelector<HTMLInputElement>('input[type="checkbox"][aria-label="Assistants may only propose"]')
    ?? [...host.querySelectorAll<HTMLLabelElement>("label")]
      .find((label) => label.textContent?.includes("Assistants may only propose"))
      ?.querySelector<HTMLInputElement>('input[type="checkbox"]');
  expect(toggle).not.toBeNull();
  expect(toggle!.checked).toBe(false);

  act(() => toggle!.click());
  await settle();
  expect(setProposeOnly).toHaveBeenCalledWith(true);
  expect(toggle!.checked).toBe(true);
  expect(current.assistant.proposeOnly).toBe(true);
});
