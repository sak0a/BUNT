// Console match: what it sets, what the window says about it, and the way back.
import assert from "node:assert/strict";
import { test } from "node:test";
import "./dom.mjs";
import { tableRows } from "../src/state/quality.ts";
import { defaults, rows, schema } from "../src/state/schema.ts";
import { withoutStar } from "../src/state/values.ts";
import { gapNames, matchChanged, matchGaps, matchHead } from "../src/state/match.ts";
import { isChanged } from "../src/state/rules.ts";
const { matchCard, matchNote } = await import("../src/areas/quality/match.ts");
const { cardName, smallCard, unknownCard } = await import("../src/areas/play/card.ts");

const set = new Map(schema.consoleMatch);
const pc = { picked: "RX 9000", own: "RX 9000", family: "RX 9000", model: "RX 9070 XT", generic: false, polaris: false, legacy: false, low: false, small: false };

/** An app that answers, and keeps what it was asked. */
function app(facts, answer = null) {
  const asked = [];
  const values = { ...defaults };
  return {
    asked,
    facts: { known: { playProfile: pc, hardware: { gpu: "AMD Radeon RX 9070 XT" }, ...facts } },
    settings: { editable: true, values },
    world: () => ({ values, facts: { playProfile: pc, ...facts } }),
    run: async (...call) => (asked.push(call), answer),
    toast: (text) => asked.push(["toast", text]),
    describe: () => {},
    edit: (changes) => asked.push(["edit", changes]),
  };
}
const shown = (view) => (view.sync(), view.element);
const named = (element, text) => element.all((one) => one.tag === "button" && one.text === text)[0];

test("each of its settings is a choice of a row, so that a saved setup keeps it and the page shows it", () => {
  for (const [key, value] of schema.consoleMatch) {
    const { row } = rows.get(key) ?? assert.fail(key);
    assert.ok(row.choices.map(withoutStar).includes(value), `${key}=${value}`);
  }
});

test("every row of the table has the console's value, which High does not", () => {
  assert.deepEqual(tableRows.filter((row) => set.get(row.key) !== (row.console || "Profile")).map(({ key }) => key), []);
  assert.equal(set.get("Quality"), "High");
  const high = tableRows.filter((row) => ![row.console, "default"].includes(row.picks[2])).map(({ key }) => key);
  assert.ok(high.includes("D_reflection_quality") && high.includes("D_tex_lod_scale_global"), high.join());
});

test("it has no upscaler, no generated frames, no frame limit and nothing of others", () => {
  const off = ["Upscaler", "FrameGen", "AmdNrFgMode", "AmdNrEnabled", "AmdNrQuickNr", "AntiLag", "VSync", "FwOn", "Mods", "ModMenu", "Multiplayer", "FastSimulation", "SpeckleFilter"];
  assert.deepEqual(off.filter((key) => set.get(key) !== "Off"), []);
  assert.deepEqual(["FrameRate", "Compile", "Console", "TextureSharpness"].map((key) => set.get(key)), ["Uncapped", "Complete", "Series X", "As on the console"]);
  // What the player decides and names beside the result, or what is no part of the picture.
  for (const key of ["Resolution", "Window", "Hdr", "Theme", "Language", "Overlay", "GenericProfile", "LegacyGpu", "Kerosene", "KeroseneChannel"]) assert.ok(!set.has(key), key);
});

test("Play says that it is on, in one line with the way back, until the player's own settings are back", async () => {
  const note = (match) => shown(matchNote(app({ consoleMatch: match })));
  assert.equal(note(undefined).hidden, true);
  assert.equal(note({ saved: "no", differ: [] }).hidden, true, "set by hand: there is nothing to go back to");
  const on = note({ saved: "yes", differ: [] });
  assert.match(on.text, /^Console match is on: .*without your mods/);
  assert.ok(named(on, "Back to my settings"));
  const changed = note({ saved: "yes", differ: ["D_reflection_quality", "Mods"] });
  assert.match(changed.text, /^Console match, 2 settings changed: Reflections, Mods\./);
  assert.ok(named(changed, "Back to my settings"));
});

