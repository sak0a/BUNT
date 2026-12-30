// The two references: the game's keys, and every JAXE_ switch.
import type { App } from "../app.ts";
import { copySwitches, manualSwitches, switchesFor, switchValues } from "../areas/launch/switches.ts";
import { defaults, isChanged } from "../areas/controls/rules.ts";
import { button } from "../controls/button.ts";
import { openDialog } from "../controls/dialog.ts";
import { setTip } from "../controls/tooltip.ts";
import { h, newId } from "../dom.ts";
import { icon } from "../icons/index.ts";
import { t } from "../state/i18n.ts";
import { schema } from "../state/schema.ts";
import { withSwitch } from "../state/values.ts";
import { note } from "./parts.ts";

/** Whether the player has other keys in the game than the ones in the guide. With a file it cannot read it has those. */
function hasOwnKeys({ facts: { known } }: App): boolean {
  const { controls } = known;
  if (!controls || controls.unreadable || controls.encoding) return false;
  return Object.keys(defaults).some((action) => isChanged(controls.keys, action));
}

export function openKeybindsGuide(app: App): void {
  const cards = schema.keybinds.map(({ title, keyWidth, keys }) => {
    const list = h("dl", { class: "keys" }, ...keys.map(([key, action]) => h("div", {}, h("dt", {}, h("kbd", {}, t(`g.${key}`))), h("dd", {}, t(`g.${action}`)))));
    list.style.setProperty("--keys", `${keyWidth}px`);
    return h("section", { class: "card guide-card" }, h("h3", {}, t(`g.${title}`)), list);
  });
  // The first two cards on the left, as in the PowerShell launcher.
  const body = h("div", { class: "guide", attrs: { tabindex: 0 } }, h("p", { class: "guide-note" }, t(hasOwnKeys(app) ? "controls.guideOwn" : "ctl.note")), note(t("controls.scheme")), h("div", { class: "guide-columns" }, h("div", {}, ...cards.slice(0, 2)), h("div", {}, ...cards.slice(2))));
  void openDialog({
    title: t("ctl.title"),
    width: 980,
    height: 760,
    body,
    buttons: [
      { text: t("ctl.open"), glyph: "E70F", click: () => app.open("bindings") },
      { text: t("ui.close"), look: "accent", first: true },
    ],
  });
}

/** The switches about this PC's graphics card stand out in the table; this line below it says for which card. */
function hardwareLine({ facts: { known } }: App): string {
  const { launch, hardware } = known;
  if (!launch || !hardware?.gpu) return "";
  const memory = hardware.vramGb ? `${hardware.vramGb} GB VRAM` : t("sw.vramUnknown");
  return t(launch.hardware.length ? "sw.hwYes" : "sw.hwNo", hardware.gpu, hardware.generation, memory);
}

