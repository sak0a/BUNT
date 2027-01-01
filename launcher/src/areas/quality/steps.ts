// Beside the name of a row that the levels set: a dot for each step it has, and what it stands at now.
import { setTip } from "../../controls/tooltip.ts";
import { h } from "../../dom.ts";
import { t } from "../../state/i18n.ts";
import type { Standing } from "../../state/quality.ts";
import { rowValue } from "./texts.ts";

export function rowSteps() {
  const dots = h("span", { class: "steps-dots", attrs: { "aria-hidden": "true" } });
  const word = h("span", { class: "steps-word" });
  const element = h("span", { class: "steps" }, dots, word);
  return {
    element,
    sync(standing: Standing) {
      const { step, last } = standing;
      dots.replaceChildren(...Array.from({ length: last + 1 }, (_, i) => h("i", i <= step ? { class: "on" } : {})));
      element.classList.toggle("top", step === last);
      word.textContent = step === last ? t("quality.atTop", rowValue(standing)) : rowValue(standing);
      setTip(element, t("quality.steps", step + 1, last + 1));
    },
  };
}
