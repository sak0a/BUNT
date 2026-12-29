import all from "../../schema/looks.json" with { type: "json" };
import { schema } from "../state/schema.ts";
import { colorsOf, panesOf, sceneOf, type Glass, type Tones } from "./palette.ts";
import { cssValue, groups, tokens } from "./tokens.ts";

/** What the window looks like apart from the theme's colours. Glass is the default for built-in themes. */
export type Look = "redline" | "glass" | "legacy";
type Values = Record<string, string | number>;
/** What a look sets, by the groups of schema/theme.json; the colours for each built-in theme. Legacy sets nothing. */
const looks: Partial<Record<Look, { colors: Record<string, Values> } & Record<string, Record<string, Values | string | number>>>> = { redline: all.redline, glass: all.glass };

/** A theme of the player's: what its file has. Everything it leaves out comes from the base theme and the defaults. */
export interface CustomTheme {
  name: string;
  author?: string;
  /** The built-in theme it starts from. Its look is `shape.look`, Legacy without one. */
  base: string;
  css?: string;
  /** By the groups and tokens of schema/theme.json. */
  [group: string]: unknown;
}

/** The picture behind the window in the look Glass, and what the player set for it. */
export interface Scene extends Glass {
  /** Undefined for a picture that was not measured yet. */
  tones: Tones | undefined;
  /** Whether a built-in theme takes its colours from the picture. */
  colors: boolean;
}

const LONGEST_CSS = 256 * 1024;

/** The theme that follows the app mode of Windows. Its own colours are the light ones. A dark Windows gets Red. */
const FOLLOWS = "Windows";
export const DARK = "Red";
/** Set-UiTheme in release/jaxe.ps1: the usual ones are too pale on a light page. */
const LIGHT_STATES = { good: "#146C39", warn: "#884800", bad: "#B01B2E" };

/** Tells when Windows changes between light and dark apps. */
export const lightApps = (): MediaQueryList => matchMedia("(prefers-color-scheme: light)");

const follows = (name: string) => name.toLowerCase() === FOLLOWS.toLowerCase();
/** With light apps in Windows, *Windows* is light, and stays so whatever look was picked. */
export const isLight = (name: string): boolean => follows(name) && lightApps().matches;

const named = (name: string) => schema.themes.find((theme) => theme.name.toLowerCase() === name.toLowerCase());

/** The theme with this name, Red for an unknown one. *Windows* is the light one. */
export const themeOf = (name: string) => named(name) ?? named("Red")!;

/** What a theme sets in a group of the catalogue. */
function ownOf(theme: CustomTheme | undefined, group: string): Record<string, unknown> {
  const given = theme?.[group];
  return typeof given === "object" && given !== null ? (given as Record<string, unknown>) : {};
}

const lookOf = (theme: CustomTheme): Look => {
  const { look } = ownOf(theme, "shape");
  return look === "redline" || look === "glass" ? look : "legacy";
};

/** What a built-in theme has in a look, by token: the thirteen colours, and what the look sets. Only Legacy can be light. */
function builtIn(name: string, look: Look): Map<string, string | number> {
  const light = follows(name) && look === "legacy";
  const theme = themeOf(follows(name) && !light ? DARK : name);
  const ids = new Map(tokens.map(({ id }) => [id.toLowerCase(), id]));
  const values = new Map<string, string | number>(Object.entries(theme.colors).map(([role, color]) => [ids.get(role.toLowerCase())!, color]));
  const { colors, ...others } = looks[look] ?? { colors: {} };
  for (const set of [colors[theme.name] ?? {}, ...Object.values(others)]) for (const [id, value] of Object.entries(set)) values.set(id, value as string | number);
  if (look !== "legacy") values.set("look", look);
  if (light) for (const [id, color] of Object.entries(LIGHT_STATES)) values.set(id, color);
  return values;
}

/** The built-in theme of the settings. */
function builtInNow(name: string, look: Look): Map<string, string | number> {
  if (isLight(name)) return builtIn(name, "legacy");
  return builtIn(follows(name) ? DARK : name, look);
}

/** What a theme of the player's starts from: what counts, by token, for all it does not set itself. */
export function startOf(theme: CustomTheme): Map<string, string | number> {
  const values = builtIn(String(theme.base), lookOf(theme));
  // The photograph's opacity is tuned to its own lighting. Keep the usual image default for a player's picture.
  if (ownOf(theme, "background").image) values.delete("imageOpacity");
  // Filled buttons go along with the theme's own accent, not with that of the base.
  const { accent, accentFg, accentHover, solid } = ownOf(theme, "colors");
  if (accent !== undefined || accentFg !== undefined) for (const id of ["solid", "solidHover", "solidText"]) values.delete(id);
  if (accentHover !== undefined) values.delete("solidHover");
  else if (typeof solid === "string") values.set("solidHover", solid);
  return values;
}

/** What the window shows, by token, as CSS. */
function valuesOf(start: Map<string, string | number>, custom?: CustomTheme): Map<string, string> {
  const values = new Map<string, string>();
  for (const group of groups) {
    const own = ownOf(custom, group.id);
    for (const token of group.tokens) {
      const value = (Object.hasOwn(own, token.id) ? cssValue(token, own[token.id]) : undefined) ?? cssValue(token, start.get(token.id));
      if (value !== undefined) values.set(token.id, value);
    }
  }
  return values;
}

