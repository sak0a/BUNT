import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { h } from "../../dom.ts";
import { item, itemList, panel } from "../../pages/parts.ts";
import type { View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import type { Area } from "../area.ts";
import { hardwareCard } from "../hardware/card.ts";
import { tuneCard } from "../tune/card.ts";
import { startAssistant } from "./assistant.ts";
import { folderCard } from "./folder.ts";
import { layoutLibrary } from "./library.ts";
import { phaseOf } from "./layout.ts";
import { startGamepad } from "./gamepad.ts";

function detectItem(app: App): View {
  const detect = button({ text: t("ui.detectBtn"), click: () => void app.job("hardware.detect") });
  return {
    element: item({ glyph: "E81D", title: t("play.detect"), text: t("ui.detectDesc"), tone: "accent", end: [detect] }),
    sync: () => void (detect.disabled = !app.settings.editable),
  };
}

/** Also what the search shows for it. */
export function quickSetup(app: App): View {
  const detect = detectItem(app);
  const tune = tuneCard(app);
  return {
    element: panel(t("sec.Quick setup"), itemList(detect.element, tune.element)),
    sync: () => {
      detect.sync();
      tune.sync();
    },
    close: () => tune.close?.(),
  };
}

/** The game's folder and this PC, side by side above the settings of System. */
function gameCards(app: App): View {
  const detect = detectItem(app);
  const views = [folderCard(app), hardwareCard(app)];
  return {
    element: h("div", { class: "system-game" }, ...views.map((view) => view.element), h("div", { class: "card panel" }, detect.element)),
    sync: () => {
      for (const view of views) view.sync();
      detect.sync();
    },
    close: () => views.forEach((view) => view.close?.()),
  };
}

/** Counts the cache and the mods again when that can have changed: Update-Status and where the PowerShell launcher calls it. */
function watchFiles(app: App, signal: AbortSignal): void {
  const look = (again: boolean) => {
    if (app.settings.state !== "none") void app.run("play.look", { again });
  };
  let running = app.facts.known.game?.running ?? false;
  addEventListener("focus", () => look(false), { signal });
  phaseOf(app.facts, running);
  const facts = app.facts.subscribe((name) => {
    if (name !== "game") return;
    const before = running;
    running = app.facts.known.game?.running ?? false;
    phaseOf(app.facts, running);
    if (before && !running) look(false);
  });
  const jobs = app.jobs.subscribe((news) => {
    if (news.type === "ended" && news.name.startsWith("shaders.")) look(true);
  });
  signal.addEventListener("abort", () => (facts(), jobs()));
}

export const area: Area = {
  above: { Customization: [layoutLibrary], System: [gameCards] },
  start: (app, signal) => {
    startAssistant(app, signal);
    watchFiles(app, signal);
    startGamepad(app, signal);
  },
};
