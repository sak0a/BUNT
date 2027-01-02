import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { beside, held, Presses } from "../src/areas/play/pad.ts";
import { cardLine, profileName, sessionTip, setupState, size, statusText } from "../src/areas/play/texts.ts";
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
test("one line names the graphics card, and warns only where the player has something to do", () => {
  const radeon = pc("RX 9000", "RX 9000", "RX 9070 XT");
  assert.deepEqual(cardLine(radeon, "AMD Radeon RX 9070 XT"), { text: "Tuned for RX 9070 XT, automatic", warn: false });
  assert.deepEqual(cardLine(pc("RX 7000", "RX 7000", null), "AMD Radeon 780M"), { text: "Tuned for AMD Radeon 780M, automatic", warn: false });
  assert.match(cardLine({ ...radeon, picked: "Other", generic: true }, "").text, /System > Diagnostics/);
  assert.match(cardLine(pc(null, null, null), "").text, /Pick one under Expert/);
  assert.equal(cardLine(undefined, "AMD Radeon RX 9070 XT"), undefined);
  // Where a layout of the player's own names it: "Auto" would say nothing.
  const card = pc("Auto", "RTX 40", "RTX 4070");
  assert.equal(profileName(card), "RTX 4070");
  assert.equal(profileName({ ...card, model: null }), "RTX 40 Series");
  assert.equal(profileName({ ...card, picked: "Other", generic: true }), "Other");
  assert.equal(profileName(radeon), "RX 9000");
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
