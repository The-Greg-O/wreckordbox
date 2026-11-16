/**
 * The parts of the release script that decide things, kept free of side
 * effects so `lib.test.mjs` can check them: argument parsing, the version
 * and environment checks, the test-feature check, choosing the previous
 * release, and the release notes. `release.mjs` does the work.
 */
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?$/;

export const USAGE = `Usage: node scripts/release/release.mjs <tag> [options]

Builds, signs, notarises and publishes the GitHub release for <tag>, a version
tag (vX.Y.Z or vX.Y.Z-pre) that already exists on the remote's main branch.
It never creates or moves a tag.

Options:
  --dry-run            do everything except signing, notarising and publishing
  --draft              publish as a draft release
  --no-prerelease      publish as a full release (default: pre-release)
  --notes <file>       the human part of the notes (required unless --dry-run)
  --title <text>       release title (default: "wreckordbox <version>")
  --out <dir>          where the artifacts go (default: target/releases/<tag>)
  --remote <name>      git remote holding the tag and main (default: origin)
  --repo <owner/name>  GitHub repository (default: from the remote's URL)
  --previous <tag|none>  previous release (default: the newest earlier release)
  --beads-dir <dir>    folder where \`bd\` finds the beads (default: none, so no bead list)
  --linux-hook <cmd>   Linux build hook (default: $WBX_LINUX_BUILD_HOOK)
  --skip-macos         build no macOS app
  --skip-linux         build no Linux tarball
  --jobs <n>           cargo build jobs (default: 4)
  --keep-worktree      leave the temporary worktree for inspection
  --yes                publish without asking (needed when not run in a terminal)

Signing (needed unless --dry-run or --skip-macos; no defaults):
  WBX_SIGN_IDENTITY    codesign identity, e.g. "Developer ID Application: <name> (<team>)"
  WBX_SIGN_KEYCHAIN    keychain holding that identity and the notary profile
  WBX_NOTARY_PROFILE   notarytool keychain profile
  WBX_KEYCHAIN_UNLOCK  optional command run first to unlock that keychain`;

export function parseArgs(argv) {
  const opts = {
    tag: null, dryRun: false, draft: false, prerelease: true, notes: null, title: null,
    out: null, remote: "origin", repo: null, previous: null, beadsDir: null, linuxHook: null,
    skipMacos: false, skipLinux: false, jobs: 4, keepWorktree: false, yes: false, help: false,
  };
  const flags = {
    "--dry-run": "dryRun", "--draft": "draft", "--skip-macos": "skipMacos",
    "--skip-linux": "skipLinux", "--keep-worktree": "keepWorktree", "--yes": "yes",
    "--help": "help", "-h": "help",
  };
  const values = {
    "--notes": "notes", "--title": "title", "--out": "out", "--remote": "remote",
    "--repo": "repo", "--previous": "previous", "--beads-dir": "beadsDir",
    "--linux-hook": "linuxHook", "--jobs": "jobs",
  };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--no-prerelease") opts.prerelease = false;
    else if (flags[arg]) opts[flags[arg]] = true;
    else if (values[arg]) {
      const value = argv[++i];
      if (value === undefined || value.startsWith("--")) throw new Error(`${arg} needs a value`);
      opts[values[arg]] = value;
    } else if (arg.startsWith("-")) throw new Error(`unknown option ${arg}`);
    else if (opts.tag === null) opts.tag = arg;
    else throw new Error(`unexpected argument ${arg}`);
  }
  if (opts.help) return opts;
  if (!opts.tag) throw new Error("no tag given");
  opts.jobs = Number(opts.jobs);
  if (!Number.isInteger(opts.jobs) || opts.jobs < 1) throw new Error("--jobs must be a whole number of at least 1");
  if (opts.skipMacos && opts.skipLinux) throw new Error("--skip-macos and --skip-linux together leave nothing to release");
  return opts;
}

