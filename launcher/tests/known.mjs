// What a test found out has to be what tests/known/<name>.txt has, line by line. When a change is meant to change it, run
// the tests with BUNT_WRITE_KNOWN=1 and read the difference in Git before it is committed: that is the review.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";

const at = (name) => new URL(`known/${name}.txt`, import.meta.url);

/** `found`: a list of names, each with what goes with it. */
export function known(name, found) {
  const lines = found.map(([what, value]) => `${what}: ${JSON.stringify(value)}`);
  if (process.env.BUNT_WRITE_KNOWN) {
    mkdirSync(new URL("known/", import.meta.url), { recursive: true });
    writeFileSync(at(name), `${lines.join("\n")}\n`);
    return;
  }
  const before = existsSync(at(name)) ? readFileSync(at(name), "utf8").replaceAll("\r\n", "\n").trimEnd().split("\n") : [];
  const [old, now] = [new Set(before), new Set(lines)];
  const first = (list) => list.slice(0, 8);
  const changed = { gone: first(before.filter((line) => !now.has(line))), new: first(lines.filter((line) => !old.has(line))) };
  assert.deepEqual(changed, { gone: [], new: [] }, `${name} is not what it was. If this is meant, BUNT_WRITE_KNOWN=1 writes it to tests/known`);
}
