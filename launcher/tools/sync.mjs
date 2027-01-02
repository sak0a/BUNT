// Makes schema/controls.json from the engine's source, and puts the files that people edit in order: schema/settings.json,
// schema/addons.json and src/locales/*.json, so that a change of one value is a change of one line.
//
//   pnpm sync           writes the files
//   pnpm sync --check   only reports files that are out of date or out of order (exit code 1)
//
// Run it after a change to the engine's controls or to one of those files. tests/sync.test.mjs runs the check.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const launcher = join(dirname(fileURLToPath(import.meta.url)), "..");

// Two spaces, with lists of plain values and small objects on one line, so a changed choice is a one-line diff.
function format(value, indent = "") {
  const flat = JSON.stringify(value);
  if (value === null || typeof value !== "object") return flat;
  const items = Array.isArray(value) ? value : Object.values(value);
  const plain = items.every((v) => v === null || typeof v !== "object");
  if (!items.length || (plain && Array.isArray(value))) return Array.isArray(value) ? `[${items.map((v) => JSON.stringify(v)).join(", ")}]` : "{}";
  const deeper = `${indent}  `;
  const lines = Array.isArray(value)
    ? value.map((v) => deeper + format(v, deeper))
    : Object.entries(value).map(([k, v]) => `${deeper}${JSON.stringify(k)}: ${format(v, deeper)}`);
  const [open, close] = Array.isArray(value) ? "[]" : "{}";
  return `${open}\n${lines.join(",\n")}\n${indent}${close}`;
}

const engine = join(launcher, "..", "crates", "jaxe-hle", "src", "modules", "gameinput");

/** The part of `text` between two marks. An error when the source looks different now. */
function between(text, from, to) {
  const start = text.indexOf(from);
  const end = text.indexOf(to, start + from.length);
  if (start < 0 || end < 0) throw new Error(`The engine's source has no "${from}" any more`);
  return text.slice(start + from.length, end);
}

const quoted = (text) => [...text.matchAll(/"([^"]*)"/g)].map(([, name]) => name);

/** What the game's controls are: from `mnk.rs` those of keyboard and mouse, from `padcfg.rs` the controller's buttons. */
export function controls(mnk = readFileSync(join(engine, "mnk.rs"), "utf8"), padcfg = readFileSync(join(engine, "padcfg.rs"), "utf8")) {
  // A checkout on Windows can have its line ends.
  [mnk, padcfg] = [mnk, padcfg].map((text) => text.replaceAll("\r\n", "\n"));
  const list = between(mnk, "const CONTROLS: &[ControlMeta] = &[", "\n];");
  const found = [...list.matchAll(/key: "(\w+)",[^]*?default_text: "([^"]*)"/g)];
  const defaults = found.map(([, key, keys]) => [key, keys === "none" ? [] : keys.split(",").map((name) => name.trim())]);
  // Where a control counts, one bit each: on foot, in a vehicle, in an aircraft. Two share a key only where both do.
  const context = between(mnk, "fn context(name: &str) -> u8 {", "\n        }\n");
  const groups = [...context.matchAll(/((?:"\w+"\s*\|?\s*)+)=>\s*(\d)/g)].flatMap(([, names, bits]) => quoted(names).map((name) => [name, Number(bits)]));
  const aircraft = Number(/starts_with\("Aircraft"\) \{\s*return (\d)/.exec(context)[1]);
  const others = Number(/_ => (\d)/.exec(context)[1]);
  const where = new Map(groups);
  const contexts = Object.fromEntries(defaults.map(([key]) => [key, key.startsWith("Aircraft") ? aircraft : (where.get(key) ?? others)]));
  const buttons = between(padcfg, "pub const BUTTONS:", "\n];");
  const pad = [...buttons.matchAll(/\(\w+, "(\w+)", "([^"]+)", "([^"]+)"\)/g)].map(([, id, xbox, playstation]) => ({ id, xbox, playstation }));
  if (found.length !== list.split("ControlMeta {").length - 1 || pad.length !== 14) throw new Error("The engine lists its controls in another way now");
  return { controls: defaults, contexts, pad };
}

/** The files as they should be by path, relative to launcher/. */
export function generate(root = launcher) {
  const read = (name) => JSON.parse(readFileSync(join(root, name), "utf8"));
  const files = { "schema/controls.json": `${format(controls())}\n` };
  for (const name of ["schema/settings.json", "schema/addons.json"]) files[name] = `${format(read(name))}\n`;
  for (const name of readdirSync(join(root, "src", "locales")).map((file) => `src/locales/${file}`)) {
    const sorted = Object.fromEntries(Object.entries(read(name)).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
    files[name] = `${JSON.stringify(sorted, null, 2)}\n`;
  }
  return files;
}

/** The files on disk that differ from that. `root` is launcher/, or a test's own folder. */
export const stale = (files = generate(), root = launcher) =>
  Object.keys(files).filter((name) => readFileSync(join(root, name), "utf8").replaceAll("\r\n", "\n") !== files[name]);

/** Writes what is out of date and returns it. The others keep the line ends Git gave them. */
export function update(files = generate(), root = launcher) {
  const changed = stale(files, root);
  for (const name of changed) writeFileSync(join(root, name), files[name]);
  return changed;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  if (process.argv.includes("--check")) {
    const changed = stale();
    if (changed.length) {
      console.error(`Out of date or out of order: ${changed.join(", ")}. Run "pnpm sync" in launcher/.`);
      process.exit(1);
    }
    console.log("The controls match the engine, and the schema and the texts are in order.");
  } else {
    const changed = update();
    console.log(changed.length ? `Updated ${changed.join(", ")}` : "Nothing changed.");
  }
}
