// Console match: one button for benchmarks and for comparing builds, which sets the game as the Xbox Series X has it. It
// is no level. The player's own settings are kept meanwhile, and as long as they are, Play says so with the way back.
import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { h } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import { chip } from "../../pages/parts.ts";
import type { View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import { gapNames, matchChanged, matchGaps } from "../../state/match.ts";
import { done } from "../play/reply.ts";

const start = async (app: App) => {
  if (await done(app.run("play.match"))) app.toast(t("match.on"), "E7FC");
};
const stop = async (app: App, keep: boolean) => {
  if (await done(app.run("play.matchBack", { keep }))) app.toast(t(keep ? "match.kept" : "match.back"), "E7A7");
};

export async function copyTestInfo(app: App): Promise<void> {
  const text = await app.run<string>("launch.testInfo");
  if (text === undefined) return;
  try {
    await navigator.clipboard.writeText(text);
    app.toast(t("match.copied"), "E8C8");
  } catch (error) {
    app.toast(t("launch.copyFailed", error instanceof Error ? error.message : String(error)), "E7BA");
  }
}

export function matchCard(app: App): View {
  const on = chip(t("match.onChip"), "good");
  const about = h("p", {}, t("match.about"));
  const ways = h("p", { class: "match-ways" }, t("match.ways"));
  const state = h("p", { class: "match-state" });
  const go = button({ text: t("match.setBtn"), glyph: "E7FC", click: () => void start(app) });
  const back = button({ text: t("match.backBtn"), glyph: "E7A7", look: "accent", click: () => void stop(app, false) });
  const keep = button({ text: t("match.keepBtn"), look: "ghost", click: () => void stop(app, true) });
  const copy = button({ text: t("match.copyBtn"), glyph: "E8C8", click: () => void copyTestInfo(app) });
  return {
    element: h(
      "section",
      { class: "section match" },
      h(
        "div",
        { class: "card panel" },
        h("span", { class: "item-icon" }, icon("E7FC", 18)),
        h("div", { class: "match-text" }, h("h3", { class: "item-title" }, t("match.title"), on), about, ways, state),
        h("div", { class: "action-row" }, back, go, keep, copy),
      ),
    ),
    sync() {
      const match = app.facts.known.consoleMatch;
      const gaps = matchGaps(match);
      const isBroken = match?.saved === "broken";
      on.hidden = gaps?.length !== 0;
      // What it does is said before it is pressed.
      about.hidden = ways.hidden = !!gaps;
      state.textContent = isBroken ? t("match.broken") : !gaps ? "" : gaps.length ? t("match.differs", matchChanged(gaps.length), gapNames(gaps)) : t("match.isOn");
      state.hidden = !state.textContent;
      state.classList.toggle("warn", isBroken || !!gaps?.length);
      go.hidden = match?.differ.length === 0;
      go.disabled = !match || isBroken || !app.settings.editable;
      back.hidden = keep.hidden = match?.saved !== "yes";
      back.disabled = keep.disabled = !app.settings.editable;
    },
  };
}

/** On Play, whatever the layout is: nobody should play for a week without their mods and wonder. */
export function matchNote(app: App): View {
  const text = h("p", {});
  const back = button({ text: t("match.backBtn"), glyph: "E7A7", click: () => void stop(app, false) });
  const element = h("div", { class: "card match-note" }, icon("E7FC", 18), text, back);
  return {
    element,
    sync() {
      const match = app.facts.known.consoleMatch;
      element.hidden = match?.saved !== "yes";
      if (!element.hidden) text.textContent = match!.differ.length ? `${matchChanged(match!.differ.length)}: ${gapNames(match!.differ)}.` : t("match.playOn");
      back.disabled = !app.settings.editable;
    },
  };
}
