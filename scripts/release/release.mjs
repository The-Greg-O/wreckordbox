#!/usr/bin/env node
/**
 * Release wreckordbox from a version tag that already exists on the remote's
 * main branch. See docs/development/releases.md; `--help` lists the options.
 *
 * 1. Refuses unless this checkout is clean, the tag is a wreckordbox tag on
 *    <remote>/main, the shell is not set up for tests, and (unless --dry-run)
 *    a notes file is given and the signing identity is readable in its
 *    keychain. Finds the previous release.
 * 2. Checks the tag out in a temporary worktree; refuses unless every version
 *    file says the tag's version, and unless no shipped crate is built with a
 *    test-only feature.
 * 3. macOS: `pnpm build:macos`, scripts/macos/check-bundle.sh, then
 *    scripts/release/sign-macos.sh (sign, notarise, staple, spctl), the
 *    checks again on the signed app, then scripts/release/make-dmg.sh (a disk
 *    image with the licence files, signed and notarised too).
 * 4. Linux: the Linux build hook builds the release binaries from a source
 *    archive; they are packed with a README and the licence.
 * 5. SHA256SUMS and the release notes.
 * 6. Prints what it will publish and runs `gh release create --verify-tag`
 *    (which never makes a tag), unless --dry-run.
 *
 * It never creates, moves or pushes a tag, and never writes outside the
 * temporary worktree and the output folder.
 */
import { execFileSync, spawnSync } from "node:child_process";
import {
  copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";

import {
  LICENCE_FILES, USAGE, artifactNames, beadIds, githubRepo, isDryRunNotes, linuxReadme, missingSigning, parseArgs,
  parseNotes, previousRelease, readVersions, releaseCandidates, renderNotes, sha256Line, testEnvironment, testFeatures,
  versionFromTag, versionMismatches,
} from "./lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SHIPPED = ["wreckordbox", "wreckordbox-mcp", "rbxport"];
/** Exit code a Linux build hook uses to say "no Linux build environment here". */
const HOOK_UNAVAILABLE = 3;

const say = text => console.log(`release: ${text}`);
const step = text => console.log(`\n==== ${text}`);
function die(text) {
  console.error(`release: REFUSED: ${text}`);
  process.exit(1);
}
function git(args, cwd, options = {}) {
  return execFileSync("git", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], ...options }).trim();
}
function tryGit(args, cwd) {
  const r = spawnSync("git", args, { cwd, encoding: "utf8" });
  return r.status === 0 ? r.stdout.trim() : null;
}
/** Runs a command with output on the terminal; dies when it fails. */
function run(cmd, args, { cwd, env, what } = {}) {
  say(`$ ${[cmd, ...args].join(" ")}${cwd ? `   (in ${cwd})` : ""}`);
  const r = spawnSync(cmd, args, { cwd, env, stdio: "inherit" });
  if (r.status !== 0) die(`${what ?? cmd} failed (exit ${r.status ?? r.signal})`);
}
const size = path => {
  const bytes = statSync(path).size;
  return bytes > 1 << 20 ? `${(bytes / (1 << 20)).toFixed(1)} MB` : `${(bytes / 1024).toFixed(1)} KB`;
};

let opts;
try {
  opts = parseArgs(process.argv.slice(2));
} catch (error) {
  console.error(`${error.message}\n\n${USAGE}`);
  process.exit(2);
}
if (opts.help) {
  console.log(USAGE);
  process.exit(0);
}

const tag = opts.tag;
const version = versionFromTag(tag);
if (!version) die(`${tag} is not a version tag (vX.Y.Z or vX.Y.Z-pre)`);
const names = artifactNames(version);

// ---- 1. Checks before anything is built
step(`checks for ${tag}${opts.dryRun ? " (DRY RUN: nothing will be signed, notarised or published)" : ""}`);
const testVars = testEnvironment(process.env);
if (testVars.length) die(`the shell is set up for tests or mocks (${testVars.join(", ")}); a release is never built that way. Unset them and run again.`);

