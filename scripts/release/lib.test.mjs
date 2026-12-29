import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  DRY_RUN_BANNER, beadIds, compareVersions, githubRepo, isDryRunNotes, linuxReadme, missingSigning, parseArgs, parseNotes,
  previousRelease, readVersions, releaseCandidates, renderNotes, sha256Line, testEnvironment, testFeatures, versionFromTag,
  versionMismatches,
} from "./lib.mjs";

test("a release tag is vX.Y.Z or vX.Y.Z-pre, nothing else", () => {
  assert.equal(versionFromTag("v0.1.0"), "0.1.0");
  assert.equal(versionFromTag("v0.2.0-rc.1"), "0.2.0-rc.1");
  for (const bad of ["0.1.0", "v0.1", "v01.0.0", "release-1", "v0.1.0+meta"]) assert.equal(versionFromTag(bad), null, bad);
});

test("arguments: pre-release by default, refusals for nonsense", () => {
  const o = parseArgs(["v0.1.0", "--dry-run", "--notes", "n.md", "--jobs", "3"]);
  assert.equal(o.tag, "v0.1.0");
  assert.equal(o.dryRun, true);
  assert.equal(o.prerelease, true);
  assert.equal(o.draft, false);
  assert.equal(o.notes, "n.md");
  assert.equal(o.jobs, 3);
  assert.equal(parseArgs(["v0.1.0", "--no-prerelease", "--draft"]).prerelease, false);
  assert.throws(() => parseArgs([]), /no tag/);
  assert.throws(() => parseArgs(["v0.1.0", "--notes"]), /needs a value/);
  assert.throws(() => parseArgs(["v0.1.0", "--sign-anyway"]), /unknown option/);
  assert.throws(() => parseArgs(["v0.1.0", "--jobs", "0"]), /--jobs/);
  assert.throws(() => parseArgs(["v0.1.0", "--skip-macos", "--skip-linux"]), /nothing to release/);
});

function checkout(versions) {
  const dir = mkdtempSync(join(tmpdir(), "wbx-release-test-"));
  mkdirSync(join(dir, "src-tauri"));
  writeFileSync(join(dir, "package.json"), JSON.stringify({ name: "rbxport", version: versions.pkg }));
  writeFileSync(join(dir, "src-tauri", "tauri.conf.json"), JSON.stringify({ version: versions.tauri }));
  writeFileSync(join(dir, "Cargo.toml"), `[workspace]\nmembers = []\n\n[workspace.package]\nedition = "2021"\nversion = "${versions.cargo}"\n`);
  writeFileSync(join(dir, "Cargo.lock"), [
    "version = 4\n",
    `[[package]]\nname = "wreckordbox"\nversion = "${versions.cargo}"\n`,
    `[[package]]\nname = "wreckordbox-mcp"\nversion = "${versions.cargo}"\n`,
    `[[package]]\nname = "rbxport"\nversion = "${versions.lock ?? versions.cargo}"\n`,
    `[[package]]\nname = "serde"\nversion = "1.0.0"\nsource = "registry+https://github.com/rust-lang/crates.io-index"\n`,
  ].join("\n"));
  return dir;
}

test("versions: every file must say the tag's version", () => {
  const same = checkout({ pkg: "0.1.0", tauri: "0.1.0", cargo: "0.1.0" });
  assert.deepEqual(versionMismatches(readVersions(same), "0.1.0"), []);
  const upstream = checkout({ pkg: "1.10.0", tauri: "0.1.0", cargo: "0.1.0", lock: "1.10.0" });
  assert.deepEqual(versionMismatches(readVersions(upstream), "0.1.0"), ["package.json: 1.10.0", "Cargo.lock rbxport: 1.10.0"]);
  for (const dir of [same, upstream]) rmSync(dir, { recursive: true });
});

test("this checkout's version files agree with each other", () => {
  const root = fileURLToPath(new URL("../../", import.meta.url));
  const versions = readVersions(root);
  assert.deepEqual(versionMismatches(versions, versions["package.json"]), []);
});

