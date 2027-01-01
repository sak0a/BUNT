//! What a card's own profile brings beside the picture: older cards, small ones, and the helpers of *Hardware support*.

use std::fs;
use std::sync::OnceLock;

use regex::Regex;

use crate::hardware::{Gen, Hardware};
use crate::pairs::Pairs;
use crate::settings::Settings;

use super::Run;
use super::plan::{Draft, is_number};
use super::policy::{is_one_of, set_reflections};
use super::profile::{is_low_end, series, series_profile};

pub(super) const OFF: [&str; 3] = ["0", "off", "false"];

fn matches(pattern: &'static OnceLock<Regex>, text: &'static str, gpu: &str) -> bool {
    pattern
        .get_or_init(|| Regex::new(text).expect("a valid pattern"))
        .is_match(gpu)
}

macro_rules! is_match {
    ($pattern:literal, $gpu:expr) => {{
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        matches(&PATTERN, $pattern, $gpu)
    }};
}

/// The parts of a card's own profile that are on for this launch. All of them need the current engine.
pub(super) struct Card {
    /// `$gpuProfile`.
    pub profile: &'static str,
    /// The card's own profile is wanted: not the general one, nor the fixed one of a benchmark.
    pub auto_series: bool,
    /// An RX 400 or 500.
    pub polaris: bool,
    /// An RX 5000 with its own profile.
    pub rx5000_auto: bool,
    /// `JAXE_LEGACY_GPU` for the engine, where it is not on Auto.
    legacy: Option<&'static str>,
    pub legacy_trial: bool,
    /// An NVIDIA card with 4 GB that gets its own lighter detail.
    pub nvidia_4gb: bool,
    /// `$tiny`: such a card with *Experimental*, which goes further.
    pub trial: bool,
    /// Series S, and the lighter size and scale.
    pub lighter: bool,
    /// The profile of an RX 7900 XT or XTX has a mesh guard of its own.
    pub mesh: bool,
}

impl Card {
    pub fn read(
        card: &Hardware,
        s: &Settings,
        extra: &Pairs,
        run: Run,
        old: bool,
        pro: bool,
    ) -> Self {
        // A benchmark's fixed preset has its own detail and display.
        let auto_series =
            !s.on("GenericProfile") && !(run.is_bench() && s.is("Profile", "High end"));
        let profile = series_profile(card, s);
        let polaris = card.generation == Gen::Polaris && card.is_amd && !old;
        let rdna1 = card.generation == Gen::Rdna1 && card.is_amd && !old;
        let rx5000_auto = rdna1 && auto_series && !is_one_of(extra.text("JAXE_RDNA1_AUTO"), &OFF);
        // The engine knows these two only as they are written here.
        let polaris_auto =
            polaris && auto_series && !matches!(extra.get("JAXE_POLARIS_AUTO"), Some("0" | "off"));
        let mode = extra.get("JAXE_LEGACY_GPU").unwrap_or(s.get("LegacyGpu"));
        let legacy_off = is_one_of(mode, &OFF);
        let legacy_trial = !old && mode.eq_ignore_ascii_case("experimental");
        let own = !old && auto_series && !legacy_off;
        // Only the display goes by the name. Whether mesh, lighting and transfer workarounds are safe is the engine's to
        // find out on the device it runs on.
        let legacy_display = own
            && match card.is_amd {
                true => profile == "Vega",
                false => is_match!(r"(?i)\bGTX\s*10[5-8]0(?:Ti|M)?\b", &card.gpu),
            };
        // Only the adapter's own reading of its memory counts: Windows' fallback shows 4 GB for much larger cards.
        let nvidia_4gb = own
            && !pro
            && !card.is_amd
            && card.classic_vram_gb.is_none_or(|gb| gb == 0)
            && card.vram_gb == 4
            && is_match!(
                r"(?i)\b(?:GTX\s*(?:1050|1630|1650)|RTX\s*3050)(?:Ti|SUPER|M)?\b",
                &card.gpu
            );
        Self {
            profile,
            auto_series,
            polaris,
            rx5000_auto,
            legacy: match (old, legacy_off, legacy_trial) {
                (true, ..) => None,
                (_, true, _) => Some("off"),
                (.., true) => Some("experimental"),
                _ => None,
            },
            legacy_trial,
            nvidia_4gb,
            trial: nvidia_4gb && legacy_trial && !is_one_of(extra.text("JAXE_NVIDIA_4GB"), &OFF),
            lighter: polaris_auto || rx5000_auto || legacy_display || nvidia_4gb,
            // Classic can describe another card.
            mesh: s.is("MeshGuard", "Profile")
                && !old
                && card.is_amd
                && is_match!(r"(?i)\bRX\s*7900\s*XTX?\s*$", &card.gpu),
        }
    }
}

