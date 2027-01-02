// The rows of all settings pages against the PowerShell launcher's own code, which tools/rows.ps1 works like a player:
// every choice of every row, what it shows, saves and moves along, how it reads, and the sliders.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { aboutLine } from "../src/areas/launch/line.ts";
import { choiceText, setLanguage } from "../src/state/i18n.ts";
import * as rules from "../src/state/rules.ts";
import { defaults, rows, schema } from "../src/state/schema.ts";
import { slide } from "../src/state/slide.ts";
import { GONE, picked, resetChanges, shown } from "../src/state/values.ts";
import { runScript } from "../tools/powershell.mjs";

const row = (key) => rows.get(key).row;
const inPages = (...pages) => [...rows.values()].filter(({ page }) => pages.includes(page.key)).map(({ row: own }) => own);

/** Always the same numbers from 0 up to `end`. */
function dice(seed) {
  let state = seed;
  return (end) => {
    state = (Math.imul(state, 1103515245) + 12345) >>> 0;
    return (state >>> 8) % end;
  };
}

/** Situations with a dozen settings changed each, some spelled another way, as a hand or an older version leaves them. */
function situations(count) {
  const next = dice(7);
  const list = inPages("Play", "Graphics", "Detail", "Frame generation", "Frame warp", "Controls", "Customization", "System").filter(({ kind, key }) => kind !== "text" && key !== "Language");
  const spell = [(text) => text, (text) => text, (text) => text.toLowerCase(), (text) => text.replace(/^★ /, ""), () => "no such choice"];
  return Array.from({ length: count }, (_, i) => {
    const set = {};
    for (let n = 0; n < 12; n++) {
      const { key, choices: all } = list[next(list.length)];
      set[key] = spell[next(spell.length)](all[next(all.length)]);
    }
    if (i % 5 === 1) set.Ultrawide = schema.ultrawide.at(-1);
    if (i % 5 === 2) set.Extra = "JAXE_A=1; jaxe_probe_opt=0";
    if (i % 5 === 3) set.StreamBudget = "1650";
    if (i % 4 === 1) set.SupportPack = "Custom";
    // The parts of Hardware support that the plan has.
    const support = ["storage", "textures", "ram", "apu", "dsp"].filter(() => next(2) === 0);
    // Console match is on, and these differ from it.
    const match = i % 8 === 7 ? ["D_reflection_quality", "Upscaler"] : undefined;
    return { set, match, old: next(3) === 0, flare: next(3) > 0, starburst: next(3) > 0, support };
  });
}

/** What a plan says of itself, with the card, and how the launch bar has it beside the player's choice. */
const plans = [
  ["RX 9000  |  Series X, 1440p, FSR Quality, 60 fps + FSR 2x frame gen, smooth compiles, Anti-Lag 2", "High · 1440p · FSR Quality · 60 fps", "AMD Radeon RX 9070 XT", "Tuned for RX 9070 XT · FSR 2x frame generation · smooth compiles · Anti-Lag 2"],
  ["RX 7000 (lighter)  |  Series X, 1080p, FSR Quality, 60 fps, smooth compiles", "Auto · 1080p · FSR Quality · 60 fps", "AMD Radeon RX 7600", "Tuned for RX 7600 · lighter detail · smooth compiles"],
  ["RX 7000 (lighter)  |  Series X, 1080p, FSR Quality, 60 fps, smooth compiles, quality Low", "Low · 1080p · FSR Quality · 60 fps", "AMD Radeon RX 7600", "Tuned for RX 7600 · smooth compiles"],
  ["RTX 50xx  |  PS5 Pro, game's own size, native TAA, no frame limit, AMD-NR (Mochi, FSR4 x), Hardware support (storage, ram)", "Custom (Auto, 2 own rows) · game's own size · native TAA · no frame limit", "NVIDIA GeForce RTX 5050", "Tuned for RTX 5050 · PS5 Pro · AMD-NR (Mochi, FSR4 x) · Hardware support (storage, ram)"],
  // The profile for any card, and a card nobody knows.
  ["Other  |  Series S, 1080p, FSR Quality, 60 fps + XeSS 3x (OptiScaler) frame gen", "High · 1080p · FSR Quality · 60 fps", "", "Other · Series S · XeSS 3x (OptiScaler) frame generation"],
];

