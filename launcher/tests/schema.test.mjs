import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { test } from "node:test";
import { defaults, rows, schema } from "../src/state/schema.ts";
import { themeOf } from "../src/theme/theme.ts";
import { scaleFor } from "../src/theme/scale.ts";
import { rustSources, sources } from "./sources.mjs";

const src = new URL("../src/", import.meta.url);

test("every row is a setting jaxe.ini has, on one page only", () => {
  const keys = schema.pages.flatMap((page) => page.sections.flatMap((section) => section.rows.map((row) => row.key)));
  assert.deepEqual(keys.filter((key, i) => keys.indexOf(key) !== i), []);
  assert.deepEqual(keys.filter((key) => !(key in defaults)), []);
  assert.equal(rows.size, keys.length);
});

test("a new installation tells nobody what the player does", () => {
  // Discord would show the application of Jaxe, not of BUNT.
  assert.deepEqual([defaults.DiscordPresence, rows.get("DiscordPresence").row.base], ["Off", "Off"]);
});

test("Windows shows who made BUNT.exe", () => {
  // Without a publisher Tauri takes the second part of the identifier, "github".
  const { bundle } = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  assert.equal(schema.issues, `https://github.com/${bundle.publisher}/BUNT/issues`);
});

test("every row can show its base value", () => {
  for (const { row } of rows.values()) {
    if (row.kind === "text") continue;
    assert.ok(row.choices.includes(row.base), `${row.key}: ${row.base}`);
    if (row.kind === "toggle") assert.deepEqual([...row.choices].sort(), ["Off", "On"], row.key);
  }
});

test("every row has a control kind the window can draw", () => {
  const drawn = readFileSync(new URL("pages/row.ts", src), "utf8");
  for (const { row } of rows.values()) assert.match(drawn, new RegExp(`\\b${row.kind}\\b`), row.key);
});

test("every icon the schema and the window name is shipped", () => {
  const source = readFileSync(new URL("icons/index.ts", src), "utf8");
  const glyphs = Object.fromEntries([...source.matchAll(/\b([0-9A-F]{4}|fluxer): "(\w+)"/g)].map((m) => [m[1], m[2]]));
  const files = readdirSync(new URL("icons/", src)).filter((name) => name.endsWith(".svg"));
  for (const [glyph, name] of Object.entries(glyphs)) assert.ok(files.includes(`${name}.svg`), `${glyph}: ${name}.svg`);

  const code = [...sources(), ...rustSources()].join("\n");
  const used = [
    ...schema.pages.map((page) => page.icon),
    ...schema.tools.map((tool) => tool.icon),
    ...schema.fixes.map((fix) => fix.icon),
    ...[...code.matchAll(/[(\s:]"(E[0-9A-F]{3}|fluxer)"/g)].map((m) => m[1]),
  ];
  assert.deepEqual([...new Set(used)].filter((glyph) => !glyphs[glyph]), []);
  assert.deepEqual(files.filter((name) => !Object.values(glyphs).includes(name.slice(0, -4))), [], "icons nobody uses");
});

test("themes have the thirteen colours, Red is the default and the fallback", () => {
  const roles = Object.keys(schema.themes[0].colors);
  assert.equal(roles.length, 13);
  for (const { name, colors } of schema.themes) {
    assert.deepEqual(Object.keys(colors), roles, name);
    for (const color of Object.values(colors)) assert.match(color, /^#[0-9A-F]{6}$/i, name);
  }
  assert.deepEqual(rows.get("Theme").row.choices, schema.themes.map((theme) => theme.name));
  assert.equal(defaults.Theme, "Red");
  assert.equal(themeOf("Santos").name, "Santos");
  assert.equal(themeOf("Vice").name, "Red");
});

test("Auto scale follows the width in 5 % steps from 90 % to 125 %, a picked one does not", () => {
  assert.deepEqual([1020, 1366, 1440, 1490, 1600, 1920, 3840].map((width) => scaleFor("Auto", width)), [0.9, 0.95, 1, 1.05, 1.1, 1.25, 1.25]);
  assert.equal(scaleFor("150%", 1020), 1.5);
  assert.equal(scaleFor("large", 1440), 1);
});

test("neither launcher offers RADV or runs anything from its folder", () => {
  const choices = [...rows.values()].flatMap(({ row }) => row.choices);
  assert.deepEqual(choices.filter((choice) => /radv/i.test(choice)), []);
  const script = readFileSync(new URL("../../release/jaxe.ps1", import.meta.url), "utf8");
  // For BUNT.exe `src/start/parity/launch.rs` looks at the engine that starts.
  assert.doesNotMatch(script, /(?:bin|\$Bin|\$Root)[^\n]{0,20}radv/i);
  // One that another launcher saved is known, so that Play can say it runs with DX12: `msg.noRadv`.
  assert.equal(defaults.GraphicsDriver, "DX12 (Default)");
});
