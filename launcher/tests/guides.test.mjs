// The guide of the switches: finding one, those the player set by hand, and a copy of them.
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { Element } from "./dom.mjs";

Object.assign(Element.prototype, { showModal() {}, close() {}, remove() {}, focus() {}, scrollIntoView() {} });
document.body = new Element("body");
const copied = [];
let isBusy = false;
Object.defineProperty(globalThis, "navigator", { value: { clipboard: { writeText: async (text) => (isBusy ? Promise.reject(new Error("busy")) : void copied.push(text)) } }, configurable: true });

const { openSwitchesGuide } = await import("../src/pages/guides.ts");
const { switchesBox } = await import("../src/controls/switches.ts");
const { manualSwitches } = await import("../src/areas/launch/switches.ts");
const { setLanguage, t } = await import("../src/state/i18n.ts");
const { schema } = await import("../src/state/schema.ts");
const { withSwitch } = await import("../src/state/values.ts");

beforeEach(() => {
  copied.length = 0;
  isBusy = false;
});

/** The guide over these Advanced switches, as a player uses it. */
function guide(Extra, at) {
  const heard = [];
  const settings = { editable: true, values: { Extra } };
  const launch = () => ({ summary: "", stock: { JAXE_VSYNC: "0" }, active: { JAXE_VSYNC: "0" }, hardware: [] });
  const app = {
    settings,
    facts: { known: { launch: launch(), hardware: { gpu: "RX 9070 XT", generation: "RDNA4", vramGb: 16 } }, subscribe: (listener) => (heard.push(listener), () => {}) },
    edit: ({ Extra }) => {
      settings.values.Extra = Extra;
      app.facts.known.launch = launch();
      for (const listener of heard) listener("launch");
    },
  };
  document.body = new Element("body");
  openSwitchesGuide(app, at);
  const [dialog] = document.body.children;
  const [find, value] = dialog.all(({ tag }) => tag === "input");
  const press = (text) => dialog.all(({ tag, text: own }) => tag === "button" && own === text)[0].dispatchEvent(new Event("click"));
  const lines = () => dialog.all(({ tag, attributes }) => tag === "tr" && "aria-selected" in attributes);
  return {
    app,
    find,
    value,
    status: () => dialog.all(({ attributes }) => attributes.role === "status").map(({ text }) => text),
    count: () => dialog.all(({ className }) => className === "switch-count")[0].text,
    about: () => dialog.all(({ className }) => /switch-about/.test(className))[0].text,
    lines,
    names: () => lines().filter(({ hidden }) => !hidden).map(({ children }) => children[0].text),
    line: (name) => lines().find(({ children }) => children[0].text === name),
    type: (text) => {
      find.value = text;
      find.dispatchEvent(new Event("input"));
    },
    pick: (name) => lines().find(({ children }) => children[0].text === name).dispatchEvent(new Event("click")),
    copy: async () => {
      press(t("sw.copy"));
      await new Promise((done) => setImmediate(done));
    },
    insert: () => press(t("sw.insert")),
  };
}

test("a switch is found by its name in any case and by its text, and the number of matches shows", () => {
  const shown = guide("");
  const all = shown.names().length;
  assert.equal(shown.count(), `${all} / ${all}`);
  shown.type(" legACY_aVx ");
  assert.deepEqual(shown.names(), ["JAXE_LEGACY_AVX"]);
  assert.equal(shown.count(), `1 / ${all}`);
  shown.type("Watch for wrong textures");
  assert.deepEqual(shown.names(), ["JAXE_MIP_TILES"]);
  // No pattern.
  shown.type("[*");
  assert.deepEqual(shown.names(), []);
  shown.type("");
  assert.equal(shown.names().length, all);
});

test("a switch that the search hides is no longer the one Insert means", () => {
  const shown = guide("JAXE_VSYNC=1");
  shown.pick("JAXE_VSYNC");
  shown.type("VSYNC");
  assert.match(shown.about(), /^JAXE_VSYNC/, "one that still shows stays picked");
  shown.type("LEGACY_AVX");
  assert.equal(shown.about(), t("sw.pick"));
  assert.equal(shown.value.value, "");
  shown.insert();
  assert.equal(shown.app.settings.values.Extra, "JAXE_VSYNC=1");
  assert.ok(shown.status().includes(t("sw.pickFirst")));
  // The arrow keys walk over what shows alone, and Tab reaches it.
  const [line] = shown.lines().filter(({ hidden }) => !hidden);
  assert.equal(line.tabIndex, 0);
});

