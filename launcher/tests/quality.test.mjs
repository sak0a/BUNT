// The quality levels: the table, what a level picks and keeps, and how the window counts and explains it.
import assert from "node:assert/strict";
import { test } from "node:test";
import { AUTO, isOwn, levelChanges, levels, pickOf, quality, standing, stepOf, tableRows } from "../src/state/quality.ts";
import { firstRow, partsOf } from "../src/state/parts.ts";
import { defaults, rows, schema } from "../src/state/schema.ts";
import { isConsole, picked, withoutStar } from "../src/state/values.ts";
import { preview } from "../src/areas/launch/preview.ts";
import { standsAt, whyEnough, wholeText } from "../src/areas/quality/texts.ts";
import placed from "../schema/window.json" with { type: "json" };
import source from "../schema/settings.json" with { type: "json" };

const byKey = new Map(tableRows.map((row) => [row.key, row]));
/** What the preview's plan says for these settings, which is that of an RX 9070 XT. */
function world(values = {}, facts = {}) {
  const all = { ...defaults, ...values };
  let launch;
  preview.refresh({ values: all, fact: (_, value) => (launch = value) });
  return { values: all, facts: { launch, hardware: { generation: "RDNA4" }, engine: { old: false }, ...facts } };
}

test("no row goes down from one level to the next", () => {
  assert.deepEqual(levels, ["Low", "Medium", "High", "Ultra"]);
  assert.ok(tableRows.length >= 18);
  for (const row of tableRows) {
    // As the table has it, and as it is played while Ultra waits on some rows.
    for (const picks of [row.picks, levels.map((_, level) => pickOf(row, level))]) {
      const steps = picks.map((pick) => stepOf(row, pick));
      assert.ok(steps.every((step) => step >= 0), `${row.key}: ${picks} are steps of ${row.steps}`);
      assert.deepEqual(steps, steps.toSorted((a, b) => a - b), `${row.key}: ${picks}`);
    }
  }
});

test("High is at least the console and at least what a strong card gets on Auto, in every row", () => {
  const high = levels.indexOf("High");
  const auto = world();
  for (const row of tableRows) {
    const step = stepOf(row, row.picks[high]);
    if (row.console) assert.ok(step >= stepOf(row, row.console), `${row.key} is below the console`);
    assert.ok(step >= standing(row, auto).step, `${row.key} is below Auto on an RX 9070 XT`);
  }
});

test("Ultra is the last step of each row", () => {
  for (const row of tableRows) assert.equal(stepOf(row, row.picks.at(-1)), row.steps.length - 1, row.key);
});

test("the steps of a row are its choices, and each row of the table is a setting with a place", () => {
  for (const { key, steps, picks } of tableRows) {
    const { row, page, section } = rows.get(key);
    assert.deepEqual([page.key, section.part], ["Graphics", "Detail"], key);
    const choices = row.choices.map(withoutStar).filter((choice) => choice !== "Profile");
    assert.deepEqual(steps.filter((step) => step !== "default").toSorted(), choices.toSorted(), key);
    // What a level picks can be picked by hand as well.
    for (const pick of picks) assert.ok(pick === "default" || choices.includes(pick), `${key}: ${pick}`);
  }
});

test("picking a level saves the level and its rows, and nothing about size, upscaler, frame rate or taste", () => {
  const changes = levelChanges("High");
  assert.deepEqual(Object.keys(changes).sort(), ["Quality", ...byKey.keys()].sort());
  assert.equal(changes.Quality, "High");
  for (const key of byKey.keys()) assert.equal(changes[key], rows.get(key).row.base, key);
  for (const key of ["Resolution", "Upscaler", "UpscaleQuality", "FrameRate", "FrameGen", "D_motion_blur", "Vignette", "DepthOfField", "D_upscaler_sharpening", "D_full_size_glass", "CrowdDensity"]) assert.ok(!(key in changes), key);
  // The row of the search does the same as the large buttons.
  assert.deepEqual(picked(rows.get("Quality").row, "High", { ...defaults, D_lod_scale: "0.5" }), changes);
});

test("Auto says what it comes closest to, and changes nothing for a file from before there were levels", () => {
  const now = quality(world({ Quality: undefined, Anisotropy: "Game" }));
  assert.equal(now.level, AUTO);
  assert.equal(now.closest, "High");
  assert.deepEqual(now.own, [], "every older file says Anisotropy=Game");
  // A card with little memory.
  const small = world();
  small.facts.launch = { ...small.facts.launch, profile: { ...small.facts.launch.profile, D_texture_streaming_quality: "low", D_tex_lod_scale_global: "1", D_lod_scale: "0.75", D_grass_lod: "0.5", D_volumetrics_quality: "medium", D_hair_gpu_memory_budget: "low" } };
  assert.equal(quality(small).closest, "Medium");
});

