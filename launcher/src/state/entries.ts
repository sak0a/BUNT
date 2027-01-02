// What the search looks through: every setting, tool, fix, switch of the guide and card of Play and System with its
// texts, in the language of now.
import raw from "../../schema/controls.json" with { type: "json" };
import { choiceText, has, helpParagraphs, t } from "./i18n.ts";
import { rows, schema, type Page, type Row, type Section } from "./schema.ts";
import type { Entry } from "./search.ts";
import { withoutStar } from "./values.ts";

const controls = raw.controls as [string, string[]][];

export interface Card {
  /** The page it belongs to. A switch of the guide belongs to System, where the guide opens. */
  page: "Graphics" | "Saves" | "Shaders" | "Mods" | "Neural" | "Tools" | "Fixes" | "Controls" | "Play" | "Customization" | "System";
  id: string;
  group: string;
  glyph: string;
  name: string;
  text: string;
}

// Keep the tool IDs stable for search and the backend while grouping actions by task.
const destinations: Partial<Record<Card["page"], string[]>> = {
  Play: ["Preview Launch", "Resume Previous Launch", "Start Benchmark Preset", "Copy Test Info", "Copy Launch Info"],
  Graphics: ["Get XeSS", "AMD Fluid Motion Frames"],
  Controls: ["Export Bindings", "Import Bindings"],
  System: ["Export Settings", "Import Settings", "Reset Game Settings", "Portable Profile", "Reset All Settings", "Create Desktop Shortcut", "Update DirectX"],
  Neural: ["Get AMD-NR Suite", "Get AMD-NR Mochi", "Get AMD-NR Launcher", "Open AMD-NR Folder", "Get ANR FG"],
  Mods: ["Delete Mod", "Mod Order", "Open Mods Folder", "Open VISE Scripts Folder", "Update Multiplayer", "Update VISE", "Update Kerosene", "Restore managed Kerosene", "Get Custom Radio"],
};

function toolPage(name: string, group: string): Card["page"] {
  for (const [page, names] of Object.entries(destinations)) {
    if (names.includes(name)) return page as Card["page"];
  }
  return group === "Saves" || group === "Shaders" ? group : "Tools";
}

// Use the same section labels on the page and in the search index.
function toolSection(page: Card["page"], name: string): string {
  switch (page) {
    case "Play":
      return t(["Start Benchmark Preset", "Copy Test Info", "Benchmark History"].includes(name) ? "play.benchmarks" : "play.launchTools");
    case "Tools":
      if (name === "Save Logs" || name === "Open Logs") return t("manage.diagnostics");
      if (name === "Check Updates" || name === "Switch Version") return t("manage.updates");
      return t("manage.support");
    case "System":
      if (name === "Update DirectX") return t("manage.dependencies");
      if (name === "Reset Game Settings" || name === "Reset All Settings") return t("manage.reset");
      return t("manage.configuration");
    case "Shaders":
      if (name === "Repair Pipelines" || name === "Fix Shaders") return t("manage.repair");
      if (name === "Cache Storage" || name === "Shader Cache Folder") return t("manage.cache");
      return t("manage.packages");
    case "Mods": return t("manage.addons");
    case "Saves": return t("nav.Saves");
    case "Neural": return "AMD-NR";
    default: return t("manage.actions");
  }
}

/** Tools that became something else than in the PowerShell launcher: the keys of their name and text. */
const renamed: Record<string, readonly [name: string, text: string]> = {
  "Tester Key": ["reports.testerLogin", "reports.testerAbout"],
};

/** The cards of the Play page: their headings, and what they say at one time or another, whatever the PC is. */
const play: readonly { id: string; name: string; texts: readonly string[] }[] = [
  { id: "folder", name: "play.gameFolder", texts: ["ui.setup", "ui.setupSub", "play.openGame", "play.openSaves"] },
  { id: "hardware", name: "hardware.thisPc", texts: ["ui.pageTitle", "ui.pageDesc"] },
  { id: "profiles", name: "quality.graphicsCard", texts: ["quality.pickCard", "play.prof.RX 9000", "play.prof.RX 7000", "play.prof.RX 6000", "play.prof.Other"] },
  { id: "quick", name: "sec.Quick setup", texts: ["play.detect", "ui.detectDesc", "play.tune", "play.tuneNote"] },
  { id: "session", name: "sec.Last session", texts: ["ui.lsNone"] },
  { id: "setups", name: "sec.Saved setups", texts: ["slot.Load", "slot.Save", "slot.rename"] },
];

