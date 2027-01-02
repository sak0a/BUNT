// What the launcher knows about its settings. schema/settings.json is made from release/jaxe.ps1 by `pnpm sync`.
// The Rust side reads the same file.
import settings from "../../schema/settings.json" with { type: "json" };
import placed from "../../schema/window.json" with { type: "json" };

export type Kind = "toggle" | "seg" | "combo" | "slider" | "swatch" | "text";

export interface Row {
  key: string;
  kind: Kind;
  /** The value "Back to default" gives. */
  base: string;
  choices: readonly string[];
}

export interface Section {
  title: string;
  /** The part of its page it belongs to. Only Graphics has parts. */
  part?: string;
  rows: readonly Row[];
}

export interface Page {
  key: string;
  icon: string;
  settings: boolean;
  /** The sidebar heading above this page, a text key. */
  heading?: string;
  sections: Section[];
}

export interface Theme {
  name: string;
  colors: Record<string, string>;
}

interface Schema {
  defaults: [string, string][];
  ultrawide: string[];
  themes: Theme[];
  languages: { name: string; label: string; code: string }[];
  pages: Page[];
  tools: { group: string; icon: string; name: string }[];
  /** A fix sets switches (name, value) or settings (key, value with the fix, value without it). */
  fixes: { key: string; icon: string; switches: [string, string][]; settings: [string, string, string][] }[];
  keybinds: { title: string; keyWidth: number; keys: [string, string][] }[];
  /** `generations`: the graphics cards for which the guide lists the switch, missing when it is for all. */
  switches: { name: string; example: string; unset: string; generations?: string[] }[];
  quality: { levels: string[]; rows: QualityRow[] };
  /** Settings without a row, for they do nothing. */
  unread: string[];
  /** Console match: what it sets. */
  consoleMatch: [string, string][];
}

/** A row that the quality levels set, `$QualityRows`. */
export interface QualityRow {
  key: string;
  /** What each level picks. `default` leaves it to the game. */
  picks: readonly string[];
  /** What the game sets itself on a Series X. "" where its file has no word for it. */
  console: string;
  /** "" until somebody has measured it. */
  costs: "" | "none" | "little" | "much" | "memory";
  /** Ultra waits at High's value until somebody has looked at it on a PC. */
  held: boolean;
  /** From the least to the most. */
  steps: readonly string[];
}

// Keep the generated schema shared with Rust intact. schema/window.json says where the window has the rows.
export const schema = structuredClone(settings) as unknown as Schema;
const systemIndex = schema.pages.findIndex(({ key }) => key === "System");
schema.pages.find(({ key }) => key === "Mods")!.heading = "nav.grpManagement";
const support = schema.pages.find(({ key }) => key === "Tools")!;
delete support.heading;
support.icon = "E9CE";
schema.pages.splice(systemIndex, 0,
  { key: "Saves", icon: "E74E", settings: false, sections: [] },
  { key: "Shaders", icon: "E7B8", settings: false, sections: [] },
  { key: "Customization", icon: "E790", settings: true, heading: "nav.grpMore", sections: [] },
);

function arrange({ pages, gone }: { pages: { key: string; sections: { title: string; part?: string; rows?: string[] }[] }[]; gone: string[] }) {
  const sections = schema.pages.flatMap((page) => page.sections);
  // Nothing for a row that is not there any more: $UnreadRows in jaxe.ps1.
  const take = (key: string): Row[] => {
    const from = sections.find(({ rows }) => rows.some((row) => row.key === key));
    const row = from?.rows.find((row) => row.key === key);
    if (!from || !row) return [];
    from.rows = from.rows.filter((entry) => entry !== row);
    return [row];
  };
  for (const { key, sections: wanted } of pages) {
    const page = schema.pages.find((page) => page.key === key)!;
    const before = page.sections;
    page.sections = wanted.map(({ title, part, rows }) => ({
      title,
      ...(part && { part }),
      rows: rows ? rows.flatMap(take) : before.find((section) => section.title === title)!.rows,
    }));
    // A row nobody placed yet must not get lost: it stays at the end.
    page.sections.push(...before.filter((section) => section.rows.length > 0 && !page.sections.some(({ rows }) => rows === section.rows)));
  }
  const graphics = schema.pages.find(({ key }) => key === "Graphics")!;
  const rest = schema.pages.filter(({ key }) => gone.includes(key)).flatMap((page) => page.sections).filter(({ rows }) => rows.length > 0);
  graphics.sections.push(...rest.map((section) => ({ ...section, part: "Expert" })));
  schema.pages = schema.pages.filter(({ key }) => !gone.includes(key));
}
arrange(placed);

export const defaults: Readonly<Record<string, string>> = Object.fromEntries(schema.defaults);

export interface Placed {
  row: Row;
  section: Section;
  page: Page;
}

/** Every setting with a row, by key, in display order. */
export const rows: ReadonlyMap<string, Placed> = new Map(
  schema.pages.flatMap((page) => page.sections.flatMap((section) => section.rows.map((row) => [row.key, { row, section, page }] as const))),
);