test("a shell set up for tests or mocks is refused", () => {
  assert.deepEqual(testEnvironment({ PATH: "/bin", HOME: "/h", CARGO_BUILD_JOBS: "4" }), []);
  assert.deepEqual(testEnvironment({ RBXPORT_TEST: "1", RBXPORT_TEST_FIXTURE: "/x", RBL_MOCK: "1", PATH: "/bin" }),
    ["RBL_MOCK", "RBXPORT_TEST", "RBXPORT_TEST_FIXTURE"]);
  assert.deepEqual(testEnvironment({ RBXPORT_TEST: "" }), ["RBXPORT_TEST"], "set but empty still counts");
  assert.deepEqual(testEnvironment({ CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS: "true", CARGO_PROFILE_RELEASE_DEBUG: "0" }),
    ["CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS"]);
  assert.deepEqual(testEnvironment({ RB_LITE_TEST: "1", CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS: "true", WRECKORDBOX_TEST_X: "1" }),
    ["CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS", "RB_LITE_TEST", "WRECKORDBOX_TEST_X"], "upstream's legacy RB_LITE_TEST too");
});

test("test-only features on workspace crates are found; third-party features are not", () => {
  const tree = [
    "wreckordbox v0.1.0 (/src/crates/wreckordbox)",
    "wreckordbox-service feature \"default\"",
    "rbl-deck feature \"rubberband\"",
    "tokio feature \"test-util\"",
    "wreckordbox-service feature \"test-faults\"",
    "rbl-backup feature \"testing\"",
    "wreckordbox-stick-outline feature \"testing\" (*)",
  ].join("\n");
  const workspace = ["wreckordbox", "wreckordbox-service", "rbl-deck", "rbl-backup", "wreckordbox-stick-outline"];
  assert.deepEqual(testFeatures(tree, workspace), ["rbl-backup/testing", "wreckordbox-service/test-faults", "wreckordbox-stick-outline/testing"]);
  assert.deepEqual(testFeatures("rbl-deck feature \"rubberband\"\nrbl-db feature \"default\"", workspace), []);
});

test("version order follows semver, pre-releases before their release", () => {
  const sorted = ["1.10.0", "0.1.0", "0.2.0-rc.2", "0.2.0", "0.2.0-rc.10", "0.10.0", "1.9.0"].sort(compareVersions);
  assert.deepEqual(sorted, ["0.1.0", "0.2.0-rc.2", "0.2.0-rc.10", "0.2.0", "0.10.0", "1.9.0", "1.10.0"]);
});

// The remote as it is: upstream rbxport's own tags v0.1.0 to v1.10.0 on main's history (trees without
// crates/wreckordbox), then wreckordbox's, numbered above them (the owner's option 2), plus one not yet merged.
const UPSTREAM = ["v0.1.0", "v0.2.0", "v0.9.0", "v1.0.0", "v1.9.0", "v1.10.0"];
const remoteTags = new Map([
  ...UPSTREAM.map((t, i) => [t, `up${i}`]),
  ["v2.0.0", "wb0"], ["v2.1.0-rc.1", "wb1"], ["v2.1.0", "wb2"], ["v3.0.0", "wb-later"], ["not-a-version", "wb0"],
]);
const repoFacts = { isAncestor: sha => sha !== "wb-later", isWreckordbox: sha => sha.startsWith("wb") };

test("release candidates: upstream's tags never count, nor tags not below this one", () => {
  const candidates = releaseCandidates(remoteTags, repoFacts);
  assert.deepEqual(candidates.sort(), ["v2.0.0", "v2.1.0", "v2.1.0-rc.1"]);
});

