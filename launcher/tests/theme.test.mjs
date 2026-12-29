import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { afterEach, test } from "node:test";
import { schema } from "../src/state/schema.ts";
import { strings } from "../src/strings/index.ts";
import { colorsOf, lchOf, measure, panesOf, PANE, rgbOf, sceneOf } from "../src/theme/palette.ts";
import { photos } from "../src/areas/backdrops/facts.ts";
import { outdated } from "../tools/themes.mjs";

// What theme.ts needs of a document.
class Root {
  variables = new Map();
  attributes = new Map();
  style = { setProperty: (name, value) => void this.variables.set(name, value), removeProperty: (name) => void this.variables.delete(name) };
  setAttribute = (name, value) => void this.attributes.set(name, value);
  removeAttribute = (name) => void this.attributes.delete(name);
  toggleAttribute = (name, on) => (on ? this.attributes.set(name, "") : this.attributes.delete(name));
}
const root = new Root();
globalThis.document = { documentElement: root, adoptedStyleSheets: [] };
globalThis.CSSStyleSheet = class {
  text = "";
  cssRules = [];
  constructor({ media }) {
    this.media = media;
  }
  /** Enough of a parser for the rules here: one level of them, without anything nested. */
  replaceSync(text) {
    this.text = text;
    this.cssRules = [...text.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map(([, selector, body]) => {
      const values = new Map(body.split(";").filter((part) => part.trim()).map((part) => [part.split(":")[0].trim(), part]));
      return { selector: selector.trim(), values, style: { [Symbol.iterator]: () => values.keys(), removeProperty: (name) => void values.delete(name) } };
    });
  }
};
let lightApps = false;
globalThis.matchMedia = (query) => ({ matches: query === "(prefers-color-scheme: light)" && lightApps });
const { applyTheme } = await import("../src/theme/theme.ts");
const { cssValue, groups, tokens, LARGEST_IMAGE, LONGEST_FONT, LONGEST_GRADIENT } = await import("../src/theme/tokens.ts");

const at = (path) => new URL(`../${path}`, import.meta.url);
const read = (path) => readFileSync(at(path), "utf8");
const css = (path) => read(path).replace(/\/\*[^]*?\*\//g, "");
const files = [
  ...readdirSync(at("src/styles/")).map((name) => `src/styles/${name}`),
  ...readdirSync(at("src/areas/"), { withFileTypes: true }).filter((entry) => entry.isDirectory()).map(({ name }) => `src/areas/${name}/style.css`),
];
const sheets = new Map(files.map((path) => [path, css(path)]));
const variables = new Map([...css("src/styles/theme.css").matchAll(/^ {2}(--[\w-]+):\s*([^;]+);/gm)].map(([, name, value]) => [name, value.trim()]));
/** All built-in themes but the one that follows Windows. */
const dark = schema.themes.map(({ name }) => name).filter((name) => name !== "Windows");
const colors = Object.keys(schema.themes[0].colors).map((role) => role.toLowerCase());
const now = () => ({
  variables: Object.fromEntries([...root.variables].sort()),
  attributes: Object.fromEntries([...root.attributes].sort()),
  css: (document.adoptedStyleSheets[1] ?? { text: "" }).text,
  image: (document.adoptedStyleSheets[0] ?? { text: "" }).text,
});
const examples = readdirSync(at("themes/")).map((name) => [name, JSON.parse(read(`themes/${name}`))]);
const PIXEL = "data:image/png;base64,iVBORw0KGgo=";
/** A theme that sets everything, the numbers to one of their ends and the choices to one that is not the default. */
const full = (end, extra) => ({
  name: "Full",
  base: "Slate",
  css: ".app { opacity: 1 }",
  ...Object.fromEntries(groups.map((group) => [group.id, Object.fromEntries(group.tokens.map((token) => [token.id, { color: "#12345678", number: token[end], choice: token.choices?.find((c) => c !== token.default), font: "Verdana", gradient: "linear-gradient(red, blue)", image: PIXEL }[token.type]]))])),
  ...extra,
});

const rgba = (hex) => {
  const digits = hex.length === 4 ? [...hex.slice(1)].map((c) => c + c) : hex.slice(1).match(/../g);
  const [r, g, b, a = 255] = digits.map((pair) => Number.parseInt(pair, 16));
  return [r, g, b, a / 255];
};
const over = ([r, g, b, a], below) => [r, g, b].map((v, i) => v * a + below[i] * (1 - a));
const light = (color) => color.slice(0, 3).map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
const ratioOf = (a, b) => (Math.max(light(a), light(b)) + 0.05) / (Math.min(light(a), light(b)) + 0.05);
const contrast = (text, back) => ratioOf(rgba(text), rgba(back));

afterEach(() => applyTheme("Red", "legacy"));

test("every token has a type, one place it goes to, and what it is without a theme", () => {
  const ids = tokens.map(({ id }) => id);
  assert.deepEqual(ids.filter((id, i) => ids.indexOf(id) !== i), []);
  const places = tokens.map((token) => token.var ?? token.attr ?? token.id);
  assert.deepEqual(places.filter((place, i) => places.indexOf(place) !== i), []);
  for (const token of tokens) {
    assert.match(token.id, /^[a-z][A-Za-z0-9]*$/);
    if (token.type === "image") assert.ok(!token.attr && !token.var, token.id);
    else assert.ok(token.type === "choice" ? /^data-[a-z-]+$/.test(token.attr) && !token.var : /^--[a-z0-9-]+$/.test(token.var) && !token.attr, token.id);
    const without = [token.default, token.derived, colors.includes(token.id.toLowerCase()) || undefined].filter((value) => value !== undefined);
    assert.equal(without.length, 1, token.id);
    if (token.default !== undefined && token.default !== "none") assert.ok(cssValue(token, token.default) !== undefined, `${token.id}: ${token.default}`);
    if (token.type === "number") assert.ok(Number.isInteger(Math.round(((token.default - token.min) / token.step) * 1e6) / 1e6), `${token.id} is on its steps`);
  }
  assert.deepEqual(colors.filter((role) => !ids.some((id) => id.toLowerCase() === role)), []);
});

test("theme.css has the defaults of the catalogue", () => {
  for (const token of tokens) {
    if (!token.var || colors.includes(token.id.toLowerCase())) continue;
    // What follows the accent where it is used, so that css which changes the accent of one part changes these too.
    if (token.id.startsWith("solid")) {
      assert.equal(variables.get(token.var), undefined, token.id);
      const uses = [...sheets.values()].join("\n").match(new RegExp(`var\\(${token.var}(?![\\w-]).{0,30}`, "g"));
      assert.deepEqual(uses.filter((use) => !use.startsWith(`var(${token.var}, ${token.derived})`)), []);
      continue;
    }
    assert.equal(variables.get(token.var), token.derived ?? `${token.default}${token.unit ?? ""}`, token.id);
  }
});

test("every token does something in the styles", () => {
  const all = [...sheets.values()].join("\n");
  assert.deepEqual(tokens.filter((token) => token.var && !all.includes(`var(${token.var}`)).map(({ id }) => id), []);
  const choices = tokens.filter((token) => token.attr).flatMap((token) => token.choices.filter((choice) => choice !== token.default).map((choice) => `[${token.attr}="${choice}"]`));
  assert.deepEqual(choices.filter((selector) => !all.includes(selector)), []);
  const asked = [...all.matchAll(/\[(data-[a-z-]+)="/g)].map((m) => m[1]).filter((name) => /^data-(sidebar|help|dock|content|density|image|animations|everyday)/.test(name));
  assert.deepEqual(asked.filter((name) => !tokens.some((token) => token.attr === name)), []);
});

test("colours, text sizes, weights and times are only in theme.css, so that a theme reaches all of them", () => {
  const named = "white|black|red|green|blue|gray|grey|yellow|orange|purple|pink|cyan|magenta|silver|gold|navy|teal|lime|brown";
  const raw = new RegExp(`#[0-9a-f]{3,8}\\b|\\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\\(|(?<![\\w-])(?:${named})(?![\\w-])`, "i");
  const wrong = [];
  for (const [path, text] of sheets) {
    if (path.endsWith("/theme.css")) continue;
    for (const [, selector, body] of text.matchAll(/([^{};]+)\{([^{}]*)\}/g)) {
      for (const [, name, value] of body.matchAll(/([\w-]+):\s*([^;]+);/g)) {
        // A mask is no colour, and the logo is a picture made of letters.
        const bad =
          (name !== "mask-image" && raw.test(value)) ||
          (/^font(-size|-weight)?$/.test(name) && /(^|\s)\d{3}\b|\d(px|pt)/.test(value) && !selector.trim().startsWith(".logo")) ||
          (/^(transition|animation)/.test(name) && /\d(ms|s)\b/.test(value) && !value.includes("var(--speed)"));
        if (bad) wrong.push(`${path}: ${selector.trim()} { ${name}: ${value} }`);
      }
    }
  }
  assert.deepEqual(wrong, []);
});

test("every variable the styles ask for is set somewhere", () => {
  const code = readdirSync(at("src/"), { recursive: true }).filter((name) => name.endsWith(".ts")).map((name) => read(`src/${name}`)).join("\n");
  const all = [...sheets.values()].join("\n");
  const set = new Set([...all.matchAll(/(--[\w-]+):/g), ...code.matchAll(/setProperty\("(--[\w-]+)"/g), ...tokens.map((token) => [0, token.var])].map((m) => m[1]));
  assert.deepEqual([...new Set([...all.matchAll(/var\((--[\w-]+)\)/g)].map((m) => m[1]))].filter((name) => !set.has(name)), []);
});

test("every group, token and choice has its text, and no text is left over", () => {
  const keys = groups.flatMap((group) => [
    `themes.group.${group.id}`,
    ...group.tokens.flatMap((token) => [`themes.token.${token.id}`, ...(token.choices ?? []).map((choice) => `themes.choice.${token.id}.${choice}`)]),
  ]);
  assert.deepEqual(keys.filter((key) => !strings[key]), []);
  assert.deepEqual(Object.keys(strings).filter((key) => /^themes\.(group|token|choice)\./.test(key) && !keys.includes(key)), []);
});

test("a built-in theme sets its thirteen colours and nothing else", () => {
  for (const { name, colors: own } of schema.themes.filter(({ name }) => dark.includes(name))) {
    applyTheme(name, "legacy");
    assert.deepEqual(now(), { variables: Object.fromEntries(Object.entries(own).map(([role, color]) => [`--${role.toLowerCase()}`, color]).sort()), attributes: {}, css: "", image: "" }, name);
  }
});

test("the theme Windows is light with light apps, in every look, and Red with dark ones", (t) => {
  t.after(() => ((lightApps = false), applyTheme("Red", "legacy")));
  const { colors: own } = schema.themes.find(({ name }) => name === "Windows");
  for (const look of ["legacy", "redline", "glass"]) {
    lightApps = false;
    applyTheme("Red", look);
    const red = now();
    applyTheme("windows", look);
    assert.deepEqual(now(), red, look);
    lightApps = true;
    applyTheme("Windows", look);
    const { variables, attributes } = now();
    assert.deepEqual(attributes, {}, look);
    for (const [role, color] of Object.entries(own)) assert.equal(variables[`--${role.toLowerCase()}`], color, `${look}: ${role}`);
    // The marks of a state are dark enough for the page: the usual ones have under 3.
    for (const id of ["good", "warn", "bad"]) assert.ok(contrast(variables[`--${id}`], own.Surface) >= 4.5, `${look}: ${id}`);
    // The others do not follow it.
    applyTheme("Gold", look);
    const gold = now();
    lightApps = false;
    applyTheme("Gold", look);
    assert.deepEqual(now(), gold, look);
  }
});

test("Redline sets its values for every built-in theme, and all of them can be read", () => {
  const { redline } = JSON.parse(read("schema/looks.json"));
  const { colors: all, ...others } = redline;
  assert.deepEqual(Object.keys(all), dark);
  const token = (id) => tokens.find((item) => item.id === id);
  for (const [group, values] of Object.entries(others)) for (const id of Object.keys(values)) assert.ok(groups.find((item) => item.id === group)?.tokens.includes(token(id)), `${group}.${id}`);
  for (const name of dark) {
    applyTheme(name, "redline");
    const { variables, attributes } = now();
    assert.deepEqual(attributes, { "data-look": "redline" }, name);
    const own = Object.entries({ ...all[name], ...Object.assign({}, ...Object.values(others)) });
    for (const [id, value] of own) assert.equal(variables[token(id).var], cssValue(token(id), value), `${name}: ${id}`);
    const c = (id) => variables[token(id).var] ?? { solid: variables["--accent"], solidHover: variables["--accent"], solidText: variables["--accentfg"] }[id];
    // The darker stripes of the Play button: 18 % of the page's colour, as in redline.css.
    const two = (color) => color.match(/[0-9a-f]{2}/gi).map((pair) => Number.parseInt(pair, 16));
    const [solid, bg] = [two(c("solid")), two(c("bg"))];
    const stripe = `#${solid.map((v, i) => Math.round(v * 0.82 + bg[i] * 0.18).toString(16).padStart(2, "0")).join("")}`;
    for (const [text, places] of [["text", ["bg", "side", "surface", "surface2", "surface3"]], ["muted", ["bg", "side", "surface", "surface2", "surface3"]], ["faint", ["bg", "side", "surface", "surface2"]], ["accent", ["bg", "surface", "surface2"]], ["accentFg", ["accent"]], ["solidText", ["solid", "solidHover"]]])
      for (const place of places) assert.ok(contrast(c(text), c(place)) >= 4.5, `${name}: ${text} on ${place} has ${contrast(c(text), c(place)).toFixed(2)}`);
    // Marks and picks; under the pointer the text is the normal one.
    for (const [text, strength] of [["accent", 38 / 255], ["text", 0.24]]) {
      const accent = two(c("accent"));
      const soft = `#${two(c("surface")).map((v, i) => Math.round(v * (1 - strength) + accent[i] * strength).toString(16).padStart(2, "0")).join("")}`;
      assert.ok(contrast(c(text), soft) >= 4.5, `${name}: ${text} on the soft accent has ${contrast(c(text), soft).toFixed(2)}`);
    }
    assert.ok(contrast(c("solidText"), stripe) >= 4.5, `${name}: Play's stripes have ${contrast(c("solidText"), stripe).toFixed(2)}`);
  }
  applyTheme("Red", "legacy");
  assert.deepEqual(now().attributes, {}, "nothing stays when the look changes");
});

test("Glass shows the bundled wallpaper until a theme supplies a picture or gradient, and restores it on return", () => {
  const mine = { name: "Mine", base: "Red", shape: { look: "glass" } };
  const wallpaper = () => root.attributes.has("data-wallpaper");
  applyTheme("Red", "glass");
  assert.ok(wallpaper());
  applyTheme("Red", "legacy", { ...mine, background: { image: PIXEL } });
  assert.equal(wallpaper(), false);
  assert.ok(now().image.includes(PIXEL));
  assert.equal(now().variables["--image-opacity"], undefined, "a custom picture gets the usual image opacity");
  applyTheme("Red", "legacy", { ...mine, background: { image: PIXEL, imageOpacity: 0.6 } });
  assert.equal(now().variables["--image-opacity"], "0.6");
  applyTheme("Red", "legacy", { ...mine, background: { gradient: "linear-gradient(red, blue)" } });
  assert.equal(wallpaper(), false);
  assert.equal(now().image, "");
  applyTheme("Red", "legacy", { ...mine, background: { cardOpacity: 0.8 } });
  assert.ok(wallpaper());
  assert.equal(now().variables["--gradient"], undefined);
  for (const look of ["legacy", "redline"]) {
    applyTheme("Red", look);
    assert.equal(wallpaper(), false);
    applyTheme("Red", "glass");
    assert.ok(wallpaper());
  }
});

test("Glass keeps settings readable even over the brightest pixel in the wallpaper", () => {
  const { glass } = JSON.parse(read("schema/looks.json"));
  const { colors: all, ...others } = glass;
  assert.deepEqual(Object.keys(all), dark);
  const token = (id) => tokens.find((item) => item.id === id);
  for (const [group, values] of Object.entries(others)) for (const id of Object.keys(values)) assert.ok(groups.find((item) => item.id === group)?.tokens.includes(token(id)), `${group}.${id}`);
  // Bound the wallpaper by solid white. Blurring cannot raise that maximum. Play's open sky is checked separately.
  const own = css("src/styles/glass.css");
  const percent = (name) => Number(new RegExp(`--${name}: [^;]*? (\\d+)%`).exec(own)[1]) / 100;
  const brightness = (name) => Number(new RegExp(`--${name}: [^;]*brightness\\(([.\\d]+)\\)`).exec(own)[1]);
  const shade = Number(/opacity: calc\(var\(--image-opacity\) \* var\(--scene, ([.\d]+)\)\)/.exec(own)[1]);
  const [mist, frost] = ["mist", "frost"].map(brightness);
  const [sheen, control, controlHover, well, pane] = ["sheen", "control-fill", "control-fill-hover", "well", "pane"].map(percent);
  assert.ok([shade, mist, frost, sheen, control, controlHover, well, pane].every((value) => value > 0 && value < 1));
  // palette.ts works out how much of a picture may show with the same numbers.
  assert.deepEqual(PANE, { mist, frost, sheen, control, hover: controlHover });
  for (const name of dark) {
    applyTheme(name, "glass");
    const { variables, attributes } = now();
    assert.deepEqual(attributes, { "data-background": "", "data-look": "glass", "data-wallpaper": "" }, name);
    for (const [id, value] of Object.entries({ ...all[name], ...Object.assign({}, ...Object.values(others)) })) assert.equal(variables[token(id).var], cssValue(token(id), value), `${name}: ${id}`);
    const c = (id) => rgba(variables[token(id).var] ?? { solid: variables["--accent"], solidHover: variables["--accent"], solidText: variables["--accentfg"] }[id]).slice(0, 3);
    const mix = (top, strength, below) => over([...top, strength], below);
    const opacity = (id) => Number(variables[token(id).var]);
    const page = mix([255, 255, 255], opacity("imageOpacity") * shade, c("bg"));
    const glass = (fill, strength, light) => mix(c("text"), sheen, mix(c(fill), strength, page.map((v) => v * light)));
    const card = glass("surface", opacity("cardOpacity"), mist);
    const places = {
      page,
      card,
      sidebar: glass("side", opacity("sidebarOpacity"), frost),
      dock: glass("surface", opacity("dockOpacity"), frost),
      control: mix(c("text"), control, card),
      hover: mix(c("text"), controlHover, card),
      well: mix(c("bg"), well, card),
      list: mix(c("surface2"), pane, page.map((v) => v * frost)),
    };
    const check = (text, place, back) => {
      const ratio = ratioOf(c(text), back);
      assert.ok(ratio >= 4.5, `${name}: ${text} on ${place} has ${ratio.toFixed(2)}`);
    };
    for (const [place, back] of Object.entries(places)) {
      check("text", place, back);
      check("muted", place, back);
      if (place !== "control" && place !== "hover") check("faint", place, back);
    }
    check("accent", "card", card);
    check("accent", "soft accent", mix(c("accent"), 38 / 255, card));
    check("text", "marked", mix(c("accent"), 0.24, card));
    check("accentFg", "accent", c("accent"));
    for (const fill of ["solid", "solidHover"]) check("solidText", fill, c(fill));
  }
  applyTheme("Red", "legacy");
  assert.deepEqual(now().attributes, {}, "nothing stays when the look changes");
});

// Counted apart from palette.ts, which chooses its colours with its own.
const ratio01 = (one, other) => ratioOf(...[one, other].map((color) => color.map((v) => v * 255)));
const glassSettings = [0, 25, 60, 100].flatMap((glass) => [20, 100].map((brightness) => ({ glass, blur: 0, brightness })));
const hues = [0, 40, 80, 120, 160, 200, 240, 280, 320];
const madeUp = hues.flatMap((hue) => {
  const accent = `#${[0, 120, 240].map((shift) => Math.round(128 + 120 * Math.cos(((hue - shift) * Math.PI) / 180)).toString(16).padStart(2, "0")).join("")}`;
  return [0.2, 0.6, 1].map((peak) => ({ accent, accent2: accent, base: accent, peak, spark: 1 }));
});

test("text stays readable over every picture, with its colours or the theme's, however the glass is set", () => {
  const over = (top, strength, below) => below.map((v, i) => v + (top[i] - v) * strength);
  const own = css("src/styles/glass.css");
  assert.match(own, /var\(--scene, /);
  assert.match(own, /var\(--scene-shade, /);
  const all = [...photos.map(({ id, tones }) => [id, tones]), ...madeUp.map((tones) => [JSON.stringify(tones), tones]), ["not measured", undefined]];
  for (const [id, tones] of all) for (const settings of glassSettings) for (const colors of [true, false]) {
    applyTheme("Gold", "glass", undefined, { tones, colors, ...settings });
    const { variables, attributes } = now();
    assert.ok("data-wallpaper" in attributes);
    const c = (name) => rgbOf(variables[`--${name}`]);
    const [peak, spark] = tones ? [tones.peak, tones.spark] : [1, 1];
    const strength = Number(variables["--image-opacity"]);
    const where = `${id} ${JSON.stringify(settings)} ${colors}`;
    for (const part of [Number(variables["--scene"]), 1 - parseInt(variables["--scene-shade"]) / 100]) {
      assert.ok(part >= 0.05 && part <= 0.71, where);
      const behind = (light) => over([light, light, light], strength * part, c("bg"));
      const card = over(c("text"), PANE.sheen, over(c("surface"), Number(variables["--card-opacity"]), behind(peak).map((v) => v * PANE.mist)));
      for (const [ink, back] of [["text", behind(spark)], ["muted", behind(spark)], ["text", card], ["muted", card], ["faint", card], ["accent", card], ["muted", over(c("text"), PANE.hover, card)]]) {
        const ratio = ratio01(c(ink), back);
        assert.ok(ratio >= 4.5, `${where}: ${ink} has ${ratio.toFixed(2)}`);
      }
    }
    for (const [ink, back] of [["accentfg", "accent"], ["solidfg", "solid"], ["solidfg", "solid-hover"]]) {
      if (colors && tones) assert.ok(ratio01(c(ink), c(back)) >= 4.5, `${where}: ${ink} on ${back}`);
    }
  }
  applyTheme("Red", "legacy");
  assert.deepEqual(Object.keys(now().variables).filter((name) => /scene|mist|frost/.test(name)), [], "nothing of it stays");
});

test("what Play writes on the picture itself has one of the two colours that stay readable there", () => {
  const rules = (path) => [...css(path).matchAll(/([^{}]+)\{([^{}]*)\}/g)].flatMap(([, selectors, body]) => selectors.split(",").map((selector) => [selector.trim().replace(/\s+/g, " "), /(?:^|\s)color: ([^;]+);/.exec(body)?.[1]]));
  const colored = (path) => new Map(rules(path).filter(([selector, color]) => color && /^\.play-(head|everyday-pages)\b/.test(selector)));
  const [usual, glass] = [colored("src/areas/play/style.css"), colored("src/styles/glass.css")];
  assert.ok(usual.size >= 4, [...usual.keys()].join());
  // The same selector, later in the sheet. The test above has `text` and `muted` over every picture.
  for (const selector of usual.keys()) assert.match(glass.get(selector) ?? "none of its own", /^var\(--(text|muted)\)$/, selector);
});

test("a dark picture may show more than a bright one, and clear glass lets less of it through than frosted", () => {
  const needs = { bg: "#101010", side: "#181818", surface: "#222222", text: "#f5f5f5", muted: "#dddddd", faint: "#c8c8c8", accent: "#ffbbaa", cardOpacity: 0.3, sidebarOpacity: 0.35, imageOpacity: 0.9 };
  const page = (peak, cardOpacity = 0.3) => sceneOf({ peak, spark: peak }, { ...needs, cardOpacity }).page;
  assert.ok(page(0.3) > page(1));
  assert.ok(page(1, 0.7) >= page(1, 0.15));
});

test("a picture gives its own colours, and a theme of the player's keeps those it has", () => {
  const tones = photos[0].tones;
  const scene = { tones, colors: true, glass: 25, blur: 10, brightness: 100 };
  applyTheme("Red", "glass", undefined, scene);
  assert.equal(now().variables["--accent"], colorsOf(tones).accent);
  assert.equal(now().variables["--image-blur"], "3px");
  applyTheme("Red", "glass", undefined, { ...scene, colors: false });
  const red = now().variables["--accent"];
  assert.notEqual(red, colorsOf(tones).accent);
  applyTheme("Red", "legacy", { name: "Mine", base: "Red", shape: { look: "glass" }, background: { cardOpacity: 0.8 } }, scene);
  assert.deepEqual([now().variables["--accent"], now().variables["--card-opacity"], now().variables["--image-blur"]], [red, "0.8", "3px"]);
  // Its own picture is not behind ours, and nothing of ours is set for it.
  applyTheme("Red", "legacy", { name: "Mine", base: "Red", shape: { look: "glass" }, background: { gradient: "linear-gradient(#000, #111)" } }, scene);
  assert.equal("data-wallpaper" in now().attributes, false);
  assert.equal(now().variables["--image-blur"], undefined);
  applyTheme("Red", "legacy", undefined, scene);
  assert.deepEqual(now().attributes, {});
  assert.deepEqual(panesOf({ glass: 25, blur: 0, brightness: 100 }), { cardOpacity: 0.3, sidebarOpacity: 0.35, dockOpacity: 0.35, imageBlur: 0, imageOpacity: 0.9 }, "the look's own numbers");
});

test("measuring finds the sign on a dark wall, a second colour, and how bright it gets", () => {
  const paint = (at) => Array.from({ length: 96 * 60 }, (_, i) => [...at(i % 96, Math.floor(i / 96)), 255]).flat();
  const hue = (hex) => lchOf(rgbOf(hex))[2];
  const near = (hex, other) => Math.abs(((hue(hex) - hue(other) + 540) % 360) - 180) < 25;
  const night = measure(paint((x, y) => (y > 20 && y < 30 ? (x < 60 ? [255, 30, 180] : [20, 200, 230]) : [14, 16, 40])), 96, 60);
  assert.ok(near(night.accent, "#ff1eb4"), night.accent);
  assert.ok(near(night.accent2, "#14c8e6"), night.accent2);
  assert.ok(near(night.base, "#0e1028"), night.base);
  const grey = measure(paint(() => [120, 120, 120]), 96, 60);
  assert.ok(lchOf(rgbOf(grey.accent))[1] < 0.03, "a grey picture gets no made-up colour");
  assert.ok(Math.abs(grey.peak - 120 / 255) < 0.01);
  const black = measure(paint(() => [0, 0, 0]), 96, 60);
  const white = measure(paint(() => [255, 255, 255]), 96, 60);
  assert.deepEqual([black.peak, white.peak, white.spark], [0, 1, 1]);
  for (const { accent, accent2, base } of [grey, black, white]) for (const color of [accent, accent2, base]) assert.match(color, /^#[0-9a-f]{6}$/);
});

test("every photograph has its small copy, its credit and its colours, and only the first is in the launcher whole", () => {
  assert.equal(new Set(photos.map(({ id }) => id)).size, photos.length);
  assert.deepEqual(readdirSync(at("src/assets/backgrounds")).sort(), photos.map(({ id }) => `${id}.webp`).sort());
  assert.deepEqual(readdirSync(at("src/assets")).filter((name) => name.endsWith(".webp")), [`${photos[0].id}.webp`]);
  for (const { id, name, by, page, url, at: place, tones } of photos) {
    const small = readFileSync(at(`src/assets/backgrounds/${id}.webp`));
    assert.equal(small.toString("ascii", 8, 12), "WEBP", id);
    assert.ok(small.length < 40_000, id);
    assert.ok(name && by, id);
    assert.ok(page.startsWith("https://unsplash.com/photos/") && url.startsWith("https://images.unsplash.com/photo-"), id);
    assert.ok(place.length === 2 && place.every((part) => part >= 0 && part <= 100), id);
    for (const color of [tones.accent, tones.accent2, tones.base]) assert.match(color, /^#[0-9a-f]{6}$/, id);
    assert.ok(tones.peak > 0 && tones.spark >= tones.peak && tones.spark <= 1, id);
  }
});

test("a theme of the player's has the look its file says, Legacy without one, whatever is picked for the built-in ones", () => {
  const mine = { name: "Mine", base: "Midnight" };
  applyTheme("Red", "redline", mine);
  const legacy = now();
  applyTheme("Midnight", "legacy");
  assert.deepEqual(legacy, now());
  const red = { ...mine, base: "Red", shape: { look: "redline", cardRadius: 20 } };
  applyTheme("Gold", "legacy", red);
  assert.deepEqual([now().attributes["data-look"], now().variables["--r2"], now().variables["--r3"], now().variables["--solid"]], ["redline", "2px", "20px", "#cf333a"]);
  // Its own accent also fills the buttons, which would stay red otherwise.
  applyTheme("Gold", "legacy", { ...red, colors: { accent: "#28d7fe" } });
  assert.deepEqual([now().variables["--accent"], now().variables["--solid"], now().variables["--solidfg"]], ["#28d7fe", undefined, undefined]);
  // A colour for filled buttons does not turn into the look's under the pointer.
  applyTheme("Gold", "legacy", { ...red, colors: { solid: "#5030a0" } });
  assert.equal(now().variables["--solid-hover"], "#5030a0");
  applyTheme("Gold", "legacy", { ...red, colors: { accentHover: "#00ffff" } });
  assert.deepEqual([now().variables["--accent-hover"], now().variables["--solid-hover"]], ["#00ffff", undefined]);
  // Glass, with one of its values set again.
  applyTheme("Gold", "redline", { ...mine, shape: { look: "glass" }, background: { cardOpacity: 0.8 } });
  assert.deepEqual([now().attributes["data-look"], now().variables["--r3"], now().variables["--card-opacity"], now().variables["--sidebar-opacity"]], ["glass", "16px", "0.8", "0.35"]);
  applyTheme("Gold", "glass", { ...mine, shape: { look: "frosted" } });
  assert.equal(now().attributes["data-look"], undefined, "a look that does not exist is Legacy");
});

test("the styles of a look count for that look only", () => {
  for (const look of ["redline", "glass"]) {
    const own = css(`src/styles/${look}.css`).replace(/@keyframes [^{]+\{(?:[^{}]*\{[^{}]*\})*\s*\}/g, "");
    let depth = 0;
    // The rules of the file, and those right inside its @media and @container.
    const rules = [];
    const inside = [];
    for (const part of own.split(/(?<=[{}])/)) {
      if (part.endsWith("{")) {
        const selector = part.slice(0, -1).trim();
        if (depth === inside.length) selector.startsWith("@") ? inside.push(selector) : rules.push(selector);
        depth++;
      }
      if (part.endsWith("}") && --depth < inside.length) inside.pop();
    }
    assert.ok(rules.length > 1, look);
    assert.deepEqual(rules.filter((selector) => !selector.startsWith(`:where(:root[data-look="${look}"]`)), [], look);
  }
});

test("no variable a theme sets reaches the editor and the question whether to keep it", () => {
  const shelter = css("src/areas/themes/shelter.css");
  const [, own] = /\.themes-shelter \{([^}]*)\}/.exec(shelter);
  const used = ["base", "controls", "parts", "contrast"].map((name) => css(`src/styles/${name}.css`)).join("\n") + shelter + [...variables.values()].join("\n");
  const open = tokens.filter((token) => token.var && !colors.includes(token.id.toLowerCase()) && new RegExp(`var\\(${token.var}(?![\\w-])`).test(used) && !variables.has(token.var));
  assert.deepEqual(open.map((token) => token.var).filter((name) => !own.includes(`${name}: initial;`)), []);
  assert.ok(open.length, "those of filled buttons");
});

test("a theme leaves nothing behind for the next one", () => {
  applyTheme("Midnight", "legacy");
  const plain = now();
  const small = { name: "Small", base: "Midnight", shape: { cardRadius: 3 }, layout: { dock: "top" } };
  applyTheme("Midnight", "legacy", small);
  const alone = now();
  assert.notDeepEqual(alone, plain);
  applyTheme("Slate", "legacy", full("min"));
  assert.equal(root.variables.size + root.attributes.size, tokens.length, "all tokens but the image, and data-background");
  assert.equal(now().image, `body::after { background-image: url("${PIXEL}") }`);
  assert.equal(now().css, ".app { opacity: 1 }");
  applyTheme("Slate", "legacy", full("max"));
  applyTheme("Midnight", "legacy", small);
  assert.deepEqual(now(), alone);
  applyTheme("Midnight", "legacy");
  assert.deepEqual(now(), plain);
});

test("a theme's own values count over its base, and its own base over the picked theme", () => {
  applyTheme("Gold", "legacy", { name: "Mine", base: "midnight", colors: { accent: "#28d7fe" }, text: { size: 14, font: "Bahnschrift" }, motion: { speed: 0.5 } });
  const { variables } = now();
  assert.equal(variables["--accent"], "#28d7fe");
  assert.equal(variables["--bg"], schema.themes.find(({ name }) => name === "Midnight").colors.Bg);
  assert.equal(variables["--size"], "14px");
  assert.equal(variables["--speed"], "0.5");
  assert.equal(variables["--font"], `"Bahnschrift", ${tokens.find(({ id }) => id === "font").default}`);
  applyTheme("Gold", "legacy", { name: "Mine", base: "Vice" });
  assert.equal(now().variables["--bg"], schema.themes.find(({ name }) => name === "Red").colors.Bg);
});

test("an image is in no variable, for Chromium ignores one with more than two million characters", () => {
  const picture = (bytes) => `data:image/png;base64,${Buffer.alloc(bytes, bytes).toString("base64")}`;
  const show = (image) => applyTheme("Red", "legacy", { name: "A", base: "Red", background: { image } });
  show(picture(LARGEST_IMAGE));
  assert.ok(now().image.length > LARGEST_IMAGE * 1.3);
  assert.deepEqual([...root.variables].filter(([, value]) => value.length > 1000), []);
  const [sheet] = document.adoptedStyleSheets;
  const { replaceSync } = sheet;
  let set = 0;
  sheet.replaceSync = (text) => (set++, replaceSync.call(sheet, text));
  for (const imageOpacity of [0.1, 0.2, 0.3]) applyTheme("Red", "legacy", { name: "A", base: "Red", background: { image: picture(LARGEST_IMAGE), imageOpacity } });
  assert.equal(set, 0, "the other values leave a large image as it is");
  show(PIXEL);
  assert.equal(now().image, `body::after { background-image: url("${PIXEL}") }`);
  show("data:image/svg+xml;base64,PHN2Zz4=");
  assert.equal(now().image, "");
  delete sheet.replaceSync;
});

test("what moves is taken out of a theme's css, for reduced motion and for animations: off", () => {
  const css = ".a { color: red; animation-name: s; -webkit-animation-duration: 1s } .b { transition-property: all; scroll-behavior: smooth; translate: 1px }";
  const left = (index) => document.adoptedStyleSheets[index].cssRules.map(({ values }) => [...values.keys()]);
  const all = [["color", "animation-name", "-webkit-animation-duration"], ["transition-property", "scroll-behavior", "translate"]];
  const still = [["color"], ["translate"]];
  const show = (animations) => applyTheme("Red", "legacy", { name: "A", base: "Red", css, motion: { animations } });
  for (const [animations, moving] of [["on", all], ["off", still], ["on", all]]) {
    show(animations);
    assert.deepEqual([left(1), left(2)], [moving, still], animations);
  }
  const media = document.adoptedStyleSheets.map((sheet) => sheet.media);
  assert.deepEqual(media, ["", "(not (forced-colors: active)) and (prefers-reduced-motion: no-preference)", "(not (forced-colors: active)) and (prefers-reduced-motion: reduce)"]);
});

test("the background's own styles are on only while a theme sets something of it", () => {
  applyTheme("Red", "legacy", { name: "A", base: "Red", background: { cardOpacity: 0.5 } });
  assert.ok(root.attributes.has("data-background"));
  applyTheme("Red", "legacy", { name: "A", base: "Red", background: { cardOpacity: 5 }, colors: { bg: "#000" } });
  assert.ok(!root.attributes.has("data-background"));
});

test("values that do not fit are left out, the rest of the theme counts", () => {
  applyTheme("Red", "legacy");
  const plain = now();
  const wrong = { colors: { bg: "red", accent: 5, nope: "#123" }, background: { image: "https://example.org/a.png" }, shape: { cardRadius: 41 }, text: { size: "14", font: "a;b" }, layout: { dock: "left", sidebar: ["right"] }, motion: { speed: Number.NaN }, extra: { a: 1 }, css: 7 };
  applyTheme("Red", "legacy", { name: "Wrong", base: "Red", ...wrong });
  assert.deepEqual(now(), plain);
  for (const odd of [{}, { colors: null, shape: 3, layout: "x", motion: [] }, { base: 4 }, { css: "x".repeat(256 * 1024 + 1) }]) {
    applyTheme("Red", "legacy", odd);
    assert.deepEqual(now(), plain, JSON.stringify(odd).slice(0, 60));
  }
  applyTheme("Red", "legacy", { name: "Half", base: "Red", ...wrong, shape: { cardRadius: 41, controlRadius: 0 } });
  assert.deepEqual(now(), { ...plain, variables: { ...plain.variables, "--r2": "0px" } });
});

test("a value fits its type exactly as theme-values.json says", () => {
  const values = JSON.parse(read("tests/theme-values.json"));
  for (const [type, { fits, wrong }] of Object.entries(values)) {
    const token = tokens.find((item) => item.type === type);
    assert.deepEqual(fits.filter((value) => cssValue(token, value) === undefined), [], type);
    assert.deepEqual(wrong.filter((value) => cssValue(token, value) !== undefined), [], type);
  }
  const [number] = tokens.filter((token) => token.type === "number");
  for (const value of [number.min, number.max]) assert.equal(cssValue(number, value), `${value}${number.unit ?? ""}`);
  for (const value of [number.min - 0.01, number.max + 0.01, Infinity, NaN, String(number.min), null]) assert.equal(cssValue(number, value), undefined, String(value));
});

test("theme.schema.json accepts what the launcher accepts, and what it cannot use only inside a gradient or a picture", () => {
  const { properties } = JSON.parse(read("schema/theme.schema.json"));
  const at = { color: ["colors", "bg"], font: ["text", "font"], gradient: ["background", "gradient"], image: ["background", "image"] };
  const [{ enum: names }, { pattern: other }] = properties.base.anyOf;
  assert.deepEqual(names, schema.themes.map(({ name }) => name));
  assert.deepEqual(["Midnight", "midnight", " RED ", "Vice", ""].map((name) => new RegExp(other, "u").test(name)), [true, true, true, false, false]);
  // Brackets and functions inside of a gradient, which a pattern cannot count.
  const beyond = (type, value) => type === "gradient" && /^(repeating-)?(linear|radial|conic)-gradient\([^:;"*\\]*\)$/.test(value);
  for (const file of ["theme-values", "theme-edges"]) {
    const { $comment, ...values } = JSON.parse(read(`tests/${file}.json`));
    for (const [type, { fits, wrong }] of Object.entries(values)) {
      const [group, id] = at[type];
      const { pattern, maxLength = Infinity } = properties[group].properties[id];
      const accepts = (value) => typeof value === "string" && value.length <= maxLength && new RegExp(pattern, "u").test(value);
      assert.deepEqual(fits.filter((value) => !accepts(value)), [], `${file}: ${type}`);
      // The backend passes over "none", which is how a style sheet says that there is no picture.
      const none = type === "gradient" || type === "image" ? ["none"] : [];
      assert.deepEqual(none.filter((value) => !accepts(value)), []);
      assert.deepEqual(wrong.filter((value) => accepts(value) && !none.includes(value) && !beyond(type, value)), [], `${file}: ${type}`);
    }
  }
});

test("fonts, gradients and images have an upper limit", () => {
  const of = (type) => tokens.find((token) => token.type === type);
  assert.ok(cssValue(of("font"), "a".repeat(LONGEST_FONT)));
  assert.equal(cssValue(of("font"), "a".repeat(LONGEST_FONT + 1)), undefined);
  const gradient = (length) => `linear-gradient(red, ${"blue".padEnd(length - 22)})`;
  assert.equal(gradient(LONGEST_GRADIENT).length, LONGEST_GRADIENT);
  assert.ok(cssValue(of("gradient"), gradient(LONGEST_GRADIENT)));
  assert.equal(cssValue(of("gradient"), gradient(LONGEST_GRADIENT + 1)), undefined);
  const image = (bytes) => `data:image/png;base64,${Buffer.alloc(bytes).toString("base64")}`;
  assert.ok(cssValue(of("image"), image(LARGEST_IMAGE)));
  assert.equal(cssValue(of("image"), image(LARGEST_IMAGE + 3)), undefined);
});

test("the policy of the window lets a theme load nothing", () => {
  const { csp } = JSON.parse(read("src-tauri/tauri.conf.json")).app.security;
  const rules = Object.fromEntries(csp.split(";").map((rule) => rule.trim().split(/ (.*)/s).slice(0, 2)));
  assert.equal(rules["default-src"], "'self'");
  assert.equal(rules["style-src"], "'self'");
  assert.equal(rules["img-src"], "'self' data:");
  assert.equal(rules["font-src"], undefined);
});

test("theme.schema.json and the tables of THEMES.md are up to date", () => {
  assert.deepEqual(outdated(), [], "run: node tools/themes.mjs");
});

test("THEMES.md names classes and variables that exist", () => {
  const guide = read("THEMES.md");
  const section = guide.slice(guide.indexOf("## CSS"), guide.indexOf("## Is a theme"));
  const all = [...sheets.values()].join("\n");
  const code = [...section.matchAll(/`([^`\n]+)`/g)].map((m) => m[1]).join(" ");
  const classes = [...code.matchAll(/\.([a-z][\w-]*)/g)].map((m) => m[1]);
  assert.ok(classes.length > 60);
  assert.deepEqual(classes.filter((name) => !new RegExp(`\\.${name}(?![\\w-])`).test(all)), []);
  const names = [...code.matchAll(/--[\w-]+/g)].map((m) => m[0]);
  assert.deepEqual(names.filter((name) => !variables.has(name)), []);
});

test("the example themes fit the catalogue and can be read", () => {
  assert.ok(examples.length >= 2);
  for (const [file, theme] of examples) {
    const { $schema, name, author, base, css: own, ...rest } = theme;
    assert.ok($schema.endsWith("/launcher/schema/theme.schema.json") && name && author !== undefined, file);
    assert.ok(schema.themes.some((item) => item.name === base), file);
    for (const [id, values] of Object.entries(rest)) {
      const group = groups.find((item) => item.id === id);
      assert.ok(group, `${file}: ${id}`);
      for (const [key, value] of Object.entries(values)) {
        const token = group.tokens.find((item) => item.id === key);
        assert.ok(token && cssValue(token, value) !== undefined, `${file}: ${id}.${key}`);
      }
    }
    assert.ok(!/@import|url\(|expression|-moz-/i.test(own ?? ""), file);
    assert.ok(read(`themes/${file}`).length < 8 * 1024, `${file} is small`);
    const all = { ...Object.fromEntries(Object.entries(schema.themes.find((item) => item.name === base).colors).map(([role, color]) => [role[0].toLowerCase() + role.slice(1), color])), ...theme.colors };
    const c = Object.fromEntries(Object.entries(all).map(([role, color]) => [role, rgba(color)]));
    const shades = [...(theme.background?.gradient?.match(/#[0-9a-f]{3,8}\b/gi) ?? [])].map((color) => over(rgba(color), c.bg));
    for (const [text, places] of [["text", ["bg", "side", "surface", "surface2", "surface3"]], ["muted", ["bg", "side", "surface", "surface2"]], ["faint", ["bg", "side", "surface"]], ["accentFg", ["accent"]], ["accent", ["bg", "surface"]]]) {
      for (const [where, below] of [...places.map((place) => [place, c[place]]), ...(places.includes("bg") ? shades.map((shade, i) => [`gradient ${i}`, shade]) : [])]) {
        const ratio = ratioOf(over(c[text], below), below);
        assert.ok(ratio >= 4.5, `${file}: ${text} on ${where} has ${ratio.toFixed(2)}`);
      }
    }
  }
});
