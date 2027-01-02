//! What the window shows of the plan.

use serde::Serialize;

use crate::ctx::Ctx;
use crate::hardware::{Gen, Hardware};
use crate::pairs::Pairs;
use crate::schema::{Place, schema};
use crate::settings::Settings;

use super::picture::without_star;
use super::policy::is_mesh_guard_gpu;
use super::{Plan, Run, Suited, Surroundings, plan_in, quality, surroundings};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// The line in the dock.
    summary: String,
    /// Level, size, upscaler and frame rate, with a dot between them.
    headline: String,
    /// The switches of the guide by name: what the launcher sets with every choice at its default, and with these. A
    /// switch it leaves out is missing.
    stock: Values,
    active: Values,
    /// The switches of the guide that are about this graphics card.
    hardware: Vec<&'static str>,
    /// What the choice *Profile* stands for now, row by row: one of the row's choices, or a value between them. `game`
    /// where the game keeps its own and [`GAME`] does not have it.
    profile: Values,
    /// The parts of *Hardware support* that this launch uses, by the ends of their keys and in lower case: `ram` for
    /// `PackRam`.
    support: Vec<String>,
    /// The profile gives an NVIDIA card with 4 GB its own lighter detail.
    nvidia4_gb: bool,
}

type Values = serde_json::Map<String, serde_json::Value>;

pub fn read(ctx: &Ctx) -> Launch {
    let settings = ctx.settings();
    let around = surroundings(ctx, &settings);
    let hw = ctx.machine.for_rules(&settings);
    let now = plan_in(ctx, &hw, &settings, Run::Preview, None, &around);
    let stock = stock(ctx, &hw, &settings, &around).env;
    Launch {
        stock: known(&stock),
        active: known(&now.env),
        hardware: about(&hw, &stock),
        profile: profile(ctx, &hw, settings, &around, &now.suited),
        support: support(&now.env),
        nvidia4_gb: now.nvidia_4gb,
        summary: now.summary,
        headline: now.headline,
    }
}

const PROFILE: &str = "Profile";
/// The rows with that choice which set a switch of the engine: the value it has where the profile turns it on, which is
/// less than the row's *On*. Elsewhere it is *Off*.
const IN_ENV: [(&str, &str, &str); 2] = [
    ("MeshGuard", "JAXE_GUARD_MESH_INDIRECT", "reported"),
    ("SpeckleFilter", "JAXE_MOTION_DENOISE", "spatial"),
];

/// The detail the game sets itself for the console it is told, as the engine reads it in a start of game version 1.0.2.1:
/// on Series X, Series S and PS5 Pro. Empty: not read yet. On Series X no size or frame rate changed one.
const GAME: [(&str, [&str; 3]); 15] = [
    ("texture_streaming_quality", ["medium", "low", "medium"]),
    ("lod_scale", ["1", "1", "1"]),
    ("grass_lod", ["1", "0.8", "1"]),
    ("small_cull_threshold", ["1", "1", "1"]),
    ("tex_lod_scale_global", ["1", "1", ""]),
    ("directional_shadow_quality", ["high", "medium", "low"]),
    // From the community's table of both consoles' settings, not from the engine.
    ("local_shadow_quality", ["high", "low", ""]),
    ("reflection_quality", ["low", "low", "low"]),
    ("global_illumination_quality", ["medium", "medium", "high"]),
    ("rt_directional_shadows", ["low", "low", "high"]),
    ("rt_dynamic_shadows", ["on", "on", "on"]),
    // Above every choice of the row: `high` is 2.
    ("volumetrics_quality", ["4", "4", "4"]),
    ("particle_quality", ["medium", "medium", "medium"]),
    ("hair_gpu_memory_budget", ["high", "low", "high"]),
    ("motion_blur", ["on", "on", "on"]),
];

fn own_of_the_game(name: &str, console: &str) -> &'static str {
    let column = ["Series X", "Series S", "PS5 Pro"]
        .iter()
        .position(|own| own.eq_ignore_ascii_case(console));
    let row = GAME.iter().find(|(own, _)| *own == name);
    match (row, column) {
        (Some((_, values)), Some(column)) if !values[column].is_empty() => values[column],
        // The engine's own option, at the full size for every console.
        _ if name == "texture_detail" => "full",
        _ => "game",
    }
}

