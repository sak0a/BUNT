import assert from "node:assert/strict";
import { test } from "node:test";
import "./dom.mjs";
import { switchesFor, switchValues } from "../src/areas/launch/switches.ts";
import { preview } from "../src/areas/launch/preview.ts";
import { rows, schema } from "../src/state/schema.ts";
import { choiceWith, standsFor } from "../src/state/profile.ts";

const { helpDetails } = await import("../src/shell/inspector.ts");

const launch = (stock, active) => ({ summary: "", stock, active, hardware: [] });
const entry = (name) => schema.switches.find((entry) => entry.name === name);

test("a switch the launcher leaves out shows what the engine does without it", () => {
  const antiLag = entry("JAXE_ANTILAG2");
  assert.equal(antiLag.unset, "0");
  assert.deepEqual(switchValues(antiLag, launch({ JAXE_ANTILAG2: "1" }, {})), { stock: "1", active: "0", changed: true });
  assert.deepEqual(switchValues(antiLag, launch({}, { JAXE_ANTILAG2: "0" })), { stock: "0", active: "0", changed: false });
});

test("a switch whose default depends on the card shows as not set", () => {
  const scale = entry("JAXE_UPSCALER_SCALE");
  assert.deepEqual(switchValues(scale, launch({}, {})), { stock: undefined, active: undefined, changed: false });
  assert.deepEqual(switchValues(scale, launch({}, { JAXE_UPSCALER_SCALE: "0.5" })), { stock: undefined, active: "0.5", changed: true });
});

test("the guide lists the switches of one series only for its cards, at their place in jaxe.ps1", () => {
  const names = (generation) => switchesFor(generation).map(({ name }) => name);
  const own = { Polaris: ["JAXE_POLARIS_AUTO"], RDNA1: ["AUTO", "PIXEL_GUARD", "BARY", "FAST_MESH", "PAIRS"].map((name) => `JAXE_RDNA1_${name}`), RDNA4: ["JAXE_RDNA4"] };
  const all = Object.values(own).flat();
  const common = names(undefined);
  assert.equal(common.length, schema.switches.length - all.length);
  for (const card of ["RDNA4", "RDNA3.5", "RDNA3", "RDNA2", "RDNA1", "Polaris", "Other"]) {
    assert.deepEqual(names(card).filter((name) => all.includes(name)).sort(), (own[card] ?? []).sort(), card);
    assert.deepEqual(names(card).filter((name) => !all.includes(name)), common, card);
  }
  // After the two for older processors, which every PC has.
  assert.deepEqual(names("Polaris").slice(0, 3), ["JAXE_LEGACY_AVX", "JAXE_LEGACY_BMI", "JAXE_POLARIS_AUTO"]);
});

test("another case of the same value is no change", () => {
  const theme = entry("JAXE_THEME");
  assert.equal(switchValues(theme, launch({ JAXE_THEME: "red" }, { JAXE_THEME: "Red" })).changed, false);
});

test("the preview's guide shows a switch once it is inserted", () => {
  let shown;
  preview.refresh({ values: { Extra: "JAXE_FEED_DIRECT=0; JAXE_CORES=free;" }, fact: (name, value) => (shown = { name, value }) });
  assert.equal(shown.name, "launch");
  assert.equal(shown.value.active.JAXE_FEED_DIRECT, "0");
  assert.equal(shown.value.active.JAXE_CORES, "free");
  assert.equal(shown.value.stock.JAXE_FEED_DIRECT, "1");
  const known = new Set(schema.switches.map(({ name }) => name));
  const names = [...Object.keys(shown.value.stock), ...Object.keys(shown.value.active), ...shown.value.hardware];
  assert.deepEqual(names.filter((name) => !known.has(name)), []);
});

test("a setting on the profile says what that is, in the words of its own choices", () => {
  const { profile } = preview.facts.launch;
  const told = (key, values = {}, Quality = "Auto") => standsFor(rows.get(key).row, { profile: { ...profile, ...values } }, { Quality });
  assert.equal(choiceWith("Resolution", "Profile", told("Resolution")), "Auto: 1440p");
  assert.equal(choiceWith("Resolution", "4K", told("Resolution")), "4K");
  // Only what a level sets goes by it, and only while one is on.
  assert.equal(choiceWith("D_texture_detail", "Profile", told("D_texture_detail")), "Auto: Full");
  assert.equal(choiceWith("D_texture_detail", "Profile", told("D_texture_detail", {}, "High")), "By level: Full");
  assert.equal(choiceWith("Resolution", "Profile", told("Resolution", {}, "High")), "Auto: 1440p");
  assert.equal(told("D_upscaler_sharpening").text, "100%");
  // Values between the choices.
  assert.deepEqual(told("UpscaleQuality"), { label: "Auto", value: undefined, text: "75%" });
  assert.deepEqual(told("D_lod_scale", { D_lod_scale: "2" }), { label: "Auto", value: undefined, text: "2" });
  if (rows.has("D_volumetrics_quality")) assert.deepEqual(told("D_volumetrics_quality"), { label: "Auto", value: undefined, text: "4 (high is 2)" });
  // The game's own value is not always known, so nothing claims to know it.
  const own = told("D_small_cull_threshold", { D_small_cull_threshold: "game" });
  assert.deepEqual(own, { label: "Auto", value: undefined, text: "the game's own value" });
  assert.equal(choiceWith("D_small_cull_threshold", "Profile", own), "Auto");
  // The engine does only a part of what On does.
  assert.deepEqual(told("MeshGuard", { MeshGuard: "reported" }), { label: "By card", value: undefined, text: "three known shader pairs" });
  assert.deepEqual(told("SpeckleFilter", { SpeckleFilter: "spatial" }), { label: "Auto", value: undefined, text: "shade only" });
  assert.deepEqual(told("SpeckleFilter", { SpeckleFilter: "Off" }), { label: "Auto", value: "Off", text: "Off" });
  // A row without that choice says nothing, and a window that knows nothing yet only who picks.
  assert.equal(told("VSync", { VSync: "On" }), undefined);
  assert.deepEqual(standsFor(rows.get("Resolution").row, undefined, {}), { label: "Auto", value: undefined, text: "" });
});

test("the help shows the value of the profile, now and as the default", () => {
  const boxes = (key, values = {}) => {
    const world = { values: { [key]: rows.get(key).row.base, ...values }, facts: preview.facts };
    const [list] = helpDetails({ world: () => world, settings: { editable: true } }, key);
    return list.children.map((box) => box.children.map(({ text }) => text));
  };
  const full = ["Full", "Auto"];
  const console = [["Xbox Series X", "Full"], ["Costs", "Video memory"]];
  assert.deepEqual(boxes("D_texture_detail"), [["NOW", ...full], ["DEFAULT", ...full], ...console]);
  assert.deepEqual(boxes("D_texture_detail", { D_texture_detail: "2 levels down" }), [["NOW", "2 levels down"], ["DEFAULT", ...full], ...console]);
  assert.deepEqual(boxes("VSync"), [["NOW", "Off"], ["DEFAULT", "Off"]]);
});

test("the preview knows what the profile stands for on every setting that has it", () => {
  const { profile } = preview.facts.launch;
  const own = [...rows.values()].filter(({ row }) => row.choices.includes("Profile")).map(({ row }) => row);
  assert.deepEqual(Object.keys(profile).sort(), own.map(({ key }) => key).sort());
  const between = own.filter(({ key, choices }) => !choices.includes(profile[key])).map(({ key }) => key);
  assert.deepEqual(between.sort(), ["D_volumetrics_quality", "UpscaleQuality"]);
});