test("the card offers what can be done", async () => {
  const buttons = ["Set Console match", "Back to my settings", "Keep what is set now", "Copy test info"];
  const offered = (match) => {
    const element = shown(matchCard(app({ consoleMatch: match })));
    return buttons.filter((text) => named(element, text) && !named(element, text).disabled);
  };
  assert.deepEqual(offered({ saved: "no", differ: ["Mods"] }), ["Set Console match", "Copy test info"]);
  assert.deepEqual(offered({ saved: "yes", differ: [] }), buttons.slice(1));
  assert.deepEqual(offered({ saved: "yes", differ: ["Mods"] }), buttons);
  // Nothing may be set as long as the player's own settings could not be kept.
  assert.deepEqual(offered({ saved: "broken", differ: ["Mods"] }), ["Copy test info"]);
  assert.match(shown(matchCard(app({ consoleMatch: { saved: "broken", differ: ["Mods"] } }))).text, /cannot be read/);

  const own = app({ consoleMatch: { saved: "yes", differ: ["Mods"] } });
  const element = shown(matchCard(own));
  named(element, "Back to my settings").dispatchEvent(new Event("click"));
  named(element, "Keep what is set now").dispatchEvent(new Event("click"));
  named(element, "Set Console match").dispatchEvent(new Event("click"));
  await new Promise((done) => setTimeout(done));
  assert.deepEqual(own.asked.filter(([what]) => what !== "toast"), [["play.matchBack", { keep: false }], ["play.matchBack", { keep: true }], ["play.match"]]);
});

test("what it does stands there before it is pressed, and while it is on one sentence", () => {
  const text = (match) => shown(matchCard(app({ consoleMatch: match }))).text;
  const before = text({ saved: "no", differ: ["Mods"] });
  assert.match(before, /For benchmarks and comparing builds\..*Your own settings are saved first/);
  assert.match(text({ saved: "yes", differ: [] }), /^Console matchOnThe picture of an Xbox Series X, [^.]+\.Back to my settings/);
  assert.match(text({ saved: "yes", differ: ["Vignette"] }), /^Console matchConsole match, 1 setting changed: Vignette\. A result does not compare like this\./);
});

test("it is one choice: while it is on only what differs from it counts, and the bar at the bottom says how much", () => {
  const values = { ...defaults, ...Object.fromEntries(set), D_reflection_quality: "ultra", Overlay: "On" };
  const counted = (match) => [...rows.values()].filter(({ row }) => isChanged(row, { values, facts: { consoleMatch: match } })).map(({ row }) => row.key);
  assert.ok(counted({ saved: "no", differ: ["D_reflection_quality"] }).length > 15, "as ever while it is not on");
  assert.deepEqual(counted({ saved: "yes", differ: ["D_reflection_quality"] }), ["D_reflection_quality"]);
  assert.deepEqual(counted({ saved: "yes", differ: [] }), []);
  assert.deepEqual(counted({ saved: "no", differ: [] }), [], "set by hand");
  const line = "Custom (High, 1 own row) · 1440p · native TAA · no frame limit";
  assert.equal(matchHead(line, { saved: "yes", differ: ["D_reflection_quality"] }), "Console match, 1 setting changed · 1440p · native TAA · no frame limit");
  for (const match of [undefined, { saved: "no", differ: ["Mods"] }, { saved: "yes", differ: [] }]) assert.equal(matchHead(line, match), line);
  assert.equal(matchChanged(3), "Console match, 3 settings changed");
  assert.equal(matchGaps({ saved: "broken", differ: ["Mods"] }), undefined);
  assert.equal(gapNames(["Mods", "D_reflection_quality", "Vignette", "DepthOfField", "HeatHaze", "Extra"]), "Mods, Reflections, Vignette, Depth of field and 2 more");
});

test("a known graphics card has nothing to pick, and an unknown one gets one row", () => {
  const pickers = (facts) => shown(unknownCard(app(facts))).hidden;
  assert.equal(pickers({}), true);
  assert.equal(pickers({ playProfile: { ...pc, picked: "Other", generic: true } }), true);
  assert.equal(pickers({ playProfile: { ...pc, own: null, picked: "Other", family: null, model: null } }), false);
});

test("the card names the graphics card, and the button for small cards has its place", () => {
  assert.match(shown(cardName(app({}))).text, /Tuned for RX 9070 XT, automatic/);
  const small = (profile, always) => shown(smallCard(app({ playProfile: { ...pc, ...profile } }), always));
  assert.equal(small({}).hidden, true);
  assert.equal(small({ low: true }).hidden, true, "lighter detail alone is no reason for a card on the Quality page");
  assert.equal(small({ low: true }, true).hidden, false, "but the old layout said it");
  assert.ok(named(small({ low: true, small: true }), "Series S without frame generation"));
});
