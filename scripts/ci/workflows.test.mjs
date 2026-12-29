import assert from "node:assert/strict";
import { readFileSync, readdirSync, existsSync } from "node:fs";
import { spawnSync } from "node:child_process";
import test from "node:test";

const root = new URL("../../", import.meta.url);
const workflows = new URL(".github/workflows/", root);
const files = readdirSync(workflows).filter(name => name.endsWith(".yml"));
const read = name => readFileSync(new URL(name, workflows), "utf8");

test("validation uses hosted runners, read-only permissions and pinned actions", () => {
  for (const name of files) {
    const source = read(name);
    assert.doesNotMatch(source, /self-hosted|pull_request_target|secrets:|:\s*write\b/, name);
    assert.match(source, /permissions:\n  contents: read/, name);
    for (const [, action] of source.matchAll(/uses: ([^\n]+)/g)) {
      if (action.startsWith("./")) {
        assert.ok(existsSync(new URL(action, root)), action);
      } else {
        assert.match(action, /^[\w-]+\/[\w-]+@[0-9a-f]{40} # v[\d.]+$/, action);
      }
    }
  }
  assert.match(read("ci.yml"), /schedule:\n(?: +#.*\n)* +- cron: /);
  assert.doesNotMatch(read("ci.yml"), /^  push:/m, "a merge must not repeat what the pull request ran");
  assert.match(read("ci.yml"), /pull_request:\n    branches: \[main\]/);
  assert.doesNotMatch(read("ci.yml"), /head.repo.full_name/);
});

test("the actual aggregate gate fails on failed or cancelled jobs, permits docs-only skips", () => {
  const source = read("validation.yml");
  assert.match(source, /name: Validation complete\n    needs:.*\n    if: always\(\)/);
  const code = source.split("<<'JS'\n")[1].split("\n          JS")[0];
  for (const [result, expected] of [["success", 0], ["skipped", 0], ["failure", 1], ["cancelled", 1]]) {
    const run = spawnSync(process.execPath, ["--input-type=module", "-e", code], {
      env: { ...process.env, RESULTS: JSON.stringify({ rust: { result }, frontend: { result: "success" } }) },
    });
    assert.equal(run.status, expected, result);
  }
});

test("a draft still runs the safety tests, by names that exist", () => {
  const rust = read("validate-rust.yml");
  const safety = rust.slice(rust.indexOf("\n  safety:"), rust.indexOf("\n  tests:"));
  assert.match(safety, /if: inputs\.quick\n/);
  for (const [dir, module] of [
    ["src-tauri", "stick_protection"],
    ["crates/wreckordbox", "library_protection"],
  ]) {
    // `cargo test` passes when a filter matches nothing, so a rename must fail here.
    assert.ok(safety.includes(`--test it ${module}::`), module);
    assert.ok(existsSync(new URL(`${dir}/tests/it/${module}.rs`, root)), module);
  }
});

test("the browser tests are split into as many parts as there are machines", () => {
  const frontend = read("validate-frontend.yml");
  assert.match(frontend, /SHARD: \$\{\{ matrix\.shard \}\}\/\$\{\{ strategy\.job-total \}\}/);
  const runs = frontend.match(/pnpm e2e|playwright test/g);
  assert.equal(frontend.match(/--shard "\$SHARD"/g).length, runs.length);
});

test("every package whose tests run the prebuilt CLI gets it built first", () => {
  // Those tests say so themselves when it is missing.
  const found = spawnSync("git", ["grep", "-l", "run `cargo build -p wreckordbox`", "--", "crates/*.rs", "src-tauri/*.rs"], {
    cwd: root, encoding: "utf8",
  });
  const packages = new Set(found.stdout.trim().split("\n").map(file =>
    file.startsWith("src-tauri/") ? "rbxport" : file.split("/")[1]));
  assert.ok(packages.size > 1, found.stderr);
  const built = read("validate-rust.yml").split("\n").find(line => line.includes(") cargo build -p wreckordbox ;;"));
  for (const name of packages) assert.ok(built.includes(`" ${name} "`), `${name} runs without the CLI`);
});
