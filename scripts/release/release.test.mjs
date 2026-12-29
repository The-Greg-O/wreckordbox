// The release script's refusals, run for real against a throwaway git remote
// and clone in a temporary folder: no network, no build, no keychain. Each
// refusal happens before anything is built, so this takes seconds.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";

import { testEnvironment } from "./lib.mjs";

const release = fileURLToPath(new URL("./release.mjs", import.meta.url));
const signMacos = fileURLToPath(new URL("./sign-macos.sh", import.meta.url));
const makeDmg = fileURLToPath(new URL("./make-dmg.sh", import.meta.url));
const appleSilicon = process.platform === "darwin" && process.arch === "arm64";

let root, clone, out, baseEnv;

/** The caller's environment without test, signing or git settings, with an empty git config. */
function cleanEnv() {
  const drop = new Set(testEnvironment(process.env));
  const env = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (drop.has(k) || k.startsWith("WBX_") || k.startsWith("GIT_")) continue;
    env[k] = v;
  }
  return {
    ...env, GIT_CONFIG_GLOBAL: join(root, "gitconfig"), GIT_CONFIG_NOSYSTEM: "1",
    GIT_AUTHOR_NAME: "Release Test", GIT_AUTHOR_EMAIL: "release-test@example.invalid",
    GIT_COMMITTER_NAME: "Release Test", GIT_COMMITTER_EMAIL: "release-test@example.invalid",
  };
}
function git(cwd, ...args) {
  const r = spawnSync("git", args, { cwd, env: baseEnv, encoding: "utf8" });
  assert.equal(r.status, 0, `git ${args.join(" ")}: ${r.stderr}`);
  return r.stdout.trim();
}
function write(dir, files) {
  for (const [path, text] of Object.entries(files)) {
    mkdirSync(join(dir, path, ".."), { recursive: true });
    writeFileSync(join(dir, path), text);
  }
}
function versionFiles(version) {
  return {
    "package.json": JSON.stringify({ name: "rbxport", version, scripts: {} }),
    "src-tauri/tauri.conf.json": JSON.stringify({ version }),
    "Cargo.toml": `[workspace]\nmembers = []\n\n[workspace.package]\nversion = "${version}"\n`,
    "Cargo.lock": ["wreckordbox", "wreckordbox-mcp", "rbxport"].map(n => `[[package]]\nname = "${n}"\nversion = "${version}"\n`).join("\n"),
  };
}
/** Runs release.mjs in the clone. */
function run(args, env = {}) {
  const r = spawnSync(process.execPath, [release, ...args], { cwd: clone, env: { ...baseEnv, ...env }, encoding: "utf8" });
  return { status: r.status, out: `${r.stdout}${r.stderr}` };
}
function refuses(args, pattern, env) {
  const r = run(args, env);
  assert.equal(r.status, 1, `expected a refusal, got exit ${r.status}:\n${r.out}`);
  assert.match(r.out, /REFUSED/, r.out);
  assert.match(r.out, pattern, r.out);
  return r;
}

before(() => {
  root = mkdtempSync(join(tmpdir(), "wbx-release-gates-"));
  writeFileSync(join(root, "gitconfig"), "");
  baseEnv = cleanEnv();
  const remote = join(root, "remote.git");
  const work = join(root, "work");
  clone = join(root, "clone");
  out = join(root, "out");
  git(root, "init", "--quiet", "--bare", "--initial-branch=main", remote);
  git(root, "init", "--quiet", "--initial-branch=main", work);
  // Upstream rbxport: no crates/wreckordbox; tagged v1.10.0 as upstream's real tags are.
  write(work, { ...versionFiles("1.10.0"), "LICENSE": "GPL-2.0-or-later\n" });
  git(work, "add", "-A");
  git(work, "commit", "--quiet", "-m", "upstream rbxport");
  git(work, "tag", "-a", "v1.10.0", "-m", "upstream 1.10.0");
  // The fork: crates/wreckordbox appears. Its versions still say 1.10.0, so v2.0.0 stops at the version check.
  write(work, { "crates/wreckordbox/Cargo.toml": "[package]\nname = \"wreckordbox\"\n" });
  git(work, "add", "-A");
  git(work, "commit", "--quiet", "-m", "wreckordbox");
  git(work, "tag", "-a", "v2.0.0", "-m", "wreckordbox 2.0.0");
  // A tag on a side branch, not on main.
  git(work, "checkout", "--quiet", "-b", "side");
  write(work, { "side.txt": "x\n" });
  git(work, "add", "-A");
  git(work, "commit", "--quiet", "-m", "side");
  git(work, "tag", "-a", "v2.1.0", "-m", "side");
  git(work, "push", "--quiet", remote, "main", "side", "--tags");
  git(root, "clone", "--quiet", remote, clone);
  // As in a real checkout that never fetched the release tag: the script must not need (or make) a local tag.
  for (const t of git(clone, "tag", "--list").split("\n").filter(Boolean)) git(clone, "tag", "-d", t);
});
after(() => rmSync(root, { recursive: true, force: true }));

const dry = tag => [tag, "--dry-run", "--skip-macos", "--out", out];

test("a shell set up for tests or mocks is refused before anything else", () => {
  for (const name of ["RBXPORT_TEST", "RB_LITE_TEST", "RBL_MOCK", "RBX_USB_STICK", "WRECKORDBOX_TEST_HOME", "CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS"]) {
    refuses(dry("v2.0.0"), new RegExp(`set up for tests or mocks \\(${name}\\)`), { [name]: "1" });
  }
});

test("a checkout with uncommitted or untracked files is refused", () => {
  writeFileSync(join(clone, "stray.txt"), "x\n");
  try {
    refuses(dry("v2.0.0"), /is not clean:\n\?\? stray\.txt/);
  } finally {
    rmSync(join(clone, "stray.txt"));
  }
});

