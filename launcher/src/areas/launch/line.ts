// The second line of the bar at the bottom: for which card the launcher set things up, then what else the start uses.
// It is put together from the plan's summary, which the log has: "RX 9000  |  Series X, 1440p, FSR Quality, 60 fps + FSR
// 2x frame gen, smooth compiles, Anti-Lag 2".
import { t } from "../../state/i18n.ts";
import type { PlayProfile } from "../play/facts.ts";
import type { Launch } from "./facts.ts";

/** At the commas that are not inside brackets. */
const split = (list: string) => list.split(/,\s+(?![^(]*\))/);

export function aboutLine({ summary, headline }: Pick<Launch, "summary" | "headline">, profile: PlayProfile | undefined, gpu: string): string {
  const [start = "", rest = ""] = summary.split(/\s+\|\s+(.*)/s);
  const [level = "", ...chosen] = headline.split(" · ");
  const [console = "", more = ""] = rest.split(`, ${chosen.join(", ")}`);
  const [, frames, others = ""] = /^(?: \+ (.+?) frame gen)?(?:,\s+)?(.*)$/s.exec(more) ?? [];
  const card = !profile || profile.generic || !profile.own ? start.replace(/\s*\(lighter\)$/, "") : t("quality.tunedFor", profile.model ?? gpu);
  return [
    card,
    // A level has said how much detail there is.
    level.startsWith("Auto") && start.endsWith("(lighter)") && t("launch.lighter"),
    console !== "Series X" && console,
    frames && t("launch.frames", frames),
    ...split(others).filter((part) => !part.startsWith("quality ")),
  ].filter(Boolean).join(" · ");
}
