import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

import {
  beadIds, compareVersions, githubRepo, linuxReadme, missingSigning, parseArgs, parseNotes, previousRelease,
  readVersions, renderNotes, testEnvironment, testFeatures, versionFromTag, versionMismatches,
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

test("previous release: upstream's tags without a release here are ignored", () => {
  const tags = ["v1.8.0", "v1.9.0", "v0.1.0", "v0.2.0", "not-a-version"];
  assert.equal(previousRelease("v0.1.0", tags, []), null, "the first release has none");
  assert.equal(previousRelease("v0.2.0", tags, ["v0.1.0"]), "v0.1.0");
  assert.equal(previousRelease("v0.3.0", tags, ["v0.1.0", "v0.2.0"]), "v0.2.0");
  assert.equal(previousRelease("v1.10.0", tags, ["v0.1.0", "v0.2.0"]), "v0.2.0", "not upstream's v1.9.0");
  assert.equal(previousRelease("v0.3.0", tags, null), "v0.2.0", "releases unknown: lower tags count");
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

test("no script in scripts/release names a person, an identity or a keychain password", () => {
  const dir = fileURLToPath(new URL("./", import.meta.url));
  for (const file of ["release.mjs", "lib.mjs", "sign-macos.sh", "linux-build-lima.sh"]) {
    const text = readFileSync(join(dir, file), "utf8");
    assert.doesNotMatch(text, /Developer ID Application: [A-Z][a-z]+ [A-Z]/, file);
    assert.doesNotMatch(text, /\([A-Z0-9]{10}\)/, `${file}: a team id`);
    assert.doesNotMatch(text, /keychain\.pass|unlock-keychain -p|\/Users\/|\/home\//, file);
  }
});
