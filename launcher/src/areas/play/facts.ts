// The Rust side is src-tauri/src/play.

export interface GameFolder {
  /** `none`: no folder is saved and none was found beside the launcher. `missing`: the game cannot be read in it. */
  state: "ok" | "none" | "missing";
  path: string;
  exe: string;
  /** The title ID. */
  id: string;
}

/** "Auto" is the card for a series that is known but has no profile of its own. */
export type Series = "RX 9000" | "RX 7000" | "RX 6000" | "RX 5000" | "Auto" | "Other";

export interface PlayProfile {
  /** The card in use. "Auto" in jaxe.ini follows the PC. */
  picked: Series;
  /** The one for this PC, null when its graphics card is unknown. With one no other can be picked. */
  own: Series | null;
  /** This PC's series, "RTX 40", and its card without the maker's name, "RTX 4070". */
  family: string | null;
  model: string | null;
  /** The profile for any card is in use, although this PC has its own. */
  generic: boolean;
  /** An RX 400 or 500. */
  polaris: boolean;
  /** The choices for older graphics cards are of use here. */
  legacy: boolean;
  /** The profile gives this PC lighter detail. */
  low: boolean;
  /** It has less than 8 GB of video memory. */
  small: boolean;
}

/** Bytes. */
export interface CacheSizes {
  shaders: number;
  pipelines: number;
  dstorage: number;
  other: number;
}

export interface PlayStatus {
  /** False while the cache is being measured. */
  measured: boolean;
  /** Null when it is not known. */
  cache: CacheSizes | null;
  /** Active files in mods\ and active scripts of the mod menu. */
  dll: number;
  luau: number;
  modsOff: boolean;
  menuOff: boolean;
  /** The save profile in use, null for the default one. */
  saves: string | null;
  /** The game never ran here, and its shaders can be prepared before it does. */
  newShaders: boolean;
}

/** One of the five saved setups. */
export interface Setup {
  full: boolean;
  name: string | null;
  /** Local time, "2026-12-24T18:30:00". */
  saved: string | null;
  profile: string;
  /** Level, size, upscaler and frame rate, with " · " between. */
  line: string;
}

export interface Session {
  /** Local time, "2026-12-24T18:30:00". */
  when: string;
  minutes: number;
  avg: number;
  peak?: number;
  samples?: number[];
  /** Null without enough busy places. */
  busy: number | null;
  freezes: number;
  /** Frames of 100 ms and more. Null from an engine that does not count them. */
  hitches: number | null;
}

/** Console match: the game as the Xbox Series X has it, to compare results. */
export interface ConsoleMatch {
  /** The player's own settings from before it: none, kept, or there and not to be read. */
  saved: "no" | "yes" | "broken";
  /** The settings that are not as it has them. None at all: it is on. */
  differ: readonly string[];
}

declare module "../../state/facts.ts" {
  interface Facts {
    consoleMatch: ConsoleMatch;
    gameFolder: GameFolder;
    playProfile: PlayProfile;
    playStatus: PlayStatus;
    setups: Setup[];
    lastSession: { session: Session | null };
  }
}
