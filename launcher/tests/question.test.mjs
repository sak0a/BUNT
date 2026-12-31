// A choice that needs a yes first: only that saves it.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";
import { Element } from "./dom.mjs";
import { t } from "../src/state/i18n.ts";
import { defaults, rows } from "../src/state/schema.ts";

// The rows bring every area along, and one of them takes style sheets as text, which only Vite can load.
registerHooks({
  resolve: (name, context, next) => (name.endsWith(".css?inline") ? { url: "data:text/javascript,export default ''", shortCircuit: true } : next(name, context)),
});
let dialog;
Object.assign(Element.prototype, {
  after() {},
  remove() {},
  scrollIntoView() {},
  getBoundingClientRect: () => ({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 }),
  showPopover() {},
  showModal() {
    dialog = this;
  },
  close() {
    this.dispatchEvent(new Event("close"));
  },
});
Object.assign(globalThis, { innerWidth: 1280, innerHeight: 800, addEventListener() {}, removeEventListener() {}, getComputedStyle: () => ({ zoom: "1", getPropertyValue: () => "1" }) });
document.body = new Element("body");
document.documentElement = new Element("html");
const { settingRow } = await import("../src/pages/row.ts");

const later = () => new Promise((resolve) => setTimeout(resolve));

function open(key, value) {
  const edits = [];
  const values = { ...defaults, [key]: value };
  const app = { settings: { values, editable: true }, facts: { known: {} }, world: () => ({ values, facts: {} }), edit: (changes) => edits.push(changes), describe() {} };
  const view = settingRow(app, rows.get(key).row);
  view.sync();
  const list = view.element.all(({ className }) => className === "combo")[0];
  const press = (name) => list.dispatchEvent(Object.assign(new Event("keydown", { cancelable: true }), { key: name }));
  const shows = () => list.all(({ className }) => className === "combo-text")[0].text;
  return { edits, press, shows };
}

test("Kerosene's newest release is only taken after a yes, and an arrow key alone does not even ask", async () => {
  for (const [answer, expected] of [["ui.btn.No", []], ["ui.btn.Yes", [{ KeroseneChannel: "Latest upstream" }]]]) {
    dialog = undefined;
    const { edits, press, shows } = open("KeroseneChannel", "Jaxe managed");
    press("ArrowDown");
    await later();
    assert.equal(dialog, undefined, "the arrow opens the list");
    press("ArrowDown");
    press("Enter");
    await later();
    assert.ok(dialog.text.includes(t("pkg.menuWarning")));
    assert.deepEqual(edits, []);
    const buttons = dialog.all(({ tag }) => tag === "button").filter(({ text }) => text);
    const named = (key) => buttons.find(({ text }) => text === t(key));
    // Enter alone says no.
    assert.equal(named("ui.btn.No").getAttribute("autofocus"), "");
    assert.equal(named("ui.btn.Yes").getAttribute("autofocus"), null);
    named(answer).dispatchEvent(new Event("click"));
    await later();
    assert.deepEqual(edits, expected);
    assert.equal(shows(), "Managed by BUNT", "the row shows what is saved");
  }
});

test("back to the managed release, and any other choice, needs no question", async () => {
  dialog = undefined;
  const back = open("KeroseneChannel", "Latest upstream");
  for (const key of ["ArrowUp", "ArrowUp", "Enter"]) back.press(key);
  const other = open("FrameRate", "60");
  other.press("End");
  await later();
  assert.equal(dialog, undefined);
  assert.deepEqual(back.edits, [{ KeroseneChannel: "Jaxe managed" }]);
  assert.equal(other.edits.length, 1);
});