impl Draft<'_> {
    pub fn older_cards(&mut self) {
        if self.old {
            self.extra.remove("JAXE_LEGACY_GPU");
        } else if let Some(mode) = self.card.legacy {
            self.e.set("JAXE_LEGACY_GPU", mode);
        }
        if !self.card.nvidia_4gb {
            return;
        }
        self.e.set("JAXE_COMPACT_HEAPS", 1);
        for (key, value) in [
            ("texture_detail", "2 levels down"),
            ("volumetrics_quality", "low"),
            ("directional_shadow_quality", "low"),
        ] {
            if !self.leveled && self.s.is(&format!("D_{key}"), "Profile") {
                self.game.set(key, value);
            }
        }
        if self.card.trial {
            self.small_scene();
        }
    }

    /// `$tiny`: a smaller scene, no ray tracing and an estimate of its light. The engine checks the card again.
    fn small_scene(&mut self) {
        for (key, value) in [
            ("local_shadow_quality", "low"),
            ("grass_lod", "0.25"),
            ("small_cull_threshold", "4"),
            ("reflection_quality", "low"),
            ("particle_quality", "low"),
            ("rt_directional_shadows", "low"),
            ("rt_dynamic_shadows", "off"),
            ("lod_scale", "0.5"),
        ] {
            let pick = self.s.get(&format!("D_{key}"));
            // The draw distance has scaled this one.
            let scaled =
                key == "lod_scale" && super::picture::percent(self.s.get("DrawDistance")) != 100;
            let free = !self.leveled && (pick.is_empty() || pick.eq_ignore_ascii_case("Profile"));
            if free && !scaled {
                self.game.set(key, value);
            }
        }
        self.e.set("JAXE_NVIDIA_4GB", 1);
        if self.has_screen_light() {
            self.e.set("JAXE_AMBIENT", 0);
        }
        for (name, value) in [
            ("JAXE_RT", "off"),
            ("JAXE_AMBIENT", "1"),
            ("JAXE_REFLEX_SLEEP", "0"),
            ("JAXE_SOLID_CABLES", "1"),
            ("JAXE_D3D12_BACKGROUND", "0"),
            ("JAXE_D3D_BG_IDLE", "1"),
            ("JAXE_DLSS_PRESET", "K"),
            ("JAXE_SHADOW_DISTANCE", "low"),
        ] {
            if !self.e.contains(name) {
                self.e.set(name, value);
            }
        }
    }

    /// Whether *Experimental lighting* is on, in place of ray tracing.
    fn has_screen_light(&self) -> bool {
        is_one_of(
            self.game.text("screen_lighting"),
            &["low", "medium", "high"],
        )
    }

    /// Whether *Profile* leaves the upscaler to the engine in the trial. It then takes DLSS, and FSR where that does not
    /// start.
    pub(super) fn has_dlss(&self) -> bool {
        let dll = self.install.bin().join("dlss").join("nvngx_dlss.dll");
        self.card.trial
            && is_match!(r"(?i)\bRTX", &self.adapter.gpu)
            && self.s.is("FrameGen", "Off")
            && !self.extra.contains("JAXE_UPSCALER")
            && dll.is_file()
    }

    /// Whether the trial's own size of the streamed memory counts.
    pub(super) fn has_small_pool(&self, managed: bool) -> bool {
        self.card.trial
            && managed
            && self.s.is("StreamBudget", "Auto")
            && !self.e.contains("JAXE_STREAM_AUTO")
            && !self.e.contains("JAXE_STREAM_FLOOR_MB")
    }

    /// The PS5 Pro's preset gets more detail where it was picked by hand and the card has room for it.
    pub(super) fn pro_detail(&mut self) {
        let asked = self.e.get("JAXE_PRO_DETAIL").map(str::to_owned);
        if !self.pro && asked.is_none() {
            return;
        }
        // The detected adapter, with the Classic rules too. The engine still checks ray tracing and the preset.
        let (card, s) = (self.adapter, &self.s);
        let family = series(card);
        // The engine turns ray tracing off for it at its start.
        let light =
            self.e.get("JAXE_SCREEN_LIGHT").is_none_or(|own| own == "1") && self.has_screen_light();
        let rt = match self.e.text("JAXE_RT") {
            "" if light => "off",
            own => own.trim(),
        };
        let eligible = self.pro
            && asked.is_none_or(|own| own == "1")
            && !self.low
            && !is_one_of(s.get("Quality"), &["Low", "Medium"])
            && !self.options.irradiance_limit
            && !s.on("GenericProfile")
            && !self.run.is_bench()
            && !is_one_of(rt, &OFF)
            && (["RX 6000", "RX 7000", "RX 9000", "Intel Arc"].contains(&family)
                || family.starts_with("RTX "))
            && !card.gpu.is_empty()
            && card.classic_vram_gb.is_none_or(|gb| gb == 0)
            && card.vram_gb >= 16
            && card.ram_gb >= 23
            && !is_match!(r"(?i)\bLaptop\b|\bRX\s*\d{4}\s*[MS]\b", &card.gpu)
            && !is_low_end(card, s);
        self.e.set("JAXE_PRO_DETAIL", i32::from(eligible));
        if !eligible || self.leveled {
            return;
        }
        for key in ["volumetrics_quality", "texture_streaming_quality"] {
            if s.is(&format!("D_{key}"), "Profile") {
                self.game.set(key, "high");
            }
        }
        // Car paint at full size runs global illumination on High: never over a pick of the player's own.
        let light = super::picture::without_star(s.get("D_global_illumination_quality"));
        if s.is("D_reflection_quality", "Profile") && is_one_of(light, &["Profile", "high"]) {
            self.game.set("reflection_quality", "ultra");
            set_reflections(&mut self.game, s, false);
        }
    }

    /// `Set-LearnedFsrScale`: the render scale the engine found for the last session's frame rate.
    pub(super) fn learned_scale(&mut self) {
        // Held until a matched Windows A/B: it lowers the render size at every start and a 60 FPS cap never raises it
        // again. `JAXE_ADAPTIVE_FSR=1` turns it on.
        let name = "JAXE_ADAPTIVE_FSR";
        let adaptive = self.e.get(name).or(self.around.own.get(name));
        if !adaptive.is_some_and(|own| is_one_of(own.trim(), &["1", "true", "on", "yes"]))
            || self.run.is_bench()
            || self.old
            || !self.is("JAXE_UPSCALER", "fsr")
            || self.is("JAXE_DRIVE_BENCH", "1")
            || self.e.contains("JAXE_UPSCALER_SCALE")
        {
            return;
        }
        // A capped game cannot reach a higher rate with a smaller picture.
        let cap = match self.e.get("JAXE_FRAME_RATE") {
            Some(own) => own,
            None if self.rate.eq_ignore_ascii_case("30 game, 60 shown") => "30",
            None => &self.rate,
        };
        let mut target = self.e.get("JAXE_FSR_TARGET_FPS").map(str::to_owned);
        if target.is_none()
            && cap.len() == 2
            && is_number(cap)
            && cap.parse().is_ok_and(|n: u32| (24..60).contains(&n))
        {
            target = Some(cap.to_owned());
            self.e
                .set("JAXE_FSR_TARGET_FPS", target.as_deref().unwrap_or_default());
        }
        let (card, s) = (self.adapter, &self.s);
        let selection = if s.on("GenericProfile") {
            "Generic"
        } else {
            s.get("Profile")
        };
        let profile = [
            &card.gpu,
            &card.driver,
            selection,
            s.get("Console"),
            &self.size,
            &self.quality,
            &self.rate,
            s.get("FsrVersion"),
            target.as_deref().unwrap_or_default(),
        ]
        .join("|");
        // Native means the full output size: its advice is never applied for the player.
        let advice = (!self.quality.eq_ignore_ascii_case("Native"))
            .then(|| fs::read_to_string(self.install.root.join("fsr-recommendation.txt")).ok())
            .flatten();
        let scale = advice.and_then(|text| recommended(&text, &profile));
        self.e.set("JAXE_FSR_LEARN_PROFILE", profile);
        if let Some(scale) = scale {
            self.e.set("JAXE_UPSCALER_SCALE", format!("{scale:.2}"));
        }
    }

    /// `Get-HardwareSupport`: the helpers for small PCs. Resolved at each launch, nothing of this PC is saved, and the
    /// engine checks the processor, the adapter and the memory again. Returns what the summary says.
    pub(super) fn support(&mut self) -> String {
        self.e.remove("JAXE_SUPPORT_PACK");
        let auto = self.s.is("SupportPack", "Auto");
        if !(auto || self.s.is("SupportPack", "Custom"))
            || self.old
            || self.run.is_bench()
            || self.options.irradiance_limit
        {
            return String::new();
        }
        let helpers = self.helpers(auto);
        if helpers.is_empty() {
            return String::new();
        }
        self.e.set("JAXE_SUPPORT_PACK", helpers.join(","));
        format!(", Hardware support ({})", helpers.join(", "))
    }

    fn helpers(&self, auto: bool) -> Vec<&'static str> {
        let (card, e) = (self.adapter, &self.e);
        let wanted = |key: &str| auto || self.s.on(key);
        let on = |name: &str| !is_one_of(e.text(name), &OFF);
        let threads = card.threads;
        let layout = card.cpu_layout.clone().unwrap_or_default();
        let fast = layout.fast;
        let known = (2..=12).contains(&threads)
            && (2..=6).contains(&fast)
            && fast <= threads
            && layout.threads == threads;
        let small = known && threads <= 8 && fast <= 4;
        let workers = (threads / 4).max(2).to_string();
        let priority = e.get("JAXE_DSTORAGE_PRIORITY").map(str::trim);
        [
            // Never over another number of workers, a priority set by hand or the launcher's own number.
            (
                "storage",
                wanted("PackStorage")
                    && known
                    && e.text("JAXE_DSTORAGE_WORKERS").trim() == workers
                    && !e.contains("JAXE_DSTORAGE_AUTO_WORKERS")
                    && priority.is_none_or(|own| own == "auto")
                    && (on("JAXE_STREAM_GUARD") || on("JAXE_STREAM_COOPERATE")),
            ),
            (
                "textures",
                wanted("PackTextures")
                    && !card.gpu.is_empty()
                    && card.classic_vram_gb.is_none_or(|gb| gb == 0)
                    && (6..=8).contains(&card.vram_gb)
                    && on("JAXE_MEMORY_AUTO")
                    && on("JAXE_COMPACT_HEAPS")
                    && !e.contains("JAXE_TEX_BLOCK_MB")
                    && !e.contains("JAXE_TEST_VRAM_GB"),
            ),
            (
                "ram",
                wanted("PackRam")
                    && (1..=16).contains(&card.ram_gb)
                    && !e.contains("JAXE_MIP_READ_POOL"),
            ),
            (
                "apu",
                wanted("PackApu")
                    && small
                    && !e.contains("JAXE_APU_WORKERS")
                    && !self.around.apu_workers,
            ),
            (
                "dsp",
                wanted("PackDsp")
                    && small
                    && !e.contains("JAXE_DSP_WORKERS")
                    && !e.contains("JAXE_DSP_THREAD")
                    && !self.around.dsp_thread,
            ),
        ]
        .into_iter()
        .filter_map(|(name, on)| on.then_some(name))
        .collect()
    }
}

/// The scale the engine advised for exactly this setup, when it is one step from the one it was measured at.
fn recommended(advice: &str, profile: &str) -> Option<f64> {
    static LINE: OnceLock<Regex> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        Regex::new(concat!(
            r"(?i)^Recommended FSR scale (0[.][0-9]{2}|1[.]00) ",
            r"\(current (0[.][0-9]{2}|1[.]00), target [0-9.]+ FPS\)$"
        ))
        .expect("a valid pattern")
    });
    let mut lines = advice.trim_start_matches('\u{feff}').lines();
    let (first, own) = (lines.next()?, lines.next()?);
    if lines.next().is_some() || own != profile {
        return None;
    }
    let found = line.captures(first)?;
    let [next, base] = [1, 2].map(|n| found[n].parse::<f64>().unwrap_or_default());
    (next >= 0.33 && (next - base).abs() <= 0.051).then_some(next)
}