/// The scale the engine takes without a pick, `JAXE_MATCH_MONITOR`: the picture stays 1920 wide, or half the size where
/// that is no scale it has.
fn monitor_scale(width: u32) -> String {
    match width {
        1920 => "Native".to_owned(),
        1921..3840 => format!("{:.0}%", 192_000.0 / f64::from(width)),
        _ => "Performance".to_owned(),
    }
}

fn rows_with_profile() -> impl Iterator<Item = Place<'static>> {
    let has_it = |row: &Place| row.choices.iter().any(|choice| choice == PROFILE);
    schema().places().filter(has_it)
}

/// `suited` is from the plan for the settings as they are. The detail is read from a plan in which it follows the
/// profile, with the rest as it is: the console decides some of it.
fn profile(
    ctx: &Ctx,
    hw: &Hardware,
    mut settings: Settings,
    around: &Surroundings,
    suited: &Suited,
) -> Values {
    // The engine runs the light on High with these reflections: `set_reflections`.
    let full_reflections = settings.is("D_reflection_quality", "ultra");
    let follows = |row: &Place| {
        row.key.starts_with("D_")
            || matches!(row.key, "Anisotropy" | "TextureSharpness")
            || IN_ENV.iter().any(|e| e.0 == row.key)
    };
    for row in rows_with_profile().filter(follows) {
        settings.set(row.key, PROFILE);
    }
    // It scales the detail distance.
    settings.set("DrawDistance", "100%");
    let Plan { game, env, .. } = plan_in(ctx, hw, &settings, Run::Preview, None, around);
    let value = |row: &Place| match row.key {
        "Console" => suited.console.to_owned(),
        "Resolution" => suited.resolution.to_owned(),
        "UpscaleQuality" if suited.quality == "Monitor" => monitor_scale(around.screen.width),
        "UpscaleQuality" => suited.quality.to_owned(),
        "Upscaler" => suited.upscaler.to_owned(),
        "FrameRate" => suited.rate.to_owned(),
        "Anisotropy" => quality::pick(&settings, "Anisotropy")
            .unwrap_or("Game")
            .to_owned(),
        "TextureSharpness" => match quality::console_textures(&settings) {
            true => "As on the console".to_owned(),
            false => "Soft".to_owned(),
        },
        // The engine's own when nothing is set.
        "D_exposure" => "0.0".to_owned(),
        key if let Some((_, name, own)) = IN_ENV.iter().find(|e| e.0 == key) => {
            let is_on = env.get(name) == Some(own);
            if is_on { own } else { &"Off" }.to_string()
        }
        "D_global_illumination_quality" if full_reflections => as_choice(row, "high").to_owned(),
        key => {
            let name = key.trim_start_matches("D_");
            let own = match game.text(name) {
                "default" | "" => own_of_the_game(name, &suited.runs),
                own => own,
            };
            as_choice(row, own).to_owned()
        }
    };
    rows_with_profile()
        .map(|row| (row.key.to_owned(), value(&row).into()))
        .collect()
}

/// The value as the row has it: `1.0` for `1`, and with the star of the best choice.
fn as_choice<'a>(row: &Place<'a>, value: &'a str) -> &'a str {
    let number = |text: &str| text.parse::<f64>().ok();
    let same = |choice: &&String| {
        let choice = without_star(choice);
        choice.eq_ignore_ascii_case(value)
            || number(value).is_some_and(|own| number(choice) == Some(own))
    };
    row.choices.iter().find(same).map_or(value, String::as_str)
}

fn stock(ctx: &Ctx, hw: &Hardware, settings: &Settings, around: &Surroundings) -> Plan {
    let mut stock = Settings::read(&crate::ini::Document::parse(""));
    stock.set("GameDir", settings.get("GameDir"));
    plan_in(ctx, hw, &stock, Run::Preview, None, around)
}

/// Only what the guide lists: other switches can hold paths.
fn known(env: &Pairs) -> Values {
    let names = schema().switches.iter().map(|switch| switch.name.as_str());
    names
        .filter_map(|name| Some((name.to_owned(), env.get(name)?.into())))
        .collect()
}

/// `$packSelections` for these settings.
pub fn support_of(ctx: &Ctx, hw: &Hardware, settings: &Settings) -> Vec<String> {
    let around = surroundings(ctx, settings);
    support(&plan_in(ctx, hw, settings, Run::Preview, None, &around).env)
}

