// The choice that is saved as "Profile": the quality level or the launcher picks the value. Which of them, and what that
// is now, so that nobody has to guess.
import type { Launch } from "../areas/launch/facts.ts";
import { choiceText, profileWord, t } from "./i18n.ts";
import { schema, type Row } from "./schema.ts";
import { same, type Values } from "./values.ts";

export const PROFILE = "Profile";

/** Values that are none of the row's choices, with their texts. The last two do more than Off and less than On. */
const notChoices: Readonly<Record<string, string>> = { game: "profile.game", reported: "profile.reported", spatial: "profile.spatial" };

export interface Stands {
  /** Who picks: "By level", or "Auto" where it is the launcher for this PC. */
  label: string;
  /** The row's choice it is the same as. Undefined when none is. */
  value: string | undefined;
  /** "" while it is not known. */
  text: string;
}

export function standsFor({ key, choices }: Row, launch: Launch | undefined, values: Values): Stands | undefined {
  if (!choices.includes(PROFILE)) return undefined;
  const label = profileWord(key, schema.quality.levels.some((level) => same(level, values.Quality ?? "")));
  const own = launch?.profile[key];
  if (own === undefined) return { label, value: undefined, text: "" };
  if (own in notChoices) return { label, value: undefined, text: t(notChoices[own]!) };
  if (choices.includes(own)) return { label, value: own, text: choiceText(key, own) };
  // The game has more steps of quality than the row.
  return { label, value: undefined, text: choices.includes("high") ? t("profile.level", own) : own };
}

/** A choice in a line of text: "By level: Medium". A text is too long for it. */
export const choiceWith = (key: string, value: string, stands: Stands | undefined): string => {
  if (value !== PROFILE || !stands) return choiceText(key, value);
  return stands.value ? `${stands.label}: ${stands.text}` : stands.label;
};
