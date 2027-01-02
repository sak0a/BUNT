// Beside the name of a row that the levels set: a dot for each step it has, and what it stands at now. Steps that make the
// picture no better are one hollow dot.
import { setTip } from "../../controls/tooltip.ts";
import { h } from "../../dom.ts";
import { t } from "../../state/i18n.ts";
import type { Standing } from "../../state/quality.ts";
import { standsAt, whyEnough } from "./texts.ts";

export function rowSteps() {
  const dots = h("span", { class: "steps-dots", attrs: { "aria-hidden": "true" } });
  const word = h("span", { class: "steps-word" });
  const element = h("span", { class: "steps" }, dots, word);
  return {
    element,
    sync(standing: Standing) {
      const { row, step, best } = standing;
      const shown = Math.max(step, best) + 1;
      dots.replaceChildren(...Array.from({ length: shown }, (_, i) => h("i", i <= step ? { class: "on" } : {})), ...(shown < row.steps.length ? [h("i", { class: "beyond" })] : []));
      element.classList.toggle("top", step >= best);
      word.textContent = standsAt(standing);
      setTip(element, whyEnough(standing) || t("quality.steps", step + 1, row.steps.length));
    },
  };
}
