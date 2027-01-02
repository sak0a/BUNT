import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("DECISIONS.md has every parameter of the command line", () => {
  const cli = read("../src-tauri/src/cli.rs");
  const named = [...cli.matchAll(/^    \("(\w+)", Kind::\w+\),$/gm), ...cli.matchAll(/\bname\.eq_ignore_ascii_case\("(\w+)"\)/g)];
  const ours = [...new Set(named.map((m) => m[1]))];
  assert.ok(ours.length > 12 && ours.includes("NoGui") && ours.includes("Mcp") && ours.includes("AfterProcess"), ours.join());
  const doc = read("../DECISIONS.md");
  assert.deepEqual(ours.filter((name) => !doc.includes(`\`-${name}`)), []);
});
