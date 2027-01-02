// What the levels say about a row.
import { choiceText, t } from "../../state/i18n.ts";
import { qualityRow, type Quality, type Standing } from "../../state/quality.ts";
import { withoutStar } from "../../state/values.ts";

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** A step of a row in words: "Medium", "1.5". The game's own has no name of its own in the row. */
export const stepText = (key: string, step: string): string => (step === "default" ? t("quality.own") : capital(withoutStar(choiceText(key, step))));

/** What a row stands at. */
export const rowValue = ({ key, row, step }: Standing): string => stepText(key, row.steps[step] ?? "default");

/** The same, and whether it can go higher. */
export function standsAt(standing: Standing): string {
  const { row, step, best } = standing;
  const value = rowValue(standing);
  if (step === row.steps.length - 1) return t("quality.atTop", value);
  return step === best ? t("quality.atBest", value) : value;
}

/** Why more makes the picture of a row no better. */
export const whyEnough = ({ key, row, step, best }: Standing): string => (row.held && step <= best ? t(`quality.held.${key}`) : "");

/** A row's name without what it has in brackets. */
export const shortName = (key: string): string => t(`lbl.${key}`).replace(/\s*\([^)]*\)$/, "");

/** First that the level is whole, which is what a player wants to know. That a row could go higher is no fault of it. */
export function wholeText({ level: name, own, rows }: Quality): string {
  const level = t(`quality.${name}`);
  if (own.length === 1) return t("quality.ownOne", level);
  if (own.length > 1) return t("quality.ownMany", level, own.length);
  return t(rows.some(({ why }) => why) ? "quality.setCard" : "quality.set", level);
}

/** What the console has in a row, and what the row costs where somebody has measured it. */
export function facts(key: string): { console: string; costs: string } | undefined {
  const row = qualityRow(key);
  if (!row) return undefined;
  return { console: row.console ? stepText(key, row.console) : t("quality.consoleOwn"), costs: row.costs && t(`quality.cost.${row.costs}`) };
}
