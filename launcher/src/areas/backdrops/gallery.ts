// The pictures to pick from, on Customization with everything that can be set for them, and in a small panel on Play.
import type { App } from "../../app.ts";
import { button } from "../../controls/button.ts";
import { ask, openDialog } from "../../controls/dialog.ts";
import { place } from "../../controls/place.ts";
import { segmented } from "../../controls/radio.ts";
import { setTip } from "../../controls/tooltip.ts";
import { arrowTarget, h, newId, setAttributes } from "../../dom.ts";
import { icon } from "../../icons/index.ts";
import { note } from "../../pages/parts.ts";
import type { View } from "../../pages/row.ts";
import { t } from "../../state/i18n.ts";
import type { Glass } from "../../theme/palette.ts";
import { DARK, isLight, showsPicture } from "../../theme/theme.ts";
import { ownOff } from "../themes/look.ts";
import { photos, type OwnPicture, type Photo } from "./facts.ts";
import { colorsNow, isComing, known, move, pick, pickedNow, settle, thumbOf, whenChanged } from "./scene.ts";

function card(app: App, id: string, name: string, about: string) {
  const image = h("img", { attrs: { alt: "", loading: "lazy", decoding: "async" } });
  const state = h("span", { class: "backdrop-state", attrs: { "aria-hidden": "true" } });
  const item = h(
    "button",
    { class: "backdrop-pick", attrs: { type: "button", role: "radio", "aria-label": [name, about].filter(Boolean).join(", ") }, onclick: () => void pick(app, id) },
    image,
    h("span", { class: "backdrop-name" }, h("span", { class: "backdrop-dot" }), h("span", {}, name)),
    state,
  );
  item.dataset.id = id;
  let was = "";
  return {
    item,
    sync(src: string | undefined, accent: string | undefined, saved: boolean, now: string): void {
      if (src && image.getAttribute("src") !== src) image.src = src;
      if (accent) item.style.setProperty("--tone", accent);
      const next = isComing(id) ? "coming" : id === now ? "on" : saved ? "" : "away";
      setAttributes(item, { "aria-checked": String(id === now), "aria-busy": next === "coming" ? "true" : undefined });
      if (next === was) return;
      was = next;
      item.dataset.state = next;
      state.replaceChildren(...(next === "on" ? [icon("E73E", 14)] : next === "coming" ? [h("span", { class: "backdrop-spin" })] : next === "away" ? [icon("E896", 14)] : []));
      setTip(item, next === "away" ? t("backdrops.download") : next === "coming" ? t("backdrops.loading") : undefined);
    },
  };
}

/** One stop for Tab. The arrows only go to a picture: Enter or Space picks it, as each may be a download. */
function pictures(app: App, labelledBy: string) {
  const cards = new Map<string, ReturnType<typeof card> & { element: HTMLElement }>();
  let order = "";
  const items = () => [...cards.values()].map(({ item }) => item);
  const stop = (at: HTMLElement | undefined) => items().forEach((item) => (item.tabIndex = item === at ? 0 : -1));
  const grid = h("div", {
    class: "backdrop-grid",
    attrs: { role: "radiogroup", "aria-labelledby": labelledBy },
    onkeydown: (event) => {
      if (!(event.target as Element).classList.contains("backdrop-pick")) return;
      const all = items();
      const next = arrowTarget(event, all, "row") ?? below(event, all);
      if (!next) return;
      event.preventDefault();
      next.focus();
    },
    onfocusin: ({ target }) => (target as Element).classList.contains("backdrop-pick") && stop(target as HTMLElement),
  });
  /** The one under or over it, as the grid is now. */
  const below = ({ key }: KeyboardEvent, all: HTMLElement[]) => {
    if (key !== "ArrowDown" && key !== "ArrowUp") return;
    const at = all.findIndex((item) => item === document.activeElement);
    const top = all[0]!.getBoundingClientRect().top;
    const columns = all.filter((item) => Math.abs(item.getBoundingClientRect().top - top) < 2).length;
    return all[at + (key === "ArrowDown" ? columns : -columns)] ?? all[at];
  };
  const add = (id: string, name: string, about: string, remove?: () => void) => {
    const made = card(app, id, name, about);
    const drop = remove && button({ glyph: "E74D", label: t("backdrops.remove", name), look: "ghost", class: "square backdrop-remove", click: remove });
    cards.set(id, { ...made, element: h("div", { class: "backdrop-card" }, made.item, drop) });
  };
  const removeOwn = async (one: OwnPicture) => {
    if (!(await ask(t("backdrops.removeAsk", one.name)))) return;
    await app.run("backdrops.remove", { id: one.id });
    items().find((item) => item.tabIndex === 0)?.focus();
  };
  /** Scrolls the list alone, not the page, so that the picked one can be seen. */
  const reveal = () => {
    const item = cards.get(pickedNow(app.facts.known))?.item;
    if (!item || grid.scrollHeight <= grid.clientHeight) return;
    const [box, at] = [grid.getBoundingClientRect(), item.getBoundingClientRect()];
    if (at.top < box.top || at.bottom > box.bottom) grid.scrollTop += ((at.top + at.bottom - box.top - box.bottom) / 2) * (grid.offsetHeight / box.height);
  };
  return {
    element: h("div", { class: "backdrop-box" }, grid),
    reveal,
    sync(): void {
      const facts = app.facts.known;
      const { own, saved } = known(facts);
      const now = pickedNow(facts);
      const next = [...own.map(({ id }) => id), ...photos.map(({ id }) => id)].join("\n");
      if (next !== order) {
        order = next;
        cards.clear();
        for (const one of own) add(one.id, one.name, "", () => void removeOwn(one));
        for (const { id, name, by } of photos) add(id, name, t("backdrops.photo", by));
        const was = grid.scrollTop;
        grid.replaceChildren(...[...cards.values()].map((one) => one.element));
        grid.scrollTop = was;
        reveal();
      }
      for (const { id, look } of own) cards.get(id)!.sync(look?.thumb, look?.tones.accent, true, now);
      for (const { id, tones } of photos) cards.get(id)!.sync(thumbOf(id), tones.accent, saved.includes(id), now);
      if (!items().includes(document.activeElement as HTMLButtonElement)) stop(cards.get(now)?.item ?? items()[0]);
    },
  };
}

