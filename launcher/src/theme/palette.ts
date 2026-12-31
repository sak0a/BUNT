// The window's colours from a picture. `measure` finds what a picture is made of; `colorsOf` makes a whole set of
// colours of that, and `sceneOf` how much of the picture can show without making any text hard to read.

/** What the launcher knows of a picture. In schema/backgrounds.json for the photographs, measured for the player's own. */
export interface Tones {
  /** Its strongest colour, and the next one that differs from it. */
  accent: string;
  accent2: string;
  /** The colour of its dark parts. */
  base: string;
  /** How bright its brightest part is when blurred as behind a card, 0 to 1. */
  peak: number;
  /** The same for small details, as behind a heading. */
  spark: number;
}

type Rgb = readonly [number, number, number];

const linear = (v: number) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
const encoded = (v: number) => (v <= 0.0031308 ? v * 12.92 : 1.055 * v ** (1 / 2.4) - 0.055);

/** `#rrggbb` as 0 to 1. What a colour with an alpha value lets through is ignored. */
export const rgbOf = (hex: string): Rgb => {
  const long = hex.length === 4 ? [...hex.slice(1)].map((c) => c + c).join("") : hex.slice(1);
  return [0, 2, 4].map((at) => parseInt(long.slice(at, at + 2), 16) / 255) as unknown as Rgb;
};
const hexOf = (rgb: Rgb) => "#" + rgb.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0")).join("");

/** OKLCH, in which the same lightness looks equally light in every hue. The hue is in degrees. */
export function lchOf(rgb: Rgb): [l: number, c: number, h: number] {
  const [r, g, b] = rgb.map(linear) as unknown as Rgb;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const y = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, Math.hypot(a, y), ((Math.atan2(y, a) * 180) / Math.PI + 360) % 360];
}

function rgbFrom(l: number, c: number, h: number): Rgb {
  const [a, b] = [c * Math.cos((h * Math.PI) / 180), c * Math.sin((h * Math.PI) / 180)];
  const x = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const y = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const z = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z, -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z, -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z];
}

/** The colour, with less of it where no screen can show that much. */
export function colorOf(l: number, c: number, h: number): string {
  const fits = (chroma: number) => rgbFrom(l, chroma, h).every((v) => v >= -0.0005 && v <= 1.0005);
  let [low, high] = [0, c];
  if (fits(c)) low = c;
  else for (let i = 0; i < 12; i++) fits((low + high) / 2) ? (low = (low + high) / 2) : (high = (low + high) / 2);
  return hexOf(rgbFrom(l, low, h).map((v) => encoded(Math.max(0, v))) as unknown as Rgb);
}

export const luminance = (rgb: Rgb) => { const [r, g, b] = rgb.map(linear) as unknown as Rgb; return 0.2126 * r + 0.7152 * g + 0.0722 * b; };

/** From 1, the same, to 21, black on white. Text needs 4.5. */
export function contrast(one: Rgb, other: Rgb): number {
  const [a, b] = [luminance(one) + 0.05, luminance(other) + 0.05];
  return a > b ? a / b : b / a;
}

const BINS = 36;

