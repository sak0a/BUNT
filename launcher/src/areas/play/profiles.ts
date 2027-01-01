// The profile: a card for each series of graphics cards, the one of this PC marked, and a remark when it means lighter
// detail. Under them the choices for older cards.
import type { App } from "../../app.ts";
import { ask } from "../../controls/dialog.ts";
import { button } from "../../controls/button.ts";
import { h, newId } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import { chip, note } from "../../pages/parts.ts";
import { settingRow, type View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import { rows } from "../../state/schema.ts";
import type { Values } from "../../state/values.ts";
import type { Series } from "./facts.ts";
import { done } from "./reply.ts";
import { cardHint, cardState, cardText } from "./texts.ts";

const cards: { series: Series; text: string }[] = [
  { series: "RX 9000", text: "play.prof.RX 9000" },
  { series: "RX 7000", text: "play.prof.RX 7000" },
  { series: "RX 6000", text: "play.prof.RX 6000" },
  { series: "RX 5000", text: "play.prof.RX 5000" },
  { series: "Auto", text: "play.prof.Auto" },
  { series: "Other", text: "play.prof.Other" },
];

/** The settings of the button for cards with little memory. */
export function smallCardChanges({ FrameRate }: Values): Record<string, string> {
  return { Console: "Series S", FrameGen: "Off", AmdNrFgMode: "Off", ...(FrameRate === "30 game, 60 shown" && { FrameRate: "30" }) };
}

function profileCard(app: App, card: (typeof cards)[number]): View {
  const { series } = card;
  const name = h("span", { class: "play-profile-name" });
  const about = h("span", { class: "play-profile-about" });
  const own = chip(t("ui.gpuDetected"), "good");
  const element = h(
    "button",
    {
      class: "card play-profile",
      attrs: { type: "button", "aria-pressed": "false" },
      onclick: async () => {
        const profile = app.facts.known.playProfile;
        // Picking resets settings; the picked one only says that it is.
        if (!profile || profile.picked === series) return;
        // Back from the profile for any card to the one of this PC: that keeps every choice.
        const keeps = profile.own === series;
        if (!keeps && !await ask(t("home.confirmProfile", name.textContent ?? series))) return;
        if (await done(app.run("play.profile", { series })) && !keeps) app.toast(t("ui.profPicked", name.textContent));
      },
    },
    h("span", { class: "play-profile-head" }, name, own, h("span", { class: "play-profile-mark" }, icon("E73E", 12))),
    about,
  );
  return {
    element,
    sync: () => {
      const { playProfile: profile, launch } = app.facts.known;
      const { isOwn, isThere, isFree } = cardState(series, profile);
      element.hidden = !isThere;
      [name.textContent, about.textContent] = cardText(card, profile, launch?.nvidia4Gb);
      element.setAttribute("aria-pressed", String(profile?.picked === series));
      own.hidden = !isOwn;
      element.disabled = !app.settings.editable || !isFree;
    },
  };
}

/** `older`: with the choices for older cards under it, which the Graphics page has in a row of its own. */
export function profileSection(app: App, older = true): View {
  const label = newId("profile");
  const views = cards.map((card) => profileCard(app, card));
  const line = h("p");
  const remark = h("span");
  const small = button({ text: t("ui.seriesSNoFg"), click: () => app.edit(smallCardChanges(app.settings.values)) });
  const low = h("div", { class: "card panel play-low" }, note(remark), small);
  const legacy = settingRow(app, rows.get("LegacyGpu")!.row);
  const compatibility = h("div", { class: "card rows play-older" }, legacy.element);
  return {
    element: h(
      "section",
      { class: "section" },
      h("div", { class: "play-head" }, h("h2", { class: "eyebrow", attrs: { id: label } }, t("play.profile")), line),
      h("div", { class: "play-profiles", attrs: { role: "group", "aria-labelledby": label } }, ...views.map((view) => view.element)),
      low,
      compatibility,
    ),
    sync: () => {
      for (const view of views) view.sync();
      legacy.sync();
      compatibility.hidden = !older || legacy.element.hidden;
      const { playProfile: profile, hardware } = app.facts.known;
      const [text, tone] = cardHint(profile, hardware?.gpu ?? "");
      line.textContent = text;
      line.className = tone;
      low.hidden = !profile?.low;
      if (!profile?.low) return;
      remark.textContent = t(profile.small ? "ui.smallCard" : "ui.profLowNote");
      const { values, editable } = app.settings;
      small.hidden = !profile.small || Object.entries(smallCardChanges(values)).every(([key, value]) => values[key] === value);
      small.disabled = !editable;
    },
    close: () => legacy.close?.(),
  };
}
