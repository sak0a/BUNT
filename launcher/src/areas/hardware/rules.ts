// Rows that depend on the graphics card and on the engine that runs for it: Update-ShaderOptimizerView,
// Update-LensEffectsView, and in Set-Val and Show-Tier of the PowerShell launcher the lock of Global illumination, the
// parts of Hardware support and the rows of FSR.
import { setByRays } from "../../state/quality.ts";
import type { Rules, World } from "../../state/rules.ts";
import { standIns } from "../../state/upscalers.ts";
import type { Availability } from "../../state/values.ts";

const is = (value: string | undefined, other: string) => (value ?? "").toLowerCase() === other.toLowerCase();

const custom = new Set(["StarburstStrength", "GhostStrength", "LensBloom", "LensPrecision", "LensExposure"]);
const overrides = /(^|;)\s*JAXE_(STARBURST|LENS_GHOSTS|SOFT_BLOOM|MASKED_GLARE|UNMASKED_GLARE|GLARE_PRECISION|BLOOM_PRECISION|EXPOSURE_WAIT|UPSCALER_AUTO_EXPOSURE)=/i;

/** The parts of *Hardware support*. */
const parts = new Set(["PackStorage", "PackTextures", "PackRam", "PackApu", "PackDsp"]);

const isCustom = ({ values }: World) => is(values.SupportPack, "Custom");
const isUsed = (key: string, { facts }: World) => facts.launch?.support.includes(key.slice(4).toLowerCase()) ?? false;

/** Only with *Custom* they are the player's to pick, and count. */
function partAvailability(key: string, world: World): Availability {
  if (!isCustom(world)) return { enabled: false };
  const isSkipped = is(world.values[key], "On") && !!world.facts.launch && !isUsed(key, world);
  return { enabled: true, ...(isSkipped && { why: "pack.skipped" }) };
}

/** What they show without the saved picks, which stay for later: with *Auto* what this PC uses. */
function partShown(key: string, world: World): string | undefined {
  if (isCustom(world)) return;
  return is(world.values.SupportPack, "Auto") && isUsed(key, world) ? "On" : "Off";
}

/** Ultra reflections go with High global illumination, except in the older engine. The saved pick stays for later. */
const isLocked = ({ values, facts }: World) => is(values.D_reflection_quality, "ultra") && facts.engine?.old === false;

/** Get-LensEffectsIssue: why the engine cannot do the lens effects. */
function lensIssue({ values, facts: { engine } }: World): string | undefined {
  if (is(values.Engine, "RX 6000 build")) return "hardware.lensNewest";
  if (!engine || engine.lens) return;
  return engine.old ? "hardware.lensNewest" : "hardware.lensUpdate";
}

function lensHint(world: World): string | undefined {
  if (overrides.test(world.values.Extra ?? "")) return "lens.override";
  if (is(world.values.LensEffects, "Soft")) return "lens.soft";
  if (is(world.values.LensEffects, "Custom")) return "lens.custom";
  return;
}

export const rules: Rules = {
  availability({ key }, world) {
    if (parts.has(key)) return partAvailability(key, world);
    const upscaler = (world.values.Upscaler ?? "").toLowerCase();
    if (key === "Upscaler" && standIns.get(upscaler)) return { enabled: true, why: standIns.get(upscaler) };
    // They bring a version of their own.
    if (key === "FsrVersion") return { enabled: !standIns.has(upscaler), resets: true };
    if (key === "ShaderOptimizer" && world.facts.engine?.old) return { enabled: false, why: "probe.newest", resets: true };
    // No way back to the default here: it would replace the saved pick, which the row does not show.
    if (key === "D_global_illumination_quality" && isLocked(world)) return { enabled: false };
    if (key === "RayLevel" && world.facts.engine?.old) return { enabled: false, why: "quality.why.oldRays", resets: true };
    if (setByRays(key, world)) return { enabled: false, why: "quality.why.rays" };
    if (key === "LensEffects") {
      const issue = lensIssue(world);
      return issue ? { enabled: false, why: issue, resets: true } : { enabled: true, why: lensHint(world) };
    }
    return;
  },
  visible({ key }, world) {
    if (custom.has(key)) return !lensIssue(world) && is(world.values.LensEffects, "Custom");
    if (key === "NoExcuseMode") return is(world.values.Upscaler, "NoExcuse-SR");
    if (key === "D_lens_flare_intensity") return !is(world.values.Engine, "RX 6000 build") && world.facts.engine?.flare !== false;
    return;
  },
  // What is only shown is nobody's change.
  base: ({ key }, world) => (parts.has(key) ? partShown(key, world) : undefined),
  shown: ({ key }, world) => {
    if (parts.has(key)) return partShown(key, world);
    return setByRays(key, world) ?? (key === "D_global_illumination_quality" && isLocked(world) ? "high" : undefined);
  },
  counts: ({ key }, world) => (key !== "LensEffects" || !lensIssue(world)) && (!parts.has(key) || isCustom(world)),
};
