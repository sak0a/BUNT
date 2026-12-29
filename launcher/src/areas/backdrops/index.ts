// The picture behind the window. The Rust side is src-tauri/src/backdrops.
import type { Area } from "../area.ts";
import { startDescribing } from "./describe.ts";
import { backgroundGallery } from "./gallery.ts";

export const area: Area = {
  above: { Customization: [backgroundGallery] },
  start: startDescribing,
};