test("switches set by hand that the reference does not have are rows of their own", () => {
  const extra = "JAXE_VSYNC=1; jaxe_my_own=a=b;JAXE_INPUT_SCRIPT=x;JAXE_OTHER=2;JAXE_MY_OWN=c;PATH=x";
  const shown = guide(extra);
  assert.equal(shown.names().length, guide("").names().length + 2);
  assert.deepEqual(shown.names().slice(-2), ["JAXE_MY_OWN", "JAXE_OTHER"]);
  const cells = (name) => shown.line(name).children.map(({ text }) => text);
  // The last one counts, as in a start.
  assert.deepEqual(cells("JAXE_MY_OWN"), ["JAXE_MY_OWN", t("launch.notSet"), "c", t("sw.manual")]);
  shown.type(t("sw.manual"));
  assert.equal(shown.names().length, 2);
  shown.pick("JAXE_OTHER");
  assert.equal(shown.value.value, "2");
  shown.value.value = "3";
  shown.insert();
  assert.equal(cells("JAXE_OTHER")[2], "3");
  assert.equal(shown.app.settings.values.Extra, withSwitch(extra, "JAXE_OTHER", "3"));
  // One of another card's list is there too: the guide would not show that it is set.
  assert.deepEqual(manualSwitches("JAXE_POLARIS_AUTO=0", new Set(["JAXE_VSYNC"])), [{ name: "JAXE_POLARIS_AUTO", value: "0" }]);
  assert.deepEqual(manualSwitches("jaxe_vsync=0;;JAXE_=1;x", new Set(["JAXE_VSYNC"])), []);
});

test("Copy Extra copies the player's own switches, whatever is searched for", async () => {
  const shown = guide(" JAXE_VSYNC=1;JAXE_INPUT_SCRIPT=x;JAXE_MY_OWN=a=b ");
  shown.type("LEGACY");
  await shown.copy();
  assert.deepEqual(copied, ["JAXE_VSYNC=1;JAXE_MY_OWN=a=b"]);
  assert.ok(shown.status().includes(t("sw.copied")));
  isBusy = true;
  await shown.copy();
  assert.ok(shown.status().includes(t("sw.copyFailed")));
  const none = guide("JAXE_INPUT_SCRIPT=x");
  isBusy = false;
  await none.copy();
  assert.equal(copied.length, 1, "nothing to copy leaves the clipboard alone");
  assert.ok(none.status().includes(t("sw.empty")));
});

test("the box for Advanced switches copies what is typed, saved or not", () => {
  const asked = [];
  const control = switchesBox({ key: "Extra", choices: [], labelledBy: "", describedBy: "", pick: () => {} }, () => {}, (list) => asked.push(list));
  const [input] = control.element.all(({ tag }) => tag === "input");
  control.show("JAXE_VSYNC=1", []);
  input.value = "JAXE_VSYNC=1;JAXE_LOG=D:";
  const [, copy] = control.element.all(({ tag }) => tag === "button");
  assert.equal(copy.attributes["aria-label"], t("sw.copy"));
  copy.dispatchEvent(new Event("click"));
  assert.deepEqual(asked, ["JAXE_VSYNC=1;JAXE_LOG=D:"]);
});

test("every language has the words of the search and the copy", async () => {
  for (const { name } of schema.languages.filter(({ code }) => code !== "en")) {
    await setLanguage(name);
    const own = ["find", "copy", "copied", "empty", "copyFailed", "manual"].map((key) => t(`sw.${key}`));
    await setLanguage("English");
    const english = ["find", "copy", "copied", "empty", "copyFailed", "manual"].map((key) => t(`sw.${key}`));
    assert.ok(own.every((text, i) => text !== english[i]), name);
  }
});
