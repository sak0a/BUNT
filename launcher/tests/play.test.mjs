import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { beside, held, Presses } from "../src/areas/play/pad.ts";
import { cardHint, cardState, cardText, profileName, sessionTip, setupState, size, statusText } from "../src/areas/play/texts.ts";
import { setLanguage } from "../src/state/i18n.ts";
import { baseOf } from "../src/state/rules.ts";
import { defaults, rows } from "../src/state/schema.ts";

afterEach(() => setLanguage("English"));

const pad = (pressed = [], axes = [0, 0, 0, 0], mapping = "standard") => ({
  connected: true,
  mapping,
  axes,
  buttons: Array.from({ length: 17 }, (_, i) => ({ pressed: pressed.includes(i) })),
});
const keys = (...pads) => [...(held(pads)?.keys ?? [])].sort();

test("a row goes back to the profile's value where it has one, else to the launcher's default", () => {
  for (const { row } of rows.values()) {
    const expected = row.key === "Extra" ? "" : row.choices.includes("Profile") ? "Profile" : defaults[row.key];
    // Theme and Language are never reset, and the list shows a language by another name than the file.
    if (row.key !== "Language") assert.equal(baseOf(row, { values: defaults, facts: {} }), expected, row.key);
  }
});

test("sizes read as Format-CacheSize of the PowerShell launcher writes them", async () => {
  const sizes = { 0: "0 B", 1023: "1023 B", 1024: "1 KiB", 1536: "1.5 KiB", 1048575: "1024 KiB", 1048576: "1 MiB", 1073741823: "1024 MiB", 1524713390: "1.42 GiB", 109951162777600: "102400 GiB" };
  for (const [bytes, text] of Object.entries(sizes)) assert.equal(size(Number(bytes)), text);
  await setLanguage("Deutsch");
  assert.equal(size(1536), "1,5 KiB");
});

test("the status says what is off, what is not known yet and what never will be", () => {
  const status = { measured: true, cache: { shaders: 1024, pipelines: 2048, dstorage: 0, other: 1024 }, dll: 2, luau: 1, modsOff: false, menuOff: false, saves: null, newShaders: false };
  const full = statusText(status);
  assert.equal(full.text, "Cache total  4 KiB   ·   Shaders  1 KiB\nActive mods  3  (2 in mods\\, 1 scripts)");
  assert.match(full.more, /^Shaders  1 KiB\nPipelines  2 KiB\nDecoded game data \(dstorage\)  0 B\nOther files  1 KiB\n/);
  const off = statusText({ ...status, measured: false, cache: null, dll: 0, luau: 0, modsOff: true, menuOff: true, saves: "Second player" });
  assert.equal(off.text, "Cache total  measuring...\nActive mods  0  (0 in mods\\, 0 scripts)  (mods folder off, mod menu off)\nSave Profiles  Second player");
  assert.equal(off.more, undefined);
  assert.match(statusText({ ...status, cache: null }).text, /^Cache total  unknown\n/);
});

test("the advice after a session is about the processor first, then about freezes", () => {
  const tip = (busy, freezes) => sessionTip({ busy, freezes }).split(" ").slice(0, 2).join(" ");
  assert.equal(tip(44, 9), "Busy areas");
  assert.equal(tip(45, 3), "Several freezes:");
  assert.equal(tip(null, 2), "Ran smoothly.");
});

const pc = (own, family, model, more) => ({ picked: own ?? "Other", own, family, model, generic: false, polaris: false, legacy: false, low: false, small: false, ...more });
const series = ["RX 9000", "RX 7000", "RX 6000", "RX 5000", "Auto", "Other"];

test("the cards are those of the three series and the one of this PC, which alone can be picked", () => {
  const states = (profile) => series.filter((name) => cardState(name, profile).isThere).map((name) => (cardState(name, profile).isFree ? name : `(${name})`)).join(" ");
  assert.equal(states(pc("RX 9000", "RX 9000", "RX 9070 XT")), "RX 9000 (RX 7000) (RX 6000)");
  assert.equal(states(pc("RX 5000", "RX 5000", "RX 5700 XT")), "(RX 9000) (RX 7000) (RX 6000) RX 5000");
  assert.equal(states(pc("Auto", "RTX 40", "RTX 4070")), "(RX 9000) (RX 7000) (RX 6000) Auto");
  // Without a known graphics card the player says which one it is.
  assert.equal(states(pc(null, null, null)), "RX 9000 RX 7000 RX 6000 Other");
  assert.equal(states(undefined), "(RX 9000) (RX 7000) (RX 6000) (Other)");
});

