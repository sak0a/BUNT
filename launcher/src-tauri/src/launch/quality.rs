//! The quality levels: what a row of the Detail page that says *Profile* stands for once `Quality` is not *Auto*. The
//! same on every card. The table is `quality` in `schema/settings.json`, and `launcher/DECISIONS.md` says how its values were
//! found.

use crate::pairs::Pairs;
use crate::schema::{QualityRow, schema};
use crate::settings::Settings;

use super::console_match;
use super::picture::without_star;

/// Where the level stands among the four. None on *Auto*, where the profile of the card decides.
fn level(s: &Settings) -> Option<usize> {
    let levels = &schema().quality.levels;
    levels.iter().position(|name| s.is("Quality", name))
}

pub fn is_leveled(s: &Settings) -> bool {
    level(s).is_some()
}

/// `Get-LevelPick`: what the level picks for a row. `default` leaves the key to the game.
pub fn pick(s: &Settings, row: &str) -> Option<&'static str> {
    let at = level(s)?;
    let own = schema().quality.rows.iter().find(|own| own.key == row)?;
    Some(own.pick(at))
}

/// Between what a player compares with others.
pub const DOT: &str = " \u{b7} ";

/// `Test-OwnRow`: whether the player has a pick of their own in a row, one that is not what the level picks anyway. On
/// *Auto* every pick is, apart from those of the rows that are the same on every level.
fn is_own(s: &Settings, row: &QualityRow) -> bool {
    let value = without_star(s.get(&row.key));
    if value.is_empty() || value.eq_ignore_ascii_case("Profile") {
        return false;
    }
    let same = (!row.key.starts_with("D_")).then(|| row.picks[2].as_str());
    let wanted = match level(s).map(|at| row.pick(at)).or(same) {
        Some("default") => row.console.as_str(),
        Some(pick) => pick,
        None => "",
    };
    wanted.is_empty() || !value.eq_ignore_ascii_case(wanted)
}

/// `Get-LevelText`: the level in words, with the number of the player's own rows: `Custom (High, 2 own rows)`.
pub fn level_text(s: &Settings) -> String {
    if console_match::is_whole(s) {
        return console_match::NAME.to_owned();
    }
    let table = &schema().quality;
    let name = level(s).map_or("Auto", |at| &table.levels[at]);
    match table.rows.iter().filter(|row| is_own(s, row)).count() {
        0 => name.to_owned(),
        1 => format!("Custom ({name}, 1 own row)"),
        own => format!("Custom ({name}, {own} own rows)"),
    }
}

/// `Get-SettingsLine`: the same for settings nobody starts now, such as a saved setup. What *Profile* stands for depends
/// on the PC and is left out.
pub fn settings_line(s: &Settings) -> String {
    let size = match s.get("Ultrawide") {
        "" => s.get("Resolution"),
        off if off.eq_ignore_ascii_case("Off") => s.get("Resolution"),
        wide => wide,
    };
    let told = |value: &str| !value.is_empty() && !value.eq_ignore_ascii_case("Profile");
    let upscaler = s.get("Upscaler");
    let scales = !["Off", "Game"]
        .iter()
        .any(|own| upscaler.eq_ignore_ascii_case(own));
    let scale = if scales { s.get("UpscaleQuality") } else { "" };
    let upscaler: Vec<&str> = [upscaler, scale].into_iter().filter(|v| told(v)).collect();
    let rate = s.get("FrameRate");
    let is_number = !rate.is_empty() && rate.bytes().all(|b| b.is_ascii_digit());
    let rate = if is_number {
        format!("{rate} fps")
    } else if rate.eq_ignore_ascii_case("Uncapped") {
        "no frame limit".to_owned()
    } else {
        rate.to_owned()
    };
    let rest = [size.to_owned(), upscaler.join(" "), rate];
    let parts = [level_text(s)]
        .into_iter()
        .chain(rest.into_iter().filter(|v| told(v)));
    parts.collect::<Vec<_>>().join(DOT)
}

/// More of the game's own ray tracing than the level has: what the engine is told. `Finest` is not offered yet.
pub fn rays(s: &Settings) -> Option<&'static str> {
    match s.get("RayLevel").to_ascii_lowercase().as_str() {
        "ps5 pro" => Some("pro"),
        "finest" => Some("finest"),
        _ => None,
    }
}

/// Whether textures are read as sharp as the console reads them, by the player's pick or the level's.
pub fn console_textures(s: &Settings) -> bool {
    let own = s.get("TextureSharpness");
    let value = match own.eq_ignore_ascii_case("Profile") {
        true => pick(s, "TextureSharpness").unwrap_or_default(),
        false => own,
    };
    value.eq_ignore_ascii_case("As on the console")
}

