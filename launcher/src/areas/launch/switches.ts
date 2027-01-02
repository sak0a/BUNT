// What the reference of the switches shows of the next launch: Update-SwitchActive in the PowerShell launcher.
import { t } from "../../state/i18n.ts";
import { schema } from "../../state/schema.ts";
import { savedSwitches } from "../../state/values.ts";
import type { Launch } from "./facts.ts";

export interface SwitchValues {
  /** What the launcher sets with every choice at its default, or what the engine does without the switch. */
  stock: string | undefined;
  /** The same with the choices as they are. */
  active: string | undefined;
  changed: boolean;
}

/** The switches the guide lists on a PC with such a graphics card. */
export function switchesFor(generation: string | undefined): typeof schema.switches {
  return schema.switches.filter(({ generations }) => !generations || (generation !== undefined && generations.includes(generation)));
}

/**
 * The switches the player set by hand that are not among the `known` ones, once each, with the value that counts: the
 * last. They stand below the reference, so that it shows everything that is set.
 */
export function manualSwitches(list: string, known: ReadonlySet<string>): { name: string; value: string }[] {
  const found = new Map<string, string>();
  for (const entry of savedSwitches(list).split(";")) {
    const [, name, value] = /^(JAXE_\w+)=(.*)$/i.exec(entry.trim()) ?? [];
    if (name && !known.has(name.toUpperCase())) found.set(name.toUpperCase(), value!);
  }
  return [...found].map(([name, value]) => ({ name, value }));
}

/** Copy-ExtraSwitches: puts the player's own switches on the clipboard, all of them. Returns what to say. */
export async function copySwitches(list: string): Promise<string> {
  const text = savedSwitches(list);
  if (!text) return t("sw.empty");
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    return t("sw.copyFailed");
  }
  return t("sw.copied");
}

export function switchValues({ name, unset }: { name: string; unset: string }, { stock, active }: Launch): SwitchValues {
  const [before, now] = [stock[name] ?? (unset || undefined), active[name] ?? (unset || undefined)];
  // As PowerShell compares: "Off" is "off".
  return { stock: before, active: now, changed: before?.toLowerCase() !== now?.toLowerCase() };
}