/** "v0.1.0" -> "0.1.0"; anything that is not a release tag -> null. */
export function versionFromTag(tag) {
  if (!tag.startsWith("v")) return null;
  const version = tag.slice(1);
  return SEMVER.test(version) ? version : null;
}

/**
 * The version every place the app takes it from says, in a checkout: the
 * files `scripts/sync-version.mjs` writes. Cargo.lock's workspace packages
 * are listed by name.
 */
export function readVersions(dir) {
  const json = file => JSON.parse(readFileSync(join(dir, file), "utf8")).version;
  const cargo = readFileSync(join(dir, "Cargo.toml"), "utf8");
  const workspace = cargo.match(/\[workspace\.package\][\s\S]*?^version\s*=\s*"([^"]+)"/m);
  const lock = readFileSync(join(dir, "Cargo.lock"), "utf8");
  const lockVersions = {};
  for (const block of lock.split(/(?=^\[\[package\]\])/m)) {
    if (!block.startsWith("[[package]]") || /^source\s*=/m.test(block)) continue;
    const name = block.match(/^name = "([^"]+)"/m)?.[1];
    const version = block.match(/^version = "([^"]+)"/m)?.[1];
    if (name) lockVersions[name] = version;
  }
  return {
    "package.json": json("package.json"),
    "src-tauri/tauri.conf.json": json("src-tauri/tauri.conf.json"),
    "Cargo.toml [workspace.package]": workspace?.[1] ?? null,
    lock: lockVersions,
  };
}

/** Every place whose version is not `expected`, as "<place>: <found>". */
export function versionMismatches(versions, expected, workspacePackages = ["wreckordbox", "wreckordbox-mcp", "rbxport"]) {
  const wrong = [];
  for (const [place, found] of Object.entries(versions)) {
    if (place === "lock") continue;
    if (found !== expected) wrong.push(`${place}: ${found ?? "missing"}`);
  }
  for (const name of workspacePackages) {
    const found = versions.lock[name];
    if (found !== expected) wrong.push(`Cargo.lock ${name}: ${found ?? "missing"}`);
  }
  return wrong;
}

/**
 * Environment variables that make a test or mock build. A release refuses to
 * start while any is set, rather than quietly unsetting it, so whoever runs
 * it learns their shell is set up for tests.
 */
export function testEnvironment(env) {
  return Object.keys(env).filter(name =>
    /^RBXPORT_TEST/.test(name) || name === "RB_LITE_TEST" || name === "RBL_MOCK" || name === "RBXPORT_PERF" ||
    name === "RBX_REAL_USB" || name === "RBX_USB_STICK" ||
    /^WRECKORDBOX_TEST/.test(name) || /^CARGO_PROFILE_RELEASE_(DEBUG_ASSERTIONS|OVERFLOW_CHECKS)$/.test(name),
  ).sort();
}

const TEST_FEATURE = /^(test|tests|testing|test-.+|.+-tests?|fixtures?|(.+-)?faults?(-.+)?|fault-.+|mocks?|e2e)$/;

/**
 * Workspace crates built with a test-only feature, from
 * `cargo tree -e normal,build,features --prefix none` over the shipped
 * packages. Lines look like `wreckordbox-service feature "test-faults"`.
 */
export function testFeatures(cargoTree, workspaceCrates) {
  const crates = new Set(workspaceCrates);
  const found = new Set();
  for (const line of cargoTree.split("\n")) {
    const m = line.match(/^(\S+) feature "([^"]+)"/);
    if (m && crates.has(m[1]) && TEST_FEATURE.test(m[2])) found.add(`${m[1]}/${m[2]}`);
  }
  return [...found].sort();
}