test("the card of this PC has the name of its graphics card, the others that of their series", () => {
  const text = (name, profile, nvidia4Gb) => cardText({ series: name, text: `play.prof.${name}` }, profile, nvidia4Gb);
  const radeon = pc("RX 9000", "RX 9000", "RX 9070 XT");
  assert.equal(text("RX 9000", radeon)[0], "RX 9070 XT");
  assert.equal(text("RX 7000", radeon)[0], "RX 7000");
  assert.equal(text("RX 7000", pc("RX 7000", "RX 7000", null))[0], "RX 7000");
  assert.deepEqual(text("Auto", pc("Auto", "RX 400/500", "RX 580", { polaris: true })), ["RX 580", "Polaris. Automatic legacy compatibility (experimental)."]);
  assert.deepEqual(text("Auto", pc("Auto", "GTX 16", "GTX 1650"), true), ["GTX 1650", "GTX 16 Series / NVIDIA 4 GB"]);
  assert.equal(text("Other", undefined)[0], "Other graphics card");
});

test("the line beside the cards says what was found, or that the profile for any card is in use", () => {
  const gpu = "NVIDIA GeForce RTX 4070";
  const card = pc("Auto", "RTX 40", "RTX 4070");
  assert.deepEqual(cardHint(card, gpu), [`Detected ${gpu}. Using RTX 40 Series.`, "good"]);
  assert.deepEqual(cardHint(pc("RX 9000", "RX 9000", "RX 9070 XT"), "AMD Radeon RX 9070 XT"), ["Detected AMD Radeon RX 9070 XT. Using RX 9000.", "good"]);
  assert.equal(cardHint({ ...card, picked: "Other", generic: true }, gpu)[1], "warn");
  assert.match(cardHint(pc(null, null, null), "")[0], /^Picking a card resets/);
  // Where a layout of the player's own names it: "Auto" would say nothing.
  assert.equal(profileName(card), "RTX 4070");
  assert.equal(profileName({ ...card, model: null }), "RTX 40 Series");
  assert.equal(profileName({ ...card, picked: "Other", generic: true }), "Other");
  assert.equal(profileName(pc("RX 9000", "RX 9000", "RX 9070 XT")), "RX 9000");
});

test("a setup says when it was saved, or only that it is there", () => {
  assert.equal(setupState(true, "2026-12-24T18:30:05"), "Saved 2026-12-24  18:30");
  assert.equal(setupState(true, null), "Saved");
  assert.equal(setupState(false, null), "Empty");
});

test("the first known gamepad counts, its left stick like the D-pad", () => {
  assert.equal(held([null, null]), undefined);
  assert.equal(held([pad([0], [], "")]), undefined);
  assert.deepEqual(keys(null, pad([12, 0]), pad([1])), ["press", "up"]);
  assert.deepEqual(keys(pad([], [-0.6, 0.6, 0, 0])), ["down", "left"]);
  assert.deepEqual(keys(pad([], [0.45, -0.45, 0.9, 0])), []);
  assert.equal(held([pad([], [0, 0, 0, 0.2])]).scroll, 0);
  assert.equal(Math.round(held([pad([], [0, 0, 0, -1])]).scroll), -36);
});

test("a held direction repeats, slowly at first, and a held button does not", () => {
  const presses = new Presses();
  const down = new Set(["down", "press"]);
  const seen = [];
  for (let now = 0; now <= 640; now += 40) for (const key of presses.next(down, now, true)) seen.push(`${key} ${now}`);
  assert.deepEqual(seen, ["down 0", "press 0", "down 400", "down 520", "down 640"]);
  presses.next(new Set(), 680, true);
  assert.deepEqual(presses.next(down, 720, true), ["down", "press"]);
});

test("what is pressed in the game does nothing here, even when the window comes to the front meanwhile", () => {
  const presses = new Presses();
  const down = new Set(["down", "start"]);
  assert.deepEqual(presses.next(down, 0, false), []);
  assert.deepEqual(presses.next(down, 5000, true), []);
  assert.deepEqual(presses.next(down, 9000, true), []);
  presses.next(new Set(), 9040, true);
  assert.deepEqual(presses.next(down, 9080, true), ["down", "start"]);
});

test("left and right go to the nearest control in the same line", () => {
  const box = (left, top, width = 80, height = 36) => ({ left, top, right: left + width, bottom: top + height });
  const line = [box(0, 0), box(100, 4), box(200, 0), box(90, 100)];
  assert.equal(beside(line[0], line, "right"), 1);
  assert.equal(beside(line[2], line, "left"), 1);
  assert.equal(beside(line[2], line, "right"), undefined);
  assert.equal(beside(line[3], line, "left"), undefined);
});
