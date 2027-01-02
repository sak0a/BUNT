// The rows of all settings pages: every choice of every row, what it shows, saves and moves along, how it reads, and the
// sliders. What comes of them is in tests/known/rows-*.txt, written while the PowerShell launcher's own code, worked like a
// player works it, gave the same.
import assert from "node:assert/strict";
import { test } from "node:test";
import { aboutLine } from "../src/areas/launch/line.ts";
import { choiceText, setLanguage } from "../src/state/i18n.ts";
import * as rules from "../src/state/rules.ts";
import { defaults, rows, schema } from "../src/state/schema.ts";
import { slide } from "../src/state/slide.ts";
import { picked, resetChanges, shown } from "../src/state/values.ts";
import { known } from "./known.mjs";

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

const every = [...rows.values()].map(({ row: own }) => own).filter(({ kind }) => kind !== "text");
/** What is different from `values`, in the order of the names. */
const changed = (changes, values) => Object.fromEntries(Object.entries(changes).filter(([key, value]) => values[key] !== value).sort());

test("the launch bar names the card and what else a start uses, in the same words", () => {
  for (const [summary, headline, gpu, line] of plans) {
    const own = gpu ? "RX 9000" : null;
    const model = gpu.replace(/^(AMD Radeon|NVIDIA GeForce) /, "");
    assert.equal(aboutLine({ summary, headline }, { own, model, generic: false }, gpu), line);
  }
  assert.equal(aboutLine({ summary: plans[0][0], headline: plans[0][1] }, { own: "RX 9000", model: "RX 9070 XT", generic: true }, "x").split(" · ")[0], "RX 9000");
});

test("every saved spelling shows as the choice it means", () => {
  const found = [];
  for (const own of every) {
    const spelled = own.choices.flatMap((choice) => [choice, choice.toLowerCase(), choice.replace(/^★ /, "")]);
    if (own.key === "StreamBudget") spelled.push("1650", "1650 MB", "1700", "0", "1650MB");
    for (const value of new Set([...spelled, "no such choice"])) {
      const now = shown(own, { ...defaults, [own.key]: value });
      const meant = own.choices.find((choice) => choice.replace(/^★ /, "").toLowerCase() === value.replace(/^★ /, "").toLowerCase());
      // A choice in another spelling shows as itself. The others are in the file.
      if (now !== meant) found.push([`${own.key}=${value}`, now]);
    }
  }
  known("rows-shown", found);
});

test("every pick saves the known values, also those of the rows that go with it", () => {
  const found = [];
  for (const last of [false, true]) {
    const values = { ...defaults };
    for (const { key, choices } of every) values[key] = last ? choices.at(-1) : (defaults[key] ?? choices[0]);
    Object.assign(values, { SupportPack: "Custom", Ultrawide: "Off", Language: "English" }, last && { Resolution: "720p" });
    for (const own of every) {
      for (const choice of own.choices) {
        const changes = changed(picked(own, choice, values), values);
        const { [own.key]: itself, ...others } = changes;
        // Most only save themselves.
        if (choice !== values[own.key] && (itself !== choice || Object.keys(others).length)) found.push([`${last ? "last" : "first"}: ${own.key}=${choice}`, changes]);
      }
    }
  }
  assert.ok(found.length > 20);
  known("rows-picked", found);
});

test("Reset tab gives every row its usual value back and clears ultrawide sizes", () => {
  const values = { ...defaults, Ultrawide: schema.ultrawide.at(-1) };
  for (const { key, choices } of every) values[key] = choices.at(-1);
  Object.assign(values, { Language: "English", Resolution: "Profile" });
  const pages = schema.pages.filter((page) => page.sections.some((section) => section.rows.length));
  const found = pages.map((page) => {
    const own = page.sections.flatMap((section) => section.rows).filter(({ kind }) => kind !== "text");
    return [page.key, changed(resetChanges(own), values)];
  });
  assert.equal(Object.fromEntries(found).Graphics.Ultrawide, "Off");
  known("rows-reset", found);
  // Each row stands in one place.
  const all = schema.pages.flatMap((page) => page.sections.flatMap((section) => section.rows.map(({ key }) => key)));
  assert.equal(new Set(all).size, all.length);
});

test("a slider goes to and from the profile the known way", () => {
  const found = [];
  for (const { key, choices } of every.filter(({ kind }) => kind === "slider")) {
    const own = slide(key, choices);
    let value = choices[0];
    own.show(value);
    const steps = [];
    for (const act of ["start", "press", "press", "grab", "end", "press", "grab", "press", "press"]) {
      if (act === "press" && !own.follows) continue;
      if (act === "press") value = own.toggled();
      if (act === "grab") value = own.touched() ?? value;
      if (act === "end") value = own.steps.at(-1);
      own.show(value);
      steps.push([act, value, own.at(), choiceText(key, value)].join(" | "));
    }
    found.push([key, steps]);
  }
  known("rows-sliders", found);
});

test("every choice reads as known, in English and in another language", async () => {
  const found = [];
  for (const language of ["English", "Deutsch"]) {
    await setLanguage(language);
    for (const { key, choices } of every) {
      const texts = choices.map((choice) => [choice, choiceText(key, choice)]).filter(([choice, text]) => text !== choice);
      if (texts.length) found.push([`${language} ${key}`, Object.fromEntries(texts)]);
    }
  }
  await setLanguage("English");
  known("rows-texts", found);
});

test("the known rows are there, can be used and count as changed in mixed situations", () => {
  const found = [];
  let [off, other] = [0, 0];
  for (const [i, { set, old, flare, starburst, support, match }] of situations(40).entries()) {
    const world = { values: { ...defaults, Extra: "", ...set }, facts: { engine: { old, flare, lens: starburst }, launch: { support, profile: {} }, ...(match && { consoleMatch: { saved: "yes", differ: match } }) } };
    const keys = (holds) => every.filter(holds).map(({ key }) => key);
    const there = ({ key }) => rules.visible(row(key), world);
    const unusable = keys((own) => there(own) && !rules.availability(own, world).enabled);
    const changes = keys((own) => rules.isChanged(own, world));
    [off, other] = [off + unusable.length, other + changes.length];
    found.push(
      [`${i}`, { ...set, engine: [old && "older", flare && "flare", starburst && "starburst"].filter(Boolean), support, match }],
      [`${i} hides`, keys((own) => !there(own))],
      [`${i} turns off`, unusable],
      [`${i} marks as changed`, changes],
      [`${i} shows`, Object.fromEntries(every.filter(({ key }) => key in set && rules.shown(row(key), world) !== set[key]).map(({ key }) => [key, rules.shown(row(key), world)]))],
    );
  }
  assert.ok(off && other);
  known("rows-situations", found);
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
