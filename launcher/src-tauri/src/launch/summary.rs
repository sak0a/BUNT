//! What a plan says about itself, in English.

use std::borrow::Cow;

use crate::hardware::Gen;
use crate::neural::GONE;
use crate::pairs::Pairs;

use super::plan::{Draft, Lighting};
use super::profile::upscaler_series;
use super::{Menus, Opti};

impl Draft<'_> {
    pub fn summary(&mut self, lighting: &Lighting, cpu: &str, menus: Option<Menus>) -> String {
        let mut sum = self.start();
        if self.old && self.s.is("Console", "PS5 Pro") {
            sum += ", PS5 Pro requires the newest engine";
        }
        if let Some(size) = &self.too_old_for {
            sum += &format!(", {size} on Series S requires the newest engine or an upscaler");
        }
        if self.is("JAXE_RADEON_LIGHTING", "1") {
            sum += ", Radeon lighting";
            if !lighting.conflicts.is_empty() {
                sum += &format!(" (ignored {})", lighting.conflicts.join(", "));
            }
        } else if lighting.wanted {
            sum += ", Radeon lighting unavailable";
        }
        sum += match self.taa.to_ascii_lowercase().as_str() {
            "on (taa 1)" => ", TAA 1",
            "on (taa 2)" => ", TAA 2",
            "off" if !self.generates("Off") => ", TAA kept on (frame gen)",
            _ => "",
        };
        if !self.generates("Off") {
            sum += &format!(" + {} frame gen", self.frame_gen);
        }
        sum += self.native_neural();
        sum += &self.other_upscaler();
        if let Some(suite) = &self.amdnr {
            sum += &neural(suite);
        }
        if cpu != "standard" {
            sum += &format!(", CPU balancing {cpu}");
        }
        if self.s.is("Compile", "Smooth") {
            sum += ", smooth compiles";
        }
        if self.s.on("DebugMode") {
            sum += ", DEBUG MODE (slower)";
        }
        sum += &self.mod_menus(menus);
        // Only AMD's driver has it, for RDNA cards. The others get the switch, and nothing comes of it.
        let hw = self.hw;
        let has_anti_lag = hw.is_amd
            && hw.generation != Gen::Polaris
            && !hw.gpu.to_ascii_lowercase().contains("vega");
        if has_anti_lag && !self.e.text("JAXE_ANTILAG2").is_empty() {
            sum += ", Anti-Lag 2";
        } else if has_anti_lag && self.s.on("AntiLag") {
            sum += ", Anti-Lag 2 OFF (it works with frame gen Off or FSR 2x only)";
        }
        sum
    }

    /// What the player chose and compares with others: the level, the size, the upscaler and the frame rate.
    pub fn headline(&self) -> String {
        let level = self.level_text();
        [
            level,
            self.size_text().to_owned(),
            self.upscaler_text(),
            self.rate_text(),
        ]
        .join(super::quality::DOT)
    }

    pub fn level_text(&self) -> String {
        match self.matched {
            true => super::console_match::text(&self.s),
            false => super::quality::level_text(&self.s),
        }
    }

    fn rate_text(&self) -> String {
        if self.rate.eq_ignore_ascii_case("Uncapped") {
            "no frame limit".to_owned()
        } else {
            format!("{} fps", self.rate)
        }
    }

    fn size_text(&self) -> &str {
        if self.size.eq_ignore_ascii_case("Game") {
            "game's own size"
        } else {
            &self.size
        }
    }

    fn upscaler_text(&self) -> String {
        if self.upscaler.eq_ignore_ascii_case("Game") {
            "game's FSR".to_owned()
        } else if !self.upscaler.eq_ignore_ascii_case("Off") {
            format!("{} {}", self.upscaler, self.quality)
        } else if self.game.text("taa") == "0" {
            "native (TAA off)".to_owned()
        } else {
            "native TAA".to_owned()
        }
    }

    fn start(&self) -> String {
        format!(
            "{}{}{}  |  {}, {}, {}, {}",
            self.card.profile,
            if self.card.nvidia_4gb {
                " / NVIDIA 4 GB"
            } else {
                ""
            },
            if self.low { " (lighter)" } else { "" },
            self.console,
            self.size_text(),
            self.upscaler_text(),
            self.rate_text()
        )
    }

    /// Native Mochi is no more, see `GONE`. Its switch is not for the player's own list either, as before.
    fn native_neural(&mut self) -> &'static str {
        self.e.remove("JAXE_NATIVE_NR");
        match self.s.is("AmdNrQuickNr", GONE) && !self.run.is_bench() {
            true => ", Native Mochi unavailable",
            false => "",
        }
    }

    /// NoExcuse-SR, DittoSR and FSR 4.1.2 Lite, for the start to set up. Frame generation and the neural page's setups
    /// come first.
    fn other_upscaler(&mut self) -> Cow<'static, str> {
        let taken = self.opti.is_some() || self.amdnr.is_some();
        let bench = self.run.is_bench();
        let fsr = self.is("JAXE_UPSCALER", "fsr");
        if self.noexcuse {
            return self.own_plugin(taken || !fsr);
        }
        let (mode, said) = if self.ditto {
            if self.s.on("Multiplayer") || bench || self.is("JAXE_DRIVE_BENCH", "1") {
                return ", DittoSR skipped (offline Play only)".into();
            }
            if taken || !fsr {
                return ", DittoSR skipped (other backend)".into();
            }
            // Only the upscaler takes the place of FSR 3.1's. The frame generator stays as it is.
            self.game.set("fsr_version", "3.1");
            ("dittosr", ", DittoSR requested (check Home)")
        } else if self.lite && fsr {
            if taken || bench {
                return ", Lite skipped (other backend or benchmark)".into();
            }
            ("lite", ", Lite requested (check Home)")
        } else {
            return "".into();
        };
        self.opti = Some(Opti {
            mode: mode.to_owned(),
            upscaler: "fsr".to_owned(),
            ..Opti::default()
        });
        said.into()
    }

    /// NoExcuse-SR is the player's own OptiScaler plugin, for the RX 6000 and the RX 7000.
    fn own_plugin(&mut self, is_taken: bool) -> Cow<'static, str> {
        let suits = matches!(upscaler_series(self.hw), Some(6 | 7));
        if !suits
            || self.s.on("Multiplayer")
            || self.run.is_bench()
            || self.is("JAXE_DRIVE_BENCH", "1")
        {
            return ", NoExcuse-SR skipped (offline RX 6000/7000 only)".into();
        }
        let version = self.e.text("JAXE_FSR_VERSION");
        if is_taken
            || self.s.on("AmdNrEnabled")
            || version == "3"
            || version.starts_with("3.")
            || !self.e.text("JAXE_FSR_PATH").is_empty()
        {
            return ", NoExcuse-SR skipped (other backend)".into();
        }
        // Said as it is written in the file: `neural/prepare.rs` looks for these words when the plugin is not there.
        let mode = self.s.get("NoExcuseMode");
        let said = format!(", NoExcuse-SR requested ({mode})");
        let sr_mode = match mode.to_ascii_lowercase().as_str() {
            "balanced" => 1,
            "performance" => 2,
            _ => 0,
        };
        self.opti = Some(Opti {
            mode: "noexcuse".to_owned(),
            upscaler: "fsr".to_owned(),
            sr_mode,
            ..Opti::default()
        });
        said.into()
    }

    /// Multiplayer needs the rebuilt VISE core for either menu. Says why Insert and F12 do nothing.
    fn mod_menus(&self, menus: Option<Menus>) -> String {
        let s = &self.s;
        let core = self.install.root.join("vise-patched").join("vise_core.dll");
        let missing = s.on("Multiplayer") && !core.exists();
        let off = |installed: Option<bool>| match installed {
            _ if missing => " OFF (multiplayer compatibility file is missing)",
            Some(false) => " OFF (setup failed)",
            _ => "",
        };
        let mut sum = String::new();
        if s.on("ModMenu") {
            sum += ", mod menu";
            sum += off(menus.map(|m| m.vise));
        }
        if s.on("Kerosene") {
            sum += ", Kerosene";
            sum += if s.is("Mods", "Off") {
                " OFF (Mods is off)"
            } else {
                off(menus.map(|m| m.kerosene))
            };
        }
        sum
    }
}

