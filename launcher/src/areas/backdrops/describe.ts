// A picture of the player's gets its small copy and its colours here, as only the window can draw.
import type { App } from "../../app.ts";
import { t } from "../../state/i18n.ts";
import { measure, type Tones } from "../../theme/palette.ts";

/** The size of src/assets/backgrounds, and that of the copy to measure. */
const SMALL = [400, 250] as const;
const TINY = [192, 120] as const;

export async function describe(src: string): Promise<{ thumb: string; tones: Tones }> {
  const image = new Image();
  image.src = src;
  await image.decode();
  const canvas = document.createElement("canvas");
  const paint = canvas.getContext("2d", { willReadFrequently: true })!;
  const draw = ([width, height]: readonly [number, number]) => {
    [canvas.width, canvas.height] = [width, height];
    paint.imageSmoothingQuality = "high";
    // What a picture lets through is as dark as the window.
    paint.fillStyle = "#000";
    paint.fillRect(0, 0, width, height);
    const scale = Math.max(width / image.naturalWidth, height / image.naturalHeight);
    const [w, h] = [image.naturalWidth * scale, image.naturalHeight * scale];
    paint.drawImage(image, (width - w) / 2, (height - h) / 2, w, h);
  };
  draw(TINY);
  const tones = measure(paint.getImageData(0, 0, ...TINY).data, ...TINY);
  draw(SMALL);
  return { thumb: canvas.toDataURL("image/jpeg", 0.8), tones };
}

/** Describes the picture that is on when nobody has yet. */
export function startDescribing(app: App, signal: AbortSignal): void {
  const tried = new Set<string>();
  const look = async () => {
    const { backdrops, backdrop } = app.facts.known;
    const own = backdrops?.own.find(({ id }) => id === backdrop?.id);
    if (!backdrop || !own || own.look || tried.has(own.id)) return;
    tried.add(own.id);
    try {
      await app.run("backdrops.describe", { id: own.id, look: await describe(backdrop.picture) });
    } catch (error) {
      console.error(error);
      app.toast(t("backdrops.other"), "E7BA");
    }
  };
  signal.addEventListener("abort", app.facts.subscribe((name) => name.startsWith("backdrop") && void look()));
  void look();
}
