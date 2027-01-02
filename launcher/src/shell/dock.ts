import type { App } from "../app.ts";
import { setTip } from "../controls/tooltip.ts";
import { h } from "../dom.ts";
import { icon } from "../icons/index.ts";
import { aboutLine } from "../areas/launch/line.ts";
import { gapNames, matchGaps, matchHead } from "../state/match.ts";
import { languageCode, t, upper } from "../state/i18n.ts";
import { schema } from "../state/schema.ts";
import { isOn } from "../state/values.ts";
import { tweaks, type Counts } from "./sidebar.ts";

/** For how long the game runs, as the dock says it. */
function since(start: number): string {
  const minutes = Math.floor((Date.now() - start) / 60_000);
  if (minutes < 1) return t("ui.runJust");
  return minutes < 60 ? t("ui.runMin", minutes) : t("ui.runHour", Math.floor(minutes / 60), minutes % 60);
}

const started = (time: number | null) => (time === null ? "" : new Date(time).toTimeString().slice(0, 5));

/** The bar at the bottom: what Play will start, and Play itself. A running job shows in place of the text. */
export function dock(app: App, job: HTMLElement, signal: AbortSignal) {
  let first: string | undefined;
  const run = () => void app.run("start.play");
  const chip = h("button", { class: "tweak-chip", attrs: { type: "button" }, onclick: () => first && app.show(first) });
  const updates = h("input", {
    attrs: { type: "checkbox" },
    onchange: () => app.edit({ CheckUpdatesOnPlay: updates.checked ? "On" : "Off" }),
  });
  // The English texts call it "Check Updates" as a tool and "Check for updates" here; the languages have one for both.
  const label = t("tool.Check Updates");
  const check = h("label", { class: "check" }, updates, h("span", { class: "check-box" }, icon("E73E", 14)), h("span", { class: "check-text" }, label === "Check Updates" ? "Check for updates" : label));
  setTip(check, t("ui.checkOnPlayTip"));
  const playText = h("span", { class: "play-text" });
  const play = h(
    "button",
    { class: "play", attrs: { type: "button", "aria-keyshortcuts": "F5" }, onclick: run },
    icon("E768", 21),
    playText,
    h("span", { class: "play-key", attrs: { "aria-hidden": "true" } }, "F5"),
  );
  const status = h("button", { class: "dock-icon", attrs: { type: "button" }, onclick: () => app.show("Play") });
  const title = h("strong", { class: "dock-title" });
  const summary = h("p", { class: "dock-summary" });
  const text = h("div", { class: "dock-text" }, h("div", { class: "dock-head" }, title, chip), summary);

  /** `others`: the changed settings by page that no quality level sets. The level has a word of its own for those. */
  function sync(others?: Counts): void {
    if (others) {
      const total = [...others.values()].reduce((sum, n) => sum + n, 0);
      first = schema.pages.find((page) => others.get(page.key))?.key;
      // While Console match is on, the line beside it says what differs from it.
      chip.hidden = !total || !!matchGaps(app.facts.known.consoleMatch);
      // The other languages have a text for it that says no more than "changed".
      chip.textContent = languageCode() !== "en" ? tweaks(total) : total === 1 ? t("quality.otherOne") : t("quality.otherMany", total);
    }
    updates.checked = isOn(app.settings.values, "CheckUpdatesOnPlay");
    updates.disabled = !app.settings.editable;

    const { launch, game, playProfile, hardware, consoleMatch } = app.facts.known;
    const running = game?.running ?? false;
    const ready = game?.folder === "ok";
    const state = running ? "running" : ready ? "ready" : "setup";
    if (status.dataset.state !== state) {
      status.dataset.state = state;
      status.replaceChildren(icon({ running: "E7FC", ready: "E73E", setup: "E7BA" }[state], 20));
      const name = t({ running: "ui.runTitle", ready: "ui.ready", setup: "ui.setup" }[state]);
      status.setAttribute("aria-label", name);
      setTip(status, name);
    }
    // First what the player chose and compares with others, then the card and the rest without saying it again.
    const headline = matchHead(launch?.headline ?? "", consoleMatch);
    const about = launch ? aboutLine(launch, playProfile, hardware?.gpu ?? "") : "";
    if (running) title.textContent = `${t("ui.runTitle")}  ·  ${since(game!.since ?? Date.now())}`;
    else title.textContent = headline || t(ready ? "ui.ready" : "ui.setup");
    summary.textContent = running && headline ? `${headline} · ${about}` : about;
    // What is set here counts for the next start.
    const gaps = matchGaps(consoleMatch);
    const all = [gaps?.length && gapNames(gaps), launch?.summary].filter(Boolean).join("\n");
    setTip(text, running ? `${t("ui.runSub", started(game!.since))}\n\n${all}`.trim() : all);

    play.classList.toggle("live", running);
    playText.textContent = upper(running ? t("ui.runChip") : t("btn.play").replace(/\s*-\s*F5$/, ""));
    setTip(play, running ? t("ui.runTip") : "");
    const busy = app.jobs.now !== undefined;
    play.disabled = busy || app.settings.state === "none";
    text.hidden = busy;
  }

  const clock = setInterval(() => app.facts.known.game?.running && sync(), 20_000);
  signal.addEventListener("abort", () => clearInterval(clock));
  return {
    element: h("section", { class: "dock", attrs: { "aria-label": t("nav.Play") } }, status, text, job, check, play),
    play: () => play.click(),
    sync,
  };
}
