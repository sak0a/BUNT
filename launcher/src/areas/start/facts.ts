// The Rust side is src-tauri/src/start.
import type { Text } from "../../state/i18n.ts";

export interface Game {
  /** Whether the game folder is chosen and has the game. */
  folder: "ok" | "none" | "missing";
  running: boolean;
  /** When it started, in milliseconds since 1970. */
  since: number | null;
}

declare module "../../state/facts.ts" {
  interface Facts {
    game: Game;
    /** The switches set under both of their names, of which one does not count. */
    unheardSwitches: Text;
  }
}
