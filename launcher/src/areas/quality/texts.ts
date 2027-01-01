// What the levels say about a row.
import { choiceText, t } from "../../state/i18n.ts";
import { qualityRow, type Standing } from "../../state/quality.ts";
import { withoutStar } from "../../state/values.ts";

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** A step of a row in words: "Medium", "1.5". The game's own has no name of its own in the row. */
export const stepText = (key: string, step: string): string => (step === "default" ? t("quality.own") : capital(withoutStar(choiceText(key, step))));

/** What a row stands at. */
export const rowValue = ({ key, row, step }: Standing): string => stepText(key, row.steps[step] ?? "default");

/** A row's name without what it has in brackets. */
export const shortName = (key: string): string => t(`lbl.${key}`).replace(/\s*\([^)]*\)$/, "");

/** What the console has in a row, and what the row costs where somebody has measured it. */
export function facts(key: string): { console: string; costs: string } | undefined {
  const row = qualityRow(key);
  if (!row) return undefined;
  return { console: row.console ? stepText(key, row.console) : t("quality.consoleOwn"), costs: row.costs && t(`quality.cost.${row.costs}`) };
}