test("a row of one's own is one that is not what the level picks anyway", () => {
  const own = (values) => quality(world(values)).own.map(({ key }) => key);
  assert.deepEqual(own({ Quality: "High", D_small_cull_threshold: "0", D_directional_shadow_quality: "medium" }).sort(), ["D_directional_shadow_quality", "D_small_cull_threshold"]);
  // The same value picked by hand, by name and by what the console has.
  assert.deepEqual(own({ Quality: "High", D_reflection_quality: "medium", D_lod_scale: "1", DrawDistance: "100%", Anisotropy: "Game" }), []);
  assert.deepEqual(own({ Quality: "High", DrawDistance: "75%", ShadowDistance: "low" }).sort(), ["DrawDistance", "ShadowDistance"]);
  // On Auto the card decides, so a pick stays one.
  assert.deepEqual(own({ D_lod_scale: "1" }), ["D_lod_scale"]);
  assert.equal(isOwn(byKey.get("D_lod_scale"), { ...defaults, D_lod_scale: "★ 1.5" }), true, "as older versions saved it");
});

test("on Ultra nothing is missing, and a row that stays lower on purpose says why", () => {
  const ultra = quality(world({ Quality: "Ultra" }));
  const held = tableRows.filter((row) => row.held).map(({ key }) => key);
  const row = (now, key) => now.rows.find((own) => own.key === key);
  assert.ok(held.length > 0);
  assert.equal(ultra.top, tableRows.length);
  assert.deepEqual(ultra.rows.filter(({ why }) => why), []);
  assert.deepEqual(ultra.rows.filter(({ stays }) => stays).map(({ key }) => key), held);
  for (const key of held) assert.ok(whyEnough(row(ultra, key)).includes("costs FPS"), key);
  assert.equal(standsAt(row(ultra, "D_rt_directional_shadows")), "Low, best");
  assert.equal(standsAt(row(ultra, "D_full_size_water")), "On, max", "seen on a PC");
  const high = quality(world({ Quality: "High" }));
  assert.ok(high.rows.every(({ stays }) => !stays));
  assert.equal(high.rows.length - high.top, 7);
  // The player can take those steps alone. They are no gap and no excuse is needed then.
  const all = quality(world({ Quality: "Ultra", ...Object.fromEntries(held.map((key) => [key, byKey.get(key).picks.at(-1)])) }));
  assert.deepEqual([all.top, all.own.length], [tableRows.length, held.length]);
  assert.deepEqual(held.map((key) => [standsAt(row(all, key)), whyEnough(row(all, key)), row(all, key).stays]), [["16x (all textures), max", "", false], ["High, max", "", false]]);
});

test("with the PS5 Pro's ray tracing the sun's rays stand at their best on every level, and are no pick of one's own", () => {
  const sun = byKey.get("D_rt_directional_shadows");
  for (const Quality of [AUTO, ...levels]) {
    const now = standing(sun, world({ Quality, RayLevel: "PS5 Pro", D_rt_directional_shadows: "low" }));
    assert.deepEqual([standsAt(now), now.stays, now.own, now.why], ["High, max", false, false, undefined], Quality);
  }
  // The level itself is as it was, and so is every other row.
  const [level, pro] = [world({ Quality: "Ultra" }), world({ Quality: "Ultra", RayLevel: "PS5 Pro" })].map((now) => quality(now).rows.filter(({ key }) => key !== sun.key));
  assert.deepEqual(pro, level);
  const graphics = placed.pages.find(({ key }) => key === "Graphics");
  assert.deepEqual(graphics.sections[0].rows, ["Quality", "RayLevel"], "right below the level");
});

test("the card never says that a row stays lower without the reason, whatever the row stands at", () => {
  const held = tableRows.filter((row) => row.held);
  for (const row of held) {
    for (const step of [...row.steps, "game", undefined]) {
      const now = world({ Quality: "Ultra" });
      now.facts.launch = { ...now.facts.launch, profile: { ...now.facts.launch.profile, [row.key]: step } };
      for (const own of quality(now).rows) assert.ok(!own.stays || whyEnough(own).length > 20, `${own.key} at ${step}`);
    }
  }
  // With PS5 Pro as the console the game itself has these shadows on High, and Ultra leaves them to the game.
  const pro = world({ Quality: "Ultra", Console: "PS5 Pro" });
  pro.facts.launch = { ...pro.facts.launch, profile: { ...pro.facts.launch.profile, D_rt_directional_shadows: "high" } };
  const now = quality(pro);
  const sun = now.rows.find(({ key }) => key === "D_rt_directional_shadows");
  assert.deepEqual([standsAt(sun), sun.stays, sun.own], ["High, max", false, false]);
  assert.deepEqual(now.rows.filter(({ stays }) => stays).map(({ key }) => key), ["Anisotropy"]);
  assert.equal(now.top, tableRows.length);
});

