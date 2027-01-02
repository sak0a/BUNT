// The graphics card. One that is known is found and has nothing to pick: one quiet line names it. Only an unknown one gets
// a row, in which the player says which series it is closest to.
import type { App } from "../../app.ts";
import { combo } from "../../controls/combo.ts";
import { ask } from "../../controls/dialog.ts";
import { button } from "../../controls/button.ts";
import { h, newId } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import { note } from "../../pages/parts.ts";
import type { View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import type { Values } from "../../state/values.ts";
import type { Series } from "./facts.ts";
import { done } from "./reply.ts";
import { cardLine } from "./texts.ts";

const series: readonly Series[] = ["Other", "RX 9000", "RX 7000", "RX 6000"];

/** The settings of the button for cards with little memory. */
export function smallCardChanges({ FrameRate }: Values): Record<string, string> {
  return { Console: "Series S", FrameGen: "Off", AmdNrFgMode: "Off", ...(FrameRate === "30 game, 60 shown" && { FrameRate: "30" }) };
}

/** The line that names the card. */
export function cardName(app: App): View {
  const element = h("p", { class: "quality-card" });
  return {
    element,
    sync() {
      const { playProfile, hardware } = app.facts.known;
      const told = cardLine(playProfile, hardware?.gpu);
      element.hidden = !told;
      element.classList.toggle("warn", told?.warn ?? false);
      element.replaceChildren(...(told ? [icon(told.warn ? "E7BA" : "E73E", 14), told.text] : []));
    },
  };
}

/** Which card an unknown one is like. Hidden for every other. */
export function unknownCard(app: App): View {
  const [label, about] = [newId("label"), newId("hint")];
  const input = combo({
    key: "GraphicsCard",
    choices: series,
    labelledBy: label,
    describedBy: about,
    deliberate: true,
    pick: async (choice) => {
      // Picking sets the automatic rows back.
      if (!await ask(t("home.confirmProfile", choice))) return;
      if (await done(app.run("play.profile", { series: choice }))) app.toast(t("ui.profPicked", choice));
    },
  });
  const element = h(
    "section",
    { class: "section" },
    h(
      "div",
      { class: "card rows" },
      h(
        "div",
        { class: "row", attrs: { "data-key": "GraphicsCard" } },
        h("div", { class: "row-text" }, h("div", { class: "row-name" }, h("span", { attrs: { id: label } }, t("quality.graphicsCard"))), h("p", { class: "row-hint whole", attrs: { id: about } }, t("quality.pickCard"))),
        h("div", { class: "row-control" }, input.element),
      ),
    ),
  );
  return {
    element,
    sync() {
      const { playProfile } = app.facts.known;
      element.hidden = !playProfile || !!playProfile.own;
      if (element.hidden) return;
      input.show(playProfile!.picked, series, undefined);
      input.enable(app.settings.editable);
    },
  };
}

/** For a card with little memory: what that means, and the smaller console in one press. */
export function smallCard(app: App, always = false): View {
  const remark = h("span");
  const small = button({ text: t("ui.seriesSNoFg"), click: () => app.edit(smallCardChanges(app.settings.values)) });
  const element = h("div", { class: "card panel play-low" }, note(remark), small);
  return {
    element,
    sync() {
      const { playProfile: profile } = app.facts.known;
      const { values, editable } = app.settings;
      const isDone = Object.entries(smallCardChanges(values)).every(([key, value]) => values[key] === value);
      element.hidden = !profile?.low || (!always && (!profile.small || isDone));
      remark.textContent = t(profile?.small ? "ui.smallCard" : "ui.profLowNote");
      small.hidden = !profile?.small || isDone;
      small.disabled = !editable;
    },
  };
}