test("previous release with realistic upstream and wreckordbox tags, releases listed or not", () => {
  const candidates = releaseCandidates(remoteTags, repoFacts);
  // Releases not listed (a dry run against a local remote): every lower wreckordbox tag counts, upstream's never.
  assert.equal(previousRelease("v2.0.0", candidates, null), null, "the first wreckordbox release has none, not upstream's v1.10.0");
  assert.equal(previousRelease("v2.1.0", candidates, null), "v2.1.0-rc.1");
  // Releases listed: only those with a GitHub release.
  assert.equal(previousRelease("v2.0.0", candidates, []), null);
  assert.equal(previousRelease("v2.1.0", candidates, ["v2.0.0"]), "v2.0.0", "the rc had no release");
  assert.equal(previousRelease("v2.1.0", candidates, ["v2.0.0", "v2.1.0-rc.1"]), "v2.1.0-rc.1");
  // Even if a GitHub release existed for an upstream tag, it is not a candidate.
  assert.equal(previousRelease("v2.0.0", candidates, ["v1.10.0"]), null);
  // Option 1 (upstream's tags removed), wreckordbox's own v0.x: ordinary semver order.
  const own = releaseCandidates(new Map([["v0.1.0", "wa"], ["v0.2.0", "wb"], ["v0.10.0", "wc"]]), { isAncestor: () => true, isWreckordbox: () => true });
  assert.equal(previousRelease("v0.10.0", own, null), "v0.2.0");
  assert.equal(previousRelease("v0.1.0", own, null), null);
});

test("bead ids come from commit messages", () => {
  assert.deepEqual(beadIds("Merge ticket/689 (wbx-689): x\nwbx-0r2.2 and wbx-689 again; not wbx- or xwbx-1"), ["wbx-689", "wbx-0r2.2"]);
});

test("the notes file: summary, what is new, known issues, other sections", () => {
  const notes = parseNotes("# Title\nThe first build for testers.\n\n## What's new\n- copies\n\n## Known Issues\n- slow scan\n\n## Thanks\nJason\n");
  assert.equal(notes.summary, "The first build for testers.");
  assert.equal(notes.whatIsNew, "- copies");
  assert.equal(notes.knownIssues, "- slow scan");
  assert.deepEqual(notes.other, [{ heading: "Thanks", body: "Jason" }]);
  assert.deepEqual(parseNotes(""), { summary: "", whatIsNew: "", knownIssues: "", other: [] });
});

const base = {
  version: "0.1.0", tag: "v0.1.0", commit: "0123456789abcdef0123", date: "2026-11-16", prerelease: true,
  previous: null, notes: parseNotes("Summary.\n## What is new\n- a\n## Known issues\n- b\n"),
  prs: [{ number: 7, title: "Release script", url: "u" }], beads: [{ id: "wbx-0r2.2", title: "Release script", issue_type: "task" }],
  artifacts: { macos: "wreckordbox-0.1.0-macos-arm64.zip", linux: "wreckordbox-0.1.0-linux-aarch64.tar.gz" },
  sums: "abc  wreckordbox-0.1.0-macos-arm64.zip\n", dryRun: false,
};

test("release notes carry the summary, install steps, merged work and checksums", () => {
  const md = renderNotes(base);
  for (const part of ["Summary.", "**pre-release**", "## What is new\n\n- a", "## Known issues\n\n- b",
    "Move `wreckordbox.app` to Applications before you open it", "work on a copy", "Library Protection",
    "## Install on Linux (aarch64)", "tar -xzf wreckordbox-0.1.0-linux-aarch64.tar.gz",
    "- Release script (#7)", "`wbx-0r2.2` (task) Release script", "shasum -a 256 -c SHA256SUMS", "abc  wreckordbox-0.1.0-macos-arm64.zip",
    "Built from `v0.1.0` (0123456789ab)"]) {
    assert.ok(md.includes(part), `missing: ${part}`);
  }
  assert.ok(!md.includes("Dry run"));
});

