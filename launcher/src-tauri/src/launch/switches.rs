//! The steps of a plan about the engine: input, stability, memory, threads, shaders, looks and tests.

use std::fs;

use crate::hardware::Gen;

use super::plan::{Draft, is_number, starts_with, text};
use super::policy::{is_mesh_guard_gpu, is_one_of, set_upload};
use super::{Run, links, profile, quality};

impl Draft<'_> {
    pub fn window_and_input(&mut self) {
        let (s, e) = (&self.s, &mut self.e);
        // The No Signal fix, for monitors that go black when the game takes the screen: a window one pixel short and
        // no tearing keep Windows composing.
        if starts_with(s.get("Window"), "Borderless (") {
            e.set("BUNT_DISPLAY_MODE", "borderless");
            e.set("BUNT_BORDERLESS_SHORT", 1);
            e.set("BUNT_NO_TEARING", 1);
        } else {
            e.set("BUNT_DISPLAY_MODE", s.get("Window").to_lowercase());
        }
        self.game
            .set("display_mode", links::game_display(s.get("Window")));
        let keys = s.is("Controls", "Mouse and keyboard");
        let pad = s.is("Controls", "Controller only");
        let controls = match (keys, pad) {
            (true, _) => "mnk",
            (_, true) => "pad",
            _ => "auto",
        };
        e.set("BUNT_CONTROLS", controls);
        // Preserve the engine defaults and apply Extra last, like Classic.
        for (key, base, name) in [
            ("DsStrength", "Strong", "BUNT_DS_TRIGGER_STRENGTH"),
            ("DsLight", "Dynamic", "BUNT_DS_LIGHTBAR"),
            ("DsHaptics", "Auto", "BUNT_DS_HAPTICS"),
            ("DsGain", "8", "BUNT_HAPTICS_GAIN_DB"),
            ("DsWireless", "Off", "BUNT_DS_BT_AUDIO"),
            ("DsSpeaker", "On", "BUNT_DUALSENSE_SPEAKER"),
            ("DsRoute", "Off", "BUNT_PAD_ROUTE"),
            ("DsGyro", "Off", "BUNT_DS_GYRO"),
            ("DsTouch", "Off", "BUNT_DS_TOUCHPAD"),
            ("DsSwipeUp", "Up", "BUNT_DS_SWIPE_UP"),
            ("DsSwipeDown", "Down", "BUNT_DS_SWIPE_DOWN"),
            ("DsSwipeLeft", "Left", "BUNT_DS_SWIPE_LEFT"),
            ("DsSwipeRight", "Right", "BUNT_DS_SWIPE_RIGHT"),
        ] {
            let value = s.get(key).to_ascii_lowercase();
            if !value.is_empty() && !value.eq_ignore_ascii_case(base) {
                e.set(
                    name,
                    match value.as_str() {
                        "on" => "1",
                        custom => custom,
                    },
                );
            }
        }
        if s.on("DsNative")
            || s.on("DsWireless")
            || e.contains("BUNT_DS_GYRO")
            || e.contains("BUNT_DS_TOUCHPAD")
        {
            e.set("BUNT_DUALSENSE", 1);
        }
        // The engine's own mouse and keyboard (aim, map, menus, prompts) as well.
        if pad {
            e.set("BUNT_MNK", 0);
        }
        let prompts = match s.get("Prompts").to_ascii_lowercase().as_str() {
            "keyboard" => "keys",
            "playstation" => "playstation",
            "xbox" => "xbox",
            _ if keys => "keys",
            _ => "",
        };
        if !prompts.is_empty() {
            e.set("BUNT_PROMPTS", prompts);
        }
        // With our FSR frame generation too, which tells the driver about each picture. The swap chains of XeSS and
        // OptiScaler do not.
        let anti_lag = s.on("AntiLag") && is_one_of(&self.frame_gen, &["Off", "FSR 2x"]);
        if anti_lag {
            e.set("BUNT_ANTILAG2", 1);
        }
        self.game
            .set("anti_lag", if anti_lag { "on" } else { "off" });
    }

    /// The crash fixes and what keeps the title's threads from crowding each other out.
    pub fn stability(&mut self) {
        let rdna2 = self.hw.generation == Gen::Rdna2;
        let older = self.is_rdna2_or_3();
        let (s, e) = (&self.s, &mut self.e);
        // For "device removed" on RX 6000. On an RX 9070 XT it made shadows under bridges flicker, so Auto is only for
        // RX 6000.
        let auto = s.is("CrashFix", "Auto");
        let all = s.is("CrashFix", "On (all AMD cards)");
        if all || (auto && rdna2) {
            e.set("BUNT_HEAP_FIRST_LANE", 1);
            e.set("BUNT_MESH_COUNTS", "exact");
        } else if s.is("CrashFix", "Off") {
            e.set("BUNT_HEAP_FIRST_LANE", 0);
        }
        if rdna2 && self.hw.is_amd && (auto || all) {
            e.set("BUNT_RX6000_LIVE_LANES", 1);
            e.set("BUNT_RX6000_QUAD_EDGES", 1);
            e.set("BUNT_RX6000_GLASS_OPT", "both");
        }
        if s.is("MeshGuard", "Profile") {
            let guard = if self.card.mesh { "reported" } else { "0" };
            e.set("BUNT_GUARD_MESH_INDIRECT", guard);
        } else if s.on("MeshGuard") || (s.is("MeshGuard", "Auto") && is_mesh_guard_gpu(self.hw)) {
            e.set("BUNT_GUARD_MESH_INDIRECT", 1);
        } else if s.is("MeshGuard", "Off") {
            e.set("BUNT_GUARD_MESH_INDIRECT", 0);
        }
        // The title's threads at above normal at most: the ones it lifts to the highest crowd out the ones they wait
        // for, which cost 13 to 28 % of the frames over 50 ms on a PC with 6 cores.
        e.set("BUNT_TITLE_PRIO_CLAMP", 1);
        // Every barrier sent as the game asks. Merging duplicates is only known to be safe on RX 9000.
        if older {
            e.set("BUNT_BARRIER_DEDUP", 0);
        }
    }

    /// The current engine's defaults, and the shader package of RX 6000 cards.
    pub fn engine_defaults(&mut self) {
        for name in [
            "BUNT_SUBMIT_AHEAD",
            "BUNT_SEND_AS_PREPARED",
            "BUNT_FOLD_SENDS",
            "BUNT_ASYNC_RESIDENT",
        ] {
            self.e.set(name, 1);
        }
        // Steam Input's action layout. Steam must run.
        if self.s.is("Controls", "Steam Controller Support") {
            self.e.set("BUNT_INPUT_BACKEND", "steam-controller-support");
        }
        if self.rx_package {
            self.e
                .set("BUNT_SHADER_REPLACE", text(&self.install.rx6000_shaders()));
        }
    }

    /// The scene turned by the mouse movement not read yet, when it is presented.
    pub fn frame_warp(&mut self) {
        let (s, e) = (&self.s, &mut self.e);
        if !s.on("FwOn") || self.run.is_bench() {
            return;
        }
        let share = |key: &str| s.get(key).trim_end_matches('%');
        e.set("BUNT_FRAME_WARP", 1);
        if s.on("FwWithFg") {
            e.set("BUNT_FRAME_WARP_WITH_FG", 1);
        }
        e.set("BUNT_FRAME_WARP_STRENGTH", share("FwStrength"));
        e.set("BUNT_FRAME_WARP_MAX_DEG", s.get("FwMaxDeg"));
        e.set("BUNT_FRAME_WARP_FOV", s.get("FwFov"));
        e.set("BUNT_FRAME_WARP_EDGE", s.get("FwEdge").to_lowercase());
        e.set("BUNT_FRAME_WARP_OVERSCAN", share("FwOverscan"));
        e.set("BUNT_FRAME_WARP_SMOOTH", share("FwSmooth"));
        let pad = s.get("FwPad");
        let pad = if s.is("FwPad", "Off") { "0" } else { pad };
        e.set("BUNT_FRAME_WARP_PAD_DPS", pad);
    }

    /// Measured on RX 9000 and on for every RDNA card since 2026-12-17: memory shared between render targets where
    /// that is safe, capped texture trim, compacted heaps, copies written in place, faster compute shaders.
    pub fn radeon_defaults(&mut self) {
        let (rdna, e) = (self.rdna, &mut self.e);
        if rdna {
            for name in [
                "BUNT_SMART_TRIM",
                "BUNT_COMPACT_HEAPS",
                "BUNT_VIEW_RESIDENCY",
                "BUNT_OBJECT_DIRECT",
                "BUNT_FAST_COMPUTE_SHADERS",
                "BUNT_COPY_ON_GRAPHICS",
            ] {
                e.set(name, 1);
            }
        }
        self.hold();
        let e = &mut self.e;
        if rdna {
            e.set("BUNT_ASYNC_COMPUTE", 1);
            e.set("BUNT_MESH_WAVE32", 1);
            e.set("BUNT_RT_FAST_TRACE", 1);
        }
        // Buffers no bigger than the monitor. The console's interface is 4K, so every PC presented that size and
        // Windows scaled it down, which pushed 8 GB cards over their budget.
        e.set("BUNT_PRESENT_CAP", 1);
    }

    pub fn memory_and_threads(&mut self) {
        let (threads, e) = (self.hw.threads, &mut self.e);
        e.set("BUNT_MEMORY_ORPHANS", 1);
        if threads >= 12 {
            e.set("BUNT_WAIT_SPIN_US", 50);
            e.set("BUNT_JOIN_WAKE", 1);
        }
        // The current engine budgets storage itself up to 16 logical processors.
        if threads > 16 {
            e.set("BUNT_DSTORAGE_WORKERS", 8);
        }
        // Every compute pipeline made while loading and none in play, where that meant freezes of seconds. It costs RAM,
        // so PCs with 16 GB keep making them when needed.
        if self.hw.ram_gb >= 23 {
            e.set("BUNT_LAZY_COMPUTE", 0);
        }
    }

    /// Crash data and debug mode. Returns whether crash data is asked for one game: summaries and shader preparation make
    /// a plan too, but only Play can spend that, once the game runs. Nothing else records what the card does, not even the
    /// first Play: it costs frames, and that game can last for hours. After a GPU crash the question about it offers this.
    pub fn diagnostics(&mut self) -> bool {
        let (s, e) = (&self.s, &mut self.e);
        let once = self.run == Run::Play && s.is("CrashData", "Next game");
        if once || s.on("CrashData") {
            e.set("BUNT_D3D12_DRED", 1);
        }
        if s.on("DebugMode") {
            e.set("BUNT_LOG", "info,bunt_gpu=debug,bunt_hle=debug,bunt=debug");
            e.set("BUNT_D3D12_DRED", 1);
            e.set("BUNT_CARD_TIMES", 1);
            e.set("BUNT_PERF_LOG", 1);
            e.set("BUNT_STACKS", "120,600,1800");
        }
        if s.on("Overlay") {
            e.set("BUNT_PERF_OVERLAY", 1);
        }
        // The top left is the game's default.
        let corner = s.get("OverlayCorner").to_ascii_lowercase();
        if let "top right" | "bottom left" | "bottom right" = corner.as_str() {
            e.set("BUNT_PERF_CORNER", corner.replace(' ', "-"));
        }
        once
    }

    /// Texture filtering, V-Sync, and the frame rates outside play.
    pub fn frame_rates(&mut self) {
        let (s, e) = (&self.s, &mut self.e);
        // The title's anisotropic samplers at this level at least, and with "all textures" the others too.
        let level = quality::pick(s, "Anisotropy").filter(|_| s.is("Anisotropy", "Profile"));
        let filter = level.unwrap_or(s.get("Anisotropy")).to_ascii_lowercase();
        let level = filter.split('x').next().unwrap_or_default();
        if filter.contains('x') && is_number(level) {
            e.set("BUNT_ANISOTROPY", level);
            if filter.contains("all") {
                e.set("BUNT_ANISOTROPY_ALL", 1);
            }
        }
        if s.on("VSync") {
            e.set("BUNT_VSYNC", 1);
        }
        // AMD's own swap chain makes and paces the generated frame.
        let paced = s.is("FsrFgPacing", "AMD driver")
            || (s.is("FsrFgPacing", "Auto") && self.hw.generation == Gen::Rdna4);
        if paced && e.text("BUNT_FRAME_GENERATOR") == "fsr" {
            e.set("BUNT_FSR_FG_SWAPCHAIN", 1);
        }
        for (key, name) in [
            ("PauseFps", "BUNT_PAUSE_FPS"),
            ("LoadingFps", "BUNT_LOADING_FPS"),
            ("BackgroundFps", "BUNT_BACKGROUND_FPS"),
        ] {
            let rate = s.get(key);
            if is_number(rate) {
                e.set(name, rate);
            } else if s.is(key, "Off") && key != "BackgroundFps" {
                e.set(name, 0);
            }
        }
        // A frame begun early to catch up shows as judder with frame generation. Intel's swap chain paces its own.
        let pick = s.get("FrameGen");
        if !pick.is_empty() && !s.is("FrameGen", "Off") && !starts_with(pick, "XeSS") {
            e.set("BUNT_EVEN_PACING", 1);
        }
        if s.is("Compile", "Smooth") {
            e.set("BUNT_PIPELINE_SMOOTH", 1);
        }
        // An RX 6000 under load draws some surfaces at half the resolution.
        if self.hw.generation == Gen::Rdna2 && self.matched {
            e.set("BUNT_VRS", 0);
        }
    }

    /// The passes of the shader translation that are known to be good on a card.
    pub fn shader_translation(&mut self) {
        // Every pass, native 16-bit, half rounding, and the exact minimum and maximum by a comparison (bit 4096), which
        // the engine replaces by the card's own on AMD.
        const EVERY_CARD: u32 = 200_959;
        // Without bit 4096: an RX 6750 XT was "device removed" with it. With the optimizer, AMD's compiler failed on
        // about 90 compute programs of RX 6900 XTs.
        const RX_6000: u32 = 196_863;
        // Also the shader optimizer (bit 1 << 23, passes 31 << 18): 44.7 against 42.9 fps.
        const RADEON: u32 = 16_716_031;
        // The card's own half multiply-add. The engine checks for native 16-bit support.
        const HALF_MULTIPLY_ADD: u32 = 0x100_0000;
        // The card's own multiply for the console's older one: 60 against 54 fps. Elsewhere an infinity times zero
        // could spread through the indirect light.
        const OWN_MULTIPLY: u32 = 256;
        let passes = match self.hw.generation {
            Gen::Rdna2 => RX_6000,
            _ if !self.rdna => EVERY_CARD,
            Gen::Rdna3 => RADEON | HALF_MULTIPLY_ADD,
            Gen::Rdna4 => RADEON | OWN_MULTIPLY,
            _ => RADEON,
        };
        self.e.set("BUNT_SHADER_OPT", passes);
        // Only for the shader of the screen probes.
        let probe = match self.s.get("ShaderOptimizer").to_ascii_lowercase().as_str() {
            "original" => "base",
            "split joins" => "split",
            "place" => "place",
            "combined" => "both",
            _ => "auto",
        };
        self.e.set("BUNT_PROBE_OPT", probe);
    }

    /// Uploads, add-ons, the overlay's colours, the looks and shader preparation. Returns the package version.
    pub fn content_and_looks(&mut self) -> String {
        set_upload(&self.s, &mut self.e);
        let card_gb = self.card_gb();
        let (s, e) = (&self.s, &mut self.e);
        // The frame reset after loads makes the renderer's resources again. Afterwards the frame rate fell on 8 GB cards.
        if card_gb < 12 {
            e.set("BUNT_LOAD_RESET", 0);
        }
        if s.on("FirstPerson") {
            e.set("BUNT_FIRST_PERSON", "on");
        }
        // Owned unless switched off: saves made with their items need them.
        if s.is("Ultimate", "Off") {
            e.set("BUNT_OWNED_ADDONS", 0);
        }
        if s.is("Mods", "Off") {
            e.set("BUNT_NO_MODS", 1);
        }
        // The dark look of the game's F1 and F10 overlays instead of the bright purple one.
        if is_one_of(s.get("Theme"), &["Red", "Santos", "Gold", "Windows"]) {
            e.set("BUNT_THEME", "red");
        }
        let (accent, back) = profile::theme_colors(s.get("Theme"));
        // The player's own theme, where it has these.
        let own = &self.overlay;
        e.set("BUNT_THEME_ACCENT", own.accent.as_deref().unwrap_or(accent));
        e.set("BUNT_THEME_BG", own.back.as_deref().unwrap_or(back));
        // Apart from what an Advanced switch makes of it later. Empty without the file, unlike `Install::version`.
        let release = fs::read_to_string(self.install.root.join("version.txt")).unwrap_or_default();
        let release = release.trim_start_matches('\u{feff}').trim().to_owned();
        e.set("BUNT_RELEASE", &release);
        // Both sent both ways: the engine keeps the title's when one is missing.
        let vignette = if s.on("Vignette") { "on" } else { "off" };
        e.set("BUNT_VIGNETTE", vignette);
        let depth = if s.on("DepthOfField") { "on" } else { "off" };
        e.set("BUNT_DOF", depth);
        if self.card.rx5000_auto && !self.extra.contains("BUNT_SHADER_REPLACE") {
            // Missing light probes are repaired from matching surfaces beside them.
            if s.is("SpeckleFilter", "Profile") {
                e.set("BUNT_MOTION_DENOISE", "spatial");
            }
            e.set("BUNT_RDNA_REFLECTIONS", 1);
        }
        if s.on("SpeckleFilter") {
            e.set("BUNT_MOTION_DENOISE", 1);
        }
        if s.is("HeatHaze", "Off") {
            e.set("BUNT_HEAT_HAZE", 0);
        }
        for (key, name) in [
            ("WeatherFix", "BUNT_WEATHER_FIX"),
            ("RainFix", "BUNT_RAIN_FIX"),
        ] {
            e.set(name, i32::from(!s.is(key, "Off")));
        }
        // Needs HDR on in Windows for the monitor, or the picture stays SDR.
        if s.on("Hdr") || (s.is("Hdr", "Auto") && self.around.hdr) {
            let white = s.get("HdrPaperWhite");
            let white = Some(white).filter(|own| is_number(own));
            e.set("BUNT_HDR", 1);
            e.set(
                "BUNT_HDR_PAPER_WHITE",
                white.and_then(|own| own.parse::<i32>().ok()).unwrap_or(200),
            );
        }
        // For Play and Compile Shaders. The driver's own threads are limited apart from it, on Max too.
        let threads = match s.get("CompileThreads").to_ascii_lowercase().as_str() {
            "max" => "max",
            "fewer" => "medium",
            "few" => "low",
            _ => "",
        };
        if !threads.is_empty() {
            e.set("BUNT_PRELOAD_THREADS", threads);
        }
        // Part of the shader cache's key: a change makes every shader again.
        if let width @ ("32" | "64") = s.get("WaveWidth") {
            e.set("BUNT_HOST_MAX_WAVE", width);
        }
        // The render size follows the monitor unless a pick or a resolution says otherwise.
        e.set("BUNT_MATCH_MONITOR", 1);
        release
    }

    /// Diagnostics of one run, from the command line. Advanced switches still win.
    pub fn engine_tests(&mut self) {
        let (test, e) = (self.options, &mut self.e);
        if !(test.mesh_guard_test || test.mesh_lane_test || test.rx6700_test)
            || !self.hw.is_amd
            || self.run.is_bench()
        {
            return;
        }
        e.set("BUNT_D3D12_DRED", 1);
        e.set("BUNT_GUARD_MESH_INDIRECT", 1);
        e.set("BUNT_MESH_COUNTS", "exact");
        e.set("BUNT_HEAP_FIRST_LANE", 1);
        e.set("BUNT_LOG", "info");
        if test.mesh_lane_test {
            e.set("BUNT_HEAP_NONUNIFORM", "default,59b1ba494f18c894");
        }
        if test.rx6700_test {
            e.set("BUNT_TEST_RX6700XT", 1);
            e.set("BUNT_TEST_VRAM_GB", 12);
            e.set("BUNT_PRELOAD_THREADS", 24);
            e.set("BUNT_CARD_BUDGET_MB", 10_240);
        }
    }
}