test("a real release needs a notes file", () => {
  refuses(["v2.0.0", "--skip-linux", "--out", out], /--notes <file> is required/);
  refuses(["v2.0.0", "--skip-linux", "--notes", join(root, "missing.md")], /no notes file at/);
});

test("a dry run's own release-notes.md is refused as --notes", () => {
  const notes = join(root, "dry-notes.md");
  writeFileSync(notes, "> **Dry run.** These notes come from a dry run.\n\nSummary.\n");
  refuses([...dry("v2.0.0"), "--notes", notes], /is a dry run's release-notes\.md/);
});

test("a real release needs a Linux build hook or --skip-linux", () => {
  const notes = join(root, "notes.md");
  writeFileSync(notes, "Summary.\n");
  refuses(["v2.0.0", "--notes", notes, "--skip-macos"], /no Linux build hook/);
});

test("a real macOS release needs the signing settings, and a keychain it can read, before building", () => {
  const notes = join(root, "notes.md");
  writeFileSync(notes, "Summary.\n");
  const args = ["v2.0.0", "--notes", notes, "--skip-linux", "--out", out];
  if (!appleSilicon) {
    refuses(args, /needs an Apple silicon Mac/);
    return;
  }
  refuses(args, /signing needs WBX_SIGN_IDENTITY, WBX_SIGN_KEYCHAIN, WBX_NOTARY_PROFILE/);
  refuses(args, /signing would fail:[\s\S]*no keychain at/, {
    WBX_SIGN_IDENTITY: "Developer ID Application: <test>", WBX_SIGN_KEYCHAIN: join(root, "none.keychain-db"), WBX_NOTARY_PROFILE: "p",
  });
});

test("a tag that is not on the remote is refused (the script never makes one)", () => {
  refuses(dry("v9.9.9"), /v9\.9\.9 is not on origin/);
});

test("a tag that is not on the remote's main is refused", () => {
  refuses(dry("v2.1.0"), /v2\.1\.0 \([0-9a-f]{12}\) is not on origin\/main/);
});

test("a local tag that differs from the remote's is refused", () => {
  git(clone, "tag", "v2.0.0", "origin/main^");
  try {
    refuses(dry("v2.0.0"), /the local tag v2\.0\.0 .* differs from origin's/);
  } finally {
    git(clone, "tag", "-d", "v2.0.0");
  }
});

test("upstream rbxport's tags are refused, as the release and as --previous", () => {
  refuses(dry("v1.10.0"), /v1\.10\.0 .* has no crates\/wreckordbox: it is one of upstream rbxport's tags/);
  refuses([...dry("v2.0.0"), "--previous", "v1.10.0"], /--previous v1\.10\.0 .* upstream rbxport's tags/);
  refuses([...dry("v2.0.0"), "--previous", "v9.9.9"], /--previous v9\.9\.9 is not a version tag on origin below v2\.0\.0/);
});

test("a wreckordbox tag gets past every gate to the version check, and upstream's tag is not its previous release", () => {
  const r = refuses(dry("v2.0.0"), /does not report 2\.0\.0:\n {2}package\.json: 1\.10\.0/);
  assert.match(r.out, /v2\.0\.0 is [0-9a-f]{12} on origin\/main/);
  assert.match(r.out, /no previous release/);
  assert.equal(git(clone, "tag", "--list"), "", "no tag was made in the clone");
  assert.equal(git(clone, "worktree", "list").split("\n").length, 1, "the temporary worktree was removed");
});

test("sign-macos.sh refuses without its settings, and checks the keychain file", () => {
  for (const args of [["/nowhere/wreckordbox.app", "/nowhere/entitlements.plist"], ["--preflight"]]) {
    const r = spawnSync("bash", [signMacos, ...args], { env: baseEnv, encoding: "utf8" });
    assert.equal(r.status, 1, r.stdout + r.stderr);
    assert.match(r.stderr, /refusing to sign: WBX_SIGN_IDENTITY WBX_SIGN_KEYCHAIN WBX_NOTARY_PROFILE not set/);
  }
  const env = { ...baseEnv, WBX_SIGN_IDENTITY: "x", WBX_SIGN_KEYCHAIN: join(root, "none.keychain-db"), WBX_NOTARY_PROFILE: "p" };
  const r = spawnSync("bash", [signMacos, "--preflight"], { env, encoding: "utf8" });
  assert.equal(r.status, 1);
  assert.match(r.stderr, /no keychain at/);
  const app = spawnSync("bash", [signMacos, join(root, "none.app"), join(root, "none.plist")], { env, encoding: "utf8" });
  assert.equal(app.status, 1);
  assert.match(app.stderr, /no app at/);
});

test("make-dmg.sh refuses a missing app, a file already there, and signing without its settings", () => {
  const run = (...args) => spawnSync("bash", [makeDmg, ...args], { env: baseEnv, encoding: "utf8" });
  const refuses = (r, why) => { assert.equal(r.status, 1, r.stdout + r.stderr); assert.match(r.stderr, why); };
  refuses(run(join(root, "none.app"), join(root, "a.dmg")), /no app at/);
  const app = join(root, "dmg", "wreckordbox.app");
  mkdirSync(join(app, "Contents", "MacOS"), { recursive: true });
  refuses(run(app, join(root, "a.zip")), /does not end in \.dmg/);
  const there = join(root, "there.dmg");
  writeFileSync(there, "");
  refuses(run(app, there), /already there/);
  refuses(run(app, join(root, "a.dmg"), "--sign"), /refusing to sign: WBX_SIGN_IDENTITY not set/);
});