test("a row that the card keeps down says so", () => {
  const sun = byKey.get("D_directional_shadow_quality");
  const radeon = world({ Quality: "High" }, { hardware: { generation: "RDNA3" } });
  radeon.facts.launch = { ...radeon.facts.launch, profile: { ...radeon.facts.launch.profile, D_directional_shadow_quality: "medium" } };
  assert.equal(standing(sun, radeon).why, "quality.why.flicker");
  assert.equal(standing(sun, { ...radeon, values: { ...radeon.values, D_directional_shadow_quality: "high" } }).why, undefined, "a pick still wins");
  assert.equal(standing(sun, { ...radeon, values: { ...radeon.values, Quality: "Medium" } }).why, undefined, "the level asks for no more");

  const dark = world({ Quality: "Ultra" });
  dark.facts.launch = { ...dark.facts.launch, active: { JAXE_RT: "off" } };
  assert.equal(standing(byKey.get("D_rt_dynamic_shadows"), dark).why, "quality.why.noRays");
  const old = world({ Quality: "Ultra" }, { engine: { old: true } });
  assert.equal(standing(byKey.get("D_reflection_quality"), old).why, "quality.why.oldEngine");
});

test("the card says first that a level is whole, or how much of it is the player's own", () => {
  const say = (values, facts) => wholeText(quality(world(values, facts)));
  assert.equal(say({}), "Auto, everything set");
  assert.equal(say({ Quality: "High" }), "High, everything set");
  // What waits for a look on a PC is no fault of this one.
  assert.equal(say({ Quality: "Ultra" }), "Ultra, everything set");
  assert.equal(say({ Quality: "Ultra" }, { engine: { old: true } }), "Ultra, as far as it goes here");
  assert.equal(say({ Quality: "High", D_lod_scale: "0.5" }), "High, 1 row of your own");
  assert.equal(say({ Quality: "High", D_lod_scale: "0.5", DrawDistance: "75%" }), "High, 2 rows of your own");
});

test("the help goes along to the first row of a part that is there", () => {
  const page = schema.pages.find(({ key }) => key === "Graphics");
  const now = world();
  assert.deepEqual(partsOf(page).map((part) => firstRow(page, part, now)), ["Quality", "Resolution", "Upscaler", "D_texture_detail", "Console"]);
});

test("a choice has the sign of the console where the console has that value, once in a row", () => {
  assert.equal(isConsole("D_reflection_quality", "low"), true);
  assert.equal(isConsole("D_reflection_quality", "medium"), false);
  assert.equal(isConsole("Resolution", "4K"), false);
  for (const { key, console } of tableRows) assert.equal(rows.get(key).row.choices.filter((choice) => isConsole(key, choice)).length, console ? 1 : 0, key);
});

test("every setting has one place in the window, and the pages that are gone are empty", () => {
  const places = schema.pages.flatMap((page) => page.sections.flatMap(({ title, part, rows: own }) => own.map(({ key }) => [key, page.key, part, title])));
  assert.equal(new Set(places.map(([key]) => key)).size, places.length);
  assert.ok(!schema.pages.some(({ key }) => key === "Detail" || key === "Frame generation"));
  const parts = [...new Set(schema.pages.find(({ key }) => key === "Graphics").sections.map(({ part }) => part))];
  assert.deepEqual(parts, ["Quality", "Display", "Upscaling", "Detail", "Expert"]);
  // A new row has to be given its place: schema/window.json.
  const named = new Set(placed.pages.flatMap(({ sections }) => sections.flatMap(({ rows: own }) => own ?? [])));
  const moved = source.pages.filter(({ key }) => key === "Graphics" || placed.gone.includes(key)).flatMap(({ sections }) => sections.flatMap(({ rows: own }) => own.map(({ key }) => key)));
  assert.deepEqual(moved.filter((key) => !named.has(key)), []);
  assert.deepEqual(places.find(([key]) => key === "Engine").slice(1), ["Graphics", "Expert", "Memory and stability"]);
});
