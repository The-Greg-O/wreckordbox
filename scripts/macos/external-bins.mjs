/**
 * Builds the `wreckordbox` CLI and the `wreckordbox-mcp` MCP server in
 * release and puts them where the macOS app bundle's `bundle.externalBin`
 * looks for them: `target/external-bin/<name>-<target triple>` (Tauri wants
 * the triple on the file it is given and drops it in the bundle, so they end
 * up as `wreckordbox.app/Contents/MacOS/wreckordbox` and `.../wreckordbox-mcp`,
 * beside the window's own `wreckordbox-desktop`).
 *
 * Run by `pnpm build:macos` (through `beforeBuildCommand` in
 * `src-tauri/tauri.macos-bundle.conf.json`), or by hand:
 *   node scripts/macos/external-bins.mjs [--target <triple>]
 * The triple defaults to `TAURI_ENV_TARGET_TRIPLE` (set by `tauri build`),
 * else the host's. Linux packaging does not use this script.
 */
import { execFileSync } from "node:child_process";
import { copyFileSync, chmodSync, mkdirSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

export const BINARIES = ["wreckordbox", "wreckordbox-mcp"];

const root = fileURLToPath(new URL("../../", import.meta.url));

function hostTriple() {
  const out = execFileSync("rustc", ["-vV"], { cwd: root, encoding: "utf8" });
  const line = out.split("\n").find(l => l.startsWith("host: "));
  if (!line) throw new Error("rustc -vV printed no host triple");
  return line.slice("host: ".length).trim();
}

function main() {
  const args = process.argv.slice(2);
  const flag = args.indexOf("--target");
  const host = hostTriple();
  const target = flag >= 0 ? args[flag + 1] : (process.env.TAURI_ENV_TARGET_TRIPLE || host);
  if (!target) throw new Error("Usage: node scripts/macos/external-bins.mjs [--target <triple>]");

  // Building for the host without --target keeps the output in
  // target/release, where `tauri build` builds the window: one set of
  // release dependencies instead of two.
  const cargo = ["build", "--release", ...BINARIES.flatMap(b => ["-p", b])];
  if (target !== host) cargo.push("--target", target);
  console.log(`external-bins: cargo ${cargo.join(" ")}`);
  execFileSync("cargo", cargo, { cwd: root, stdio: "inherit" });

  const built = target === host ? join(root, "target", "release") : join(root, "target", target, "release");
  const out = join(root, "target", "external-bin");
  mkdirSync(out, { recursive: true });
  for (const name of BINARIES) {
    const from = join(built, name);
    if (!existsSync(from)) throw new Error(`external-bins: ${from} was not built`);
    const to = join(out, `${name}-${target}`);
    copyFileSync(from, to);
    chmodSync(to, 0o755);
    console.log(`external-bins: ${to}`);
  }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