/**
 * The content security policy allows no <style>, but these, and nothing in them can load from the network. They count
 * after our own styles. In the contrast themes of Windows the css of a theme does not count at all: there the system's
 * look goes first. `moving` and `still` have the same css, but `still` has nothing in it that moves.
 */
function makeSheets() {
  const make = (media = "") => new CSSStyleSheet({ media });
  const css = (motion: string) => make(`(not (forced-colors: active)) and (prefers-reduced-motion: ${motion})`);
  const all = { image: make(), moving: css("no-preference"), still: css("reduce") };
  document.adoptedStyleSheets.push(all.image, all.moving, all.still);
  return all;
}

let made: ReturnType<typeof makeSheets> | undefined;
const sheets = () => (made ??= makeSheets());

const MOVES = /^(-webkit-)?(animation|transition)|^scroll-behavior$/;

/** Takes out what moves something. A rule against it could lose to the theme's own, by its layer or on a ::marker. */
function calm(rules: CSSRuleList): void {
  for (const rule of rules as Iterable<CSSRule & { style?: CSSStyleDeclaration; cssRules?: CSSRuleList }>) {
    for (const name of [...(rule.style ?? [])]) if (MOVES.test(name)) rule.style!.removeProperty(name);
    if (rule.cssRules) calm(rule.cssRules);
  }
}

function applyCss(css: string, still: boolean): void {
  if (!css && !made) return;
  const all = sheets();
  all.moving.replaceSync(css);
  all.still.replaceSync(css);
  calm(all.still.cssRules);
  if (still) calm(all.moving.cssRules);
}

/** A picture that was not measured can be as bright as any. */
const unknown: Pick<Tones, "peak" | "spark"> = { peak: 1, spark: 1 };

/** What the scene sets below whatever a theme of the player's has itself, which starts without the picture's colours. */
function withScene(start: Map<string, string | number>, scene: Scene, own: boolean): Map<string, string | number> {
  const colors = !own && scene.colors && scene.tones ? colorsOf(scene.tones) : {};
  return new Map([...start, ...Object.entries(colors), ...Object.entries(panesOf(scene))]);
}

/** How strongly the picture shows behind a page and on Play, for the colours the window has now. */
function showScene(root: HTMLElement, values: Map<string, string> | undefined, scene: Scene | undefined): void {
  if (!values || !scene) {
    for (const name of ["--scene", "--scene-shade", "--mist-blur", "--frost-blur"]) root.style.removeProperty(name);
    return;
  }
  const color = (id: string) => values.get(id) ?? "#000000";
  const number = (id: string) => Number(values.get(id) ?? 1);
  const { page, play } = sceneOf(scene.tones ?? unknown, {
    bg: color("bg"), side: color("side"), surface: color("surface"), text: color("text"), muted: color("muted"), faint: color("faint"), accent: color("accent"),
    cardOpacity: number("cardOpacity"), sidebarOpacity: number("sidebarOpacity"), imageOpacity: number("imageOpacity"),
  });
  root.style.setProperty("--scene", String(page));
  root.style.setProperty("--scene-shade", `${Math.round((1 - play) * 100)}%`);
  root.style.setProperty("--mist-blur", `${5 + scene.glass * 0.24}px`);
  root.style.setProperty("--frost-blur", `${16 + scene.glass * 0.24}px`);
}

let picture = false;
/** Whether the window shows one of the pictures to pick: other looks, and themes with a picture of their own, do not. */
export const showsPicture = (): boolean => picture;

let shown = new Map<string, string>();
let shownCss = "";

/**
 * Shows a built-in theme in a look, or one of the player's, which has its own look. Everything the theme before had set goes away, and values that do not
 * fit the catalogue are left out. Variables go on :root, where styles/theme.css has the defaults, and layout choices on
 * <html> as attributes. The image is in a style sheet, because Chromium ignores a variable with more than two million
 * characters.
 */
export function applyTheme(name: string, look: Look, custom?: CustomTheme, scene?: Scene): void {
  const root = document.documentElement;
  let start = custom ? startOf(custom) : builtInNow(name, look);
  const { image, gradient } = ownOf(custom, "background");
  const behind = scene && start.get("look") === "glass" && !image && !gradient;
  if (behind) start = withScene(start, scene, !!custom);
  const values = valuesOf(start, custom);
  for (const token of tokens) {
    const value = values.get(token.id);
    // Setting a large image again takes a tenth of a second.
    if (value === shown.get(token.id)) continue;
    if (token.type === "image") sheets().image.replaceSync(value === undefined ? "" : `body::after { background-image: ${value} }`);
    else if (token.var) {
      if (value === undefined) root.style.removeProperty(token.var);
      else root.style.setProperty(token.var, value);
    } else if (value === undefined) root.removeAttribute(token.attr!);
    else root.setAttribute(token.attr!, value);
  }
  root.toggleAttribute("data-background", groups.find(({ id }) => id === "background")!.tokens.some(({ id }) => values.has(id)));
  // The bundled picture is a fallback. Even a translucent gradient of the player's replaces it completely.
  const wallpaper = values.get("look") === "glass" && !values.has("image") && !values.has("gradient");
  picture = wallpaper;
  root.toggleAttribute("data-wallpaper", wallpaper);
  showScene(root, wallpaper && behind ? values : undefined, scene);
  const css = typeof custom?.css === "string" && custom.css.length <= LONGEST_CSS ? custom.css : "";
  const still = values.get("animations") === "off";
  if (css !== shownCss || still !== (shown.get("animations") === "off")) applyCss(css, still);
  shownCss = css;
  shown = values;
}
