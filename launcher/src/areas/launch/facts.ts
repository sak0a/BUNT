// The Rust side is src-tauri/src/launch.

/** The next launch with the settings as they are. */
export interface Launch {
  /** In English, as the log has it: "what  |  how". */
  summary: string;
  /** What a player compares with others, with " · " between: level, size, upscaler, frame rate. */
  headline: string;
  /** What the launcher sets with every choice at its default, by the switches of the guide. One it leaves out is missing. */
  stock: Readonly<Record<string, string>>;
  /** The same with the choices as they are. */
  active: Readonly<Record<string, string>>;
  /** The switches of the guide that are about this graphics card. */
  hardware: readonly string[];
  /**
   * What the choice "Profile" stands for now, whatever is picked, by the row's key: one of its choices, or a value between
   * them ("75%"). "game": the game keeps its own, and the launcher does not know it. "reported" and "spatial": the engine
   * does a part of what the row's On does.
   */
  profile: Readonly<Record<string, string>>;
  /** The parts of *Hardware support* that it uses: "ram" for `PackRam`. */
  support: readonly string[];
  /** The profile gives an NVIDIA card with 4 GB its own lighter detail. */
  nvidia4Gb: boolean;
}

declare module "../../state/facts.ts" {
  interface Facts {
    launch: Launch;
  }
}
