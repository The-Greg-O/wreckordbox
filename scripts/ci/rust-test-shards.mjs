import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";

/**
 * Splits the Rust packages a run tests between two machines. `app` holds the
 * two packages with the longest suites; `crates` is every other package, so a
 * new crate is always tested without being listed anywhere.
 */
export const shards = ["app", "crates"];
const appPackages = new Set(["rbxport", "wreckordbox"]);

/** The packages of `shard`; `selected` is what the run tests, or `["--workspace"]`. */
export function shardPackages(metadata, selected, shard) {
  if (!shards.includes(shard)) throw new Error(`unknown shard: ${shard}`);
  const workspaceIds = new Set(metadata.workspace_members);
  const names = metadata.packages.filter(pkg => workspaceIds.has(pkg.id)).map(pkg => pkg.name);
  const chosen = selected.includes("--workspace") ? names : names.filter(name => selected.includes(name));
  return chosen.filter(name => appPackages.has(name) === (shard === "app")).sort();
}

function main() {
  const [metadataPath, shard] = process.argv.slice(2);
  if (!metadataPath || !shard) throw new Error("usage: rust-test-shards.mjs <cargo-metadata.json> <shard>");
  const metadata = JSON.parse(readFileSync(metadataPath, "utf8"));
  const selected = readFileSync(0, "utf8").split(/\s+/).filter(Boolean);
  process.stdout.write(shardPackages(metadata, selected, shard).map(name => `${name}\n`).join(""));
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) main();
