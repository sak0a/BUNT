// Console match: what differs from it while it is on. It is one choice, and nothing else counts then.
import type { ConsoleMatch } from "../areas/play/facts.ts";
import { t } from "./i18n.ts";

/** The settings that differ while it is on, and nothing while it is not: `$script:matchGaps`. */
export const matchGaps = (match: ConsoleMatch | undefined): readonly string[] | undefined =>
  match && (match.saved === "yes" || !match.differ.length) ? match.differ : undefined;

/** "Console match, 2 settings changed": `Get-MatchChanged`. */
export const matchChanged = (count: number): string => (count === 1 ? t("match.changedOne") : t("match.changedMany", count));

const NAMED = 4;
/** `Get-GapNames`. */
export function gapNames(keys: readonly string[]): string {
  const names = keys.slice(0, NAMED).map((key) => t(`lbl.${key}`).replace(/\s*\(.*\)$/, "")).join(", ");
  return keys.length > NAMED ? `${names} ${t("quality.more", keys.length - NAMED)}` : names;
}

/** The line in the bar at the bottom. What was changed in it says more than the level: `Get-MatchHead`. */
export function matchHead(headline: string, match: ConsoleMatch | undefined): string {
  const gaps = matchGaps(match);
  if (!gaps?.length) return headline;
  return [matchChanged(gaps.length), ...headline.split(" · ").slice(1)].join(" · ");
}