async function addLink(app: App): Promise<void> {
  const input = h("input", {
    class: "text",
    attrs: { type: "url", maxlength: 2000, autofocus: true, autocomplete: "off", spellcheck: "false", placeholder: "https://", "aria-label": t("backdrops.linkField") },
    oninput: () => check(),
    onkeydown: (event) => {
      if (event.key !== "Enter" || event.isComposing) return;
      event.preventDefault();
      confirm()?.click();
    },
  });
  const confirm = () => input.closest("dialog")?.querySelector<HTMLButtonElement>(".dialog-foot .accent");
  const check = () => {
    const add = confirm();
    if (add) add.disabled = !/^https:\/\/[^\s/]+\.[^\s]+$/i.test(input.value.trim());
  };
  const body = h("div", { class: "backdrop-link" }, h("p", {}, t("backdrops.linkAbout")), input);
  const answer = openDialog({ title: t("backdrops.link"), width: 520, body, buttons: [{ text: t("ui.btn.Cancel") }, { text: t("portable.in"), look: "accent" }] });
  check();
  if ((await answer) === 1) await adding(() => app.run("backdrops.link", { url: input.value.trim() }));
}

/** How many pictures are on their way here from a link or a file. */
let busy = 0;
const waiting = new Set<() => void>();
async function adding(work: () => Promise<unknown>): Promise<void> {
  busy++;
  waiting.forEach((run) => run());
  await work();
  busy--;
  waiting.forEach((run) => run());
}

function adders(app: App) {
  const file = button({ text: t("backdrops.file"), glyph: "E710", click: () => void adding(() => app.run("backdrops.file")) });
  const link = button({ text: t("backdrops.link"), glyph: "E71B", look: "ghost", click: () => void addLink(app) });
  const wait = h("span", { class: "backdrop-wait", attrs: { role: "status" } });
  return {
    elements: [file, link, wait],
    sync() {
      file.disabled = link.disabled = busy > 0;
      wait.replaceChildren(...(busy ? [h("span", { class: "backdrop-spin", attrs: { "aria-hidden": "true" } }), t("backdrops.loading")] : []));
    },
  };
}

function range(app: App, key: keyof Glass, text: string, least = 0) {
  const id = newId("range");
  const value = h("output", { class: "slider-value" });
  const input = h("input", {
    class: "slider",
    attrs: { type: "range", min: least, max: 100, step: 5, "aria-labelledby": id },
    oninput: () => move({ [key]: input.valueAsNumber }),
    onchange: () => void settle(app),
  });
  return {
    element: h("div", { class: "backdrop-range" }, h("span", { attrs: { id } }, text), h("div", { class: "slider-row" }, input, value)),
    show(now: number): void {
      if (input.valueAsNumber !== now) input.valueAsNumber = now;
      input.style.setProperty("--part", String((now - least) / (100 - least)));
      value.textContent = `${now} %`;
    },
  };
}

/** Keeps a view current with what `scene.ts` knows before the facts do. */
function following(sync: () => void): () => void {
  waiting.add(sync);
  const stop = whenChanged(sync);
  return () => (stop(), waiting.delete(sync));
}