function compareVersions(a, b) {
  const pa = a.split(/[.-]/), pb = b.split(/[.-]/);
  const [ma, mb] = [a.split("-")[0].split(".").map(Number), b.split("-")[0].split(".").map(Number)];
  for (let i = 0; i < 3; i++) if (ma[i] !== mb[i]) return ma[i] - mb[i];
  const preA = a.includes("-"), preB = b.includes("-");
  if (preA !== preB) return preA ? -1 : 1; // 1.0.0-rc < 1.0.0
  for (let i = 3; i < Math.max(pa.length, pb.length); i++) {
    if (pa[i] === undefined) return -1;
    if (pb[i] === undefined) return 1;
    const na = /^\d+$/.test(pa[i]), nb = /^\d+$/.test(pb[i]);
    if (na && nb && Number(pa[i]) !== Number(pb[i])) return Number(pa[i]) - Number(pb[i]);
    if (pa[i] !== pb[i]) return na ? -1 : nb ? 1 : pa[i] < pb[i] ? -1 : 1;
  }
  return 0;
}
export { compareVersions };

/**
 * The version tags that can be a previous release of the tag being released:
 * from `remoteTags` (name -> commit), those whose commit is an ancestor of the
 * release (`isAncestor`) and is a wreckordbox commit (`isWreckordbox`: the
 * tree has crates/wreckordbox). Upstream rbxport's own tags (v0.1.0 to
 * v1.10.0 on this repository) fail the second test, so they never count, even
 * when the GitHub releases cannot be listed.
 */
export function releaseCandidates(remoteTags, { isAncestor, isWreckordbox }) {
  return [...remoteTags]
    .filter(([name, sha]) => versionFromTag(name) && isAncestor(sha) && isWreckordbox(sha))
    .map(([name]) => name);
}

/**
 * The previous release: the newest tag with a lower version among
 * `reachableTags` (see releaseCandidates) that has a GitHub release here
 * (not a draft). When the releases could not be listed (`released` is null,
 * only in a dry run), every lower candidate counts.
 */
export function previousRelease(tag, reachableTags, released) {
  const version = versionFromTag(tag);
  const candidates = reachableTags
    .filter(t => t !== tag && versionFromTag(t) && compareVersions(versionFromTag(t), version) < 0)
    .filter(t => released === null || released.includes(t));
  candidates.sort((a, b) => compareVersions(versionFromTag(b), versionFromTag(a)));
  return candidates[0] ?? null;
}

/** Bead ids (wbx-xxx, wbx-xxx.n) named in commit messages. */
export function beadIds(text) {
  return [...new Set(text.match(/\bwbx-[0-9a-z]+(?:\.[0-9]+)*\b/g) ?? [])];
}

/**
 * The notes file: text before the first `## ` heading is the summary;
 * `## What is new` and `## Known issues` are recognised; any other `## `
 * section is kept, in order, after those two.
 */
