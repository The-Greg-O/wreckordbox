import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

const knownLanes = [
  "frontend_lint",
  "frontend_typecheck",
  "frontend_build",
  "frontend_unit",
  "frontend_e2e",
  "frontend_budget",
  "scripts",
  "rust",
  "windows_rust",
  "windows_file_drop",
  "linux_window",
  "macos_intel",
  "nix_source",
];

// Disabled until portable hosted implementations are available.
export const disabledLanes = ["windows_rust", "windows_file_drop", "macos_intel", "nix_source"];
export const validationKeys = knownLanes.filter(key => !disabledLanes.includes(key));

function emptyPlan() {
  return Object.fromEntries(validationKeys.map(key => [key, false]));
}

function enable(plan, ...keys) {
  for (const key of keys) {
    if (validationKeys.includes(key)) plan[key] = true;
  }
}

function enableFrontend(plan) {
  enable(
    plan,
    "frontend_lint",
    "frontend_typecheck",
    "frontend_unit",
  );
}

/** Lanes a draft pull request leaves for when it is marked ready. */
export const readyOnlyLanes = ["frontend_e2e", "linux_window"];

/**
 * `draft` keeps to the quick lanes. A draft still selects `rust`, which the
 * workflow then narrows to Clippy and the safety tests.
 */
export function planValidation(paths, { all = false, draft = false } = {}) {
  const plan = planPaths(paths, { all });
  if (draft) for (const lane of readyOnlyLanes) plan[lane] = false;
  return plan;
}