impl QualityRow {
    /// Ultra stays at High's value where the last step makes the picture no better.
    fn pick(&self, level: usize) -> &str {
        let top = self.picks.len() - 1;
        let at = if self.held && level == top {
            top - 1
        } else {
            level
        };
        &self.picks[at]
    }
}

/// A level is the same picture on every card: a start as a Series S gets the values of the Series X written out.
pub fn write_out(game: &mut Pairs) {
    for row in &schema().quality.rows {
        if let Some(key) = row.key.strip_prefix("D_")
            && !row.console.is_empty()
            && game.text(key) == "default"
        {
            game.set(key, &row.console);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::{Gen, Hardware};
    use crate::launch::{Run, plan};
    use crate::testing::{self, Test};

    fn card(gpu: &str, generation: Gen, vram_gb: u32) -> Hardware {
        Hardware {
            gpu: gpu.to_owned(),
            generation,
            is_amd: gpu.contains("Radeon"),
            vram_gb,
            ram_gb: 32,
            threads: 16,
            ..Hardware::default()
        }
    }

    /// The game's settings that a start writes for these of ours.
    fn game(test: &Test, hw: &Hardware, settings: &[(&str, &str)]) -> Vec<(String, String)> {
        let mut own = test.ctx.settings();
        for (key, value) in settings {
            own.set(key, value);
        }
        let game = plan(&test.ctx, hw, &own, Run::Play, None).game;
        let table = |key: &str| {
            schema()
                .quality
                .rows
                .iter()
                .any(|row| row.key == format!("D_{key}"))
        };
        game.iter()
            .filter(|(k, _)| table(k))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    #[test]
    fn a_level_is_the_same_picture_on_every_card_apart_from_the_suns_shadows() {
        let test = testing::ctx("quality-cards");
        let strong = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
        let others = [
            card("NVIDIA GeForce RTX 4060", Gen::Other, 8),
            card("NVIDIA GeForce RTX 5090", Gen::Other, 32),
            card("AMD Radeon RX 7600", Gen::Rdna3, 8),
            card("AMD Radeon RX 6700 XT", Gen::Rdna2, 12),
            card("AMD Radeon RX 9060 XT", Gen::Rdna4, 8),
        ];
        for level in ["Low", "Medium", "High", "Ultra"] {
            let own = game(&test, &strong, &[("Quality", level)]);
            assert!(own.len() > 12, "{own:?}");
            for hw in &others {
                let mut theirs = game(&test, hw, &[("Quality", level)]);
                // Players' fix for shadows that flicker on these cards, the PowerShell launcher.
                if matches!(hw.generation, Gen::Rdna2 | Gen::Rdna3) && level != "Low" {
                    let sun = theirs
                        .iter_mut()
                        .find(|(k, _)| k == "directional_shadow_quality");
                    let (_, value) = sun.unwrap();
                    assert_eq!(value, "medium", "{level} on {}", hw.gpu);
                    let wanted = own.iter().find(|(k, _)| k == "directional_shadow_quality");
                    value.clone_from(&wanted.unwrap().1);
                }
                assert_eq!(own, theirs, "{level} on {}", hw.gpu);
            }
        }
        // Without a level the card decides, as before.
        assert_ne!(game(&test, &strong, &[]), game(&test, &others[0], &[]));
    }

    /// On every card and level, as a whole start: the row adds its one switch and its words in the log, and a file from
    /// before the row stands for the level alone.
    #[test]
    fn ray_tracing_adds_its_switch_and_nothing_else() {
        let test = testing::ctx("quality-rays");
        let cards = [
            card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16),
            card("AMD Radeon RX 7600", Gen::Rdna3, 8),
            card("AMD Radeon RX 6700 XT", Gen::Rdna2, 12),
            card("NVIDIA GeForce RTX 4060", Gen::Other, 8),
        ];
        let start = |hw: &Hardware, own: &[(&str, &str)]| {
            let mut s = test.ctx.settings();
            own.iter().for_each(|(key, value)| s.set(key, value));
            let plan = plan(&test.ctx, hw, &s, Run::Play, None);
            let all = |pairs: &Pairs| -> Vec<String> {
                pairs.iter().map(|(k, v)| format!("{k}={v}")).collect()
            };
            (all(&plan.env), all(&plan.game), plan.cmd, plan.summary)
        };
        for hw in &cards {
            for level in ["Auto", "Low", "Medium", "High", "Ultra"] {
                for console in ["Profile", "PS5 Pro"] {
                    let own = [("Quality", level), ("Console", console)];
                    let before = start(hw, &own);
                    assert!(
                        !before
                            .0
                            .iter()
                            .any(|entry| entry.contains("JAXE_RAY_TRACING"))
                    );
                    for same in ["With the level", "", "no such choice"] {
                        assert_eq!(start(hw, &[own[0], own[1], ("RayLevel", same)]), before);
                    }
                    for (pick, word) in [("PS5 Pro", "pro"), ("Finest", "finest")] {
                        let mut now = start(hw, &[own[0], own[1], ("RayLevel", pick)]);
                        let switch = format!("JAXE_RAY_TRACING={word}");
                        let at = now.0.iter().position(|entry| *entry == switch).unwrap();
                        now.0.remove(at);
                        let said = format!(", ray tracing {word}");
                        assert!(now.3.contains(&said), "{}", now.3);
                        now.3 = now.3.replace(&said, "");
                        assert_eq!(now, before, "{} {level} {console}", hw.gpu);
                    }
                }
            }
        }
        // The RX 6000 build of the engine does not know it, and an Advanced switch still has the last word.
        test.file("jaxe/bin/jaxe-rx6000.exe", "MZ");
        test.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
        let old = [("Engine", "RX 6000 build"), ("RayLevel", "PS5 Pro")];
        assert!(
            !start(&cards[2], &old)
                .0
                .iter()
                .any(|entry| entry.contains("JAXE_RAY_TRACING"))
        );
        let own = [
            ("RayLevel", "PS5 Pro"),
            ("Extra", "JAXE_RAY_TRACING=finest"),
        ];
        assert!(
            start(&cards[0], &own)
                .0
                .contains(&"JAXE_RAY_TRACING=finest".to_owned())
        );
    }

    #[test]
    fn a_start_as_a_series_s_has_the_picture_of_the_series_x() {
        let test = testing::ctx("quality-series-s");
        let hw = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
        let small = game(&test, &hw, &[("Quality", "High"), ("Console", "Series S")]);
        for row in &schema().quality.rows {
            let Some(key) = row.key.strip_prefix("D_") else {
                continue;
            };
            let value = &small.iter().find(|(k, _)| k == key).unwrap().1;
            let wanted = match row.picks[2].as_str() {
                "default" if row.console.is_empty() => "default",
                "default" => &row.console,
                own => own,
            };
            assert_eq!(value, wanted, "{key}");
        }
    }

    #[test]
    fn a_pick_of_ones_own_wins_over_the_level() {
        let test = testing::ctx("quality-own");
        let hw = card("AMD Radeon RX 7800 XT", Gen::Rdna3, 16);
        let own = [
            ("Quality", "Low"),
            ("D_lod_scale", "1.5"),
            ("D_directional_shadow_quality", "high"),
        ];
        let game = game(&test, &hw, &own);
        let value = |key: &str| &*game.iter().find(|(k, _)| k == key).unwrap().1;
        assert_eq!(
            (value("lod_scale"), value("directional_shadow_quality")),
            ("1.5", "high")
        );
        assert_eq!(
            (value("small_cull_threshold"), value("particle_quality")),
            ("4", "low")
        );
    }

    #[test]
    fn the_words_for_a_level_count_the_rows_of_ones_own() {
        let mut s = Settings::read(&crate::ini::Document::parse("Anisotropy=Game\n"));
        assert_eq!(level_text(&s), "Auto");
        s.set("Quality", "high");
        assert_eq!(level_text(&s), "High");
        // What the level picks anyway is none of one's own.
        s.set("D_lod_scale", "1");
        assert_eq!(level_text(&s), "High");
        s.set("D_lod_scale", "\u{2605} 1.5");
        assert_eq!(level_text(&s), "Custom (High, 1 own row)");
        s.set("DrawDistance", "75%");
        assert_eq!(level_text(&s), "Custom (High, 2 own rows)");
        s.set("FrameRate", "60");
        s.set("UpscaleQuality", "Quality");
        assert_eq!(
            settings_line(&s),
            "Custom (High, 2 own rows) \u{b7} Quality \u{b7} 60 fps"
        );
    }

    #[test]
    fn textures_as_on_the_console_are_sharpened_less_afterwards() {
        let test = testing::ctx("quality-sharp");
        let hw = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
        let sharp = |pick: &str| {
            let mut own = test.ctx.settings();
            own.set("TextureSharpness", pick);
            let plan = plan(&test.ctx, &hw, &own, Run::Play, None);
            let env = |name: &str| plan.env.text(name).to_owned();
            (
                env("JAXE_UPSCALER_BIAS"),
                env("JAXE_ROAD_GRADIENTS"),
                plan.game.text("upscaler_sharpening").to_owned(),
            )
        };
        let told = |bias: &str, road: &str, after: &str| {
            (bias.to_owned(), road.to_owned(), after.to_owned())
        };
        assert_eq!(sharp("Profile"), told("0", "auto", "1"));
        assert_eq!(sharp("Soft"), told("0", "auto", "1"));
        assert_eq!(sharp("As on the console"), told("1", "protected", "0.4"));
    }
}
