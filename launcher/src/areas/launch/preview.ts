import type { PreviewArea, World } from "../preview.ts";
import { isOwn, levelOf, levels, pickOf, tableRows } from "../../state/quality.ts";
import { schema } from "../../state/schema.ts";
import type { Launch } from "./facts.ts";

// The real plan of an RX 9070 XT, first with the defaults and then with the sample settings.
const stock = {
  JAXE_UPSCALER: "fsr",
  JAXE_ANTILAG2: "1",
  JAXE_DISPLAY_MODE: "borderless",
  JAXE_PRESENT_CAP: "1",
  JAXE_RT_FAST_TRACE: "1",
  JAXE_SHADER_OPT: "16716287",
  JAXE_CONTROLS: "auto",
  JAXE_OBJECT_DIRECT: "1",
  JAXE_FEED_DIRECT: "1",
  JAXE_PIPELINE_SMOOTH: "1",
  JAXE_TITLE_PRIO_CLAMP: "1",
  JAXE_GUARD_MESH_INDIRECT: "0",
  JAXE_DOF: "off",
  JAXE_WEATHER_FIX: "1",
  JAXE_RAIN_FIX: "1",
  JAXE_THEME: "red",
  JAXE_RDNA4: "tiles,probe,limit,mips,prebuild",
  JAXE_NATIVE_RENDER: "0",
  JAXE_MIP_TILES: "0",
  JAXE_VRR_HZ: "0",
  JAXE_DYNAMIC_ASYNC: "0",
  JAXE_BC7_DISK: "0",
  JAXE_FOG_DEFAULT: "title",
  JAXE_PREPARE_AHEAD: "0",
  JAXE_TRANSLATE_DEMAND: "0",
  JAXE_TRANSFER_LANES: "0",
  JAXE_COPY_SHARED_BUDGET: "0",
  JAXE_MIP_SAMPLE_SHADER: "0",
  JAXE_SPARSE_UNMAP_BATCH: "0",
  JAXE_RELAY_COPY_QUEUE: "0",
  JAXE_WORLD_LIGHTING: "0",
  JAXE_UPSCALER_BIAS: "0",
  JAXE_ROAD_GRADIENTS: "auto",
  JAXE_BATCH_SIGNALS: "0",
  JAXE_FED_HEAP_HIGH: "0",
  JAXE_GROUP_BARRIER_LISTS: "0",
  JAXE_RECENT_PIPELINES: "0",
  JAXE_SMEM_VEC: "0",
  JAXE_RETAIN_GEOMETRY: "0",
  JAXE_PIECES_DIRECT: "0",
  JAXE_ALIAS_SHARE: "1",
};
const sample = { JAXE_FRAME_GENERATION: "2x", JAXE_FRAME_GENERATOR: "fsr", JAXE_EVEN_PACING: "1", JAXE_PERF_OVERLAY: "1" };

/** What "Profile" stands for on that PC. */
const profile = {
  Console: "Series X",
  Resolution: "1440p",
  Upscaler: "FSR",
  UpscaleQuality: "75%",
  FrameRate: "60",
  D_texture_detail: "full",
  TextureSharpness: "Soft",
  D_texture_streaming_quality: "medium",
  D_lod_scale: "1",
  D_small_cull_threshold: "1",
  D_tex_lod_scale_global: "1.5",
  Anisotropy: "Game",
  D_directional_shadow_quality: "medium",
  D_local_shadow_quality: "medium",
  D_reflection_quality: "medium",
  D_global_illumination_quality: "medium",
  D_full_size_glass: "off",
  D_full_size_water: "off",
  D_screen_lighting: "off",
  D_rt_directional_shadows: "low",
  D_rt_dynamic_shadows: "on",
  D_particle_quality: "medium",
  D_hair_gpu_memory_budget: "high",
  D_motion_blur: "off",
  D_upscaler_sharpening: "1.0",
  D_exposure: "0.0",
  D_lens_flare_intensity: "1.0",
  MeshGuard: "Off",
  SpeckleFilter: "Off",
};

/** With a level on, its picks. The game's own is what the Series X has. */
function profileOf(values: World["values"]): Record<string, string> {
  const level = levels.indexOf(levelOf(values));
  if (level < 0) return profile;
  const picks = tableRows.map((row): [string, string] => {
    const pick = pickOf(row, level);
    return [row.key, pick === "default" ? row.console || "4" : pick];
  });
  return { ...profile, ...Object.fromEntries(picks) };
}

function levelText(values: World["values"]): string {
  if (schema.consoleMatch.every(([key, value]) => values[key] === value)) return "Console match";
  const own = tableRows.filter((row) => isOwn(row, values)).length;
  return own ? `Custom (${levelOf(values)}, ${own} own ${own === 1 ? "row" : "rows"})` : levelOf(values);
}

/** The sample plan with the Advanced switches on top, so that one inserted in the guide shows there. */
function launch(values: World["values"] = {}): Launch {
  const extra = values.Extra ?? "";
  const own = extra
    .split(";")
    .map((entry) => entry.trim().split(/=(.*)/s))
    .filter(([name, value]) => name && value);
  const level = levelText(values);
  const isMatch = level === "Console match";
  return {
    headline: [level, "1440p", ...(isMatch ? ["native TAA", "no frame limit"] : ["FSR Quality", "60 fps"])].join(" · "),
    summary: isMatch ? "RX 9000  |  Series X, 1440p, native TAA, no frame limit, quality Console match" : "RX 9000  |  Series X, 1440p, FSR Quality, 60 fps + FSR 2x frame gen, smooth compiles, Anti-Lag 2",
    stock,
    active: { ...stock, ...sample, ...Object.fromEntries(own) },
    hardware: ["JAXE_HEAP_FIRST_LANE", "JAXE_MESH_COUNTS"],
    profile: profileOf(values),
    support: [],
    nvidia4Gb: false,
  };
}

export const preview: PreviewArea = {
  facts: { launch: launch() },
  actions: {
    testInfo: () => "BUNT 2027.01.02.1, engine 0A1B2C3D\r\nGraphics card: AMD Radeon RX 9070 XT, 16 GB, driver 32.0.1\r\nConsole match: yes (sample)",
    info: (_: null, { values }: World) => `jaxe launch info (sample)\r\nLaunch summary: ${launch(values).summary}`,
  },
  refresh: ({ values, fact }) => fact("launch", launch(values)),
};