/** Of the pixels of a small copy of a picture, four numbers each as a canvas gives them. */
export function measure(pixels: ArrayLike<number>, width: number, height: number): Tones {
  const bins = Array.from({ length: BINS }, () => ({ weight: 0, x: 0, y: 0, chroma: 0 }));
  const dark = { weight: 0, x: 0, y: 0, chroma: 0 };
  const light = new Float64Array(width * height);
  for (let i = 0; i < width * height; i++) {
    const rgb = [0, 1, 2].map((part) => pixels[i * 4 + part]! / 255) as unknown as Rgb;
    light[i] = luminance(rgb);
    const [l, c, h] = lchOf(rgb);
    const [x, y] = [Math.cos((h * Math.PI) / 180), Math.sin((h * Math.PI) / 180)];
    // Small and vivid counts more than large and dull: a sign, not the wall it hangs on.
    const add = (to: typeof dark, weight: number) => ((to.weight += weight), (to.x += x * weight), (to.y += y * weight), (to.chroma += c * weight));
    if (l > 0.25 && l < 0.97 && c > 0.03) add(bins[Math.floor((h / 360) * BINS) % BINS]!, c * c * Math.min(1, l * 1.4));
    if (l < 0.5) add(dark, c);
  }
  const hue = ({ x, y }: { x: number; y: number }) => ((Math.atan2(y, x) * 180) / Math.PI + 360) % 360;
  // With its neighbours, so that a colour on the border between two of them is not split.
  const wide = bins.map((_, at) =>
    [-1, 0, 1].map((step) => bins[(at + step + BINS) % BINS]!).reduce((sum, bin) => ({ weight: sum.weight + bin.weight, x: sum.x + bin.x, y: sum.y + bin.y, chroma: sum.chroma + bin.chroma }), { weight: 0, x: 0, y: 0, chroma: 0 }),
  );
  const best = (list: typeof wide) => list.reduce((most, bin) => (bin.weight > most.weight ? bin : most), { weight: 0, x: 0, y: 0, chroma: 0 });
  const first = best(wide);
  const colorful = first.weight / (width * height) > 0.00006;
  const mainHue = colorful ? hue(first) : dark.weight ? hue(dark) : 270;
  const away = (h: number) => Math.abs(((h - mainHue + 540) % 360) - 180);
  const second = best(wide.filter((bin) => bin.weight > first.weight * 0.12 && away(hue(bin)) > 45));
  const vivid = (bin: typeof dark) => Math.min(0.2, Math.max(0.09, bin.chroma / (bin.weight || 1)));
  const accent = colorful ? colorOf(0.78, vivid(first), mainHue) : colorOf(0.82, 0.02, mainHue);
  const accent2 = colorful && second.weight ? colorOf(0.74, vivid(second), hue(second)) : colorOf(0.7, colorful ? vivid(first) * 0.9 : 0.02, (mainHue + (colorful ? 40 : 0)) % 360);
  const baseChroma = dark.weight ? dark.chroma / dark.weight : 0;
  const base = colorOf(0.24, Math.min(0.05, baseChroma), dark.weight ? hue(dark) : mainHue);

  // As bright as a grey of the same luminance. What a blur leaves of it is the mean of a part of the picture.
  const grey = (value: number) => Math.round(encoded(value) * 1000) / 1000;
  const [columns, lines] = [Math.min(24, width), Math.min(14, height)];
  let peak = 0;
  for (let line = 0; line < lines; line++)
    for (let column = 0; column < columns; column++) {
      const [left, right, top, bottom] = [Math.floor((column * width) / columns), Math.floor(((column + 1) * width) / columns), Math.floor((line * height) / lines), Math.floor(((line + 1) * height) / lines)];
      let sum = 0;
      for (let y = top; y < bottom; y++) for (let x = left; x < right; x++) sum += light[y * width + x]!;
      peak = Math.max(peak, sum / ((right - left) * (bottom - top)));
    }
  const sorted = light.slice().sort();
  const spark = sorted[Math.floor((sorted.length - 1) * 0.985)]!;
  return { accent, accent2, base, peak: grey(peak), spark: Math.max(grey(spark), grey(peak)) };
}