fn neural(suite: &Pairs) -> String {
    let mut tags = Vec::new();
    for name in ["Runtime", "RayRegen"] {
        let value = suite.text(name);
        if !value.is_empty() && !value.eq_ignore_ascii_case("Off") {
            tags.push(without_note(value).to_owned());
        }
    }
    let fast = suite.text("Fsr4Fast");
    if !fast.is_empty() && !fast.eq_ignore_ascii_case("Off (Stock)") {
        tags.push(format!("FSR4 {fast}"));
    }
    if tags.is_empty() {
        ", AMD-NR".to_owned()
    } else {
        format!(", AMD-NR ({})", tags.join(", "))
    }
}

/// `\s*\(.*\)$` taken off.
fn without_note(value: &str) -> &str {
    match value.find('(') {
        Some(at) if value.ends_with(')') => value[..at].trim_end(),
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use crate::hardware::{Gen, Hardware};
    use crate::launch::{Run, plan};
    use crate::testing;

    /// The game's own FSR 4 of a Series S only knows 1080p. The older engine cannot keep the game from using it at another
    /// size, and then the game ends.
    #[test]
    fn the_older_engine_gets_no_size_that_ends_the_game_on_a_series_s() {
        let test = testing::ctx("summary-series-s");
        test.file("jaxe/bin/jaxe-rx6000.exe", "MZ");
        test.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
        let hw = Hardware {
            gpu: "AMD Radeon RX 6600".to_owned(),
            generation: Gen::Rdna2,
            is_amd: true,
            vram_gb: 8,
            ram_gb: 32,
            threads: 16,
            ..Hardware::default()
        };
        let base = [
            ("Engine", "RX 6000 build"),
            ("Console", "Series S"),
            ("Upscaler", "Off"),
            ("Resolution", "1440p"),
        ];
        let run = |change: (&str, &str)| {
            let mut settings = test.ctx.settings();
            for (key, value) in base.into_iter().chain([change]) {
                settings.set(key, value);
            }
            let plan = plan(&test.ctx, &hw, &settings, Run::Play, None);
            let told = plan
                .summary
                .contains("on Series S requires the newest engine");
            (plan.game.text("resolution").to_owned(), told, plan.headline)
        };
        for (change, size, told) in [
            (("Upscaler", "Game"), "1920x1080", true),
            (("Resolution", "936p"), "1920x1080", true),
            (("Resolution", "1080p"), "1920x1080", false),
            (("Upscaler", "FSR"), "2560x1440", false),
            (("Console", "Series X"), "2560x1440", false),
            (("Engine", "Newest"), "2560x1440", false),
            // Typed by hand, for a test.
            (("Extra", "JAXE_RESOLUTION=2560x1440"), "2560x1440", false),
        ] {
            let (found, says, headline) = run(change);
            assert_eq!((found.as_str(), says), (size, told), "{change:?}");
            assert_eq!(
                headline.contains("1080p"),
                size == "1920x1080",
                "{headline}"
            );
        }
    }

    /// Only AMD's driver has Anti-Lag 2. On another card the switch does nothing, so the plan does not promise it.
    #[test]
    fn a_plan_names_anti_lag_2_only_where_the_driver_has_it() {
        let test = testing::ctx("summary-anti-lag");
        for (gpu, generation, named) in [
            ("AMD Radeon RX 9070 XT", Gen::Rdna4, true),
            ("AMD Radeon RX 5700 XT", Gen::Rdna1, true),
            ("AMD Radeon 780M Graphics", Gen::Other, true),
            ("AMD Radeon RX 580 2048SP", Gen::Polaris, false),
            ("Radeon RX Vega 56", Gen::Other, false),
            ("NVIDIA GeForce RTX 5070", Gen::Other, false),
            ("Intel(R) Arc(TM) B580 Graphics", Gen::Other, false),
        ] {
            let hw = Hardware {
                gpu: gpu.to_owned(),
                generation,
                is_amd: gpu.contains("Radeon"),
                vram_gb: 12,
                ram_gb: 32,
                threads: 16,
                ..Hardware::default()
            };
            for (frames, says) in [("Off", ", Anti-Lag 2"), ("XeSS 2x", ", Anti-Lag 2 OFF")] {
                let mut settings = test.ctx.settings();
                settings.set("FrameGen", frames);
                let summary = plan(&test.ctx, &hw, &settings, Run::Play, None).summary;
                assert_eq!(summary.contains(says), named, "{gpu}: {summary}");
                assert_eq!(summary.contains("Anti-Lag"), named, "{gpu}: {summary}");
            }
        }
    }
}