test("a dry run's notes are recognised, so they are never fed back as --notes", () => {
  const md = renderNotes({ ...base, dryRun: true });
  assert.ok(md.startsWith(DRY_RUN_BANNER));
  assert.ok(isDryRunNotes(md));
  assert.ok(!isDryRunNotes(renderNotes(base)));
  assert.ok(!isDryRunNotes("Summary.\n## What is new\n- a dry run of the export\n"));
});

test("sha256Line is a sha256sum line: the hash, two spaces, the name", () => {
  const dir = mkdtempSync(join(tmpdir(), "wbx-release-sum-"));
  writeFileSync(join(dir, "a.zip"), "abc");
  assert.equal(sha256Line(join(dir, "a.zip"), "wreckordbox-0.1.0-macos-arm64.zip"),
    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  wreckordbox-0.1.0-macos-arm64.zip");
  writeFileSync(join(dir, "empty"), "");
  assert.equal(sha256Line(join(dir, "empty"), "e"), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  e");
  rmSync(dir, { recursive: true });
});

test("release notes leave out what was not built, and say when they come from a dry run", () => {
  const md = renderNotes({ ...base, artifacts: { macos: "m.zip", linux: null }, prerelease: false, dryRun: true, prs: [], beads: [], notes: parseNotes("") });
  assert.ok(!md.includes("Install on Linux"));
  assert.ok(!md.includes("pre-release**"));
  assert.ok(md.includes("**Dry run.**"));
  assert.ok(md.includes("This is the first wreckordbox release."));
  assert.ok(md.includes("None known at release time."));
});

test("the Linux README says how to run it and what it was built on", () => {
  const readme = linuxReadme({ version: "0.1.0", commit: "abc", buildEnv: "Arch Linux ARM (aarch64)\nglibc 2.42-1\n" });
  for (const part of ["./wreckordbox-desktop", "~/.local/bin", "webkit2gtk-4.1", "glibc 2.42-1", "Library Protection"]) assert.ok(readme.includes(part), part);
});

test("GitHub repository from a remote URL", () => {
  assert.equal(githubRepo("https://github.com/owner/wreckordbox.git"), "owner/wreckordbox");
  assert.equal(githubRepo("git@github.com:owner/wreckordbox.git\n"), "owner/wreckordbox");
  assert.equal(githubRepo("/tmp/clone"), null);
});

test("signing needs all three settings and has no defaults", () => {
  assert.deepEqual(missingSigning({}), ["WBX_SIGN_IDENTITY", "WBX_SIGN_KEYCHAIN", "WBX_NOTARY_PROFILE"]);
  assert.deepEqual(missingSigning({ WBX_SIGN_IDENTITY: "x", WBX_SIGN_KEYCHAIN: " ", WBX_NOTARY_PROFILE: "p" }), ["WBX_SIGN_KEYCHAIN"]);
});

test("nothing in scripts/release or releases.md names a person, an identity, a keychain or a password", () => {
  const dir = fileURLToPath(new URL("./", import.meta.url));
  const files = [...readdirSync(dir).map(f => join(dir, f)), fileURLToPath(new URL("../../docs/development/releases.md", import.meta.url))];
  assert.ok(files.length >= 7, "every file in scripts/release, plus the release doc");
  // Built from pieces so these patterns do not match this file's own text.
  const identity = new RegExp("Developer ID " + "Application: *(?!<)\\S"); // any value but a <placeholder>
  for (const file of files) {
    const text = readFileSync(file, "utf8");
    assert.doesNotMatch(text, identity, `${file}: a signing identity`);
    assert.doesNotMatch(text, /\([A-Z0-9]{10}\)/, `${file}: a team id`);
    assert.doesNotMatch(text, /\b[0-9A-F]{40}\b/, `${file}: a certificate fingerprint`);
    assert.doesNotMatch(text, /keychain\.pass|unlock-keychain +-[p]|\/Users\/|\/home\/|[a-z0-9._-]+@(?!github\.com)[a-z0-9-]+\.(com|net|org)\b/, `${file}: a path, a password or an email address`);
  }
});
