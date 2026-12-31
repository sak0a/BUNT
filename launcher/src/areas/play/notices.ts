import type { App } from "../../app.ts";
import { h } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import type { View } from "../../pages/row.ts";
import { say } from "../../state/i18n.ts";

const line = (text: string, ...more: HTMLElement[]) => h("div", { class: "card play-notice" }, icon("E7BA", 20), h("p", {}, text), ...more);

/** What the player has to know before Play, above the tiles of every layout. */
export function notices(app: App): View {
  const element = h("div", { class: "play-notices" });
  let shown = "[null]";
  return {
    element,
    sync() {
      const { unheardSwitches } = app.facts.known;
      // The other facts change often, and what has the focus must not go each time.
      const now = JSON.stringify([unheardSwitches ?? null]);
      if (now === shown) return;
      shown = now;
      element.replaceChildren(...(unheardSwitches ? [line(say(unheardSwitches))] : []));
    },
  };
}
