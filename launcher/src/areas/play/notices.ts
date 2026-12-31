import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { h } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import type { View } from "../../pages/row.ts";
import { say, t } from "../../state/i18n.ts";

const line = (text: string, ...more: HTMLElement[]) => h("div", { class: "card play-notice" }, icon("E7BA", 20), h("p", {}, text), ...more);

/** What the player has to know before Play, above the tiles of every layout. */
export function notices(app: App): View {
  const element = h("div", { class: "play-notices" });
  let shown = "[null,null]";
  return {
    element,
    sync() {
      const { newerSaves, unheardSwitches } = app.facts.known;
      // The other facts change often, and what has the focus must not go each time.
      const now = JSON.stringify([newerSaves ?? null, unheardSwitches ?? null]);
      if (now === shown) return;
      shown = now;
      const lines: HTMLElement[] = [];
      if (newerSaves) {
        // Never by itself: the job asks before it replaces anything.
        const take = button({ text: t("ui.takeNewer"), click: () => void app.job("saves.takeNewer") });
        lines.push(line(say(newerSaves), take));
      }
      if (unheardSwitches) lines.push(line(say(unheardSwitches)));
      element.replaceChildren(...lines);
    },
  };
}