const repoRoot = tryGit(["rev-parse", "--show-toplevel"], process.cwd());
if (!repoRoot) die("run this from inside a wreckordbox checkout");
const hookSetting = opts.linuxHook ?? process.env.WBX_LINUX_BUILD_HOOK ?? null;
// A relative hook path is relative to the checkout (e.g. scripts/release/linux-build-lima.sh).
const linuxHook = hookSetting && hookSetting.includes("/") ? resolve(repoRoot, hookSetting) : hookSetting;
if (linuxHook && linuxHook.includes("/") && spawnSync("test", ["-x", linuxHook]).status !== 0) die(`the Linux build hook ${linuxHook} is not an executable file`);
const dirty = git(["status", "--porcelain", "--untracked-files=normal"], repoRoot);
if (dirty) die(`the working tree at ${repoRoot} is not clean:\n${dirty}`);

if (!opts.dryRun && !opts.notes) die("--notes <file> is required for a real release (the summary, what is new and known issues)");
if (opts.notes && !existsSync(opts.notes)) die(`no notes file at ${opts.notes}`);
// Read now, before anything is built or the output folder is emptied (it may be in there).
const notesText = opts.notes ? readFileSync(opts.notes, "utf8") : "";
if (isDryRunNotes(notesText)) die(`${opts.notes} is a dry run's release-notes.md (it has the "Dry run" banner); pass the notes file you wrote, not the generated one`);
if (!opts.skipLinux && !linuxHook && !opts.dryRun) {
  die("no Linux build hook (--linux-hook or WBX_LINUX_BUILD_HOOK); pass --skip-linux to publish without the Linux build");
}
if (!opts.skipMacos && (process.platform !== "darwin" || process.arch !== "arm64")) die("the macOS build needs an Apple silicon Mac; pass --skip-macos elsewhere");
if (!opts.dryRun && !opts.skipMacos) {
  const missing = missingSigning(process.env);
  if (missing.length) die(`signing needs ${missing.join(", ")} (no defaults: they name the owner's identity, keychain and notary profile). Use --dry-run to build without signing.`);
  // The keychain file, the unlock command and the identity, checked before a long build rather than after it.
  const pre = spawnSync("bash", [join(here, "sign-macos.sh"), "--preflight"], { encoding: "utf8" });
  if (pre.status !== 0) die(`signing would fail:\n${`${pre.stdout}${pre.stderr}`.trim()}`);
  say(pre.stdout.trim());
}

// The tag as the remote has it: fetched by name into FETCH_HEAD, so no local tag is made or moved.
const remote = opts.remote;
const remoteTag = tryGit(["ls-remote", "--tags", remote, `refs/tags/${tag}`, `refs/tags/${tag}^{}`], repoRoot);
if (!remoteTag) die(`${tag} is not on ${remote} (tags are made by the owner and pushed first; this script never makes one)`);
const lines = remoteTag.split("\n").map(l => l.split("\t"));
const commit = (lines.find(([, ref]) => ref.endsWith("^{}")) ?? lines[0])[0];
run("git", ["fetch", "--quiet", "--no-tags", remote, `+refs/heads/main:refs/remotes/${remote}/main`, `refs/tags/${tag}`], { cwd: repoRoot, what: "git fetch" });
const localTag = tryGit(["rev-parse", "--verify", "--quiet", `refs/tags/${tag}^{commit}`], repoRoot);
if (localTag && localTag !== commit) die(`the local tag ${tag} (${localTag}) differs from ${remote}'s (${commit}); fix the local tag by hand`);
if (spawnSync("git", ["merge-base", "--is-ancestor", commit, `refs/remotes/${remote}/main`], { cwd: repoRoot }).status !== 0) {
  die(`${tag} (${commit.slice(0, 12)}) is not on ${remote}/main`);
}
// Upstream rbxport's own tags (v0.1.0 to v1.10.0 on this repository) are on main's history too; their trees have no CLI.
const isWreckordbox = sha => spawnSync("git", ["cat-file", "-e", `${sha}:crates/wreckordbox`], { cwd: repoRoot }).status === 0;
if (!isWreckordbox(commit)) {
  die(`${tag} (${commit.slice(0, 12)}) has no crates/wreckordbox: it is one of upstream rbxport's tags, not a wreckordbox release. Release tags must not reuse upstream's names; see docs/development/releases.md.`);
}
say(`${tag} is ${commit.slice(0, 12)} on ${remote}/main`);