/** The cards between the settings of System, in the same way. */
const system: typeof play = [{ id: "assistants", name: "mcp.title", texts: ["mcp.about", "mcp.level", "mcp.manual", "mcp.manual.entry"] }];

/** The cards beside the fixes, in the same way. */
const fixes: typeof play = [{ id: "shaderHeap", name: "fixes.heapTitle", texts: ["fixes.heapSetWhat", "fixes.heapEffect"] }];

/** The switches of the guide by name: two of them are there twice, for different graphics cards. */
export const switchNames: readonly string[] = [...new Set(schema.switches.map(({ name }) => name))];

/** The tools, the fixes, the actions of the game that have keys, the cards of Play and System and the switches. */
export function allCards(): Card[] {
  return [
    ...schema.tools.map(({ group, icon: glyph, name }): Card => {
      const page = toolPage(name, group);
      return {
        page,
        id: `Tools/${name}`,
        group: toolSection(page, name),
        glyph,
        name: t(renamed[name]?.[0] ?? `tool.${name}`),
        text: t(renamed[name]?.[1] ?? `tooldesc.${name}`),
      };
    }),
    { page: "Customization", id: "Customization/background", group: "", glyph: "E8B9", name: t("backdrops.title"),
      text: [t("backdrops.about"), t("backdrops.link"), t("backdrops.glass"), t("backdrops.blur"), t("backdrops.brightness"), t("backdrops.colors")].join(" ") },
    { page: "Customization", id: "Customization/layouts", group: "", glyph: "E790", name: t("home.library"),
      text: [t("nav.Customization"), t("home.preset"), t("home.edit"), t("home.import"), t("home.export")].join(" ") },
    // History is a launcher-only action, separate from the PowerShell tool list.
    {
      page: "Play", id: "Tools/Benchmark History", group: toolSection("Play", "Benchmark History"),
      glyph: "E81C", name: t("tune.history.title"), text: t("tune.history.about"),
    },
    ...schema.fixes.map(({ key, icon: glyph }): Card => ({ page: "Fixes", id: `Fixes/${key}`, group: "", glyph, name: t(`fix.${key}.title`), text: t(`fix.${key}.desc`) })),
    ...fixes.map(({ id, name, texts }): Card => ({ page: "Fixes", id: `Fixes/${id}`, group: "", glyph: "", name: t(name), text: texts.map((key) => t(key)).join(" ") })),
    ...controls.map(([key]): Card => ({ page: "Controls", id: `Controls/${key}`, group: t("controls.title"), glyph: "", name: t(`controls.act.${key}`), text: has(`controls.act.${key}.about`) ? t(`controls.act.${key}.about`) : "" })),
    ...play.map(({ id, name, texts }): Card => ({ page: "Play", id: `Play/${id}`, group: "", glyph: "", name: t(name), text: texts.map((key) => t(key)).join(" ") })),
    ...system.map(({ id, name, texts }): Card => ({ page: "System", id: `System/${id}`, group: "", glyph: "", name: t(name), text: texts.map((key) => t(key)).join(" ") })),
    ...switchNames.map((name): Card => ({ page: "System", id: `Switches/${name}`, group: t("lbl.Extra"), glyph: "E8FD", name, text: t(`sw.${name}`) })),
  ];
}

/** Words a player may type that are in no name or help text, from the PowerShell launcher's search. */
const extra: Record<string, string> = {
  Controls: "keybinds bindings rebind remap keys buttons",
  Theme: "look glass",
  LensEffects: "starburst streaks ghosts bloom flare glare precision exposure",
  AmdNrQuickNr: "dlss 5 dlss5 mochi amd-nr",
  Quality: "detail preset level graphics quality low medium high ultra",
};

/**
 * Other names for a thing, separated by commas, in any language: abbreviations, and what players call it elsewhere.
 * Typed as a whole, one of them finds its setting or card before everything that only mentions the word.
 */