/** Also what the search shows for it. */
export function backgroundGallery(app: App): View {
  const title = newId("backdrops");
  const list = pictures(app, title);
  const add = adders(app);
  let shown: Photo | undefined;
  const credit = button({ text: t("backdrops.title"), glyph: "E71B", look: "ghost", class: "backdrop-credit", tip: t("backdrops.photoTip"), click: () => shown && void app.run("backdrops.page", { id: shown.id }) });
  const theme = () => app.settings.values.Theme ?? DARK;
  const why = h("span");
  const use = button({
    text: t("backdrops.show"),
    look: "accent",
    click: () =>
      void ownOff(app, () => {
        if (isLight(theme())) app.edit({ Theme: DARK });
        return app.run("themes.look", { look: "glass" });
      }),
  });
  const hidden = note(h("div", { class: "backdrop-hidden" }, why, use));

  const colorsId = newId("colors");
  const names = { [t("backdrops.fromPicture")]: "picture", [t("backdrops.fromTheme")]: "theme" } as const;
  const choices = Object.keys(names);
  const colors = segmented({ key: "BackdropColors", choices, labelledBy: colorsId, describedBy: colorsId, pick: (name) => void app.run("backdrops.set", { colors: names[name] }) });
  const ranges = { glass: range(app, "glass", t("backdrops.glass")), blur: range(app, "blur", t("backdrops.blur")), brightness: range(app, "brightness", t("backdrops.brightness"), 20) };
  const reset = button({ text: t("backdrops.reset"), glyph: "E777", look: "ghost", click: () => void app.run("backdrops.reset") });
  const controls = h(
    "div",
    { class: "backdrop-controls" },
    h("div", { class: "backdrop-range" }, h("span", { attrs: { id: colorsId } }, t("backdrops.colors")), colors.element),
    ranges.glass.element,
    ranges.blur.element,
    ranges.brightness.element,
  );
  const sync = () => {
    const facts = app.facts.known;
    const now = known(facts);
    list.sync();
    add.sync();
    shown = photos.find(({ id }) => id === pickedNow(facts));
    credit.hidden = !shown;
    credit.querySelector("span")!.textContent = shown ? t("backdrops.photo", shown.by) : "";
    hidden.hidden = showsPicture();
    // There Glass alone changes nothing.
    const light = isLight(theme());
    why.textContent = t(light ? "themes.lightOnly" : "backdrops.hidden");
    use.querySelector("span")!.replaceChildren(light ? t("backdrops.showDark", DARK) : t("backdrops.show"));
    colors.show(choices.find((name) => names[name] === colorsNow(facts, theme()))!, choices);
    for (const [key, one] of Object.entries(ranges)) one.show(now[key as keyof Glass]);
  };
  const close = following(sync);
  // Once it is in the page.
  requestAnimationFrame(list.reveal);
  return {
    element: h(
      "section",
      { class: "section backdrop-gallery" },
      h("h2", { class: "eyebrow", attrs: { id: title } }, t("backdrops.title")),
      h("div", { class: "card panel" }, hidden, h("p", { class: "backdrop-about" }, t("backdrops.about")), list.element, h("div", { class: "backdrop-bar" }, h("div", { class: "action-row" }, ...add.elements), credit), controls, h("div", { class: "backdrop-end" }, reset)),
    ),
    sync,
    close,
  };
}

/** The button on Play: the same pictures in a panel over the page. None where no picture shows. */
export function quickBackground(app: App): HTMLElement[] {
  if (!showsPicture()) return [];
  const title = newId("backdrops");
  let end: ((back: boolean) => void) | undefined;
  const opener = button({ text: t("backdrops.title"), glyph: "E8B9", click: () => (end ? end(true) : open()) });
  opener.setAttribute("aria-haspopup", "dialog");
  opener.setAttribute("aria-expanded", "false");

  const open = () => {
    const list = pictures(app, title);
    const add = adders(app);
    const more = button({ text: t("backdrops.more"), glyph: "E713", look: "ghost", click: () => (end?.(false), app.show("Customization")) });
    const popup = h(
      "div",
      { class: "backdrop-quick", attrs: { popover: "manual", role: "dialog", "aria-labelledby": title } },
      h("div", { class: "backdrop-quick-head" }, h("h2", { attrs: { id: title } }, t("backdrops.title")), more),
      list.element,
      h("div", { class: "backdrop-bar" }, h("div", { class: "action-row" }, ...add.elements)),
    );
    const sync = () => (opener.isConnected ? (list.sync(), add.sync()) : end?.(false));
    // Ends where the buttons of the page do.
    const put = () => {
      const { top, bottom } = opener.getBoundingClientRect();
      const { right } = opener.parentElement!.getBoundingClientRect();
      place(popup, { left: right - popup.getBoundingClientRect().width, top, bottom }, 8);
    };
    const over = new AbortController();
    const { signal } = over;
    const stops = [following(sync), app.facts.subscribe((name) => name === "backdrops" && sync())];
    end = (back) => {
      end = undefined;
      over.abort();
      for (const stop of stops) stop();
      opener.setAttribute("aria-expanded", "false");
      popup.remove();
      if (back) opener.focus();
    };
    // Beside the button in the page, so Tab goes on from there. A dialog over it is not a click elsewhere.
    addEventListener("pointerdown", ({ target }) => !popup.contains(target as Node) && !opener.contains(target as Node) && !(target as Element).closest("dialog") && end?.(false), { capture: true, signal });
    addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      event.stopPropagation();
      end?.(true);
    }, { capture: true, signal });
    addEventListener("resize", put, { signal });
    opener.after(popup);
    sync();
    popup.showPopover();
    put();
    list.reveal();
    opener.setAttribute("aria-expanded", "true");
    list.element.querySelector<HTMLElement>('[tabindex="0"]')?.focus();
  };
  return [opener];
}