fn support(env: &Pairs) -> Vec<String> {
    let parts = env.text("JAXE_SUPPORT_PACK").split(',');
    parts
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `$swHwSet`.
fn about(hw: &Hardware, stock: &Pairs) -> Vec<&'static str> {
    let radeon = matches!(hw.generation, Gen::Rdna2 | Gen::Rdna3 | Gen::Rdna4);
    let has_reported = stock.get("JAXE_GUARD_MESH_INDIRECT") == Some("reported");
    [
        ("JAXE_GUARD_MESH_INDIRECT", is_mesh_guard_gpu(hw)),
        ("JAXE_MESH_GUARD_LITE", has_reported),
        ("JAXE_MESH_BARRIER", has_reported),
        ("JAXE_CABLE_BARRIER", has_reported),
        ("JAXE_OWNED_SLAB", hw.generation == Gen::Rdna3),
        ("JAXE_HEAP_FIRST_LANE", radeon),
        ("JAXE_MESH_COUNTS", radeon),
        ("JAXE_LOAD_RESET", stock.get("JAXE_LOAD_RESET") == Some("0")),
    ]
    .into_iter()
    .filter_map(|(name, applies)| applies.then_some(name))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Screen;
    use crate::testing;

    #[test]
    fn the_guide_sees_what_the_settings_change_and_what_is_stock() {
        let test = testing::ctx("launch-facts");
        let before = read(&test);
        assert!(!before.summary.is_empty());
        assert_eq!(before.stock, before.active);
        let changes = [("VSync", "On"), ("Extra", "JAXE_FEED_DIRECT=0;JAXE_OWN=1")];
        test.ctx.change(&changes).unwrap();
        let after = read(&test);
        assert_eq!(after.stock, before.stock);
        assert_eq!(after.active["JAXE_FEED_DIRECT"], "0");
        assert_eq!(after.active["JAXE_VSYNC"], "1");
        assert!(
            !after.active.contains_key("JAXE_OWN"),
            "only what the guide lists"
        );
    }

    #[test]
    fn no_folder_and_no_tester_key_reaches_the_window() {
        let test = testing::ctx("launch-private");
        test.file("jaxe/bin/jaxe-rx6000.exe", "MZ");
        test.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
        test.machine.set(Hardware {
            generation: Gen::Rdna2,
            is_amd: true,
            vram_gb: 12,
            ..Hardware::default()
        });
        let key = "jxt_0123456789abcdef0123";
        test.ctx
            .change(&[("TesterKey", key), ("Mods", "On"), ("ModMenu", "On")])
            .unwrap();
        let shown = serde_json::to_string(&read(&test)).unwrap();
        assert!(!shown.contains(key));
        let folder = test.dir().file_name().unwrap().to_str().unwrap().to_owned();
        assert!(!shown.contains(&folder), "{shown}");
    }

    #[test]
    fn only_a_polaris_card_has_its_switch_in_the_guide() {
        let test = testing::ctx("launch-polaris");
        let shown = |generation, gpu: &str, extra: &str| {
            test.machine.set(Hardware {
                gpu: gpu.to_owned(),
                generation,
                is_amd: true,
                vram_gb: 8,
                ram_gb: 16,
                ..Hardware::default()
            });
            test.ctx.change(&[("Extra", extra)]).unwrap();
            let now = read(&test);
            let value = |values: &Values| values.get("JAXE_POLARIS_AUTO").cloned();
            (value(&now.stock), value(&now.active), now.summary)
        };
        let (stock, active, summary) = shown(Gen::Polaris, "AMD Radeon RX 580", "");
        assert_eq!((stock, active), (Some("1".into()), Some("1".into())));
        assert!(
            summary.starts_with("RX 400/500 (lighter)  |  Series S"),
            "{summary}"
        );
        let off = "JAXE_POLARIS_AUTO=0";
        let (stock, active, summary) = shown(Gen::Polaris, "AMD Radeon RX 580", off);
        assert_eq!((stock, active), (Some("1".into()), Some("0".into())));
        assert!(
            summary.starts_with("RX 400/500 (lighter)  |  Series X"),
            "{summary}"
        );
        // Copied from another PC.
        let (stock, active, _) = shown(Gen::Rdna2, "AMD Radeon RX 6600", off);
        assert_eq!((stock, active), (None, None));
    }

    #[test]
    fn the_guide_marks_the_switches_a_card_starts_with() {
        let test = testing::ctx("launch-guide-card");
        let shown = |generation, gpu: &str, vram_gb| {
            test.machine.set(Hardware {
                gpu: gpu.to_owned(),
                generation,
                is_amd: true,
                vram_gb,
                ram_gb: 32,
                ..Hardware::default()
            });
            read(&test)
        };
        let guards = [
            "JAXE_GUARD_MESH_INDIRECT",
            "JAXE_MESH_GUARD_LITE",
            "JAXE_MESH_BARRIER",
            "JAXE_CABLE_BARRIER",
        ];
        let big = shown(Gen::Rdna3, "AMD Radeon RX 7900 XTX", 24);
        assert!(guards.iter().all(|name| big.hardware.contains(name)));
        assert_eq!(big.stock["JAXE_CABLE_BARRIER"], "full8");
        let new = shown(Gen::Rdna4, "AMD Radeon RX 9070 XT", 16);
        assert!(!guards.iter().any(|name| new.hardware.contains(name)));
        // What the launcher holds back can be seen and turned on here.
        let held = "tiles,probe,limit,mips,prebuild";
        assert_eq!(new.active["JAXE_RDNA4"], held);
        assert_eq!(new.active["JAXE_FOG_DEFAULT"], "title");
        assert_eq!(new.active["JAXE_ROAD_GRADIENTS"], "auto");
        for name in [
            "JAXE_NATIVE_RENDER",
            "JAXE_MIP_TILES",
            "JAXE_VRR_HZ",
            "JAXE_DYNAMIC_ASYNC",
            "JAXE_BC7_DISK",
            "JAXE_PREPARE_AHEAD",
            "JAXE_TRANSLATE_DEMAND",
            "JAXE_TRANSFER_LANES",
            "JAXE_COPY_SHARED_BUDGET",
            "JAXE_MIP_SAMPLE_SHADER",
            "JAXE_SPARSE_UNMAP_BATCH",
            "JAXE_RELAY_COPY_QUEUE",
            "JAXE_WORLD_LIGHTING",
            "JAXE_UPSCALER_BIAS",
            "JAXE_BATCH_SIGNALS",
            "JAXE_FED_HEAP_HIGH",
            "JAXE_GROUP_BARRIER_LISTS",
            "JAXE_RECENT_PIPELINES",
            "JAXE_SMEM_VEC",
            "JAXE_RETAIN_GEOMETRY",
            "JAXE_PIECES_DIRECT",
        ] {
            assert_eq!(new.active[name], "0", "{name}");
        }
        test.ctx.change(&[("Extra", "JAXE_RDNA4=all")]).unwrap();
        let changed = read(&test);
        assert_eq!(
            (&changed.stock["JAXE_RDNA4"], &changed.active["JAXE_RDNA4"]),
            (&held.into(), &"all".into())
        );
    }

    #[test]
    fn the_window_hears_which_helpers_this_pc_uses() {
        let test = testing::ctx("launch-support");
        let shown = |changes: &[(&str, &str)], hw: Hardware| {
            test.machine.set(hw);
            test.ctx.change(changes).unwrap();
            let now = serde_json::to_value(read(&test)).unwrap();
            (now["support"].clone(), now["nvidia4Gb"].clone())
        };
        let own = |gpu: &str, generation, vram_gb, ram_gb| Hardware {
            gpu: gpu.to_owned(),
            generation,
            is_amd: generation != Gen::Other,
            vram_gb,
            ram_gb,
            threads: 16,
            ..Hardware::default()
        };
        let small = || own("NVIDIA GeForce GTX 1650", Gen::Other, 4, 8);
        let big = || own("AMD Radeon RX 9070 XT", Gen::Rdna4, 16, 32);
        let none = serde_json::json!([]);
        assert_eq!(shown(&[], big()), (none.clone(), false.into()));
        let (support, is_4gb) = shown(&[], small());
        let support = support.as_array().unwrap();
        assert!(support.contains(&"ram".into()), "{support:?}");
        assert!(is_4gb.as_bool().unwrap());
        assert_eq!(shown(&[("SupportPack", "Off")], small()).0, none);
        let own_choice = [("SupportPack", "Custom"), ("PackRam", "On")];
        assert_eq!(shown(&own_choice, small()).0, serde_json::json!(["ram"]));
    }

    /// A PC of a tier, and what the window is told about *Profile* there.
    fn card(generation: Gen, vram_gb: u32, ram_gb: u32) -> Hardware {
        Hardware {
            generation,
            is_amd: generation != Gen::Other,
            vram_gb,
            ram_gb,
            threads: 16,
            ..Hardware::default()
        }
    }

    #[test]
    fn picking_what_the_profile_stands_for_changes_nothing() {
        let test = testing::ctx("launch-profile-same");
        let cards = [
            card(Gen::Rdna4, 16, 32),
            card(Gen::Rdna2, 12, 32),
            card(Gen::Rdna3, 8, 16),
            card(Gen::Polaris, 8, 16),
            card(Gen::Other, 24, 64),
        ];
        let screens = [(1920, 1080), (2560, 1440), (3840, 2160), (3440, 1440)];
        let mut compared = 0;
        let mut seen = std::collections::BTreeSet::new();
        for (hw, console, level) in cards.iter().flat_map(|hw| {
            [
                ("Profile", "Auto"),
                ("Series S", "Auto"),
                ("PS5 Pro", "Auto"),
                ("Profile", "Low"),
                ("Series S", "High"),
                ("Profile", "Ultra"),
            ]
            .map(|(console, level)| (hw, console, level))
        }) {
            for (width, height) in screens {
                let around = Surroundings {
                    screen: Screen { width, height },
                    ..Surroundings::default()
                };
                let mut settings = test.ctx.settings();
                settings.set("Console", console);
                settings.set("Quality", level);
                let game = |settings: &Settings| {
                    let plan = plan_in(&test.ctx, hw, settings, Run::Preview, None, &around);
                    // With a level it counts the rows of one's own: also one that the card keeps down.
                    let summary = (level == "Auto").then_some(plan.summary);
                    (plan.game, summary)
                };
                let before = game(&settings);
                let suited = plan_in(&test.ctx, hw, &settings, Run::Preview, None, &around).suited;
                let told = profile(&test.ctx, hw, settings.clone(), &around, &suited);
                assert_eq!(told.len(), rows_with_profile().count());
                for row in rows_with_profile() {
                    let value = told[row.key].as_str().unwrap();
                    // No pick of the launcher: the game's own value, and the engine's own scale.
                    let left = if row.key == "UpscaleQuality" {
                        suited.quality == "Monitor"
                    } else {
                        let name = row.key.trim_start_matches("D_");
                        before.0.text(name) == "default" && row.key.starts_with("D_")
                    };
                    if left {
                        seen.insert(format!("{} {}: {value}", suited.runs, row.key));
                        continue;
                    }
                    assert!(
                        row.choices.iter().any(|c| c == value),
                        "{}: {value}",
                        row.key
                    );
                    if row.key == "Console" && console != "Profile" {
                        continue;
                    }
                    let mut picked = settings.clone();
                    picked.set(row.key, value);
                    let mut after = game(&picked);
                    // Written out, it is the same as leaving the line out or `1`.
                    if row.key == "D_exposure" {
                        assert_eq!(after.0.remove("exposure").as_deref(), Some("0.0"));
                    }
                    if row.key == "D_upscaler_sharpening" {
                        assert_eq!(after.0.text("upscaler_sharpening"), "1.0");
                        after.0.set("upscaler_sharpening", "1");
                    }
                    assert_eq!(
                        after, before,
                        "{} {value} {console} {level} {hw:?}",
                        row.key
                    );
                    compared += 1;
                }
            }
        }
        assert!(compared > 500, "{compared}");
        for own in [
            "PS5 Pro D_global_illumination_quality: high",
            "PS5 Pro D_grass_lod: 1",
            "Series S D_grass_lod: 0.8",
            "Series X D_grass_lod: 1",
            "Series X UpscaleQuality: 56%",
            "Series X UpscaleQuality: 75%",
            "Series X UpscaleQuality: Native",
            "Series X UpscaleQuality: Performance",
        ] {
            assert!(seen.contains(own), "{own} is not in {seen:?}");
        }
    }

    #[test]
    fn the_light_of_the_profile_goes_by_the_reflections_that_are_picked() {
        let test = testing::ctx("launch-profile-light");
        let around = Surroundings::default();
        for vram_gb in [8, 16] {
            let hw = card(Gen::Rdna2, vram_gb, 16);
            for (reflections, light) in
                [("Profile", "medium"), ("ultra", "high"), ("low", "medium")]
            {
                let mut settings = test.ctx.settings();
                settings.set("D_reflection_quality", reflections);
                let plan = plan_in(&test.ctx, &hw, &settings, Run::Preview, None, &around);
                // Only the lighter tier writes it. With more memory the game keeps its own.
                let written = if vram_gb == 8 { light } else { "default" };
                assert_eq!(plan.game.text("global_illumination_quality"), written);
                // What is picked for the light itself does not matter.
                for own in ["Profile", "low"] {
                    settings.set("D_global_illumination_quality", own);
                    let plan = plan_in(&test.ctx, &hw, &settings, Run::Preview, None, &around);
                    let told = profile(&test.ctx, &hw, settings.clone(), &around, &plan.suited);
                    let told = told["D_global_illumination_quality"].as_str().unwrap();
                    assert_eq!(without_star(told), light);
                }
            }
        }
    }

    #[test]
    fn the_window_is_told_what_the_profile_stands_for_whatever_is_picked() {
        let test = testing::ctx("launch-profile-told");
        test.machine.set(card(Gen::Rdna3, 8, 16));
        let before = read(&test).profile;
        assert_eq!(before["D_volumetrics_quality"], "medium");
        assert_eq!(before["D_texture_detail"], "full");
        assert_eq!(before["D_particle_quality"], "medium");
        assert_eq!(before["D_upscaler_sharpening"], "1.0");
        let picks = [
            ("D_volumetrics_quality", "high"),
            ("D_lod_scale", "0.5"),
            ("DrawDistance", "150%"),
            ("FrameRate", "120"),
            ("Upscaler", "XeSS"),
        ];
        test.ctx.change(&picks).unwrap();
        assert_eq!(read(&test).profile, before);
    }

    #[test]
    fn the_console_that_is_picked_decides_what_the_game_keeps_of_its_own() {
        let test = testing::ctx("launch-profile-console");
        test.machine.set(card(Gen::Rdna4, 16, 32));
        let told = |console, key: &str| {
            test.ctx.change(&[("Console", console)]).unwrap();
            read(&test).profile[key].as_str().unwrap().to_owned()
        };
        for (key, series_x, pro) in [
            ("D_texture_detail", "full", "full"),
            ("D_rt_directional_shadows", "low", "high"),
            ("D_volumetrics_quality", "4", "4"),
            ("D_motion_blur", "off", "on"),
        ] {
            assert_eq!(told("Profile", key), series_x);
            assert_eq!(told("PS5 Pro", key), pro);
        }
        assert_eq!(told("Series S", "D_particle_quality"), "medium");
        assert_eq!(told("Series S", "D_motion_blur"), "off");
    }

    #[test]
    fn series_s_and_ps5_pro_show_values_of_their_own() {
        let test = testing::ctx("launch-profile-measured");
        test.machine.set(card(Gen::Rdna4, 16, 32));
        for (console, key, own) in [
            // Between two choices of the row.
            ("Series S", "D_grass_lod", "0.8"),
            ("Series S", "D_texture_streaming_quality", "low"),
            ("PS5 Pro", "D_directional_shadow_quality", "low"),
            ("PS5 Pro", "D_texture_streaming_quality", "medium"),
        ] {
            test.ctx.change(&[("Console", console)]).unwrap();
            let told = read(&test).profile;
            assert_eq!(told[key], own, "{console} {key}");
        }
    }

    #[test]
    fn the_values_of_the_game_are_of_rows_the_profile_has() {
        for (name, _) in GAME {
            let key = format!("D_{name}");
            assert!(rows_with_profile().any(|row| row.key == key), "{key}");
        }
    }

    #[test]
    fn the_switches_about_a_card_are_marked() {
        let card = |generation, vram_gb: u32| {
            let hw = Hardware {
                generation,
                vram_gb,
                ..Hardware::default()
            };
            // What the launcher sends such a card.
            let stock = (vram_gb < 12).then_some(("JAXE_LOAD_RESET", "0"));
            about(&hw, &stock.into_iter().collect())
        };
        assert_eq!(card(Gen::Other, 24), Vec::<&str>::new());
        assert_eq!(
            card(Gen::Rdna4, 16),
            ["JAXE_HEAP_FIRST_LANE", "JAXE_MESH_COUNTS"]
        );
        assert!(card(Gen::Rdna3, 8).contains(&"JAXE_OWNED_SLAB"));
        assert!(card(Gen::Rdna3, 8).contains(&"JAXE_LOAD_RESET"));
        // Classic has it as a card of 4 GB, and the launcher knows that it has 16.
        let small = Hardware {
            vram_gb: 4,
            ..Hardware::default()
        };
        assert_eq!(about(&small, &Pairs::default()), Vec::<&str>::new());
    }
}