export const otherNames: Record<string, string> = {
  Quality: "graphics quality, quality preset, preset, detail, details, gpu profile, profile, rx 9000, rx 7000, rx 6000, maximum",
  Resolution: "res, screen resolution, display resolution",
  CameraFov: "fov, field of view",
  Hdr: "hdr10, high dynamic range",
  Anisotropy: "af, anisotropic, anisotropic filtering, anisotropy",
  VSync: "vertical sync, tearing",
  Upscaler: "upscaling, super resolution, fsr, xess",
  UpscaleQuality: "render scale, resolution scale, render resolution",
  Taa: "aa, anti aliasing, antialiasing",
  FrameRate: "fps, fps cap, fps limit, fps limiter, frame limit, frame limiter, frame rate limit, framerate, max fps, bildrate",
  StreamBudget: "vram, video memory",
  D_texture_detail: "texture quality, texture detail",
  D_lod_scale: "lod, level of detail",
  DrawDistance: "view distance, render distance, sichtweite",
  D_directional_shadow_quality: "shadow quality",
  D_global_illumination_quality: "gi",
  D_rt_directional_shadows: "rt, ray tracing, raytracing, ray traced, dxr",
  D_rt_dynamic_shadows: "rt, ray tracing, raytracing, ray traced, dxr",
  DepthOfField: "dof, bokeh",
  D_upscaler_sharpening: "sharpness, sharpen",
  D_exposure: "brightness, gamma",
  FrameGen: "fg, framegen, frame gen, frame interpolation",
  AmdNrFgMode: "mfg, multi frame generation",
  AntiLag: "antilag, latency, input lag",
  AmdNrQuickNr: "nr",
  AmdNrRtgi: "ray tracing, raytracing, ray traced global illumination",
  FwOn: "reprojection, timewarp",
  FirstPerson: "fpp, first person",
  Multiplayer: "mp, online, coop",
  UiScale: "dpi, zoom",
  DiscordPresence: "rpc",
  Window: "display mode, window mode",
  Overlay: "fps counter, performance overlay",
  Intro: "intro, skip intro, logos",
  Extra: "switches, environment variables, env, launch options, arguments, overrides, flags",
  "Play/hardware": "hardware, specs, pc, gpu, graphics card, vram, ram, cpu, processor, rebar, resizable bar, page file, pagefile",
  "Play/quick": "auto tune, autotune, detect",
  "Play/setups": "slots, presets",
  "Customization/background": "wallpaper, backdrop, background image, photo, picture, glass, hintergrundbild",
  "System/assistants": "mcp, claude, claude code, codex, chatgpt, ai, ki",
};

/**
 * The switches of the engine that a setting decides, from src-tauri/src/launch: what the player reads in the guide, in
 * a log or in a report, and types to find the setting behind it.
 */