/** The colours of the window, by the names of schema/theme.json. Light enough for text on every pane of Glass. */
export function colorsOf({ accent, accent2, base }: Tones): Record<string, string> {
  const [, accentChroma, hue] = lchOf(rgbOf(accent));
  const [, chroma2, hue2] = lchOf(rgbOf(accent2));
  const [, baseChroma, baseHue] = lchOf(rgbOf(base));
  const tint = Math.min(0.045, baseChroma);
  const pane = (l: number, part = 1) => colorOf(l, tint * part, baseHue);
  return {
    bg: pane(0.155, 0.7), side: pane(0.2, 0.8), surface: pane(0.26), surface2: pane(0.31), surface3: pane(0.39),
    line: "#ffffff1f", line2: "#ffffff45", cardLine: "#ffffff26", controlLine: "#ffffff21",
    text: colorOf(0.97, 0.006, baseHue), muted: colorOf(0.905, 0.016, baseHue), faint: colorOf(0.845, 0.022, baseHue),
    accent: colorOf(0.865, Math.min(0.11, accentChroma), hue), accent2: colorOf(0.78, Math.min(0.16, chroma2), hue2), accentFg: colorOf(0.2, 0.04, hue),
    solid: colorOf(0.79, Math.min(0.17, accentChroma), hue), solidHover: colorOf(0.85, Math.min(0.14, accentChroma), hue), solidText: colorOf(0.2, 0.05, hue),
  };
}

/** How the player set the glass, each 0 to 100. */
export interface Glass {
  /** From clear to frosted. */
  glass: number;
  /** Softens the picture. */
  blur: number;
  brightness: number;
}

export const usual: Glass = { glass: 25, blur: 0, brightness: 100 };

/** What the player's setting of the glass is in the terms of a theme. */
export const panesOf = ({ glass, blur, brightness }: Glass) => ({
  cardOpacity: round(0.15 + glass * 0.006),
  sidebarOpacity: round(0.2 + glass * 0.006),
  dockOpacity: round(0.2 + glass * 0.006),
  imageBlur: round(blur * 0.3),
  imageOpacity: round(0.9 * (0.25 + brightness * 0.0075)),
});
const round = (value: number) => Math.round(value * 1000) / 1000;

/** The same numbers as in styles/glass.css: what a pane does to what is behind it. */
export const PANE = { mist: 0.78, frost: 0.7, sheen: 0.07, control: 0.09, hover: 0.13 };
/** Text needs 4.5. The rest is for what a photograph has in one place and not in the mean. */
const ENOUGH = 4.75;

export interface Needs { bg: string; side: string; surface: string; text: string; muted: string; faint: string; accent: string; cardOpacity: number; sidebarOpacity: number; imageOpacity: number }

/**
 * How much of the picture may show: `page` behind a page of settings, `play` behind what is on Play, each 0 to 1 of the
 * opacity the theme gives it. A dark picture can show nearly whole; of a bright one less, so that text stays readable.
 */
export function sceneOf(tones: Pick<Tones, "peak" | "spark">, needs: Needs): { page: number; play: number } {
  const [bg, side, surface, text, muted, faint, accent] = [needs.bg, needs.side, needs.surface, needs.text, needs.muted, needs.faint, needs.accent].map(rgbOf) as Rgb[];
  const over = (top: Rgb, strength: number, below: Rgb) => below.map((v, i) => v + (top[i]! - v) * strength) as unknown as Rgb;
  const grey = (v: number): Rgb => [v, v, v];
  const fits = (part: number): boolean => {
    const behind = (light: number) => over(grey(light), needs.imageOpacity * part, bg!);
    const pane = (fill: Rgb, strength: number, dim: number) => over(text!, PANE.sheen, over(fill, strength, behind(tones.peak).map((v) => v * dim) as unknown as Rgb));
    const card = pane(surface!, needs.cardOpacity, PANE.mist);
    const pairs: [Rgb, Rgb][] = [
      [muted!, behind(tones.spark)],
      [faint!, card],
      [accent!, card],
      [muted!, over(text!, PANE.hover, card)],
      [muted!, pane(side!, needs.sidebarOpacity, PANE.frost)],
    ];
    return pairs.every(([ink, back]) => contrast(ink, back) >= ENOUGH);
  };
  const most = (low: number, high: number) => {
    if (fits(high)) return high;
    for (let i = 0; i < 10; i++) fits((low + high) / 2) ? (low = (low + high) / 2) : (high = (low + high) / 2);
    return round(low);
  };
  return { page: most(0.05, 0.6), play: most(0.05, 0.7) };
}
