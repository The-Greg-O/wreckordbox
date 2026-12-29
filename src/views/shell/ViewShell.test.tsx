// @vitest-environment jsdom
/**
 * With no Library open (wbx-m4v), Intake and Review show the quiet note in
 * their place instead of mounting and reading a Library that is not there.
 */
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ShellView } from "@/lib/shellViews";
import type { Platform } from "@/lib/shortcuts";
import { ViewShell } from "./ViewShell";

vi.mock("@/store/usePreferences", () => ({
  usePreferencesContext: () => ({ preferences: { view: { shellTreeWidth: 240 } }, update: () => {} }),
}));
vi.mock("@/lib/themeRoles", () => ({ useFontScales: () => ({ text: 1, numbers: 1 }) }));

const LINUX: Platform = { mac: false, linux: true };
let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  globalThis.IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

function show(view: ShellView, libraryAbsent: string | null) {
  act(() => {
    root.render(
      <ViewShell view={view} onViewChange={() => {}} tree={null} player={null} status={null} library={null} platform={LINUX}
        libraryAbsent={libraryAbsent}
        intake={() => <p data-testid="intake-mounted">Intake reads the Library</p>}
        review={<p data-testid="review-mounted">Review reads the Library</p>} />,
    );
  });
}

const NOTE = "No Library is open yet. Create one or choose one to start.";

for (const view of ["intake", "review"] as const) {
  it(`${view}: with no Library open, the note is shown and the view is not mounted`, () => {
    show(view, NOTE);
    expect(host.querySelector('[data-testid="shell-empty"]')?.textContent).toContain(NOTE);
    expect(host.querySelector(`[data-testid="${view}-mounted"]`)).toBeNull();
  });

  it(`${view}: once a Library is open, the view itself is mounted`, () => {
    show(view, null);
    expect(host.querySelector('[data-testid="shell-empty"]')).toBeNull();
    expect(host.querySelector(`[data-testid="${view}-mounted"]`)).not.toBeNull();
  });
}

it("the Library view is never replaced by the note: its list stays the window's own", () => {
  act(() => {
    root.render(
      <ViewShell view="library" onViewChange={() => {}} tree={null} player={null} status={null} platform={LINUX}
        library={<p data-testid="library-list">list</p>} libraryAbsent={NOTE} />,
    );
  });
  expect(host.querySelector('[data-testid="library-list"]')).not.toBeNull();
  expect(host.querySelector('[data-testid="shell-empty"]')).toBeNull();
});
