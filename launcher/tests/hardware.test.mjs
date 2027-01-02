import "./dom.mjs";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { driveText } from "../src/areas/hardware/drives.ts";
import { rules } from "../src/areas/hardware/rules.ts";
import { setLanguage } from "../src/state/i18n.ts";
import { asks, availability, baseOf, isChanged, resets, shown, visible } from "../src/state/rules.ts";
import { defaults, rows, schema } from "../src/state/schema.ts";

globalThis.window = new EventTarget();
const { supportBadge } = await import("../src/areas/hardware/card.ts");
const { noExcuseSetup } = await import("../src/areas/hardware/noexcuse.ts");

const row = (key) => rows.get(key).row;
const newest = { old: false, lens: true, flare: true };
const older = { old: true, lens: false, flare: false };
const world = (values, engine) => ({ values: { ...defaults, ...values }, facts: { engine } });

test("the shader optimizer is off while Auto runs the older engine, and on with a newer one", () => {
  const optimizer = row("ShaderOptimizer");
  assert.deepEqual(availability(optimizer, world({ Engine: "Auto" }, older)), { enabled: false, why: "probe.newest", resets: true });
  assert.equal(availability(optimizer, world({ Engine: "Auto" }, newest)).enabled, true);
  assert.equal(availability(optimizer, world({ Engine: "Newest", Extra: "JAXE_PROBE_OPT=1" }, newest)).why, "probe.override");
});

test("Ultra reflections show High global illumination and keep the saved pick", () => {
  const light = row("D_global_illumination_quality");
  const ultra = world({ D_reflection_quality: "Ultra", D_global_illumination_quality: "low" }, newest);
  assert.deepEqual(availability(light, ultra), { enabled: false });
  assert.equal(shown(light, ultra), "high");
  assert.equal(ultra.values.D_global_illumination_quality, "low");
  assert.equal(isChanged(light, ultra), true);

  for (const free of [world({ ...ultra.values }, older), world({ ...ultra.values }, undefined), world({ ...ultra.values, D_reflection_quality: "high" }, newest)]) {
    assert.equal(availability(light, free).enabled, true);
    assert.equal(shown(light, free), "low");
  }
});

test("the row Ray tracing shows the sun's rays as it sets them and keeps the saved pick", () => {
  const sun = row("D_rt_directional_shadows");
  const pro = world({ RayLevel: "PS5 Pro", D_rt_directional_shadows: "low" }, newest);
  assert.deepEqual(availability(sun, pro), { enabled: false, why: "quality.why.rays" });
  assert.equal(shown(sun, pro), "high");
  assert.equal(pro.values.D_rt_directional_shadows, "low");
  assert.equal(isChanged(row("RayLevel"), pro), true);
  assert.equal(availability(row("RayLevel"), pro).enabled, true);
  for (const free of [world({ ...pro.values }, older), world({ ...pro.values }, undefined), world({ ...pro.values, RayLevel: "With the level" }, newest)]) {
    assert.equal(availability(sun, free).enabled, true);
    assert.equal(shown(sun, free), "low");
  }
  assert.deepEqual(availability(row("RayLevel"), world({}, older)), { enabled: false, why: "quality.why.oldRays", resets: true });
});

test("lens effects say what they need, and do not count while the engine cannot do them", () => {
  const lens = row("LensEffects");
  const soft = (engine, values = {}) => world({ LensEffects: "Soft", ...values }, engine);
  assert.deepEqual(availability(lens, soft(older)), { enabled: false, why: "hardware.lensNewest", resets: true });
  assert.deepEqual(availability(lens, soft({ ...newest, lens: false })), { enabled: false, why: "hardware.lensUpdate", resets: true });
  assert.deepEqual(availability(lens, soft(newest, { Engine: "RX 6000 build" })), { enabled: false, why: "hardware.lensNewest", resets: true });
  assert.equal(isChanged(lens, soft(older)), false);
  assert.equal(isChanged(lens, soft(newest)), true);

  assert.equal(availability(lens, soft(newest)).why, "lens.soft");
  assert.equal(availability(lens, soft(newest, { LensEffects: "custom" })).why, "lens.custom");
  // The engine waits for the exposure histogram by default: no choice for that is left.
  assert.deepEqual(row("LensExposure").choices, ["Default", "Upscaler auto exposure"]);
  assert.deepEqual(row("LensPrecision").choices, ["Default", "Glare", "Bloom", "Both"]);
  assert.equal(availability(lens, soft(newest, { Extra: "A=1; jaxe_soft_bloom=0" })).why, "lens.override");
  assert.equal(availability(lens, world({}, newest)).why, undefined);
});

