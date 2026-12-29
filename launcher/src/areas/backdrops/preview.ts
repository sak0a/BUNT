// Stand-ins for what src-tauri/src/backdrops does with files.
import type { Text } from "../../state/i18n.ts";
import { usual } from "../../theme/palette.ts";
import type { PreviewArea, World } from "../preview.ts";
import { photos, type Backdrops, type OwnPicture } from "./facts.ts";
import { bundled, thumbOf } from "./scene.ts";

const refuse = (key: string, ...args: string[]) => ({ kind: "failed", lines: [{ key, args } satisfies Text] });
const start = (): Backdrops => ({ ...usual, picked: bundled.id, colors: null, saved: [bundled.id], own: [] });
let now = start();
const pictures = new Map<string, string>();
let asked = 0;

const addressOf = (blob: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });

/** The whole picture where the page may load it, the small one where the content security policy forbids that. */
async function load(id: string, url: string): Promise<string> {
  const get = async (address: string) => {
    const answer = await fetch(address);
    if (!answer.ok) throw refuse("backdrops.offline");
    return addressOf(await answer.blob());
  };
  return get(url).catch(() => get(thumbOf(id)).catch(() => Promise.reject(refuse("backdrops.offline"))));
}

function tell(world: World, change: Partial<Backdrops>): void {
  now = { ...now, ...change };
  const picture = pictures.get(now.picked);
  world.fact("backdrop", (picture && { id: now.picked, picture }) as { id: string; picture: string });
  world.fact("backdrops", now);
}

/** A file from the disk, as the launcher's own dialog gives it. */
const file = () =>
  new Promise<File | undefined>((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/png,image/jpeg,image/webp";
    input.addEventListener("change", () => resolve(input.files?.[0]));
    input.addEventListener("cancel", () => resolve(undefined));
    input.click();
  });

function add(world: World, name: string, picture: string): string {
  if (!/^data:image\/(png|jpeg|webp);/.test(picture)) throw refuse("backdrops.other");
  const id = `own-${String(++asked).padStart(16, "0")}`;
  pictures.set(id, picture);
  tell(world, { picked: id, own: [...now.own, { id, name, look: null }] });
  return id;
}

export const preview: PreviewArea = {
  facts: { backdrops: now },
  actions: {
    pick: async ({ id }: { id: string }, world) => {
      const mine = ++asked;
      const photo = photos.find((one) => one.id === id);
      if (photo && photo !== bundled && !pictures.has(id)) pictures.set(id, await load(id, photo.url));
      const saved = photo && !now.saved.includes(id) ? [...now.saved, id] : now.saved;
      tell(world, mine === asked ? { picked: id, saved } : { saved });
      return null;
    },
    file: async (_: null, world) => {
      const picked = await file();
      return picked ? add(world, picked.name.replace(/\.\w+$/, ""), await addressOf(picked)) : null;
    },
    link: async ({ url }: { url: string }, world) => {
      const answer = await fetch(url).catch(() => Promise.reject(refuse("backdrops.offline")));
      return add(world, new URL(url).hostname, await addressOf(await answer.blob()));
    },
    set: (change: Partial<Backdrops>, world) => (tell(world, change), null),
    reset: (_: null, world) => (tell(world, { ...start(), own: now.own, saved: now.saved }), null),
    describe: ({ id, look }: { id: string; look: OwnPicture["look"] }, world) => (tell(world, { own: now.own.map((one) => (one.id === id ? { ...one, look } : one)) }), null),
    remove: ({ id }: { id: string }, world) => (tell(world, { own: now.own.filter((one) => one.id !== id), picked: now.picked === id ? bundled.id : now.picked }), null),
    page: () => null,
  },
};
