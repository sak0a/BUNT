// What the Play page says, put together from the facts.
import { languageTag, t } from "../../state/i18n.ts";
import type { PlayProfile, PlayStatus, Series, Session } from "./facts.ts";

/** Format-CacheSize. */
export function size(bytes: number): string {
  const units: [string, number][] = [["GiB", 2 ** 30], ["MiB", 2 ** 20], ["KiB", 2 ** 10]];
  const [unit, one] = units.find(([, least]) => bytes >= least) ?? ["B", 1];
  return `${(bytes / one).toLocaleString(languageTag(), { maximumFractionDigits: 2, useGrouping: false })} ${unit}`;
}

/** Set-StatusLine: the cache and the mods. `more` is its tooltip. */
export function statusText(status: PlayStatus): { text: string; more?: string } {
  const { cache, dll, luau } = status;
  const off = [status.modsOff && t("ui.statusModsOff"), status.menuOff && t("ui.statusMenuOff")].filter(Boolean);
  const shaders = cache && t("ui.cacheShaders", size(cache.shaders));
  const total = cache ? size(cache.shaders + cache.pipelines + cache.dstorage + cache.other) : t(status.measured ? "ui.unknown" : "ui.cacheMeasuring");
  const summary = [t("ui.cacheTotal", total), shaders].filter(Boolean).join("   ·   ");
  const text = t("ui.statusLine", summary, dll + luau, dll, luau, off.length ? `  (${off.join(", ")})` : "");
  return {
    text: status.saves ? `${text}\n${t("tool.Save Profiles")}  ${status.saves}` : text,
    ...(cache && { more: `${shaders}\n${t("ui.cacheDetails", size(cache.pipelines), size(cache.dstorage), size(cache.other))}` }),
  };
}

/** The advice of Set-LastSessionCard. */
export function sessionTip({ busy, freezes }: Session): string {
  if (busy && busy < 45) return t("ui.lsTipCpu");
  return t(freezes > 2 ? "ui.lsTipFreeze" : "ui.lsTipOk");
}

/** "18:30" */
export const clock = (time: number | string): string => new Date(time).toLocaleTimeString(languageTag(), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" });

/** "24 Dec 18:30": the day comes first in English too, as `d MMM` has it. */
export function dayAndClock(time: string): string {
  const tag = languageTag();
  return `${new Date(time).toLocaleDateString(tag === "en" ? "en-GB" : tag, { day: "numeric", month: "short" })}  ${clock(time)}`;
}

/** What a saved setup says about itself. */
export function setupState(full: boolean, saved: string | null): string {
  if (!full) return t("ui.slotEmpty");
  return saved ? t("ui.slotSaved", saved.slice(0, 16).replace("T", "  ")) : t("ui.slotFull");
}

/** These three always show, so that a player with an unknown card can pick one. */
const always: readonly Series[] = ["RX 9000", "RX 7000", "RX 6000"];

/** Whether a card is there and can be picked: Update-ProfileHardware. The profile follows a graphics card that is known. */
export function cardState(series: Series, profile: PlayProfile | undefined): { isOwn: boolean; isThere: boolean; isFree: boolean } {
  const isOwn = profile?.own === series;
  const isKnown = !!profile?.own;
  return { isOwn, isThere: always.includes(series) || (isKnown ? isOwn : series === "Other"), isFree: !!profile && (!isKnown || isOwn) };
}

/** This PC's series: "RX 9000", "RTX 40 Series". */
const familyName = ({ own, family, polaris }: PlayProfile): string => (own === "Auto" && family && !polaris && /\d$/.test(family) ? t("ui.gpuSeries", family) : (family ?? ""));

/** The profile in use, in a few words. */
export const profileName = (profile: PlayProfile): string => (profile.picked === "Auto" ? profile.model || familyName(profile) : "") || profile.picked;

/** Name and description of a card. The one of this PC has the name of its graphics card. */
export function cardText({ series, text }: { series: Series; text: string }, profile: PlayProfile | undefined, nvidia4Gb = false): [name: string, about: string] {
  const [name = "", about = ""] = t(text).split("\n");
  if (!profile || profile.own !== series) return [name, about];
  const own = profile.model ?? familyName(profile);
  if (nvidia4Gb) return [own, `${familyName(profile)} / NVIDIA 4 GB`];
  return [own, profile.polaris ? t("ui.polarisAuto") : about];
}

/** What stands beside the heading of the cards, and whether it warns. */
export function cardHint(profile: PlayProfile | undefined, gpu: string): [text: string, tone: "plain" | "good" | "warn"] {
  if (!profile?.own) return [t("ui.profileReset"), "plain"];
  return profile.generic ? [t("ui.genericActive"), "warn"] : [t("ui.gpuIdentified", gpu, familyName(profile)), "good"];
}
