#!/usr/bin/env node
// Lists the open-source packages shipped inside the desktop app, with their
// licenses, for Settings → About. Reads package-lock.json (runtime npm
// packages only) and `cargo metadata` for the app's Rust crates.
// Usage: node scripts/licenses.mjs  →  src/generated/licenses.json
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = new Map();
const add = (kind, name, version, license) => {
  const key = `${kind}:${name}`;
  if (!out.has(key)) out.set(key, { kind, name, version, license: license || "See package" });
};

const lock = JSON.parse(readFileSync(join(root, "package-lock.json"), "utf8"));
for (const [path, pkg] of Object.entries(lock.packages ?? {})) {
  if (!path || pkg.dev || pkg.devOptional || path.includes("apps/")) continue;
  const name = pkg.name ?? path.split("node_modules/").pop();
  if (!name || pkg.link) continue;
  add("npm", name, pkg.version ?? "", pkg.license);
}

const meta = JSON.parse(
  execFileSync("cargo", ["metadata", "--format-version", "1", "--manifest-path", join(root, "src-tauri", "Cargo.toml")], {
    encoding: "utf8",
    maxBuffer: 256 * 1024 * 1024,
  }),
);
const members = new Set(meta.workspace_members);
// Only crates the app actually depends on (normal dependencies, any platform).
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const app = meta.packages.find((p) => p.name === "r9-cloud");
const seen = new Set();
const stack = [app.id];
while (stack.length) {
  const id = stack.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  for (const dep of nodes.get(id)?.deps ?? []) {
    if (dep.dep_kinds.some((k) => k.kind === null)) stack.push(dep.pkg);
  }
}
for (const p of meta.packages) {
  if (!seen.has(p.id) || members.has(p.id)) continue;
  add("rust", p.name, p.version, p.license);
}

const list = [...out.values()].sort((a, b) => a.name.localeCompare(b.name));
mkdirSync(join(root, "src", "generated"), { recursive: true });
writeFileSync(join(root, "src", "generated", "licenses.json"), JSON.stringify(list) + "\n");
console.log(`${list.length} packages`);
