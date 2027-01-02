// One choice of several shown side by side: the segmented control and the theme swatches. One tab stop; the arrow keys
// pick, as in a group of radio buttons.
import { arrowTarget, h, setAttributes } from "../dom.ts";
import { icon } from "../icons/index.ts";
import { choiceText, t } from "../state/i18n.ts";
import { PROFILE } from "../state/profile.ts";
import { isConsole } from "../state/values.ts";
import { themeOf } from "../theme/theme.ts";
import { setTip } from "./tooltip.ts";
import type { Control, ControlOptions } from "./types.ts";

function group(name: string, { choices, labelledBy, describedBy, pick }: ControlOptions, content: (choice: string, item: HTMLElement) => void) {
  const items = choices.map((choice) => {
    const item = h("button", { class: `${name}-item`, attrs: { type: "button", role: "radio" }, onclick: () => pick(choice) });
    item.dataset.value = choice;
    content(choice, item);
    return item;
  });
  const element = h(
    "div",
    {
      class: name,
      attrs: { role: "radiogroup", "aria-labelledby": labelledBy, "aria-describedby": describedBy },
      onkeydown: (event) => {
        const there = items.filter((item) => !item.hidden);
        const next = arrowTarget(event, there, "row") ?? arrowTarget(event, there, "column");
        if (!next) return;
        event.preventDefault();
        next.focus();
        if (next.getAttribute("aria-checked") !== "true") pick(next.dataset.value!);
      },
    },
    ...items,
  );
  let selected: HTMLButtonElement | undefined;
  const control: Control = {
    element,
    show: (value, offered) => {
      let next: HTMLButtonElement | undefined;
      for (const item of items) {
        const on = item.dataset.value === value;
        item.hidden = !offered.includes(item.dataset.value!);
        if (on && !item.hidden) next = item;
        setAttributes(item, { "aria-checked": on ? "true" : "false", tabindex: on ? 0 : -1 });
      }
      if (name === "seg" && selected !== next) {
        // Move only the fill. The labels, keyboard target and focus ring stay put.
        // Grid tracks can have different widths in translation. Measure only on a real change.
        if (selected) delete selected.dataset.slide;
        if (selected && next && !selected.hidden && element.isConnected) {
          const from = selected.offsetWidth, to = next.offsetWidth;
          if (from && to) {
            next.style.setProperty("--segment-x", `${selected.offsetLeft - next.offsetLeft}px`);
            next.style.setProperty("--segment-scale", String(from / to));
            next.dataset.slide = "";
          }
        }
        selected = next;
      }
    },
    enable: (on) => {
      for (const item of items) item.disabled = !on;
    },
    focus: () => items.find((item) => item.tabIndex === 0)?.focus(),
  };
  return control;
}

export function segmented(options: ControlOptions): Control {
  // Who picks, and what comes of it.
  const word = h("span", {}, choiceText(options.key, PROFILE));
  const now = h("small");
  const control = group("seg", options, (choice, item) => {
    if (choice === PROFILE) {
      item.classList.add("picks");
      item.append(word, now);
      return;
    }
    item.append(choiceText(options.key, choice));
    if (!isConsole(options.key, choice)) return;
    item.append(h("span", { class: "console-sign" }, icon("E7FC", 11)));
    setTip(item, t("quality.consoleHas"));
  });
  const { show } = control;
  control.show = (value, offered, stands) => {
    show(value, offered);
    if (!stands) return;
    if (word.textContent !== stands.label) word.textContent = stands.label;
    if (now.textContent !== stands.text) now.textContent = stands.text;
    now.hidden = !stands.text;
  };
  control.element.style.setProperty("--least", `${Math.min(380, Math.max(190, 96 * options.choices.length))}px`);
  return control;
}

export function swatches(options: ControlOptions): Control {
  const name = h("span", { class: "swatch-name", attrs: { "aria-hidden": "true" } });
  const control = group("swatches", options, (choice, item) => {
    const { colors } = themeOf(choice);
    const disc = h("span", { class: "swatch" }, h("span", { class: "swatch-dot" }));
    disc.style.setProperty("--fill", colors.Surface!);
    disc.style.setProperty("--edge", colors.Line2!);
    disc.style.setProperty("--dot", colors.Accent!);
    item.setAttribute("aria-label", choice);
    item.append(disc);
    setTip(item, choice);
  });
  return {
    ...control,
    element: h("div", { class: "swatch-row" }, name, control.element),
    show: (value, choices) => {
      control.show(value, choices);
      name.textContent = value;
    },
  };
}
