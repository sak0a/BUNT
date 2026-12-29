import raw from "../../../schema/backgrounds.json" with { type: "json" };
import type { Glass, Tones } from "../../theme/palette.ts";

/** A photograph of the launcher's. */
export interface Photo {
  id: string;
  name: string;
  by: string;
  page: string;
  url: string;
  /** The part that stays in view, in percent from the left and from the top. */
  at: number[];
  tones: Tones;
}

export const photos: readonly Photo[] = raw.pictures;

/** A picture of the player's. */
export interface OwnPicture {
  id: string;
  name: string;
  /** Not there until this window has drawn it small. */
  look: { thumb: string; tones: Tones } | null;
}

export interface Backdrops extends Glass {
  picked: string;
  /** Null until the player chooses. */
  colors: "picture" | "theme" | null;
  /** The photographs that need no download any more. */
  saved: string[];
  own: OwnPicture[];
}

declare module "../../state/facts.ts" {
  interface Facts {
    backdrops: Backdrops;
    /** The picture that is picked, as a `data:` address. None for the one that comes with the launcher. */
    backdrop: { id: string; picture: string };
  }
}
