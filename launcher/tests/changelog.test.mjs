// The Changelog page.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./dom.mjs";

const { changelogPage } = await import("../src/areas/updates/changelog.ts");

const tick = () => new Promise((resolve) => setImmediate(resolve));

test("the page shows the notes of the newest release", async () => {
  const asked = [];
  const releases = { loading: false, more: true, list: [{ id: "2026.12.10", age: "newer" }, { id: "2026.12.09", age: "same" }] };
  const run = async (name, input) => {
    asked.push([name, input]);
    return name === "updates.notes" ? { title: `BUNT ${input}`, day: "", text: "- A new thing" } : undefined;
  };
  const page = changelogPage({ facts: { known: { releases } }, run, version: "2026.12.09" });
  page.sync();
  await tick();
  assert.deepEqual(asked, [["updates.releases", "any"], ["updates.notes", "2026.12.10"]]);
  assert.match(page.element.text, /BUNT 2026\.12\.10.*A new thing/);
});