function planPaths(paths, { all }) {
  const plan = emptyPlan();
  if (all) {
    enable(plan, ...validationKeys);
    return plan;
  }

  for (const rawPath of paths) {
    const path = rawPath.replace(/^\.\//, "").trim();
    if (!path) continue;

    // PR checks stay intentionally focused; the nightly runs all supported lanes.
    // A lane's own workflow change exercises that lane, while orchestration
    // and packaging changes rely on actionlint here and the nightly run.
    if (/^\.github\/workflows\/.*\.ya?ml$/.test(path)) {
      enable(plan, "scripts");
      if (path.endsWith("validate-rust.yml")) enable(plan, "rust");
      if (path.endsWith("validate-windows.yml")) {
        enable(plan, "windows_rust", "windows_file_drop");
      }
      if (path.endsWith("validate-linux.yml")) enable(plan, "linux_window");
      if (path.endsWith("validate-macos.yml")) enable(plan, "macos_intel");
      if (
        path.endsWith("validate-nix.yml") ||
        path.endsWith("nix.yml") ||
        path.endsWith("nix-update.yml")
      ) {
        enable(plan, "nix_source");
      }
      if (path.endsWith("validate-frontend.yml")) {
        enableFrontend(plan);
        enable(plan, "frontend_e2e");
      }
      if (path.endsWith("validation.yml") || path.endsWith("ci.yml")) {
        enableFrontend(plan);
        enable(plan, "rust");
      }
      continue;
    }

    if (/^\.github\/actions\//.test(path)) {
      enable(plan, "scripts");
      if (path.startsWith(".github/actions/nix-smoke/")) enable(plan, "nix_source");
      continue;
    }

    // The AppImage's GTK hook is tested by scripts/appimage-gtk-hook.test.mjs.
    if (path.startsWith("packaging/appimage/")) {
      enable(plan, "scripts");
      continue;
    }

    // The Nix source package depends on the flake and its pinned hashes.
    if (path === "flake.nix" || path === "flake.lock" || path.startsWith("packaging/nix/")) {
      enable(plan, "nix_source");
      continue;
    }

    if (/^(Cargo\.toml|Cargo\.lock|rust-toolchain(?:\.toml)?|\.cargo\/)/.test(path)) {
      enable(plan, "rust");
      continue;
    }

    // Backups flush and rename files, which Windows handles differently.
    if (/^(src-tauri\/src\/backup|crates\/rbl-backup\/|crates\/rbl-core\/src\/durable\.rs$)/.test(path)) {
      enable(plan, "rust", "windows_rust");
      continue;
    }

    // rb_file_id is the NTFS file index on Windows, read through a cfg(windows)
    // Win32 call; the crate manifest holds that dependency.
    if (path === "crates/rbl-db/src/file_id.rs" || path === "crates/rbl-db/Cargo.toml") {
      enable(plan, "rust", "windows_rust");
      continue;
    }

    // USB eject on Windows is cfg(windows) Plug and Play and volume FFI in
    // rbl-devices; the manifest holds its windows-sys features.
    if (/^crates\/rbl-devices\/(src\/eject(?:\.rs$|\/)|Cargo\.toml$)/.test(path)) {
      enable(plan, "rust", "windows_rust");
      continue;
    }

    if (path.startsWith("src-tauri/")) {
      enable(plan, "rust");
      // Installer hooks and scripts only ever run on Windows. The file-drop
      // bridge has a cfg(windows) WebView2 half and the manifest holds the
      // cfg(windows) dependencies; the Linux lane compiles neither.
      if (
        path.startsWith("src-tauri/windows/") ||
        path === "src-tauri/src/file_drop.rs" ||
        path === "src-tauri/Cargo.toml"
      ) {
        enable(plan, "windows_rust");
      }
      continue;
    }

    if (path.endsWith(".rs") || path.endsWith(".toml") || /^(crates|iTunes)\//.test(path)) {
      enable(plan, "rust");
      continue;
    }

    if (/^(package\.json|pnpm-lock\.yaml|eslint\.config\.[cm]?[jt]s|vitest\.config\.[cm]?[jt]s|vite\.config\.[cm]?[jt]s|tsconfig(?:\.[^.]+)?\.json)$/.test(path)) {
      enableFrontend(plan);
      enable(plan, "frontend_build");
      enable(plan, "scripts");
      if (/^(package\.json|pnpm-lock\.yaml|vite\.config\.)/.test(path)) enable(plan, "frontend_e2e");
      continue;
    }

    if (/^playwright\.config\.[cm]?[jt]s$/.test(path)) {
      enable(plan, "frontend_lint", "frontend_typecheck", "frontend_build", "frontend_e2e");
      continue;
    }

    if (path.startsWith("src/")) {
      // Nothing runs the browser suite between the merge and the nightly run,
      // so the window's own source selects it before the merge.
      enable(plan, "frontend_lint", "frontend_typecheck", "frontend_unit");
      if (!/\.test\.[cm]?[jt]sx?$/.test(path)) enable(plan, "frontend_e2e");
      if (/^src\/ipc\/file-drop(?:\.|\/)/.test(path)) enable(plan, "windows_file_drop");
      continue;
    }

    if (path.startsWith("e2e/")) {
      enable(plan, "frontend_lint", "frontend_typecheck", "frontend_build", "frontend_e2e");
      continue;
    }

    if (/^(public\/|index\.html$)/.test(path)) {
      enable(plan, "frontend_build", "frontend_e2e");
      continue;
    }

    if (path.startsWith("design/")) {
      enable(plan, "frontend_typecheck", "frontend_unit");
      continue;
    }

    if (path.startsWith("scripts/")) {
      enable(plan, "scripts");
      if (/^scripts\/(?:cleanup(?:\.test)?\.mjs|startup-chunks\.test\.ts)$/.test(path)) enable(plan, "frontend_unit");
      if (/\.[cm]?ts$/.test(path)) enable(plan, "frontend_typecheck");
      if (/^scripts\/(?:check-(?:bundle-size|perf-budgets)|startup-chunks)\./.test(path)) {
        enable(plan, "frontend_build", "frontend_budget");
      }
      continue;
    }

    if (path === "perf-budgets.json") {
      enable(plan, "frontend_build", "frontend_budget");
    }
  }

  return plan;
}

export function formatGithubOutput(plan) {
  const frontend = validationKeys
    .filter(key => key.startsWith("frontend_"))
    .some(key => plan[key]);
  return [
    ...validationKeys.map(key => `${key}=${plan[key]}`),
    `frontend=${frontend}`,
  ].join("\n");
}

function main() {
  const all = process.argv.includes("--all");
  const draft = process.argv.includes("--draft");
  const paths = all ? [] : readFileSync(0, "utf8").split(/\0|\r?\n/);
  const plan = planValidation(paths, { all, draft });
  process.stdout.write(`${formatGithubOutput(plan)}\n`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main();
