// The quality of the picture, on the Graphics page and as a card of Play: the levels, how far the rows go, and the way
// back or up. A level is the same on every graphics card. What the card itself needs is found without a question and is
// one quiet line.
import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { setTip } from "../../controls/tooltip.ts";
import { arrowTarget, h, newId } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import { note } from "../../pages/parts.ts";
import type { View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import { AUTO, levelChanges, levels, quality, tableRows, type Quality, type Standing } from "../../state/quality.ts";
import { schema } from "../../state/schema.ts";
import { capital, rowValue, shortName, standsAt, whyEnough, wholeText } from "./texts.ts";

const choices = [AUTO, ...levels];
const TOP = levels.at(-1)!;
/** How many of the lower rows Play names. */
const SOME = 5;

/** The sections of the table's rows, so that the meter shows them in groups. */
const groups = schema.pages
  .flatMap((page) => page.sections)
  .map(({ title, rows }) => ({ title, keys: tableRows.filter(({ key }) => rows.some((row) => row.key === key)).map(({ key }) => key) }))
  .filter(({ keys }) => keys.length > 0);

/** Four steps going up, as many of them lit as the level has. */
const sign = (level: string) =>
  level === AUTO ? h("span", { class: "quality-sign auto" }, icon("E945", 18)) : h("span", { class: "quality-sign" }, ...levels.map((_, i) => h("i", i <= levels.indexOf(level) ? { class: "on" } : {})));

export function pick(app: App, level: string): void {
  app.edit(levelChanges(level));
  app.toast(t("quality.picked", t(`quality.${level}`)), "E81D");
}

function levelButton(app: App, level: string) {
  const mark = h("span", { class: "quality-tag" });
  const element = h(
    "button",
    {
      class: level === AUTO ? "quality-level auto" : "quality-level",
      attrs: { type: "button", role: "radio", "aria-checked": "false", tabindex: -1 },
      onclick: () => {
        const now = quality(app.world());
        if (now.level === level && now.own.length === 0) return;
        pick(app, level);
      },
    },
    sign(level),
    h("span", { class: "quality-name" }, t(`quality.${level}`)),
    h("span", { class: "quality-about" }, t(`quality.about.${level}`)),
    mark,
  );
  return {
    element,
    level,
    sync(now: Quality) {
      const on = now.level === level;
      element.setAttribute("aria-checked", String(on));
      element.classList.toggle("closest", now.closest === level);
      element.classList.toggle("own", on && now.own.length > 0);
      mark.textContent = on && now.own.length > 0 ? t("quality.custom") : now.closest === level ? t("quality.closestTag") : "";
      mark.hidden = !mark.textContent;
      element.disabled = !app.settings.editable;
    },
  };
}

/** One bar for each row: how far it goes, and lit when more makes the picture no better. */
function meter(app: App) {
  const bars = new Map(tableRows.map(({ key }) => [key, h("span", { class: "quality-bar", onclick: () => app.show("Graphics", key) }, h("i"))]));
  // As wide as it has rows.
  const group = (title: string, keys: readonly string[]) => {
    const part = h("span", { class: "quality-group" }, h("span", { class: "quality-bars" }, ...keys.map((key) => bars.get(key)!)), h("small", {}, t(`sec.${title}`)));
    part.style.setProperty("--bars", String(keys.length));
    return part;
  };
  const element = h("div", { class: "quality-meter", attrs: { role: "img" } }, ...groups.map(({ title, keys }) =>
    group(title, keys)));
  return {
    element,
    sync(now: Quality, label: string) {
      element.setAttribute("aria-label", label);
      for (const standing of now.rows) {
        const { key, row, step, best, own, why } = standing;
        const bar = bars.get(key)!;
        bar.className = ["quality-bar", step >= best && "top", own && "own", why && "held", best < row.steps.length - 1 && step === best && "beyond"].filter(Boolean).join(" ");
        bar.style.setProperty("--level", String(step >= best ? 1 : Math.max(0.16, step / best)));
        setTip(bar, [t("quality.row", t(`lbl.${key}`), standsAt(standing)), why ? capital(t(why)) : whyEnough(standing)].filter(Boolean).join("\n"));
      }
    },
  };
}

/** The graphics card the automatic part is for. */
function cardLine(app: App): { text: string; glyph: string; warn: boolean } | undefined {
  const { playProfile: profile, hardware } = app.facts.known;
  if (!profile || !hardware) return undefined;
  if (profile.generic) return { text: t("quality.tunedGeneric"), glyph: "E7BA", warn: true };
  if (!profile.own) return { text: t("quality.tunedNone"), glyph: "E7BA", warn: true };
  return { text: t("quality.tuned", profile.model ?? hardware.gpu), glyph: "E73E", warn: false };
}

/** `where`: on Play the card is a widget of its own, with the lower rows in one line. */
export function qualityCard(app: App, where: "page" | "play" = "page"): View {
  const title = newId("quality");
  const buttons = choices.map((level) => levelButton(app, level));
  const elements = buttons.map(({ element }) => element);
  const picker = h(
    "div",
    {
      class: "quality-levels",
      attrs: { role: "radiogroup", "aria-labelledby": title },
      // An arrow key moves the focus only: a level changes twenty settings, so Space or Enter picks it.
      onkeydown: (event) => {
        const next = arrowTarget(event, elements, "row");
        if (!next) return;
        event.preventDefault();
        next.focus();
      },
    },
    ...elements,
  );
  const card = h("p", { class: "quality-card" });
  const name = h("strong", { class: "quality-now" });
  const count = h("span", { class: "quality-count" });
  const line = h("p", { class: "quality-line" });
  const bars = meter(app);
  const lower = h("div", { class: "quality-lower" });
  const held = h("div", { class: "quality-held" });
  const backs = new Map(choices.map((level) => [level, button({ text: t("quality.back", t(`quality.${level}`)), glyph: "E7A7", click: () => pick(app, level) })]));
  const up = button({ text: t("quality.toTop"), glyph: "E898", look: "ghost", click: () => pick(app, TOP) });

  const chip = (standing: Standing) => {
    const { key, own, why } = standing;
    const element = h("button", { class: ["quality-row", own && "own", why && "held"].filter(Boolean).join(" "), attrs: { type: "button" }, onclick: () => app.show("Graphics", key) }, h("span", {}, shortName(key)), h("b", {}, rowValue(standing)));
    setTip(element, why && capital(t(why)));
    return element;
  };

  const more = (count: number) => h("button", { class: "quality-row more", attrs: { type: "button" }, onclick: () => app.show("Graphics", "Quality") }, t("quality.more", count));

  return {
    element: h(
      "section",
      { class: "section quality", attrs: { "data-where": where } },
      h("div", { class: "play-head" }, h("h2", { class: "eyebrow", attrs: { id: title } }, t("quality.title")), card),
      h("div", { class: "card quality-panel" }, picker, h("div", { class: "quality-state" }, h("div", { class: "quality-head" }, name, count, h("span", { class: "quality-actions" }, ...backs.values(), up)), bars.element, line, lower, held)),
    ),
    sync() {
      const world = app.world();
      const now = quality(world);
      for (const entry of buttons) entry.sync(now);
      const stop = buttons.find(({ level }) => level === now.level)!.element;
      for (const element of elements) element.tabIndex = element === stop ? 0 : -1;

      const told = cardLine(app);
      card.hidden = !told;
      card.classList.toggle("warn", told?.warn ?? false);
      card.replaceChildren(...(told ? [icon(told.glyph, 14), told.text] : []));

      const all = now.rows.length;
      const under = now.rows.filter(({ step, best }) => step < best);
      const level = t(`quality.${now.level}`);
      const said = wholeText(now);
      if (name.textContent !== said) name.replaceChildren(...(now.own.length ? [] : [icon("E73E", 16)]), said);
      name.classList.toggle("whole", now.own.length === 0);
      count.textContent = [now.closest && t("quality.closest", t(`quality.${now.closest}`)), now.top === all ? t("quality.meterAll", all) : t("quality.meter", all - now.top, all)].filter(Boolean).join(" · ");
      bars.sync(now, `${said}. ${count.textContent}`);

      const heavy = world.facts.playProfile?.low && levels.indexOf(now.level) >= levels.indexOf("High");
      line.textContent = heavy ? t("quality.line.memory", level) : `${now.own.length ? t("quality.line.Custom", level) : t(`quality.line.${now.level}`)} ${t("quality.unchanged")}`;
      line.classList.toggle("warn", !!heavy);
      // What is furthest below its maximum first, and the player's own before the level's. Play has room for some.
      const order = under.toSorted((a, b) => Number(b.own) - Number(a.own) || a.step / a.best - b.step / b.best);
      const few = where === "play" ? order.slice(0, order.length > SOME + 1 ? SOME : undefined) : order;
      lower.replaceChildren(...(under.length ? [h("span", { class: "quality-lower-word" }, t("quality.lower")), ...few.map(chip), ...(few.length < order.length ? [more(order.length - few.length)] : [])] : []));
      lower.hidden = lower.childElementCount === 0;
      const whys = Map.groupBy(now.rows.filter(({ why }) => why), ({ why }) => why!);
      const stays = now.rows.filter((row) => row.stays).map((row) => `${shortName(row.key)}: ${whyEnough(row)}`);
      held.replaceChildren(
        ...[...whys].map(([why, rows]) => note(`${rows.map(({ key }) => shortName(key)).join(", ")}: ${t(why)}`)),
        ...(stays.length ? [note(t("quality.held", stays.join(" ")))] : []),
      );
      held.hidden = held.childElementCount === 0;

      for (const [name, back] of backs) {
        back.hidden = now.own.length === 0 || name !== now.level;
        back.disabled = !app.settings.editable;
      }
      up.hidden = now.level === TOP || now.top === all;
      up.disabled = !app.settings.editable;
    },
  };
}
