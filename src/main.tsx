import { StrictMode, Suspense, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "./styles/base.css";
import { loadOldLayout } from "./app/oldLayout";
import { Localization } from "./i18n";
import { loadPreferences } from "./lib/preferences";
import { installPressAfterDrag } from "./lib/pressAfterDrag";
import { syncRekordboxBrowseAtStartup } from "./lib/rekordboxBrowse";
import { followTheme } from "./lib/themeRoles";
import { followUiScale } from "./lib/uiScale";

// Suppress the webview's Reload/Inspect menu in every app window. Leave
// propagation intact so the app's context-menu handlers still receive it.
window.addEventListener("contextmenu", (event) => event.preventDefault());

// The press after a drag and drop gets its `pointerdown` back (WebKitGTK),
// before anything listens for one.
installPressAfterDrag();

// The whole-interface scale, in every window this bundle draws, before any of
// them paints: each opens at the stored scale and follows a change to it.
followUiScale();

// The chrome's colours and face follow the Omarchy theme, in every window.
followTheme();

const el = document.getElementById("root");
if (!el) throw new Error("#root missing from index.html");
const root = createRoot(el);

// The same bundle serves the Preferences, Sync Manager and Log windows: the
// shell opens them at `#preferences/<pane>`, `#sync` and `#log`, and that is
// all each draws.
const preferences = window.location.hash.startsWith("#preferences");
const sync = window.location.hash.startsWith("#sync");
const log = window.location.hash.startsWith("#log");

function mount(view: ReactNode) {
  root.render(
    <StrictMode>
      <Localization>
        <Suspense fallback={null}>{view}</Suspense>
      </Localization>
    </StrictMode>,
  );
}

// A secondary window's code is its own chunk, loaded here before the first
// render rather than through `lazy`. React 19 holds a Suspense boundary's
// content back until 300 ms after its fallback was shown, so a lazy root
// kept every window blank for that long although its chunk had arrived in a
// few milliseconds.
function secondaryWindow(): Promise<ReactNode> | null {
  if (preferences) return import("./views/settings/PreferencesWindow").then(({ PreferencesWindow }) => <PreferencesWindow />);
  if (sync) return import("./views/sync/SyncWindow").then(({ SyncWindow }) => <SyncWindow />);
  if (log) return import("./views/log/LogView").then(({ LogWindow }) => <LogWindow />);
  return null;
}

// Finish evaluating this entry module before loading the mock backend. The
// production bundle can share code back into this module, so a top-level await
// on that dynamic import would leave both sides waiting and the window blank.
const view = secondaryWindow();
const browse = preferences || sync || log ? Promise.resolve() : syncRekordboxBrowseAtStartup().catch(() => {});
// The old layout's own parts are a chunk the view shell never loads. A window
// that starts in the old layout has them before its first render, so it
// still mounts whole; a failed load is shown by the window itself.
const oldLayout = view !== null || loadPreferences().view.viewShell ? null : loadOldLayout().catch(() => null);
const mainWindow = view ?? Promise.all([import("./app/App"), oldLayout]).then(([{ App }]) => <App />);
void Promise.all([mainWindow, browse]).then(([element]) => mount(element));
