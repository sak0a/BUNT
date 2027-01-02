// What the Play page says, put together from the facts.
import { languageTag, t } from "../../state/i18n.ts";
import type { PlayProfile, PlayStatus, Session } from "./facts.ts";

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

/** This PC's series: "RX 9000", "RTX 40 Series". */
const familyName = ({ own, family, polaris }: PlayProfile): string => (own === "Auto" && family && !polaris && /\d$/.test(family) ? t("ui.gpuSeries", family) : (family ?? ""));

/** The profile in use, in a few words. */
export const profileName = (profile: PlayProfile): string => (profile.picked === "Auto" ? profile.model || familyName(profile) : "") || profile.picked;

/** The graphics card the automatic part is for, and whether the player has to do something about it. */
export function cardLine(profile: PlayProfile | undefined, gpu: string | undefined): { text: string; warn: boolean } | undefined {
  if (!profile || gpu === undefined) return undefined;
  if (profile.generic) return { text: t("quality.tunedGeneric"), warn: true };
  if (!profile.own) return { text: t("quality.tunedNone"), warn: true };
  return { text: t("quality.tuned", profile.model ?? gpu), warn: false };
}
