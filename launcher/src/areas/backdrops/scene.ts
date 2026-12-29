// Which picture is behind the window, and what the player's choices for it are at this moment: also while a picture is
// still on its way, and while a slider moves.
import type { App } from "../../app.ts";
import type { FactStore, Known } from "../../state/facts.ts";
import { usual, type Glass } from "../../theme/palette.ts";
import type { Picture } from "../../theme/backdrop.ts";
import type { Scene } from "../../theme/theme.ts";
import { photos, type Backdrops } from "./facts.ts";

export const bundled = photos[0]!;
const none: Backdrops = { ...usual, picked: bundled.id, colors: null, saved: [bundled.id], own: [] };

/** The small copy of a photograph, which is in the launcher. */
export const thumbOf = (id: string): string => new URL(`../../assets/backgrounds/${id}.webp`, import.meta.url).href;
const whole = new URL("../../assets/ocean-drive.webp", import.meta.url).href;

/** The picture that was picked last and is not there yet. */
let coming: string | undefined;
/** What a slider is at. */
let moved: Partial<Glass> | undefined;
const listeners = new Set<() => void>();

export const tell = () => listeners.forEach((run) => run());

/** Runs when something here changed that no fact says yet. */
export function whenChanged(run: () => void): () => void {
  listeners.add(run);
  return () => listeners.delete(run);
}

export const known = ({ backdrops = none }: Known): Backdrops => (moved ? { ...backdrops, ...moved } : backdrops);
export const isComing = (id: string): boolean => coming === id;
export const pickedNow = (facts: Known): string => coming ?? known(facts).picked;

/** Until the player says otherwise, a theme they picked before keeps its colours. */
export const colorsNow = (facts: Known, theme: string): "picture" | "theme" => known(facts).colors ?? (theme.toLowerCase() === "red" ? "picture" : "theme");

export function sceneNow(facts: Known, theme: string): { scene: Scene; picture: Picture } {
  const now = known(facts);
  const id = pickedNow(facts);
  const own = now.own.find((one) => one.id === id);
  const photo = photos.find((one) => one.id === id) ?? bundled;
  const { backdrop } = facts;
  const small = own ? own.look?.thumb : thumbOf(photo.id);
  const at = own ? [50, 50] : photo.at;
  const picture: Picture =
    !own && photo === bundled ? { key: bundled.id, src: whole, at } : backdrop?.id === id ? { key: id, src: backdrop.picture, at } : { key: `${id} small`, src: small, at, soft: true };
  const { glass, blur, brightness } = now;
  return { scene: { tones: own ? own.look?.tones : photo.tones, colors: colorsNow(facts, theme) === "picture", glass, blur, brightness }, picture };
}

/** Shows the picture at once, small and soft while it is downloaded. The one before comes back when that fails. */
export async function pick(app: App, id: string): Promise<void> {
  if (id === pickedNow(app.facts.known)) return;
  coming = id;
  tell();
  const done = await app.run("backdrops.pick", { id });
  // The fact can arrive after the answer. `followPick` ends it then.
  if (coming === id && (done === undefined || known(app.facts.known).picked === id)) {
    coming = undefined;
    tell();
  }
}

export function followPick(facts: FactStore): () => void {
  return facts.subscribe((name) => {
    if (name === "backdrops" && coming !== undefined && facts.known.backdrops?.picked === coming) {
      coming = undefined;
      tell();
    }
  });
}

/** While a slider moves. */
export function move(change: Partial<Glass>): void {
  moved = { ...moved, ...change };
  tell();
}

/** Keeps what the sliders are at. */
export async function settle(app: App): Promise<void> {
  const change = moved;
  if (!change) return;
  await app.run("backdrops.set", change);
  if (moved !== change) return;
  moved = undefined;
  tell();
}