export function parseNotes(text) {
  const parts = text.replace(/\r\n/g, "\n").split(/^(?=## )/m);
  const notes = { summary: "", whatIsNew: "", knownIssues: "", other: [] };
  for (const part of parts) {
    const heading = part.match(/^## (.*)\n?/);
    if (!heading) { notes.summary = part.replace(/^# .*\n/, "").trim(); continue; }
    const body = part.slice(heading[0].length).trim();
    const name = heading[1].trim().toLowerCase().replace(/[’']/g, "'");
    if (/^what('s| is) new/.test(name)) notes.whatIsNew = body;
    else if (/^known issues?/.test(name)) notes.knownIssues = body;
    else notes.other.push({ heading: heading[1].trim(), body });
  }
  return notes;
}

export function artifactNames(version) {
  return {
    macos: `wreckordbox-${version}-macos-arm64.zip`,
    linux: `wreckordbox-${version}-linux-aarch64.tar.gz`,
    linuxDir: `wreckordbox-${version}-linux-aarch64`,
    macosDir: `wreckordbox-${version}-macos-arm64`,
  };
}

const oneLine = (text, max = 110) => {
  const line = text.replace(/\s+/g, " ").trim();
  return line.length > max ? `${line.slice(0, max - 1)}…` : line;
};

/**
 * The release notes, in Markdown.
 * @param {object} r
 *   version, tag, commit, date, prerelease, previous (tag or null),
 *   notes (parseNotes result), prs [{number,title,url}], beads [{id,title,issue_type}],
 *   artifacts {macos: name|null, linux: name|null}, sums (SHA256SUMS text), dryRun
 */
/** The first line of notes a dry run makes; a notes file carrying it is a dry run's output, not the owner's notes. */
export const DRY_RUN_BANNER = "> **Dry run.**";
export const isDryRunNotes = text => text.includes(DRY_RUN_BANNER);

/** The licence files every artifact carries (GPL: the text, and where it comes from), as [path in the checkout, name in the artifact]. */
export const LICENCE_FILES = [
  ["LICENSE", "LICENSE"],
  ["LICENSING.md", "LICENSING.md"],
  ["crates/rbl-deck/vendor/rubberband/COPYING", "COPYING"],
];

export function renderNotes(r) {
  const out = [];
  const names = artifactNames(r.version);
  if (r.dryRun) out.push(`${DRY_RUN_BANNER} These notes come from a dry run: the macOS app in it is not signed or notarised, and nothing was published.\n`);
  out.push(r.notes.summary || `wreckordbox ${r.version}.`);
  if (r.prerelease) out.push(`\nThis is a **pre-release**, a test build: it may have rough edges. wreckordbox never writes to your rekordbox Library until you allow it (see *Library Protection* below), so it is safe to try.`);

  out.push("\n## What is new\n");
  if (r.notes.whatIsNew) out.push(r.notes.whatIsNew);
  else if (r.prs.length) out.push("See the merged pull requests below.");
  else out.push(r.previous ? "See the closed beads below." : "This is the first wreckordbox release.");

  out.push("\n## Known issues\n");
  out.push(r.notes.knownIssues || "None known at release time.");

  for (const section of r.notes.other) out.push(`\n## ${section.heading}\n\n${section.body}`);

  if (r.artifacts.macos) {
    out.push(`\n## Install on macOS (Apple silicon)

1. Download \`${names.macos}\` and open it: Finder unpacks a folder, \`${names.macosDir}\`, holding \`wreckordbox.app\` and the licence files.
2. **Move \`wreckordbox.app\` to Applications before you open it.** Opened straight from Downloads, macOS runs it from a hidden temporary place, and the command-line tool cannot be installed from there.
3. Open it from Applications. It is signed and notarised by Apple; macOS asks once whether to open an app downloaded from the internet.
4. **First start: work on a copy.** When a rekordbox Library is found, wreckordbox offers to make a copy of it and work on the copy, or to open your rekordbox Library protected. On the copy nothing outside the copy is written (no audio file is touched) until you choose *Make this copy my Library*. rekordbox itself must be closed while the copy is made; its menu-bar helper can stay open.
5. **Library Protection.** Your rekordbox Library opens with Library Protection on: nothing can change it until you turn Protection off yourself. A USB stick is protected the same way (Stick Protection) until you unlock it by name.
6. macOS asks the first time wreckordbox needs each: removable volumes (USB sticks), the folders that hold your music, and the local network (to find players over PRO DJ LINK).
7. Optional: *Preferences › Advanced › Command-line tool* links the \`wreckordbox\` command and the \`wreckordbox-mcp\` server (for AI assistants) into \`~/.local/bin\`.`);
  }
  if (r.artifacts.linux) {
    out.push(`\n## Install on Linux (aarch64)

1. Download \`${names.linux}\` and unpack it: \`tar -xzf ${names.linux}\`.
2. Run \`${names.linuxDir}/wreckordbox-desktop\` for the window. \`wreckordbox\` (the command line) and \`wreckordbox-mcp\` (the MCP server) are beside it; link them into \`~/.local/bin\` to use them from anywhere. The \`README.md\` inside says more.
3. It needs \`webkit2gtk-4.1\` and \`gtk3\`, and a glibc at least as new as the one it was built with (Arch Linux ARM; the README names the versions).
4. The first start and Library Protection work as on macOS: work on a copy, or open your rekordbox Library protected.`);
  }

  if (r.prs.length) {
    out.push(`\n## Merged pull requests${r.previous ? ` since ${r.previous}` : ""}\n`);
    for (const pr of r.prs) out.push(`- ${oneLine(pr.title)} (#${pr.number})`);
  }
  if (r.beads.length) {
    out.push(`\n<details><summary>Closed beads${r.previous ? ` since ${r.previous}` : ""} (${r.beads.length})</summary>\n`);
    for (const bead of r.beads) out.push(`- \`${bead.id}\` ${bead.issue_type ? `(${bead.issue_type}) ` : ""}${oneLine(bead.title)}`);
    out.push("\n</details>");
  }

  if (r.sums) {
    out.push(`\n## Checksums\n\nCheck a download with \`shasum -a 256 -c SHA256SUMS\` (macOS) or \`sha256sum -c SHA256SUMS\` (Linux), with \`SHA256SUMS\` from this release.\n\n\`\`\`\n${r.sums.trimEnd()}\n\`\`\``);
  }
  out.push(`\n---\nBuilt from \`${r.tag}\` (${r.commit.slice(0, 12)}) on ${r.date}${r.previous ? `; previous release ${r.previous}` : ""}.`);
  return out.join("\n") + "\n";
}

/** README.md for the Linux tarball. */
export function linuxReadme({ version, commit, buildEnv }) {
  return `# wreckordbox ${version} for Linux (aarch64)

wreckordbox is a rekordbox-compatible DJ library and USB export app.
Built from commit ${commit}. Licence: GPL-2.0-or-later (see LICENSE; the
licence text is COPYING, and LICENSING.md says what each part is under).

## What is here

- \`wreckordbox-desktop\`: the window. It also hosts the Library service.
- \`wreckordbox\`: the command line, and the Library service when no window is open.
- \`wreckordbox-mcp\`: the MCP server, for AI assistants (it starts \`wreckordbox\` from beside itself).

## Run it

\`\`\`sh
./wreckordbox-desktop          # the window
./wreckordbox status           # which Library, and whether Library Protection is on
\`\`\`

To use the command line from anywhere, keep this folder (for example as
\`~/.local/opt/wreckordbox\`) and link the programs into a folder on your PATH:

\`\`\`sh
mkdir -p ~/.local/bin
ln -sf "$PWD/wreckordbox" "$PWD/wreckordbox-mcp" "$PWD/wreckordbox-desktop" ~/.local/bin/
\`\`\`

## Needs

\`webkit2gtk-4.1\`, \`gtk3\`, and a glibc at least as new as the one it was built
with. Built on:

\`\`\`
${(buildEnv || "Arch Linux ARM (versions not recorded)").trim()}
\`\`\`

## Your Library is safe

On the first start wreckordbox offers to make a copy of your rekordbox Library
and work on it; nothing outside the copy is written until you make the copy
your Library. Your rekordbox Library itself opens with **Library Protection**
on: nothing can change it until you turn Protection off. A USB stick is
protected the same way until you unlock it by name.
`;
}

/** `sha256sum`-format lines for the given files (name only, two spaces). */
export function sha256Line(path, name) {
  const hash = createHash("sha256").update(readFileSync(path)).digest("hex");
  return `${hash}  ${name}`;
}

/** Owner and name from a GitHub remote URL, or null. */
export function githubRepo(url) {
  const m = url.trim().match(/github\.com[:/]([^/]+)\/([^/]+?)(?:\.git)?\/?$/);
  return m ? `${m[1]}/${m[2]}` : null;
}

/** What is missing to sign: names of the unset variables. */
export function missingSigning(env) {
  return ["WBX_SIGN_IDENTITY", "WBX_SIGN_KEYCHAIN", "WBX_NOTARY_PROFILE"].filter(name => !env[name]?.trim());
}