test("the parts of Hardware support show what this PC uses, and are the player's only with Custom", () => {
  const ram = row("PackRam");
  const pc = (values, support = []) => ({ values: { ...defaults, ...values }, facts: { engine: newest, launch: { support, profile: {} } } });
  const seen = (where) => [shown(ram, where), availability(ram, where).enabled, isChanged(ram, where), resets(ram, where)];
  assert.deepEqual(seen(pc({}, ["ram"])), ["On", false, false, false]);
  assert.deepEqual(seen(pc({}, ["storage"])), ["Off", false, false, false]);
  // A saved pick stays for later, unseen.
  assert.deepEqual(seen(pc({ SupportPack: "Off", PackRam: "On" })), ["Off", false, false, false]);
  assert.deepEqual(seen(pc({ SupportPack: "custom", PackRam: "On" }, ["ram"])), ["On", true, true, true]);
  assert.equal(availability(ram, pc({ SupportPack: "Custom", PackRam: "On" }, ["ram"])).why, undefined);
  assert.equal(availability(ram, pc({ SupportPack: "Custom", PackRam: "On" })).why, "pack.skipped");
  assert.equal(availability(ram, { values: { ...defaults, SupportPack: "Custom", PackRam: "On" }, facts: {} }).why, undefined, "the plan is not known yet");
  assert.equal(baseOf(ram, pc({}, ["ram"])), "On");
});

test("the FSR version is off with an upscaler that brings its own", () => {
  const own = {
    "FSR 4.1.2 Lite (Experimental)": undefined,
    "DittoSR (Experimental)": "help.DittoSR",
    "NoExcuse-SR": "help.NoExcuseMode",
    "FSR 4 INT8 Exact (RX 6000/7000)": "help.NativeFsrExact",
    "FSR 4 FP8 Exact (RX 9000)": "help.Fp8Exact",
  };
  const others = ["Profile", "Game", "FSR", "XeSS", "Off"];
  assert.deepEqual([...Object.keys(own), ...others].sort(), [...row("Upscaler").choices].sort());
  for (const Upscaler of row("Upscaler").choices) {
    const now = (key) => availability(row(key), world({ Upscaler }, newest));
    assert.equal(now("FsrVersion").enabled, others.includes(Upscaler), Upscaler);
    // What the player has to install is said at the row itself, not only when it is missing at the start.
    assert.equal(now("Upscaler").why, own[Upscaler], Upscaler);
  }
});

test("the notice of FP8 Exact names the guide to the approval in every language", () => {
  const guide = "docs/native-fsr-exact.md";
  // The script for the approval is not in the package, so the guide is where the player finds it.
  assert.match(readFileSync(new URL(`../../${guide}`, import.meta.url), "utf8"), /tools\/confirm_fp8_exact\.py/);
  const languages = readdirSync(new URL("../src/locales/", import.meta.url)).filter((name) => name.endsWith(".json"));
  assert.ok(languages.length > 10);
  for (const name of languages) {
    const texts = JSON.parse(readFileSync(new URL(`../src/locales/${name}`, import.meta.url), "utf8"));
    assert.ok(texts["help.Fp8Exact"].includes(guide), name);
  }
});

test("NoExcuse-SR has its mode and the way to its installer only while it is picked", () => {
  const mode = row("NoExcuseMode");
  for (const Upscaler of row("Upscaler").choices) assert.equal(visible(mode, world({ Upscaler }, newest)), Upscaler === "NoExcuse-SR", Upscaler);
  const did = [];
  const { element } = noExcuseSetup({ run: async (name) => void did.push(name) });
  assert.match(element.text, /Quality = FSR4\+ +\/ +Balanced = FSR4- +\/ +Performance = FSR4- Lite/);
  element.all(({ tag }) => tag === "button")[0].dispatchEvent(new Event("click"));
  assert.deepEqual(did, ["neural.noexcuse"]);
});

