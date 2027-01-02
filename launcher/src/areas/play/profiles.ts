// The card for the graphics card in a layout of the player's own, where the list of profiles was.
import type { App } from "../../app.ts";
import { h } from "../../dom.ts";
import { settingRow, type View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import { rows } from "../../state/schema.ts";
import { cardName, smallCard, unknownCard } from "./card.ts";

/** What it is, a choice only for an unknown one, and what older and smaller cards need. */
export function cardSection(app: App): View {
  const legacy = settingRow(app, rows.get("LegacyGpu")!.row);
  const older = h("div", { class: "card rows play-older" }, legacy.element);
  const views = [cardName(app), unknownCard(app), smallCard(app, true), legacy];
  return {
    element: h("section", { class: "section" }, h("div", { class: "play-head" }, h("h2", { class: "eyebrow" }, t("quality.graphicsCard")), views[0]!.element), views[1]!.element, views[2]!.element, older),
    sync() {
      for (const view of views) view.sync();
      older.hidden = legacy.element.hidden;
    },
    close: () => legacy.close?.(),
  };
}
