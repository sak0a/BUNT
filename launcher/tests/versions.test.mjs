// Switch Version when GitHub refuses the list: a word on what to do, and the way to the releases page.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { Element } from "./dom.mjs";
import { t } from "../src/state/i18n.ts";

// The dialog itself is not what this is about.
registerHooks({
  resolve: (name, context, next) =>
    name.endsWith("/controls/dialog.ts") ? { url: "data:text/javascript,export const openDialog = (dialog) => new Promise((close) => globalThis.opened({ ...dialog, close }))", shortCircuit: true } : next(name, context),
});
Object.assign(Element.prototype, { contains: () => false });
const { openVersions } = await import("../src/areas/updates/versions.ts");

test("a refused list leads to the releases page, and only then", async () => {
  const known = {};
  const asked = [];
  let told;
  const facts = { known, subscribe: (tell) => ((told = tell), () => {}) };
  const app = { facts, version: "2026.12.31.5", run: async (...call) => void asked.push(call), job: async () => assert.fail("nothing was picked") };
  let dialog;
  globalThis.opened = (opened) => (dialog = opened);
  const done = openVersions(app);
  const button = (key) => dialog.body.all(({ tag }) => tag === "button").find(({ text }) => text === t(key));

  known.releases = { loading: false, more: false, list: [], error: { key: "release.failed", args: ["(403) Forbidden."] } };
  told("releases");
  // (What is hidden has no text here.)
  const page = button("release.page");
  assert.ok(page && button("app.retry"));
  assert.ok(dialog.body.text.includes("(403) Forbidden.") && dialog.body.text.includes(t("release.byHand")), dialog.body.text);
  page.dispatchEvent(new Event("click"));
  assert.deepEqual(asked, [["updates.releases", "new"], ["updates.open"]]);

  known.releases = { loading: false, more: false, list: [{ id: "2026.12.31.3", day: "31", size: 1, age: "older" }] };
  told("releases");
  assert.equal(page.hidden, true);
  assert.ok(!dialog.body.text.includes(t("release.byHand")));
  dialog.close();
  await done;
});
