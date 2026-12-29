import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { h } from "../../dom.ts";
import type { View } from "../../pages/row.ts";
import { choiceText, t } from "../../state/i18n.ts";

/** What the plugin itself calls its modes: Get-HelpHint. */
const models = { Quality: "FSR4+", Balanced: "FSR4-", Performance: "FSR4- Lite" };

/** Under the mode of NoExcuse-SR: the way to its installer, which the launcher neither has nor downloads. */
export function noExcuseSetup(app: App): View {
  const modes = Object.entries(models).map(([mode, model]) => `${choiceText("NoExcuseMode", mode)} = ${model}`);
  const get = button({ text: t("btn.getNoExcuse"), glyph: "E71B", click: () => void app.run("neural.noexcuse") });
  return {
    element: h("div", { class: "hardware-under" }, h("p", {}, modes.join("   /   ")), get),
    sync: () => {},
  };
}
