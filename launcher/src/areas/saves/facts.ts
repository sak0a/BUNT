// The Rust side is src-tauri/src/saves/home.rs.
import type { Text } from "../../state/i18n.ts";

declare module "../../state/facts.ts" {
  interface Facts {
    /** Jaxe's folder has saves of the active save profile that BUNT does not have, and the player has not answered yet. */
    newerSaves: Text;
  }
}