test("only the choice that runs what others release asks first", () => {
  const all = [...rows.values()].flatMap(({ row: own }) => own.choices.map((choice) => [own.key, choice, asks(own, choice)]));
  assert.deepEqual(all.filter(([, , question]) => question), [["KeroseneChannel", "Latest upstream", "pkg.menuWarning"]]);
});

test("a row that does nothing now can still go back to its default, except a locked one", () => {
  assert.equal(resets(row("LensEffects"), world({ LensEffects: "Soft" }, older)), true);
  assert.equal(resets(row("LensEffects"), world({}, older)), false, "it has its default");
  assert.equal(resets(row("ShaderOptimizer"), world({ ShaderOptimizer: "PLACE" }, older)), true);
  const ultra = { D_reflection_quality: "Ultra", D_global_illumination_quality: "low" };
  assert.equal(resets(row("D_global_illumination_quality"), world(ultra, newest)), false);
  assert.equal(resets(row("D_global_illumination_quality"), world({ ...ultra, D_reflection_quality: "high" }, newest)), true);
  assert.equal(resets(row("Theme"), world({ Theme: "Purple" }, newest)), false);
});

test("the custom lens rows are there only for Custom, the flare row only for an engine that knows it", () => {
  const custom = { LensEffects: "Custom", GhostStrength: "50%" };
  assert.equal(visible(row("GhostStrength"), world(custom, newest)), true);
  assert.equal(isChanged(row("GhostStrength"), world(custom, newest)), true);
  assert.equal(visible(row("GhostStrength"), world(custom, older)), false);
  assert.equal(visible(row("GhostStrength"), world({ ...custom, LensEffects: "Soft" }, newest)), false);
  assert.equal(visible(row("D_lens_flare_intensity"), world({}, newest)), true);
  assert.equal(visible(row("D_lens_flare_intensity"), world({}, older)), false);
  assert.equal(visible(row("D_lens_flare_intensity"), world({ Engine: "rx 6000 build" }, newest)), false);
});

test("before the engine is known no row is locked or hidden for it", () => {
  for (const { row: any } of rows.values()) {
    const start = world({}, undefined);
    // The parts of Hardware support wait for the player's own Custom, whatever the engine is.
    if (!/^Pack/.test(any.key)) assert.notEqual(rules.availability(any, start)?.enabled, false, any.key);
    if (!/^(Starburst|Ghost|Lens(Bloom|Precision|Exposure)|NoExcuse)/.test(any.key)) assert.notEqual(rules.visible(any, start), false, any.key);
  }
});

test("a drive's line has its name and its free space in every language", async () => {
  const drive = { id: "D:", name: "D: $& {1}", freeGb: 212, windows: false };
  for (const { name } of schema.languages) {
    await setLanguage(name);
    const line = driveText(drive);
    assert.ok(line.includes(drive.name) && line.includes("212") && !line.includes("N0"), `${name}: ${line}`);
  }
  await setLanguage("English");
});

test("the card of this PC says which help for a weak processor or little memory is on by itself", () => {
  const hardware = { cores: 4, threads: 8, ramGb: 12 };
  const badge = (support, SupportPack = "Auto") => supportBadge({ values: { SupportPack }, facts: { hardware, launch: { support } } });
  assert.deepEqual(badge(["storage", "textures", "ram", "apu", "dsp"]), {
    detail: "CPU 4C / 8T   ·   Low RAM mode (12 GB)",
    reasons: ["Late storage reads", "Audio decoding", "Audio reverb", "Idle RAM release"],
  });
  assert.equal(badge(["dsp"]).detail, "CPU 4C / 8T");
  assert.equal(badge(["ram"]).detail, "Low RAM mode (12 GB)");
  // Smaller texture pools are about the graphics card, and picks of the player's own are not automatic.
  assert.equal(badge(["textures"]), undefined);
  assert.equal(badge([]), undefined);
  assert.equal(badge(["storage", "ram"], "Custom"), undefined);
  assert.equal(supportBadge({ values: { SupportPack: "Auto" }, facts: { hardware } }), undefined);
});