const repo = opts.repo ?? process.env.WBX_GITHUB_REPO ?? githubRepo(tryGit(["remote", "get-url", remote], repoRoot) ?? "");
if (!repo) say(`WARNING: ${remote} is not a GitHub URL and no --repo was given: no pull requests in the notes`);
if (!repo && !opts.dryRun) die("--repo <owner/name> is needed to publish");

// A failure to read what goes into the notes stops a real release; a dry run says so and carries on.
function cannot(text) {
  if (!opts.dryRun) die(text);
  say(`WARNING (dry run): ${text}`);
}

// The previous release, from the remote's tags (peeled to commits), so a tag missing here is still seen and none is made.
const remoteTags = new Map();
for (const line of git(["ls-remote", "--tags", remote], repoRoot).split("\n").filter(Boolean)) {
  const [sha, ref] = line.split("\t");
  const name = ref.replace(/^refs\/tags\//, "").replace(/\^\{\}$/, "");
  if (ref.endsWith("^{}") || !remoteTags.has(name)) remoteTags.set(name, sha);
}
const isAncestor = sha => spawnSync("git", ["merge-base", "--is-ancestor", sha, commit], { cwd: repoRoot }).status === 0;
const reachable = releaseCandidates(remoteTags, { isAncestor, isWreckordbox });
let released = null;
if (repo) {
  const list = spawnSync("gh", ["release", "list", "--repo", repo, "--limit", "200", "--json", "tagName,isDraft"], { encoding: "utf8" });
  if (list.status === 0) released = JSON.parse(list.stdout).filter(r => !r.isDraft).map(r => r.tagName);
  else cannot(`could not list ${repo}'s releases (${(list.stderr ?? list.error?.message ?? "").trim()}); every earlier wreckordbox tag counts as a release`);
}
let previous = null;
if (opts.previous && opts.previous !== "none") {
  previous = opts.previous;
  const sha = remoteTags.get(previous);
  if (!versionFromTag(previous) || !sha || previous === tag || !isAncestor(sha)) die(`--previous ${previous} is not a version tag on ${remote} below ${tag}`);
  if (!isWreckordbox(sha)) die(`--previous ${previous} (${sha.slice(0, 12)}) has no crates/wreckordbox: it is one of upstream rbxport's tags, never a wreckordbox release`);
} else if (opts.previous !== "none") previous = previousRelease(tag, reachable, released);
const previousCommit = previous ? remoteTags.get(previous) : null;
say(previous ? `previous release ${previous} (${previousCommit.slice(0, 12)})` : "no previous release: notes cover everything up to this tag");

const out = resolve(opts.out ?? join(repoRoot, "target", "releases", tag));
if (existsSync(out) && readdirSync(out).length) {
  if (!existsSync(join(out, ".wbx-release"))) die(`${out} exists and is not a release folder this script made; choose another --out`);
  rmSync(out, { recursive: true, force: true });
}
mkdirSync(out, { recursive: true });
writeFileSync(join(out, ".wbx-release"), `${tag} ${commit}\n`);
if (opts.dryRun) writeFileSync(join(out, "DRY-RUN"), "Made by a dry run: the macOS app is not signed or notarised; nothing was published.\n");

// The builds run with the test variables gone (they were refused above) and a modest job count.
// No CARGO_TARGET_DIR: the build scripts expect target/ in the tree.
const buildEnv = { ...process.env, CARGO_BUILD_JOBS: String(opts.jobs), CARGO_PROFILE_RELEASE_DEBUG: "0", CI: "true" };
delete buildEnv.CARGO_TARGET_DIR;

// ---- 2. A clean worktree at the tag
step("temporary worktree");
const scratch = mkdtempSync(join(tmpdir(), `wbx-release-${tag}-`));
const tree = join(scratch, "src");
run("git", ["worktree", "add", "--quiet", "--detach", tree, commit], { cwd: repoRoot, what: "git worktree add" });
let cleaned = false;
function cleanup() {
  if (cleaned) return;
  cleaned = true;
  if (opts.keepWorktree) { say(`kept the worktree at ${tree}`); return; }
  spawnSync("git", ["worktree", "remove", "--force", tree], { cwd: repoRoot });
  rmSync(scratch, { recursive: true, force: true });
}
process.on("exit", cleanup);
for (const signal of ["SIGINT", "SIGTERM"]) process.on(signal, () => process.exit(130));

const mismatches = versionMismatches(readVersions(tree), version);
if (mismatches.length) die(`the app at ${tag} does not report ${version}:\n  ${mismatches.join("\n  ")}\nSet it with node scripts/sync-version.mjs --version ${version}, merge that, and tag again.`);
say(`every version file says ${version}`);

if (!opts.skipMacos) {
  const scripts = JSON.parse(readFileSync(join(tree, "package.json"), "utf8")).scripts ?? {};
  const lacking = [!scripts["build:macos"] && "the build:macos script in package.json",
    !existsSync(join(tree, "scripts", "macos", "check-bundle.sh")) && "scripts/macos/check-bundle.sh"].filter(Boolean);
  if (lacking.length) die(`${tag} has no ${lacking.join(" and no ")}: it predates the macOS app that carries the CLI and MCP server. Release a later tag, or pass --skip-macos.`);
}
const mise = (args, what, cwd = tree) => run("mise", ["exec", "--", ...args], { cwd, env: buildEnv, what });
run("mise", ["trust", "--quiet", join(tree, "mise.toml")], { cwd: tree, what: "mise trust" });

const workspaceCrates = JSON.parse(execFileSync("mise", ["exec", "--", "cargo", "metadata", "--no-deps", "--format-version", "1"], {
  cwd: tree, env: buildEnv, encoding: "utf8", maxBuffer: 64 << 20,
})).packages.map(p => p.name);
const cargoTree = execFileSync("mise", [
  "exec", "--", "cargo", "tree", "--quiet", "--target", "all", "-e", "normal,build,features", "--prefix", "none",
  ...SHIPPED.flatMap(p => ["-p", p]),
], { cwd: tree, env: buildEnv, encoding: "utf8", maxBuffer: 64 << 20 });
const leaks = testFeatures(cargoTree, workspaceCrates);
if (leaks.length) die(`a shipped program would be built with a test-only feature: ${leaks.join(", ")}`);
say(`no test-only feature in ${SHIPPED.join(", ")} (checked ${workspaceCrates.length} workspace crates)`);

// The source for the Linux build, taken before anything is built in the tree.
const sourceArchive = join(scratch, `wreckordbox-${version}-source.tar.gz`);
run("git", ["archive", "--format=tar.gz", `--prefix=wreckordbox-${version}/`, "-o", sourceArchive, commit], { cwd: repoRoot, what: "git archive" });

const artifacts = { macos: null, linux: null };
const report = { checkBundle: null, macosContents: null, linuxContents: null };

// ---- 3. macOS
/** The version checks and check-bundle.sh (the CLI and MCP running from the bundle on a fixture Library). */
function checkApp(app, label, logName) {
  const plistVersion = execFileSync("plutil", ["-extract", "CFBundleShortVersionString", "raw", join(app, "Contents", "Info.plist")], { encoding: "utf8" }).trim();
  if (plistVersion !== version) die(`the ${label} app's Info.plist says ${plistVersion}, not ${version}`);
  const cli = spawnSync(join(app, "Contents", "MacOS", "wreckordbox"), ["--version"], { encoding: "utf8", env: { PATH: "/usr/bin:/bin" } });
  const cliVersion = `${cli.stdout ?? ""}`.trim();
  if (cli.status !== 0) die(`the ${label} app's CLI does not run (exit ${cli.status ?? cli.signal}): ${`${cli.stderr ?? ""}${cli.error?.message ?? ""}`.trim()}`);
  if (!cliVersion.endsWith(` ${version}`)) die(`the ${label} app's CLI reports "${cliVersion}", not ${version}`);
  say(`${label} app ${plistVersion}, bundled CLI "${cliVersion}"`);

  step(`macOS: scripts/macos/check-bundle.sh (${label} app)`);
  const check = spawnSync("mise", ["exec", "--", "bash", join(tree, "scripts", "macos", "check-bundle.sh"), app], { cwd: tree, env: buildEnv, encoding: "utf8" });
  const text = `${check.stdout}${check.stderr}`;
  process.stdout.write(text);
  writeFileSync(join(out, logName), text);
  if (check.status !== 0) die(`check-bundle.sh failed on the ${label} app`);
  return text;
}

if (opts.skipMacos) say("skipping macOS (--skip-macos)");
else {
  step("macOS: build");
  mise(["pnpm", "install", "--frozen-lockfile"], "pnpm install");
  mise(["pnpm", "build:macos"], "pnpm build:macos");
  const app = join(tree, "target", "release", "bundle", "macos", "wreckordbox.app");
  if (!existsSync(app)) die(`no app at ${app}`);
  report.checkBundle = checkApp(app, "built", "check-bundle.log");

  if (opts.dryRun) {
    step("macOS: sign, notarise, staple (DRY RUN: skipped)");
    const missing = missingSigning(process.env);
    say(missing.length ? `would refuse to sign: ${missing.join(", ")} not set` : "would sign with WBX_SIGN_IDENTITY in WBX_SIGN_KEYCHAIN and notarise with WBX_NOTARY_PROFILE");
  } else {
    step("macOS: sign, notarise, staple, spctl");
    run("bash", [join(here, "sign-macos.sh"), app, join(tree, "src-tauri", "entitlements.plist")], { env: buildEnv, what: "signing" });
    // The hardened runtime and the entitlements must not stop the programs: run them again, signed.
    report.checkBundle = checkApp(app, "signed", "check-bundle-signed.log");
  }
  step(`macOS: disk image (the app and the licence files${opts.dryRun ? "" : "; signed and notarised"})`);
  artifacts.macos = join(out, names.macos);
  const licences = LICENCE_FILES.map(([from, to]) => {
    const file = join(scratch, to);
    copyFileSync(join(tree, from), file);
    return file;
  });
  run("bash", [join(here, "make-dmg.sh"), app, artifacts.macos, ...(opts.dryRun ? [] : ["--sign"]), ...licences], { env: buildEnv, what: "the disk image" });
  // Read from the image itself, mounted read-only.
  const mount = join(scratch, "image");
  mkdirSync(mount);
  run("hdiutil", ["attach", "-quiet", "-readonly", "-nobrowse", "-mountpoint", mount, artifacts.macos], { what: "hdiutil attach" });
  try {
    report.macosContents = [".", "Licences", "wreckordbox.app/Contents/MacOS"]
      .flatMap(dir => readdirSync(join(mount, dir)).filter(name => !name.startsWith(".")).map(name => (dir === "." ? name : `${dir}/${name}`)))
      .join("\n");
  } finally {
    run("hdiutil", ["detach", "-quiet", mount], { what: "hdiutil detach" });
  }
  say(`image holds:\n${report.macosContents}`);
}

// ---- 4. Linux
if (opts.skipLinux) say("skipping Linux (--skip-linux)");
else if (!linuxHook) {
  step("Linux: SKIPPED");
  say("no Linux build hook (--linux-hook or WBX_LINUX_BUILD_HOOK): no Linux tarball in this dry run");
} else {
  step("Linux: build (hook)");
  const linuxOut = join(scratch, "linux");
  mkdirSync(linuxOut);
  say(`$ ${linuxHook} ${sourceArchive} ${linuxOut}`);
  const hook = spawnSync(linuxHook, [sourceArchive, linuxOut], { env: { ...buildEnv, WBX_RELEASE_VERSION: version }, stdio: "inherit", shell: false });
  if (hook.status === HOOK_UNAVAILABLE) {
    if (!opts.dryRun) die("the Linux build hook says no Linux build environment is available; pass --skip-linux to publish without it");
    say("SKIPPED: the Linux build hook says no Linux build environment is available here");
  } else if (hook.status !== 0) die(`the Linux build hook failed (exit ${hook.status ?? hook.error?.message ?? hook.signal})`);
  else {
    const dir = join(scratch, names.linuxDir);
    mkdirSync(dir);
    for (const bin of ["wreckordbox", "wreckordbox-desktop", "wreckordbox-mcp"]) {
      const from = join(linuxOut, bin);
      if (!existsSync(from)) die(`the Linux build hook left no ${bin}`);
      const kind = execFileSync("file", ["-b", from], { encoding: "utf8" });
      if (!/ELF 64-bit .*ARM aarch64/.test(kind)) die(`${bin} is not an aarch64 ELF program: ${kind.trim()}`);
      copyFileSync(from, join(dir, bin));
      execFileSync("chmod", ["755", join(dir, bin)]);
    }
    const reported = existsSync(join(linuxOut, "version.txt")) ? readFileSync(join(linuxOut, "version.txt"), "utf8").trim() : "";
    if (!reported) die("the Linux build hook left no version.txt (what the Linux wreckordbox --version prints)");
    if (!reported.endsWith(` ${version}`)) die(`the Linux CLI reports "${reported}", not ${version}`);
    const env = existsSync(join(linuxOut, "build-env.txt")) ? readFileSync(join(linuxOut, "build-env.txt"), "utf8") : "";
    writeFileSync(join(dir, "README.md"), linuxReadme({ version, commit, buildEnv: env }));
    for (const [from, to] of LICENCE_FILES) copyFileSync(join(tree, from), join(dir, to));
    artifacts.linux = join(out, names.linux);
    run("tar", ["-czf", artifacts.linux, "-C", scratch, names.linuxDir], { what: "tar" });
    report.linuxContents = execFileSync("tar", ["-tvzf", artifacts.linux], { encoding: "utf8" });
    say(`Linux CLI reports "${reported}"`);
  }
}

const files = [artifacts.macos, artifacts.linux].filter(Boolean);
if (!files.length) die("nothing was built");

// ---- 5. Checksums and notes
step("SHA256SUMS and notes");
const sums = files.map(f => sha256Line(f, f.split("/").pop())).join("\n") + "\n";
writeFileSync(join(out, "SHA256SUMS"), sums);

const range = previous ? `${previousCommit}..${commit}` : commit;
const log = git(["log", "--format=%B", range], repoRoot, { maxBuffer: 64 << 20 });
const inRange = new Set(git(["rev-list", range], repoRoot, { maxBuffer: 64 << 20 }).split("\n"));

let prs = [];
if (repo) {
  const since = previous ? ` merged:>${git(["log", "-1", "--format=%cI", previousCommit], repoRoot)}` : "";
  const list = spawnSync("gh", ["pr", "list", "--repo", repo, "--state", "merged", "--base", "main", "--limit", "300",
    "--search", `is:merged${since}`, "--json", "number,title,url,mergeCommit"], { encoding: "utf8" });
  if (list.status === 0) prs = JSON.parse(list.stdout).filter(pr => pr.mergeCommit && inRange.has(pr.mergeCommit.oid)).sort((a, b) => a.number - b.number);
  else cannot(`could not list merged pull requests (${(list.stderr ?? list.error?.message ?? "").trim()})`);
}
say(`${prs.length} merged pull request(s) in range`);

let beads = [];
const beadsDir = opts.beadsDir ?? process.env.WBX_BEADS_DIR ?? null;
if (beadsDir) {
  const list = spawnSync("bd", ["--readonly", "list", "--status", "closed", "--json", "--limit", "0"], { cwd: beadsDir, encoding: "utf8", maxBuffer: 64 << 20 });
  if (list.status === 0) {
    const named = new Set(beadIds(log));
    beads = JSON.parse(list.stdout).filter(b => named.has(b.id)).sort((a, b) => a.id.localeCompare(b.id, "en", { numeric: true }));
  } else cannot(`bd could not list closed beads in ${beadsDir} (${(list.stderr ?? list.error?.message ?? "").trim()}); fix --beads-dir / WBX_BEADS_DIR or unset it`);
} else say("no --beads-dir / WBX_BEADS_DIR: no bead list in the notes");
say(`${beads.length} closed bead(s) named in the commits in range`);

if (!opts.notes) say("WARNING: no --notes file; the notes have no summary, what is new or known issues");
const notes = renderNotes({
  version, tag, commit, date: git(["log", "-1", "--format=%cs", commit], repoRoot), prerelease: opts.prerelease,
  previous, notes: parseNotes(notesText), prs, beads,
  artifacts: { macos: artifacts.macos && names.macos, linux: artifacts.linux && names.linux }, sums, dryRun: opts.dryRun,
});
const notesFile = join(out, "release-notes.md");
writeFileSync(notesFile, notes);
if (report.linuxContents) writeFileSync(join(out, "linux-contents.txt"), report.linuxContents);
if (report.macosContents) writeFileSync(join(out, "macos-contents.txt"), `${report.macosContents}\n`);

// ---- 6. Publish
const title = opts.title ?? `wreckordbox ${version}`;
const assets = [...files, join(out, "SHA256SUMS")];
step(`${opts.dryRun ? "would publish" : "will publish"} to ${repo ?? "(no repository)"}`);
console.log(`  tag:     ${tag} (${commit.slice(0, 12)}), existing; --verify-tag stops gh from making one`);
console.log(`  title:   ${title}`);
console.log(`  kind:    ${opts.prerelease ? "pre-release" : "release"}${opts.draft ? ", draft" : ""}`);
for (const f of assets) console.log(`  asset:   ${f.split("/").pop()}  ${size(f)}`);
console.log(`  notes:   ${notesFile}  (read them: bead and pull-request titles are copied as they are)\n`);
console.log(notes.split("\n").map(l => `  | ${l}`).join("\n"));
if (report.linuxContents) console.log(`\nLinux tarball:\n${report.linuxContents}`);
console.log(`SHA256SUMS:\n${sums}`);

const ghArgs = ["release", "create", tag, "--repo", repo ?? "", "--verify-tag", "--title", title, "--notes-file", notesFile,
  ...(opts.prerelease ? ["--prerelease"] : []), ...(opts.draft ? ["--draft"] : []), ...assets];
if (opts.dryRun) {
  say(`DRY RUN: would run gh ${ghArgs.map(a => (/\s/.test(a) ? JSON.stringify(a) : a)).join(" ")}`);
  say(`DRY RUN done: artifacts in ${out}; nothing was signed, notarised or published`);
  process.exit(0);
}
if (!opts.yes) {
  if (!process.stdin.isTTY) die("not a terminal: pass --yes to publish without asking");
  const rl = createInterface({ input: process.stdin, output: process.stdout });
  const answer = await rl.question(`Publish ${tag} to ${repo}? Type the tag to confirm: `);
  rl.close();
  if (answer.trim() !== tag) die("not confirmed; nothing published");
}
run("gh", ghArgs, { what: "gh release create" });
say(`published ${tag}${opts.draft ? " as a draft" : ""}; artifacts kept in ${out}`);
