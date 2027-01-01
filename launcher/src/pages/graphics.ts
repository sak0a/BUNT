// The Graphics page: everything about the picture in the order of use, in parts with a bar that stays in sight. What is
// technical stands closed at the end.
import type { App } from "../app.ts";
import { profileSection } from "../areas/play/profiles.ts";
import { qualityCard } from "../areas/quality/card.ts";
import { tuneCard } from "../areas/tune/card.ts";
import { arrowTarget, h } from "../dom.ts";
import { icon } from "../icons/index.ts";
import { allCards } from "../state/entries.ts";
import { t } from "../state/i18n.ts";
import { isChanged } from "../state/rules.ts";
import type { Page } from "../state/schema.ts";
import { section, toolGrid } from "./page.ts";
import { settingRow, type View } from "./row.ts";

export const EXPERT = "Expert";
/** Whether the closed part is open. It outlives the page, not the window. */
let open = false;

/** The parts of a page, in its order. */
export const partsOf = (page: Page): string[] => [...new Set(page.sections.flatMap(({ part }) => part ?? []))];

/** The part that has a row. */
export const partOf = (page: Page, key: string): string | undefined => page.sections.find(({ rows }) => rows.some((row) => row.key === key))?.part;

/** The card for a graphics card the launcher does not know: the only one that has to be picked. */
function unknownCard(app: App): View {
  const view = profileSection(app, false);
  return {
    ...view,
    sync() {
      view.sync();
      const { playProfile } = app.facts.known;
      view.element.hidden = !playProfile || (!!playProfile.own && !playProfile.generic);
    },
  };
}

function tune(app: App): View {
  const card = tuneCard(app);
  return { ...card, element: h("section", { class: "section" }, h("div", { class: "card panel" }, card.element)) };
}

function expert(app: App, page: Page, views: readonly View[]): View {
  const keys = page.sections.filter(({ part }) => part === EXPERT).flatMap(({ rows }) => rows);
  const count = h("span", { class: "chip accent" });
  const element = h(
    "details",
    { class: "expert", attrs: { open } },
    h("summary", { class: "card expert-head" }, h("span", { class: "item-icon" }, icon("E90F", 18)), h("span", { class: "item-text" }, h("span", { class: "item-title" }, t("part.Expert"), count), h("span", { class: "item-about" }, t("expert.why"))), icon("E70D", 16)),
    h("div", { class: "expert-body" }, ...views.map((view) => view.element)),
  );
  element.addEventListener("toggle", () => (open = element.open));
  return {
    element,
    sync() {
      for (const view of views) view.sync();
      const world = app.world();
      const changed = keys.filter((row) => isChanged(row, world)).length;
      count.textContent = t("expert.changed", changed);
      count.hidden = !changed;
    },
    close: () => views.forEach((view) => view.close?.()),
  };
}

export interface PartsView extends View {
  /** Brings a part, or a row with the part it is in, into sight. */
  reveal(at: string): void;
}

export function graphicsParts(app: App, page: Page): PartsView {
  const names = partsOf(page);
  const sections = (part: string): View[] =>
    page.sections.filter((own) => own.part === part).map((own) => section(t(`sec.${own.title}`), own.rows.map((row) => settingRow(app, row))));
  const tools = allCards().filter(({ page: own, id }) => own === page.key && id.startsWith("Tools/"));
  const views: Record<string, () => View[]> = {
    Quality: () => [qualityCard(app), tune(app)],
    Upscaling: () => [...sections("Upscaling"), toolGrid(app, tools)],
    [EXPERT]: () => [expert(app, page, [unknownCard(app), ...sections(EXPERT)])],
  };
  const parts = names.map((name) => {
    const own = views[name]?.() ?? sections(name);
    return { name, own, element: h("div", { class: "part", attrs: { "data-part": name } }, ...own.map((view) => view.element)) };
  });

  const tabs = parts.map(({ name }) => {
    const tab = h("button", { class: "part-tab", attrs: { type: "button", tabindex: -1 }, onclick: () => go(name) }, t(`part.${name}`));
    tab.dataset.part = name;
    return tab;
  });
  const bar = h(
    "nav",
    {
      class: "card part-bar",
      attrs: { "aria-label": t("part.bar") },
      onkeydown: (event) => {
        const next = arrowTarget(event, tabs, "row");
        if (!next) return;
        event.preventDefault();
        next.focus();
      },
    },
    ...tabs,
  );
  const element = h("div", { class: "parts" }, bar, ...parts.map((part) => part.element));

  const mark = (name: string) => {
    for (const tab of tabs) {
      const on = tab.dataset.part === name;
      if (on) tab.setAttribute("aria-current", "true");
      else tab.removeAttribute("aria-current");
      tab.tabIndex = on ? 0 : -1;
    }
  };
  /** A click marks its part also where the page is too short to scroll that far. */
  let wanted = "";
  const spy = () => {
    if (wanted) return;
    const line = bar.getBoundingClientRect().bottom + 24;
    const at = parts.findLast((part) => part.element.getBoundingClientRect().top <= line) ?? parts[0]!;
    const scroller = element.closest("main");
    const end = scroller && scroller.scrollHeight - scroller.clientHeight - scroller.scrollTop < 2;
    mark(end && scroller.scrollTop > 0 ? parts.at(-1)!.name : at.name);
  };
  const openExpert = () => {
    const details = element.querySelector<HTMLDetailsElement>("details.expert");
    if (details) details.open = open = true;
  };
  const go = (name: string, behavior: ScrollBehavior = "smooth") => {
    if (name === EXPERT) openExpert();
    mark((wanted = name));
    parts.find((part) => part.name === name)?.element.scrollIntoView({ behavior, block: "start" });
    setTimeout(() => (wanted = ""), 700);
  };
  mark(names[0]!);

  let scroller: HTMLElement | null = null;
  return {
    element,
    sync() {
      for (const { own } of parts) for (const view of own) view.sync();
      if (scroller || !element.isConnected) return;
      scroller = element.closest("main");
      scroller?.addEventListener("scroll", spy, { passive: true });
    },
    close() {
      scroller?.removeEventListener("scroll", spy);
      for (const { own } of parts) for (const view of own) view.close?.();
    },
    reveal(at) {
      if (names.includes(at)) return go(at, "instant");
      const part = partOf(page, at);
      if (!part) return;
      if (part === EXPERT) openExpert();
      const row = element.querySelector<HTMLElement>(`[data-key="${CSS.escape(at)}"]`);
      if (!row || row.hidden) return go(part, "instant");
      mark((wanted = part));
      row.scrollIntoView({ behavior: "instant", block: "center" });
      row.classList.add("found");
      setTimeout(() => row.classList.remove("found"), 1600);
      setTimeout(() => (wanted = ""), 300);
      app.describe(at);
    },
  };
}
