import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { shardPackages, shards } from "./rust-test-shards.mjs";

const names = ["rbxport", "wreckordbox", "rbl-db", "wreckordbox-service", "brand-new"];
const metadata = {
  workspace_members: names,
  packages: [...names, "serde"].map(name => ({ id: name, name })),
};

test("the shards of a full run hold every workspace package exactly once", () => {
  const all = shards.flatMap(shard => shardPackages(metadata, ["--workspace"], shard));
  assert.deepEqual(all.sort(), [...names].sort());
});

test("a narrowed run keeps only the packages it selected, and a shard may be empty", () => {
  assert.deepEqual(shardPackages(metadata, ["rbl-db"], "app"), []);
  assert.deepEqual(shardPackages(metadata, ["rbl-db"], "crates"), ["rbl-db"]);
});

test("an unknown shard is an error, not an empty run", () => {
  assert.throws(() => shardPackages(metadata, ["--workspace"], "ap"), /unknown shard/);
});

test("the workflow runs every shard", () => {
  const workflow = readFileSync(new URL("../../.github/workflows/validate-rust.yml", import.meta.url), "utf8");
  assert.ok(workflow.includes(`shard: [${shards.join(", ")}]`));
});
