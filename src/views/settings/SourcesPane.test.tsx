/** @vitest-environment jsdom */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { __setSources, createMockSources, type SourcesBackend } from "@/ipc/sources";
import { SourcesPane } from "./SourcesPane";

declare global {
  var IS_REACT_ACT_ENVIRONMENT: boolean;
}

let host: HTMLDivElement;
let root: Root;

async function show(backend: SourcesBackend) {
  __setSources(backend);
  act(() => root.render(<SourcesPane />));
  await settle();
}

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => { await new Promise((r) => setTimeout(r, 0)); });
}

function setInput(input: HTMLInputElement, value: string) {
  act(() => {
    // eslint-disable-next-line @typescript-eslint/unbound-method
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function sectionOf(name: string): HTMLElement {
  const found = [...host.querySelectorAll("section")].find(
    (s) => s.getAttribute("aria-label") === name,
  );
  if (!found) throw new Error(`no section ${name}`);
  return found;
}

function buttonIn(container: ParentNode, label: string): HTMLButtonElement {
  const found = [...container.querySelectorAll("button")].find((b) => b.textContent === label);
  if (!found) throw new Error(`no button ${label}`);
  return found;
}

beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  __setSources(null);
});

it("shows all three sources with links, storage notice, offline statement, and no test-key button", async () => {
  const backend = createMockSources({ storagePath: "~/.config/wreckordbox/sources.json" });
  const openPage = vi.spyOn(backend, "openPage");
  await show(backend);

  const info = host.querySelector('[data-testid="sources-storage-info"]')?.textContent ?? "";
  expect(info).toContain("~/.config/wreckordbox/sources.json");
  expect(info).toContain("0600");
  expect(host.textContent).toContain("never uses the network");
  expect(host.textContent).not.toMatch(/test this key/i);

  // Links open in the system browser only on click, matching the report's URLs.
  expect(openPage).not.toHaveBeenCalled();
  act(() => buttonIn(sectionOf("MusicBrainz"), "User-Agent and rate-limiting guide").click());
  expect(openPage).toHaveBeenCalledWith("https://musicbrainz.org/doc/MusicBrainz_API/Rate_Limiting");

  act(() => buttonIn(sectionOf("AcoustID"), "Register an application").click());
  expect(openPage).toHaveBeenCalledWith("https://acoustid.org/new-application");

  act(() => buttonIn(sectionOf("Discogs"), "Developer settings (personal access token)").click());
  expect(openPage).toHaveBeenCalledWith("https://www.discogs.com/settings/developers");
});

it("keeps stored secrets masked until Show is clicked for one field, and hides them again immediately on Hide", async () => {
  const backend = createMockSources({
    values: {
      musicbrainz: { contact: "dj@example.test" },
      discogs: { token: "discogs-super-secret-4321" },
    },
  });
  const readSpy = vi.spyOn(backend, "read");
  await show(backend);

  // Initial load asks for masked values only; neither secret appears in the DOM.
  expect(readSpy).toHaveBeenLastCalledWith(null);
  expect(host.textContent).not.toContain("discogs-super-secret-4321");
  expect(host.textContent).not.toContain("dj@example.test");
  expect(host.querySelector('[data-testid="source-masked-discogs-token"]')?.textContent).toContain("••••••••4321");

  const discogsSection = sectionOf("Discogs");
  const discogsInput = discogsSection.querySelector<HTMLInputElement>('input[aria-label="Discogs Personal access token"]')!;
  expect(discogsInput.type).toBe("password");
  expect(discogsInput.value).toBe("");

  // Click Show on Discogs token -> requests reveal for that single field only.
  act(() => buttonIn(discogsSection, "Show").click());
  await settle();
  expect(readSpy).toHaveBeenLastCalledWith({ source: "discogs", field: "token" });
  expect(discogsInput.type).toBe("text");
  expect(discogsInput.value).toBe("discogs-super-secret-4321");
  // MusicBrainz contact remains masked and unrevealed.
  const mbInput = sectionOf("MusicBrainz").querySelector<HTMLInputElement>('input[aria-label="MusicBrainz Contact string (User-Agent)"]')!;
  expect(mbInput.type).toBe("password");
  expect(mbInput.value).toBe("");

  // Click Hide -> switches back to password and clears revealed value from input.
  act(() => buttonIn(discogsSection, "Hide").click());
  expect(discogsInput.type).toBe("password");
  expect(discogsInput.value).toBe("");
});

it("saves edited fields, preserves untouched sibling fields, and clears a source cleanly", async () => {
  const backend = createMockSources({
    values: { acoustid: { application_key: "app-key-original-1111" } },
  });
  const saveSpy = vi.spyOn(backend, "save");
  const clearSpy = vi.spyOn(backend, "clear");
  await show(backend);

  const aid = sectionOf("AcoustID");
  const userInput = aid.querySelector<HTMLInputElement>('input[aria-label="AcoustID User key (required from 1 January 2027)"]')!;
  setInput(userInput, "user-key-added-2222");

  act(() => buttonIn(aid, "Save").click());
  await settle();

  // Only the edited field was sent; application_key stayed untouched.
  expect(saveSpy).toHaveBeenCalledWith("acoustid", { user_key: "user-key-added-2222" });
  expect(host.querySelector('[data-testid="source-masked-acoustid-application_key"]')?.textContent).toContain("••••••••1111");
  expect(host.querySelector('[data-testid="source-masked-acoustid-user_key"]')?.textContent).toContain("••••••••2222");
  expect(userInput.value).toBe("");
  expect(aid.textContent).toContain("Saved AcoustID.");

  // Clear removes all fields for AcoustID.
  act(() => buttonIn(aid, "Clear").click());
  await settle();
  expect(clearSpy).toHaveBeenCalledWith("acoustid");
  expect(host.querySelector('[data-testid="source-masked-acoustid-application_key"]')).toBeNull();
  expect(host.querySelector('[data-testid="source-masked-acoustid-user_key"]')).toBeNull();
  expect(aid.textContent).toContain("Cleared AcoustID.");
});

it("toggles the command-line access switch (default off)", async () => {
  const backend = createMockSources();
  const setCliSpy = vi.spyOn(backend, "setCliRead");
  await show(backend);

  const cliSection = sectionOf("Command-line access");
  const toggle = cliSection.querySelector<HTMLInputElement>('input[role="switch"]')!;
  expect(toggle.checked).toBe(false);

  act(() => toggle.click());
  await settle();
  expect(setCliSpy).toHaveBeenCalledWith(true);
  expect(toggle.checked).toBe(true);
});

it("reports a corrupt file and disables saving until it is fixed", async () => {
  const backend = createMockSources({
    corruptError: "The Sources file at ~/.config/wreckordbox/sources.json could not be read (not valid JSON) and was left untouched.",
  });
  await show(backend);

  expect(host.textContent).toContain("left untouched");
  const discogs = sectionOf("Discogs");
  const input = discogs.querySelector<HTMLInputElement>("input")!;
  expect(input.disabled).toBe(true);
  expect(buttonIn(discogs, "Save").disabled).toBe(true);
});
