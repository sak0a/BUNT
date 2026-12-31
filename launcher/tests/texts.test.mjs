import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { afterEach, test } from "node:test";
import { choiceText, has, hint, helpParagraphs, languageTag, setLanguage, t, upper } from "../src/state/i18n.ts";
import { rows, schema } from "../src/state/schema.ts";
import { strings } from "../src/strings/index.ts";
import { rustSources, sources } from "./sources.mjs";

const folder = new URL("../src/locales/", import.meta.url);
const locales = Object.fromEntries(readdirSync(folder).map((name) => [name.replace(".json", ""), JSON.parse(readFileSync(new URL(name, folder), "utf8"))]));
const { en: english, ...others } = locales;
const translations = { de: JSON.parse(readFileSync(new URL("../src/translations/de.json", import.meta.url), "utf8")) };
const lower = (texts) => new Set(Object.keys(texts).map((key) => key.toLowerCase()));
/** The keys whose English is newer than their translation or has none yet, by language. The launchers show the English. */
const open = JSON.parse(readFileSync(new URL("../src/translations/open.json", import.meta.url), "utf8"));

/** What is wrong with a language's list of open texts. `translated` has the keys of its translations in lower case. */
function wrongWithOpen(all, translated, list) {
  const listed = new Set(list.map((key) => key.toLowerCase()));
  const faults = {
    "neither translated nor in open.json": Object.keys(all).filter((key) => !translated.has(key.toLowerCase()) && !listed.has(key.toLowerCase())),
    "in open.json and still translated": list.filter((key) => translated.has(key.toLowerCase())),
    "in open.json and not in English": list.filter((key) => !Object.hasOwn(all, key)),
    "twice in open.json or not in order": list.filter((key, i) => i > 0 && key <= list[i - 1]),
  };
  return Object.entries(faults).flatMap(([fault, keys]) => keys.map((key) => `${fault}: ${key}`));
}

afterEach(() => setLanguage("English"));

test("there is a file for every language of the launcher", () => {
  assert.deepEqual(Object.keys(locales).sort(), schema.languages.map(({ code }) => code).sort());
});

test("a switch the launcher holds off is off in every language", () => {
  // The engine's own default is another one: jaxe.ps1 sends the held value, which the guide shows as the default.
  const script = readFileSync(new URL("../../release/jaxe.ps1", import.meta.url), "utf8");
  const [, held] = /\$held = \[ordered\]@\{([^]*?)\n {8}\}/.exec(script);
  const off = [...held.matchAll(/^ +(JAXE_\w+) = '0'$/gm)].map(([, name]) => name);
  assert.ok(off.length >= 5);
  const all = [...Object.entries(locales), ...Object.entries(translations)];
  const wrong = all.flatMap(([code, texts]) => off.filter((name) => `sw.${name}` in texts && !texts[`sw.${name}`].includes("(0)")).map((name) => `${code} ${name}`));
  assert.deepEqual(wrong, []);
  assert.deepEqual(off.filter((name) => !(`sw.${name}` in english)), []);
});

test("own texts do not hide texts of the PowerShell launcher", () => {
  const keys = lower(english);
  assert.deepEqual(Object.keys(strings).filter((key) => keys.has(key.toLowerCase())), []);
});

