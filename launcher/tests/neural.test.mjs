import assert from "node:assert/strict";
import { test } from "node:test";
import { hasAmdNr, isMissing, isQuick } from "../src/areas/neural/rules.ts";
import { availability, isChanged, offered, shown, visible } from "../src/state/rules.ts";
import { defaults, schema } from "../src/state/schema.ts";
import { choices } from "../src/state/values.ts";
import { known } from "./known.mjs";

/** What belongs to the frame generation, wherever its row stands. */
const frames = new Set(["FrameGen", "FsrFgPacing", "AntiLag", "AmdNrFgMode", "AmdNrDynamicMfg", "AmdNrMfgTargetFps", "AmdNrFgPacing"]);
const rows = schema.pages
  .flatMap(({ key: page, sections }) => sections.flatMap((s) => s.rows.map((row) => ({ page: frames.has(row.key) ? "Frame generation" : page, ...row }))))
  .filter(({ page }) => page === "Neural" || page === "Frame generation");

/** Every combination of what the rules look at, with other rows left at their defaults or changed. */
function picks() {
  const list = [];
  const add = (settings, hardware, installed = []) => list.push({ settings: { ...own, ...settings }, ...hardware, installed });
  const own = Object.fromEntries(rows.map(({ key }) => [key, defaults[key]]));
  // The last choice of each row, so that a preset hides a change and shows its own.
  const changed = Object.fromEntries(rows.map(({ key, choices: all }) => [key, all.at(-1)]));
  const rdna3 = { amd: true, generation: "RDNA3" };
  for (const AmdNrQuickNr of ["Off", "On", "on", "Something else"]) {
    for (const AmdNrQuickPreset of ["Quality", "Balanced", "Low latency", "Custom", "LOW LATENCY"]) {
      for (const AmdNrRuntime of ["Off", "Auto", "Mochi (Direct D3D12 ACO)"]) {
        for (const AmdNrEnabled of ["Off", "On"]) {
          const quick = { AmdNrQuickNr, AmdNrQuickPreset, AmdNrRuntime, AmdNrEnabled };
          add(quick, rdna3);
          add({ ...changed, ...quick }, rdna3, ["suite", "xess"]);
        }
      }
    }
  }
  for (const generation of ["RDNA4", "RDNA3.5", "RDNA3", "RDNA2", "Other"]) {
    for (const amd of [true, false]) add({}, { amd, generation });
  }
  for (const FrameGen of rows.find(({ key }) => key === "FrameGen").choices) {
    for (const AmdNrFgMode of ["Off", "XeFG 2x", "FSR-FG 2x"]) {
      for (const [AmdNrEnabled, AmdNrRuntime] of [["Off", "Off"], ["On", "Off"], ["On", "Mochi (Direct D3D12 ACO)"]]) {
        for (const installed of [["suite"], ["suite", "mochi"], ["suite", "xess"], ["mochi", "xess"]]) add({ FrameGen, AmdNrFgMode, AmdNrEnabled, AmdNrRuntime }, rdna3, installed);
      }
    }
  }
  return list;
}

test("the rows, the card and the offered downloads are the known ones for all picks", () => {
  const all = picks();
  assert.ok(all.length > 300);
  const usual = Object.fromEntries(rows.map(({ key }) => [key, defaults[key]]));
  const found = all.flatMap(({ settings, amd, generation, installed }) => {
    const values = { ...defaults, ...settings };
    const world = { values, facts: { hardware: { isAmd: amd, generation } } };
    const keys = (holds) => rows.filter(holds).map(({ key }) => key);
    const there = keys((row) => visible(row, world));
    const packages = Object.fromEntries(["suite", "mochi", "xess"].map((id) => [id, { installed: installed.includes(id) }]));
    const set = Object.entries(settings).filter(([key, value]) => usual[key] !== value);
    // Of the second set of settings only the picks: all others are at their last choice.
    const told = set.length > 12 ? { ...Object.fromEntries(set.filter(([key]) => /Quick|Runtime$|Enabled$/.test(key))), others: "last" } : Object.fromEntries(set);
    const rest = rows.filter((row) => there.includes(row.key));
    return [[
      JSON.stringify({ ...told, card: `${amd ? "AMD" : "another"} ${generation}`, installed }),
      {
        shows: there,
        off: keys((row) => there.includes(row.key) && !availability(row, world).enabled),
        changed: keys((row) => there.includes(row.key) && isChanged(row, world)),
        as: Object.fromEntries(rest.filter((row) => shown(row, world) !== values[row.key]).map((row) => [row.key, shown(row, world)])),
        without: Object.fromEntries(rest.map((row) => [row.key, row.choices.filter((choice) => !offered(row, choices(row, values), world).includes(choice))]).filter(([, gone]) => gone.length)),
        card: hasAmdNr(values),
        hint: isQuick(values),
        missing: isMissing(values, packages),
      },
    ]];
  });
  // Many picks give the same: each of those once, and then which pick gives which.
  const kinds = [...new Set(found.map(([, value]) => JSON.stringify(value)))];
  known("neural-rows", [...kinds.map((value, i) => [`#${i}`, JSON.parse(value)]), ...found.map(([what, value]) => [what, kinds.indexOf(JSON.stringify(value))])]);
});

test("Native Mochi is never offered, and a saved one shows with a reason and counts as Off", () => {
  const row = rows.find(({ key }) => key === "AmdNrQuickNr");
  assert.deepEqual(row.choices, ["Off", "On"]);
  for (const facts of [{}, { hardware: { isAmd: true, generation: "RDNA4" } }]) {
    for (const AmdNrQuickNr of ["Native Mochi", "native mochi"]) {
      // Even with the runtimes turned on below, as they stay off with it.
      const world = { values: { ...defaults, AmdNrQuickNr, AmdNrEnabled: "On", AmdNrRuntime: "Auto" }, facts };
      assert.deepEqual(offered(row, choices(row, world.values), world), ["Off", "On"]);
      assert.deepEqual(availability(row, world), { enabled: true, why: "neural.nativeGone" });
      // Not as Off, which nobody could pick then.
      assert.deepEqual([shown(row, world), isChanged(row, world)], ["Native Mochi", true]);
      assert.equal(hasAmdNr(world.values), false);
      assert.equal(isMissing(world.values, { suite: { installed: false }, mochi: { installed: false }, xess: { installed: false } }), false);
      assert.deepEqual(rows.filter((r) => r.page === "Neural" && visible(r, world)).map(({ key }) => key), ["AmdNrQuickNr"]);
    }
  }
});