/** Show-SwitchesGuide. `at` names the switch whose row it opens at, for the search. */
export function openSwitchesGuide(app: App, at?: string): void {
  interface Entry {
    name: string;
    example: string;
    unset: string;
    about: string;
    /** Set by the player and not in the reference. */
    manual?: boolean;
  }
  const reference: Entry[] = switchesFor(app.facts.known.hardware?.generation).map((entry) => ({ ...entry, about: t(`sw.${entry.name}`) }));
  const known = new Set(reference.map(({ name }) => name));
  const byHand = () => manualSwitches(app.settings.values.Extra ?? "", known);
  const entries = [...reference, ...byHand().map(({ name, value }) => ({ name, example: value, unset: "", about: t("sw.manual"), manual: true }))];
  let picked: Entry | undefined;

  const name = h("h3", { class: "mono" });
  const text = h("p");
  const status = h("p", { class: "switch-status", attrs: { role: "status" } });
  text.textContent = t("sw.pick");
  status.textContent = t("sw.status");
  const label = newId("value");
  const input = h("input", { class: "text mono", attrs: { type: "text", spellcheck: "false", autocomplete: "off", id: label }, onkeydown: (event) => event.key === "Enter" && insert() });
  const insertButton = button({ text: t("sw.insert"), glyph: "E710", look: "accent", click: () => insert() });

  const card = h("p", { class: "switch-card", attrs: { id: newId("card") } });
  const table = h("tbody");
  const titles = ["sw.colName", "sw.colStock", "sw.colActive", "sw.colDesc"].map((key) => h("th", { attrs: { scope: "col" } }, t(key)));
  const board = h("div", { class: "card switch-table" }, h("table", { attrs: { role: "grid" } }, h("thead", {}, h("tr", {}, ...titles)), table));
  const lines = entries.map((entry) => {
    const [stock, active] = [h("td", { class: "mono" }), h("td", { class: "mono" })];
    const mark = h("span", { class: "switch-mark" }, icon("E950", 14));
    const about = h("td", { class: "switch-text" }, entry.about);
    const line = h(
      "tr",
      {
        attrs: { tabindex: -1, "aria-selected": "false" },
        onclick: () => pick(entry),
        ondblclick: () => insert(),
        onfocus: () => pick(entry),
      },
      h("td", { class: "mono" }, entry.name, mark),
      stock,
      active,
      about,
    );
    setTip(about, entry.about);
    table.append(line);
    return { entry, line, mark, stock, active };
  });

  const valuesOf = (entry: Entry) => {
    const { launch } = app.facts.known;
    // The backend tells the values of the reference alone. Of the others the window knows what the player wrote.
    const own = entry.manual ? byHand().find((other) => other.name === entry.name)?.value || undefined : undefined;
    return entry.manual ? { stock: undefined, active: own, changed: own !== undefined } : launch && switchValues(entry, launch);
  };
  const showValues = () => {
    const { launch } = app.facts.known;
    for (const { entry, line, mark, stock, active } of lines) {
      const values = valuesOf(entry);
      const text = (value: string | undefined) => (launch ? (value ?? t("launch.notSet")) : "–");
      stock.textContent = text(values?.stock);
      active.textContent = text(values?.active);
      active.classList.toggle("own", values?.changed ?? false);
      active.classList.toggle("none", values?.active === undefined);
      const mine = launch?.hardware.includes(entry.name) ?? false;
      mark.hidden = !mine;
      line.classList.toggle("mine", mine);
      if (mine) line.setAttribute("aria-describedby", card.id);
      else line.removeAttribute("aria-describedby");
    }
    card.textContent = hardwareLine(app);
    card.hidden = !card.textContent;
  };
  const pick = (entry: Entry) => {
    if (picked === entry) return;
    picked = entry;
    showPicked();
    name.textContent = entry.name;
    text.textContent = entry.about;
    input.value = valuesOf(entry)?.active ?? entry.example;
  };
  /** Shows which row is picked. Without one, Tab goes to the first that is there. */
  const showPicked = () => {
    const first = lines.find(({ line }) => !line.hidden);
    for (const { entry, line } of lines) {
      line.setAttribute("aria-selected", String(entry === picked));
      line.tabIndex = (picked ? entry === picked : line === first?.line) ? 0 : -1;
    }
  };

  // Update-SwitchFilter.
  const findLabel = newId("find");
  const find = h("input", { class: "text", attrs: { type: "search", spellcheck: "false", autocomplete: "off", id: findLabel }, oninput: () => filter() });
  const count = h("p", { class: "switch-count", attrs: { role: "status" } });
  const filter = () => {
    const wanted = find.value.trim().toLowerCase();
    for (const { entry, line } of lines) line.hidden = ![entry.name, entry.about].some((own) => own.toLowerCase().includes(wanted));
    count.textContent = `${lines.filter(({ line }) => !line.hidden).length} / ${lines.length}`;
    // Insert must not mean a switch that is out of sight.
    if (lines.some(({ entry, line }) => entry === picked && line.hidden)) {
      picked = undefined;
      input.value = name.textContent = status.textContent = "";
      text.textContent = t("sw.pick");
    }
    showPicked();
    board.scrollTop = 0;
  };
  const insert = () => {
    if (!picked) return void (status.textContent = t("sw.pickFirst"));
    const value = input.value.trim();
    if (value.includes(";")) return void (status.textContent = t("sw.semi"));
    app.edit({ Extra: withSwitch(app.settings.values.Extra ?? "", picked.name, value) });
    status.textContent = t("sw.added", picked.name, value);
  };
  table.addEventListener("keydown", (event) => {
    const there = lines.filter(({ line }) => !line.hidden);
    const at = there.findIndex(({ entry }) => entry === picked);
    const steps: Record<string, number> = { ArrowUp: -1, ArrowDown: 1, PageUp: -10, PageDown: 10, Home: -there.length, End: there.length };
    if (event.key === "Enter") insert();
    else if (event.key in steps) there[Math.max(0, Math.min(there.length - 1, at + steps[event.key]!))]?.line.focus();
    else return;
    event.preventDefault();
  });

  showValues();
  filter();
  insertButton.disabled = input.disabled = !app.settings.editable;
  const stop = app.facts.subscribe((name) => (name === "launch" || name === "hardware") && showValues());
  const body = h(
    "div",
    { class: "switches" },
    h("p", { class: "guide-note" }, t("sw.note")),
    h(
      "div",
      { class: "switch-find" },
      h("label", { attrs: { for: findLabel } }, t("sw.find")),
      find,
      count,
      button({ text: t("sw.copy"), glyph: "E8C8", click: () => void copySwitches(app.settings.values.Extra ?? "").then((said) => (status.textContent = said)) }),
    ),
    board,
    h("div", { class: "card switch-about" }, name, text),
    h("div", { class: "switch-insert" }, h("label", { attrs: { for: label } }, t("sw.value")), input, insertButton, status),
    card,
  );
  void openDialog({ title: t("sw.title"), width: 1120, height: 800, body, buttons: [{ text: t("ui.close"), first: true }] }).then(stop);
  const wanted = at === undefined ? undefined : lines.find(({ entry }) => entry.name === at);
  // Picked and in view, but not focused: there Enter would add the switch, and here it still closes the guide.
  if (wanted) {
    pick(wanted.entry);
    wanted.line.scrollIntoView({ block: "center" });
  }
}