export const switchesOf: Record<string, string> = {
  Resolution: "BUNT_ULTRAWIDE BUNT_ULTRAWIDE_OPTIONS",
  Hdr: "BUNT_HDR BUNT_HDR_PAPER_WHITE",
  HdrPaperWhite: "BUNT_HDR_PAPER_WHITE",
  Anisotropy: "BUNT_ANISOTROPY BUNT_ANISOTROPY_ALL",
  VSync: "BUNT_VSYNC",
  Upscaler: "BUNT_UPSCALER",
  FsrVersion: "BUNT_FSR_FG_VERSION",
  Taa: "BUNT_UPSCALER",
  PauseFps: "BUNT_PAUSE_FPS",
  LoadingFps: "BUNT_LOADING_FPS",
  BackgroundFps: "BUNT_BACKGROUND_FPS",
  UploadMode: "BUNT_FEED_DIRECT BUNT_GPU_UPLOAD BUNT_STAGED_UPLOAD_BATCH",
  DirectObjects: "BUNT_OBJECT_DIRECT",
  DirectPieces: "BUNT_PIECES_DIRECT",
  UploadReserve: "BUNT_UPLOAD_RESERVE_MB",
  MemoryManagement: "BUNT_MEMORY_AUTO",
  StreamBudget: "BUNT_STREAM_AUTO",
  CrashFix: "BUNT_HEAP_FIRST_LANE BUNT_MESH_COUNTS BUNT_RX6000_LIVE_LANES BUNT_RX6000_QUAD_EDGES BUNT_RX6000_GLASS_OPT",
  MeshGuard: "BUNT_GUARD_MESH_INDIRECT",
  Engine: "BUNT_SHADER_REPLACE",
  CrowdDensity: "BUNT_CROWD_DENSITY",
  TrafficDensity: "BUNT_TRAFFIC_DENSITY",
  ShadowDistance: "BUNT_SHADOW_DISTANCE",
  ShadowCascades: "BUNT_SHADOW_CASCADES",
  D_reflection_quality: "BUNT_FULL_SIZE_REFLECTIONS",
  WeatherFix: "BUNT_WEATHER_FIX",
  RainFix: "BUNT_RAIN_FIX",
  Vignette: "BUNT_VIGNETTE",
  DepthOfField: "BUNT_DOF",
  SpeckleFilter: "BUNT_MOTION_DENOISE",
  HeatHaze: "BUNT_HEAT_HAZE",
  LensEffects: "BUNT_STARBURST BUNT_LENS_GHOSTS BUNT_SOFT_BLOOM",
  StarburstStrength: "BUNT_STARBURST",
  GhostStrength: "BUNT_LENS_GHOSTS",
  LensBloom: "BUNT_SOFT_BLOOM",
  LensPrecision: "BUNT_GLARE_PRECISION BUNT_BLOOM_PRECISION",
  LensExposure: "BUNT_UPSCALER_AUTO_EXPOSURE",
  FrameGen: "BUNT_XESS_FG BUNT_XESS_FG_UNCAPPED BUNT_FRAME_GENERATION BUNT_FRAME_GENERATOR BUNT_REFLEX BUNT_FG_LABEL BUNT_EVEN_PACING",
  FsrFgPacing: "BUNT_FSR_FG_SWAPCHAIN",
  AntiLag: "BUNT_ANTILAG2",
  AmdNrFgMode: "BUNT_XESS_FG BUNT_XESS_FG_UNCAPPED BUNT_FRAME_GENERATION BUNT_FRAME_GENERATOR",
  AmdNrRuntime: "BUNT_NR_SHOWN",
  AmdNrRtgi: "BUNT_NR_SHOWN",
  AmdNrGi: "BUNT_NR_SHOWN",
  AmdNrLook: "BUNT_NR_SHOWN",
  AmdNrEnabled: "BUNT_NR_SHOWN BUNT_NR_PROXY",
  AmdNrProxy: "BUNT_NR_PROXY",
  FwOn: "BUNT_FRAME_WARP",
  FwWithFg: "BUNT_FRAME_WARP_WITH_FG",
  FwEdge: "BUNT_FRAME_WARP_EDGE",
  FwSmooth: "BUNT_FRAME_WARP_SMOOTH",
  FwPad: "BUNT_FRAME_WARP_PAD_DPS",
  FwOverscan: "BUNT_FRAME_WARP_OVERSCAN",
  FwStrength: "BUNT_FRAME_WARP_STRENGTH",
  FwMaxDeg: "BUNT_FRAME_WARP_MAX_DEG",
  FwFov: "BUNT_FRAME_WARP_FOV",
  Controls: "BUNT_CONTROLS BUNT_MNK BUNT_INPUT_BACKEND",
  Prompts: "BUNT_PROMPTS",
  DsNative: "BUNT_DUALSENSE",
  DsStrength: "BUNT_DS_TRIGGER_STRENGTH",
  DsLight: "BUNT_DS_LIGHTBAR",
  DsHaptics: "BUNT_DS_HAPTICS",
  DsGain: "BUNT_HAPTICS_GAIN_DB",
  DsWireless: "BUNT_DS_BT_AUDIO",
  DsSpeaker: "BUNT_DUALSENSE_SPEAKER",
  DsRoute: "BUNT_PAD_ROUTE",
  DsGyro: "BUNT_DS_GYRO",
  DsTouch: "BUNT_DS_TOUCHPAD",
  DsSwipeUp: "BUNT_DS_SWIPE_UP",
  DsSwipeDown: "BUNT_DS_SWIPE_DOWN",
  DsSwipeLeft: "BUNT_DS_SWIPE_LEFT",
  DsSwipeRight: "BUNT_DS_SWIPE_RIGHT",
  FirstPerson: "BUNT_FIRST_PERSON",
  Mods: "BUNT_NO_MODS",
  Ultimate: "BUNT_OWNED_ADDONS",
  Theme: "BUNT_THEME BUNT_THEME_ACCENT BUNT_THEME_BG",
  Window: "BUNT_DISPLAY_MODE BUNT_BORDERLESS_SHORT BUNT_NO_TEARING",
  Overlay: "BUNT_PERF_OVERLAY",
  OverlayCorner: "BUNT_PERF_CORNER",
  Intro: "BUNT_STARTUP_PROFILE",
  Compile: "BUNT_PIPELINE_SMOOTH",
  CompileThreads: "BUNT_PRELOAD_THREADS",
  ShaderOptimizer: "BUNT_PROBE_OPT",
  WaveWidth: "BUNT_HOST_MAX_WAVE",
  CrashData: "BUNT_D3D12_DRED",
  DebugMode: "BUNT_LOG BUNT_CARD_TIMES BUNT_PERF_LOG BUNT_STACKS BUNT_D3D12_DRED",
};

