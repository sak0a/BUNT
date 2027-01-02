// The quality levels: how far each row of the picture goes, which level a setup comes closest to, and why a row stays
// below its maximum. The table is `quality` in schema/settings.json.
import { PROFILE } from "./profile.ts";
import type { World } from "./rules.ts";
import { rows, schema, type QualityRow } from "./schema.ts";
import { picked, same, shown, withoutStar, type Changes, type Values } from "./values.ts";

export const AUTO = "Auto";
/** From the least to the most. */
export const levels: readonly string[] = schema.quality.levels;
export const tableRows: readonly QualityRow[] = schema.quality.rows;
const table = new Map(tableRows.map((row) => [row.key, row]));
export const qualityRow = (key: string): QualityRow | undefined => table.get(key);

/** What a level picks for a row. Ultra stays at High's value where the last step makes the picture no better. */
export const pickOf = ({ picks, held }: QualityRow, level: number): string => picks[held && level === picks.length - 1 ? level - 1 : level]!;

export const levelOf = (values: Values): string => levels.find((level) => same(level, values.Quality ?? "")) ?? AUTO;

/** Where a value stands among the row's steps. The game's own is what a Series X has, or above all steps. */
export function stepOf(row: QualityRow, value: string): number {
  const plain = withoutStar(value);
  const own = same(plain, "default") && row.console ? row.console : plain;
  const at = row.steps.findIndex((step) => same(step, own) || (own !== "" && !Number.isNaN(Number(own)) && Number(step) === Number(own)));
  // Volumetrics: the game's own has no name in the row.
  return at < 0 ? row.steps.findIndex((step) => step === "default") : at;
}

/** Up to where a row makes the picture better: its last step, or the one where Ultra stays on purpose. */
const bestOf = (row: QualityRow): number => (row.held ? stepOf(row, pickOf(row, levels.length - 1)) : row.steps.length - 1);

/** Why a row is lower than the level asks for: a text key. */
export type Why = "quality.why.flicker" | "quality.why.noRays" | "quality.why.oldEngine";

export interface Standing {
  key: string;
  row: QualityRow;
  /** Where it stands among the row's steps, and the one up to which the picture gets better. */
  step: number;
  best: number;
  /** The player picked it, and it is something else than the level's. */
  own: boolean;
  /** What keeps it down. Not the player's own pick. */
  why?: Why;
  /** Ultra leaves it there on purpose. */
  stays: boolean;
}

const rays = new Set(["D_rt_directional_shadows", "D_rt_dynamic_shadows"]);
const fullSize = new Set(["D_reflection_quality", "D_full_size_water"]);

/** What the row Ray tracing sets this one to, whatever the level or the player picked here. The saved pick stays for later. */
export const setByRays = (key: string, { values, facts }: World): string | undefined =>
  key === "D_rt_directional_shadows" && ["ps5 pro", "finest"].includes((values.RayLevel ?? "").toLowerCase()) && facts.engine?.old === false ? "high" : undefined;

function heldBy(row: QualityRow, wanted: number, step: number, top: boolean, { facts }: World): Why | undefined {
  if (row.key === "D_directional_shadow_quality" && step < wanted && /^RDNA[23]/.test(facts.hardware?.generation ?? "")) return "quality.why.flicker";
  if (rays.has(row.key) && same(facts.launch?.active.JAXE_RT ?? "", "off")) return "quality.why.noRays";
  if (top && fullSize.has(row.key) && facts.engine?.old) return "quality.why.oldEngine";
  return undefined;
}

/**
 * Test-OwnRow: whether the player has a pick of their own in a row, one that is not what the level picks anyway. On Auto
 * every pick is, apart from those of the rows that are the same on every level.
 */
export function isOwn(row: QualityRow, values: Values): boolean {
  const { base } = rows.get(row.key)!.row;
  const value = shown(rows.get(row.key)!.row, values);
  if (same(value, base)) return false;
  const level = levels.indexOf(levelOf(values));
  const usual = level >= 0 ? pickOf(row, level) : row.key.startsWith("D_") ? undefined : pickOf(row, 2);
  return usual === undefined || stepOf(row, usual) !== stepOf(row, value);
}

/** How a row stands now: with the player's pick, or with what the level or the card's profile picks. */
export function standing(row: QualityRow, world: World): Standing {
  const placed = rows.get(row.key)!.row;
  const level = levels.indexOf(levelOf(world.values));
  const set = setByRays(row.key, world);
  if (set) return { key: row.key, row, step: stepOf(row, set), best: bestOf(row), own: false, stays: false };
  const pick = shown(placed, world.values);
  const wanted = level >= 0 ? stepOf(row, pickOf(row, level)) : undefined;
  const profile = world.facts.launch?.profile[row.key];
  const follows = same(pick, placed.base);
  const auto = () => (profile !== undefined ? stepOf(row, profile) : (wanted ?? stepOf(row, "default")));
  // A row without the choice Profile has the same value on every level.
  const due = same(placed.base, PROFILE) ? auto() : stepOf(row, placed.base);
  const step = follows ? due : stepOf(row, pick);
  const own = isOwn(row, world.values);
  const top = level === levels.length - 1;
  const best = bestOf(row);
  const why = own ? undefined : heldBy(row, wanted ?? step, step, top, world);
  // Above the best step nothing stays lower: the PS5 Pro has traced sun shadows on High by itself.
  return { key: row.key, row, step, best, own, stays: top && row.held && step <= best && !own && !why, ...(why && { why }) };
}

export interface Quality {
  /** Auto or one of the levels. */
  level: string;
  /** The rows with a pick of the player's own. */
  own: readonly Standing[];
  rows: readonly Standing[];
  /** How many are as high as they make the picture better. */
  top: number;
  /** With Auto: the level this comes closest to. */
  closest?: string;
}

/** The level whose picks are the least steps away, the lower one of two. */
function closest(standings: readonly Standing[]): string {
  const away = levels.map((_, level) => standings.reduce((sum, { row, step }) => sum + Math.abs(step - stepOf(row, pickOf(row, level))) / (row.steps.length - 1), 0));
  return levels[away.indexOf(Math.min(...away))]!;
}

export function quality(world: World): Quality {
  const standings = tableRows.map((row) => standing(row, world));
  const level = levelOf(world.values);
  return {
    level,
    rows: standings,
    own: standings.filter(({ own }) => own),
    top: standings.filter(({ step, best }) => step >= best).length,
    ...(level === AUTO && { closest: closest(standings) }),
  };
}

/** What picking a level saves: the level, and its rows back on it. Nothing else. */
export const levelChanges = (level: string): Changes => picked(rows.get("Quality")!.row, level, {});
