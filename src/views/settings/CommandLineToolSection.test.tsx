/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { __setBackend } from "@/ipc/client";
import { mockCliTool } from "@/ipc/mock-cli-tool";
import type { Backend } from "@/ipc/types";
import { CommandLineToolSection } from "./CommandLineToolSection";

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setBackend(null);
});

async function show(backend: Partial<Backend>) {
  __setBackend(backend as Backend);
  act(() => { root.render(<CommandLineToolSection />); });
  await act(async () => { await Promise.resolve(); });
}

function button(name: string) {
  return [...host.querySelectorAll("button")].find(b => b.textContent === name);
}

describe("Command-line tool", () => {
  it("is not shown where the app does not carry the tool", async () => {
    await show(mockCliTool(false));
    expect(host.textContent).toBe("");
  });

  it("is not shown by a backend that does not know it", async () => {
    await show({});
    expect(host.textContent).toBe("");
  });

  it("installs, shows the exact path and the PATH line, and removes", async () => {
    await show(mockCliTool(true));
    expect(host.textContent).toContain("/Users/dj/.local/bin/wreckordbox");
    expect(host.textContent).toContain("Not installed");
    expect(host.textContent).not.toContain("~/.zprofile");

    act(() => { button("Install the command-line tool")!.click(); });
    await act(async () => { await Promise.resolve(); });
    expect(host.textContent).toContain("Installed");
    expect(host.querySelector("code")?.textContent).toBe('export PATH="$HOME/.local/bin:$PATH"');

    act(() => { button("Remove the command-line tool")!.click(); });
    await act(async () => { await Promise.resolve(); });
    expect(host.textContent).toContain("Not installed");
  });

  it("says why it cannot install, and offers no button that would fail", async () => {
    const tool = mockCliTool(true);
    const problem = "/Users/dj/.local/bin/wreckordbox is a file, not a link; remove it first if you want this app's.";
    await show({ ...tool, cliTool: async () => ({ ...(await tool.cliTool()), problem }) });
    expect(host.textContent).toContain(problem);
    expect(button("Install the command-line tool")!.disabled).toBe(true);
  });
});