const list = (text: string | undefined, by: string | RegExp): string[] => (text ?? "").split(by).map((part) => part.trim()).filter(Boolean);

/** Choices that many settings have (Off, On, Auto, Profile, the levels) tell nothing about one of them. */
const MANY = 6;

function choicesOf(shared: ReadonlyMap<string, number>, { key, kind, choices }: Row): string[] {
  if (kind === "slider" || kind === "text") return [];
  const own = choices.filter((value) => (shared.get(withoutStar(value).toLowerCase()) ?? 0) <= MANY);
  return [...new Set(own.flatMap((value) => [withoutStar(value), withoutStar(choiceText(key, value))]))];
}

/** One entry per setting, by its key, then one per card, by its id. */
export function searchEntries(cards: readonly Card[]): Entry[] {
  const shared = new Map<string, number>();
  for (const { row } of rows.values()) for (const value of new Set(row.choices.map((choice) => withoutStar(choice).toLowerCase()))) shared.set(value, (shared.get(value) ?? 0) + 1);
  return [
    ...[...rows].map(([key, { row, section }]) => ({
      id: key,
      name: t(`lbl.${key}`),
      text: [...helpParagraphs(key), t(`sec.${section.title}`), section.part ? t(`part.${section.part}`) : "", extra[key] ?? ""].join(" "),
      keys: [key, ...list(switchesOf[key], " ")],
      alias: list(otherNames[key], ","),
      choices: choicesOf(shared, row),
    })),
    // A switch of the guide is looked up; a setting or a tool with the word in its name is what was meant.
    ...cards.map(({ id, name, text, group }) => ({ id, name, text: `${text} ${group}`, alias: list(otherNames[id], ","), minor: id.startsWith("Switches/") })),
  ];
}

export interface Found {
  page: Page;
  /** The part of the page, when it has parts. */
  part?: string;
  rows: Row[];
  cards: Card[];
  /** Its cards stand above its rows: the best of them is a better hit than every row. */
  cardsFirst: boolean;
}

/** The part of Graphics that has its tools. */
const TOOLS = "Upscaling";

/**
 * What a search found, for showing it: the pages in the order of their best hit, and the rows and the cards of each in
 * the order of the hits. `ids` are the hits, the best first; `shown` leaves cards out that are not there now.
 */
export function foundByPage(ids: readonly string[], cards: readonly Card[], shown: (card: Card) => boolean = () => true): Found[] {
  const place = new Map(ids.map((id, at) => [id, at]));
  const at = (id: string) => place.get(id) ?? Infinity;
  const places = schema.pages.flatMap((page): { page: Page; part?: string; sections: readonly Section[] }[] => {
    const parts = [...new Set(page.sections.flatMap(({ part }) => part ?? []))];
    return parts.length ? parts.map((part) => ({ page, part, sections: page.sections.filter((section) => section.part === part) })) : [{ page, sections: page.sections }];
  });
  return places
    .map(({ page, part, sections }) => {
      const own = sections
        .flatMap((section) => section.rows)
        .filter((row) => place.has(row.key))
        .sort((a, b) => at(a.key) - at(b.key));
      const found = cards.filter((card) => card.page === page.key && (!part || part === TOOLS) && place.has(card.id) && shown(card)).sort((a, b) => at(a.id) - at(b.id));
      const [row, card] = [own[0] ? at(own[0].key) : Infinity, found[0] ? at(found[0].id) : Infinity];
      return { best: Math.min(row, card), found: { page, ...(part && { part }), rows: own, cards: found, cardsFirst: card < row } };
    })
    .filter(({ best }) => best !== Infinity)
    .sort((a, b) => a.best - b.best)
    .map(({ found }) => found);
}