let theirs;
before(() => {
  const dir = mkdtempSync(join(tmpdir(), "jaxe-rows-"));
  try {
    const [out, states] = [join(dir, "out.json"), join(dir, "states.json")];
    const given = join(dir, "plans.json");
    writeFileSync(states, JSON.stringify(situations(40)));
    writeFileSync(given, JSON.stringify(plans.map(([summary, headline, gpu]) => ({ summary, headline, gpu }))));
    const path = (name) => fileURLToPath(new URL(`../${name}`, import.meta.url));
    runScript(path("tools/rows.ps1"), ["-Release", path("../release"), "-Out", out, "-States", states, "-Plans", given]);
    theirs = JSON.parse(readFileSync(out, "utf8"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, { timeout: 300_000 });

const differences = (list) => assert.deepEqual(list.filter(({ ours, real }) => JSON.stringify(ours) !== JSON.stringify(real)).slice(0, 12), []);
const sorted = (changes) => Object.fromEntries(Object.entries(changes).sort());

test("the launch bar names the card and what else a start uses, in the same words", () => {
  assert.deepEqual(theirs.dock, plans.map(([, , , line]) => line));
  for (const [summary, headline, gpu, line] of plans) {
    const own = gpu ? "RX 9000" : null;
    const model = gpu.replace(/^(AMD Radeon|NVIDIA GeForce) /, "");
    assert.equal(aboutLine({ summary, headline }, { own, model, generic: false }, gpu), line);
  }
  assert.equal(aboutLine({ summary: plans[0][0], headline: plans[0][1] }, { own: "RX 9000", model: "RX 9070 XT", generic: true }, "x").split(" · ")[0], "RX 9000");
});

test("every saved spelling shows as the same choice", () => {
  assert.ok(theirs.shown.length > 1000);
  differences(theirs.shown.map(([key, value, real]) => ({ key, value, ours: shown(row(key), { ...defaults, [key]: value }), real })));
});

test("every pick saves the same values, also those of the rows that go with it", () => {
  for (const { values, picks } of theirs.starts) {
    assert.ok(picks.length > 300);
    differences(
      picks.map(({ key, choice, changes }) => {
        const ours = Object.fromEntries(Object.entries(picked(row(key), choice, values)).filter(([name, value]) => values[name] !== value));
        return { key, choice, ours: sorted(ours), real: sorted(changes) };
      }),
    );
  }
});

test("Reset tab gives every row the same value back, wherever the window has it, and clears ultrawide sizes", () => {
  const appearance = ["Theme", "Language", "UiScale", "AutoHideHelp"];
  assert.deepEqual(inPages("Customization").map(({ key }) => key), appearance);
  const source = JSON.parse(readFileSync(new URL("../schema/settings.json", import.meta.url), "utf8"));
  assert.deepEqual(theirs.resets.map(({ page }) => page), source.pages.filter(({ settings }) => settings).map(({ key }) => key));
  for (const { page, values, changes } of theirs.resets) {
    assert.notEqual(values.Ultrawide, "Off");
    // jaxe.ps1 keeps the size there, so the row still shows it after the reset.
    assert.equal("Ultrawide" in changes, false);
    const keys = source.pages.find(({ key }) => key === page).sections.flatMap((section) => section.rows.map(({ key }) => key));
    const ours = Object.entries(resetChanges(keys.map(row).filter(({ kind }) => kind !== "text"))).filter(([name, value]) => values[name] !== value);
    assert.deepEqual(Object.fromEntries(ours), { ...changes, ...(page === "Graphics" && { Ultrawide: "Off" }) }, page);
  }
  // Each row stands in one place.
  const all = schema.pages.flatMap((page) => page.sections.flatMap((section) => section.rows.map(({ key }) => key)));
  const theirsAll = source.pages.flatMap((page) => page.sections.flatMap((section) => section.rows.map(({ key }) => key)));
  assert.deepEqual(all.toSorted(), theirsAll.toSorted());
});

test("a slider goes to and from the profile the same way", () => {
  assert.equal(theirs.sliders.length, inPages(...schema.pages.map(({ key }) => key)).filter(({ kind }) => kind === "slider").length);
  for (const { key, button, steps } of theirs.sliders) {
    const own = slide(key, row(key).choices);
    assert.equal(own.follows, button, key);
    let value = row(key).choices[0];
    own.show(value);
    for (const [act, ...real] of steps) {
      if (act === "press") value = own.toggled();
      if (act === "grab") value = own.touched() ?? value;
      if (act === "end") value = own.steps.at(-1);
      own.show(value);
      assert.deepEqual([value, String(own.at()), choiceText(key, value)], real, `${key}: ${act}`);
    }
  }
});

test("every choice reads the same, in English and in another language", async () => {
  // jaxe.ps1 shows these in English: its own language files do not have them.
  const own = JSON.parse(readFileSync(new URL("../src/translations/de.json", import.meta.url), "utf8"));
  const isOurs = (language, choice) => language === "Deutsch" && `opt.${choice}` in own;
  for (const language of new Set(theirs.texts.map(([name]) => name))) {
    await setLanguage(language);
    differences(theirs.texts.filter(([name, , choice]) => name === language && choice !== GONE && !isOurs(language, choice)).map(([, key, choice, real]) => ({ language, key, choice, ours: choiceText(key, choice), real })));
  }
  await setLanguage("English");
});

test("the same rows are there, can be used and count as changed in mixed situations", () => {
  assert.equal(theirs.situations.length, 40);
  const states = situations(40);
  const list = theirs.situations.flatMap(({ set, rows: real }, i) => {
    const { old, flare, starburst, support, match } = states[i];
    const world = { values: { ...defaults, Extra: "", ...set }, facts: { engine: { old, flare, lens: starburst }, launch: { support, profile: {} }, ...(match && { consoleMatch: { saved: "yes", differ: match } }) } };
    return Object.entries(real)
      .map(([key, { value, enabled, visible: there, changed }]) => ({
        key,
        set,
        ours: [rules.shown(row(key), world), rules.availability(row(key), world).enabled, rules.visible(row(key), world), rules.isChanged(row(key), world)],
        // There an ultrawide size counts only until the launcher is opened again, and a mode of NoExcuse-SR also while
        // another upscaler is picked and its row is not there.
        real: [value, enabled, there, match ? changed : (changed && (key !== "NoExcuseMode" || there)) || (key === "Resolution" && !!set.Ultrawide)],
      }));
  });
  assert.ok(list.some(({ real }) => !real[1]) && list.some(({ real }) => real[3]));
  differences(list);
});

test("the last explicit upscaler or TAA pick resolves only incompatible choices", () => {
  for (const Upscaler of row("Upscaler").choices.filter((choice) => !["Profile", "Game", "Off"].includes(choice))) {
    for (const Taa of ["Native TAA (no upscaler)", "Off"]) {
      const values = { Upscaler, Taa, FrameGen: "Off" };
      assert.deepEqual(picked(row("Upscaler"), Upscaler, values), { Upscaler, Taa: "Default" });
      assert.deepEqual(picked(row("Taa"), Taa, values), { Taa, Upscaler: "Off" });
      assert.deepEqual(picked(row("Taa"), Taa, { ...values, FrameGen: "FSR 2x" }), { Taa });
      assert.deepEqual(picked(row("Upscaler"), Upscaler, { Taa: "On (TAA 2)" }), { Upscaler });
      assert.deepEqual(picked(row("FrameRate"), "60", values), { FrameRate: "60" });
    }
  }
});