test("every text the window and the backend ask for exists, and every own text is asked for", () => {
  const rust = rustSources().map((file) => file.replace(/#\[cfg\(test\)\]\s*(?:pub )?mod tests \{[^]*$/, ""));
  const code = [...sources(), ...rust].join("\n");
  const asked = [...code.matchAll(/\b(?:t\(|text!\()\s*"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(asked.length > 40);
  assert.deepEqual(asked.filter((key) => !has(key)), []);
  // Keys put together at run time. theme.test.mjs looks at those of the themes, controls.test.mjs at those of the keys, mods-page.test.mjs at the mods to find.
  const built = /^(app\.(none|missing|unreadable)|nav\.(Saves|Shaders|Customization)|page\.(Saves|Shaders|Customization)\.(title|sub)|sec\..+|themes\.(group|token|choice)\..+|controls\.(act|key|reserved)\..+|discover\..+)$/;
  assert.deepEqual(Object.keys(strings).filter((key) => !built.test(key) && !code.includes(`"${key}"`)), []);
});

test("an own text belongs to one file", () => {
  const dir = new URL("../src/strings/", import.meta.url);
  const keys = readdirSync(dir).filter((name) => name.endsWith(".json")).flatMap((name) => Object.keys(JSON.parse(readFileSync(new URL(name, dir), "utf8"))));
  assert.deepEqual(keys.filter((key, i) => keys.indexOf(key) !== i), []);
});

test("pages, sections, settings, tools and fixes all have their texts", () => {
  const keys = [
    ...schema.pages.flatMap((page) => [`nav.${page.key}`, `page.${page.key}.title`, `page.${page.key}.sub`, ...page.sections.map((s) => `sec.${s.title}`)]),
    ...[...rows.keys()].flatMap((key) => [`lbl.${key}`, `help.${key}`]),
    ...schema.tools.flatMap(({ name, group }) => [`tool.${name}`, `tooldesc.${name}`, `sec.${group}`]),
    ...schema.fixes.flatMap(({ key }) => [`fix.${key}.title`, `fix.${key}.desc`]),
  ];
  assert.deepEqual(keys.filter((key) => !has(key)), []);
});

test("translations keep the placeholders of the English text", () => {
  const slots = (text) => [...new Set(text.match(/\{\d+\}/g) ?? [])].sort().join();
  const byKey = new Map(Object.entries({ ...english, ...strings }).map(([key, text]) => [key.toLowerCase(), text]));
  const wrong = [...Object.entries(others), ...Object.entries(translations)].flatMap(([code, texts]) =>
    Object.entries(texts)
      .filter(([key, text]) => byKey.has(key.toLowerCase()) && slots(byKey.get(key.toLowerCase())) !== slots(text))
      .map(([key]) => `${code}: ${key}`),
  );
  assert.deepEqual(wrong, []);
});

test("a text that waits for a translation is in open.json, and only then", () => {
  const all = { "a.one": "One", "a.Two": "Two", "a.three": "Three" };
  const faults = (translated, list) => wrongWithOpen(all, new Set(translated), list);
  assert.deepEqual(faults(["a.one", "a.two", "a.three"], []), []);
  assert.deepEqual(faults(["a.one"], ["a.Two", "a.three"]), []);
  // New in English, or translated after it was listed, or gone from English, or listed by two people.
  assert.deepEqual(faults(["a.one", "a.two"], []), ["neither translated nor in open.json: a.three"]);
  assert.deepEqual(faults(["a.one", "a.two", "a.three"], ["a.Two"]), ["in open.json and still translated: a.Two"]);
  assert.deepEqual(faults(["a.one", "a.two", "a.three"], ["a.four"]), ["in open.json and not in English: a.four"]);
  assert.deepEqual(faults(["a.one"], ["a.three", "a.Two", "a.Two"]), ["a.Two", "a.Two"].map((key) => `twice in open.json or not in order: ${key}`));
});

test("German is complete but for open.json, and its own file has only what jaxe.ps1 has not translated, line for line", (context) => {
  const all = { ...english, ...strings };
  const [theirs, own] = [lower(others.de), lower(translations.de)];
  assert.deepEqual(wrongWithOpen(all, new Set([...theirs, ...own]), open.de), []);
  // The other languages may lack texts. What they list has to be open too. tools/test_launcher_turkish.ps1 looks for what Turkish lacks.
  for (const [code, list] of Object.entries(open)) {
    context.diagnostic(`${code}: ${list.length} texts wait for a translation${list.length > 0 ? `: ${list.join(", ")}` : ""}`);
    if (code === "de") continue;
    assert.ok(others[code], `${code} is no language of the launcher`);
    assert.deepEqual(wrongWithOpen(Object.fromEntries(list.filter((key) => key in english).map((key) => [key, ""])), lower(others[code]), list), [], code);
  }
  assert.deepEqual(Object.keys(translations.de).filter((key) => !(key in all)), [], "without English");
  assert.deepEqual(Object.keys(translations.de).filter((key) => theirs.has(key.toLowerCase())), [], "now in lang-de.ps1: remove them here");
  const lines = (text) => text.split("\n").length;
  assert.deepEqual(Object.keys(translations.de).filter((key) => lines(translations.de[key]) !== lines(all[key])), []);
});

test("a language translates what it has and leaves the rest in English", async () => {
  for (const { name, code } of schema.languages) {
    await setLanguage(name);
    if (code === "en") continue;
    assert.equal(t("nav.Graphics"), others[code]["nav.Graphics"], name);
    const own = translations[code] ?? {};
    assert.equal(t("app.preview"), own["app.preview"] ?? "Preview", name);
    const missing = Object.keys(english).find((key) => !lower({ ...others[code], ...own }).has(key.toLowerCase()));
    if (missing) assert.equal(t(missing), english[missing], name);
  }
  await setLanguage("Klingon");
  assert.equal(t("nav.Graphics"), english["nav.Graphics"]);
});

test("texts are found whatever the case of the key, and filled in", async () => {
  assert.equal(t("NAV.graphics"), t("nav.Graphics"));
  assert.equal(t("app.outside", "V-Sync"), "Changed outside this window: V-Sync");
  assert.equal(t("no.such.text"), "no.such.text");
  await setLanguage("Türkçe");
  assert.equal(languageTag(), "tr");
  assert.equal(upper("sistem"), "SİSTEM");
});

test("choices read as in the PowerShell launcher", async () => {
  assert.equal(choiceText("CameraFov", "1.1"), "1.1×");
  assert.equal(choiceText("CameraFov", "Default"), "Default");
  assert.equal(choiceText("Extra", ""), t("ui.empty"));
  await setLanguage("Türkçe");
  assert.equal(choiceText("Overlay", "Off"), others.tr[Object.keys(others.tr).find((key) => key.toLowerCase() === "opt.off")]);
  assert.equal(choiceText("Theme", "Red"), "Red");
});

test("the player reads BUNT, and Jaxe only where Jaxe is meant", async () => {
  // Names of files, folders and switches stay as they are on disk.
  const names = /\bJAXE_[A-Z0-9_*]*|\bjaxe\.(?:exe|ini|ps1)\b|\\jaxe\\|\bJaxe-Irradiance-Limit\.cmd\b/g;
  // The page about what this launcher has on top of Jaxe's, and what is or was in Jaxe's folder.
  const meant = ["log.mods", "page.Changelog.sub", "saves.homeCopied", "saves.homeFailed", "saves.homeMore", "saves.homeOffer", "saves.newer",
    "shaders.ownAsk", "shaders.ownAskBeside", "shaders.ownAskMore", "shaders.ownBusy", "shaders.ownLeave", "tooldesc.Shader Cache Folder"];
  const naming = (texts) => Object.keys(texts).filter((key) => /jaxe/i.test(texts[key].replace(names, "")) && !meant.includes(key));
  assert.deepEqual(naming({ ...english, ...strings }), []);
  assert.deepEqual(naming({ ...others.de, ...translations.de }), []);
  // What jaxe.ini has stays, so that every launcher reads it.
  const saved = [["KeroseneChannel", "Jaxe managed"], ["FsrFgPacing", "Jaxe"]];
  const shown = () => saved.map(([key, value]) => (assert.ok(rows.get(key).row.choices.includes(value), key), choiceText(key, value)));
  assert.deepEqual(shown(), ["Managed by BUNT", "BUNT"]);
  assert.deepEqual([choiceText("KeroseneChannel", "Latest upstream"), choiceText("FsrFgPacing", "Auto")], ["Latest upstream", "Auto"]);
  await setLanguage("Deutsch");
  assert.deepEqual(shown(), ["Von BUNT verwaltet", "BUNT"]);
});

test("the hint is the first sentence of the help, unless that is only a word or two", () => {
  for (const key of rows.keys()) {
    const [first] = helpParagraphs(key);
    assert.ok(first.startsWith(hint(key)) && hint(key).length > 0, key);
  }
  assert.equal(hint("Window"), "Fullscreen uses Borderless.");
});

test("a hint does not end inside brackets, in any language", async () => {
  for (const { name } of schema.languages) {
    await setLanguage(name);
    const open = [...rows.keys()].filter((key) => hint(key).split("(").length !== hint(key).split(")").length);
    assert.deepEqual(open, [], name);
  }
  await setLanguage("Deutsch");
  assert.equal(hint("AmdNrMfgTargetFps"), "Ziel-Bildrate des Monitors für Dynamisches MFG (z. B. 120, 144, 165 oder 240 Hz).");
  assert.equal(hint("Console"), "„Profile“ wählt je nach PC Series X oder Series S.");
});

test("a missing engine can be put back by who used Setup and by who used the ZIP, in both launchers", async () => {
  const script = readFileSync(new URL("../../release/jaxe.ps1", import.meta.url), "utf8");
  // As PowerShell writes the values and the lines of its message.
  const inScript = (text, name) => text.replaceAll("{0}", name).replaceAll("\n", "`n");
  for (const [key, name] of [["start.noEngine", "$Root"], ["shaders.noEngine", "$Exe"], ["hardware.engineMissing", ""]]) {
    assert.ok(script.includes(inScript(strings[key], name)), key);
    for (const language of ["English", "Deutsch"]) {
      await setLanguage(language);
      const text = t(key, "X");
      assert.match(text, /Setup/, `${language} ${key}`);
      assert.match(text, /ZIP/, `${language} ${key}`);
      assert.doesNotMatch(text, /extract the release|entpacke das release/i);
    }
  }
});

test("a starter that a text names is in the package under that name", () => {
  const files = readdirSync(new URL("../../release/", import.meta.url));
  const texts = [english, strings, ...Object.values(others), translations.de].flatMap((all) => Object.values(all)).join("\n");
  const named = [...new Set([...texts.matchAll(/[\w-]+(?: (?:Classic|Launcher))?\.cmd/g)].map(([name]) => name))];
  assert.ok(named.includes("Jaxe-Irradiance-Limit.cmd"), named.join(", "));
  assert.deepEqual(named.filter((name) => !files.includes(name)), []);
});
