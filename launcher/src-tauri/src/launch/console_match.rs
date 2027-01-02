//! *Console match*: the game as the Xbox Series X has it, for benchmarks and for comparing builds. What it sets is
//! `consoleMatch` in `schema/settings.json`. Here is what differs from it, and the text that goes with a result. `play::slots` keeps the player's own settings meanwhile.

use std::fs;
use std::sync::LazyLock;

use regex::Regex;

use crate::ctx::Ctx;
use crate::files;
use crate::hardware::Hardware;
use crate::pairs::Pairs;
use crate::reports::protect_secrets;
use crate::schema::{schema, user_switches};
use crate::settings::Settings;
use crate::text::Text;
use crate::{saves, title};

use super::picture::without_star;
use super::{Plan, Run, engine, holds, quality};

pub const NAME: &str = "Console match";
const EXTRA: &str = "Extra";

/// A setting that is not as *Console match* has it.
#[derive(Debug, PartialEq, Eq)]
pub struct Gap {
    pub key: &'static str,
    pub value: String,
    pub want: &'static str,
}

/// `Get-MatchGaps`. Nothing at all is a match.
pub fn gaps(s: &Settings) -> Vec<Gap> {
    let fits = |key: &str, value: &str, want: &str| {
        if value.eq_ignore_ascii_case(want) {
            return true;
        }
        // A level can have the console's value as well. The sun's shadows can be held lower on some cards then.
        let follows = value.is_empty() || value.eq_ignore_ascii_case("Profile");
        follows
            && key != "D_directional_shadow_quality"
            && quality::pick(s, key).is_some_and(|pick| pick == "default" || pick == want)
    };
    let mut gaps: Vec<Gap> = schema()
        .console_match
        .iter()
        .map(|(key, want)| (key.as_str(), without_star(s.get(key)), want.as_str()))
        .filter(|(key, value, want)| !fits(key, value, want))
        .map(|(key, value, want)| Gap {
            key,
            value: value.to_owned(),
            want,
        })
        .collect();
    let extra = user_switches(s.get(EXTRA)).trim().to_owned();
    if !extra.is_empty() {
        gaps.push(Gap {
            key: EXTRA,
            value: extra,
            want: "",
        });
    }
    gaps
}

/// Every setting is as it has them. That it is on says `Draft::matched`: nothing may go by this alone, or a tester who
/// changes one setting gets more than that one.
pub fn is_whole(s: &Settings) -> bool {
    gaps(s).is_empty()
}

/// `Get-MatchText`, for the log: `Console match (2 settings changed)`.
pub fn text(s: &Settings) -> String {
    match gaps(s).len() {
        0 => NAME.to_owned(),
        1 => format!("{NAME} (1 setting changed)"),
        count => format!("{NAME} ({count} settings changed)"),
    }
}

/// Those that Play keeps when they were picked in F10 and the launcher leaves them to the game.
const KEPT: [&str; 3] = ["bvh_quality", "rt_local_shadows", "rt_lod_light_shadows"];

/// A value of the game's settings file in one spelling: the game writes 1.0 as 1.
fn spelled(key: &str, value: &str) -> String {
    let number = value.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    match value.parse::<f64>() {
        Ok(zero) if zero == 0.0 && key == "upscaler_sharpening" => "off".to_owned(),
        Ok(value) if number => value.to_string(),
        _ => value.to_ascii_lowercase(),
    }
}

/// `Get-GamePicks`: what was picked in F10 and the launcher does not show, from the game's settings file. `wrote`: what the
/// launcher wrote there last. `game`: what it writes now. Of those keys a value counts that is neither.
pub(crate) fn game_picks(text: &str, wrote: &str, game: &Pairs) -> Vec<String> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[ \t]*(\w+)[ \t]*=[ \t]*(.*?)[ \t]*$").expect("a valid pattern")
    });
    // Texts, sound, controls and the map are nobody's business here.
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            "(?i)^(?:language|interface_colour|dualsense|borderless|frame_generator)$|^game_",
        )
        .expect("a valid pattern")
    });
    static COUNTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^game_(?:ped_density|vehicle_density|ai_\w+|physics\w*|fov)$")
            .expect("a valid pattern")
    });
    let wrote: Pairs = wrote
        .lines()
        .filter_map(|line| line.split_once('='))
        .collect();
    text.lines()
        .filter_map(|line| LINE.captures(line))
        .map(|found| (found[1].to_owned(), found[2].to_owned()))
        .filter(|(key, value)| {
            let is_default = value.eq_ignore_ascii_case("default");
            if value.is_empty() {
                return false;
            }
            let Some(now) = game.get(key) else {
                let is_same = is_default
                    || key.eq_ignore_ascii_case("rain_fix") && value.eq_ignore_ascii_case("on");
                return !is_same && (!ASIDE.is_match(key) || COUNTS.is_match(key));
            };
            let value = spelled(key, value);
            let is_kept = KEPT.contains(&key.as_str()) && !is_default;
            let is_edited = wrote
                .get(key)
                .is_some_and(|last| spelled(key, last) != value);
            value != spelled(key, without_star(now)) && (is_kept || is_edited)
        })
        .map(|(key, value)| format!("{key} = {value}"))
        .collect()
}

/// What `Get-TestInfo` needs beside the settings and the hardware.
#[derive(Default)]
pub(crate) struct About {
    pub version: String,
    pub commit: String,
    pub engine: String,
    pub headline: String,
    pub size: String,
    pub screen: String,
    pub console: &'static str,
    pub picks: Vec<String>,
    /// What the launcher's environment says about features that wait for their measurement. Play passes it on.
    pub own: Pairs,
}

/// What *Console match* leaves to the PC.
const ASIDE: [&str; 5] = [
    "Window",
    "Hdr",
    "LegacyGpu",
    "GenericProfile",
    "SupportPack",
];

/// The name of a row, without what stands in brackets behind it.
fn label(key: &str) -> String {
    let text = Text {
        key: format!("lbl.{key}"),
        args: vec![],
    };
    let name = text.english();
    match name
        .strip_suffix(')')
        .and_then(|name| name.split_once(" ("))
    {
        Some((name, _)) => name.to_owned(),
        None => name,
    }
}

/// A switch can name a folder, and that somebody.
fn without_folders(value: &str) -> String {
    static FOLDER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"=[^;]*[\\/:][^;]*").expect("a valid pattern"));
    FOLDER.replace_all(value, "=...").into_owned()
}

/// `Get-TestInfo`: on what a result ran, with which settings, and in one line whether it compares. In English, for
/// whoever reads it.
pub(crate) fn info(hw: &Hardware, s: &Settings, about: &About) -> String {
    let say = |value: &str| match value.to_ascii_lowercase().as_str() {
        "" | "profile" => "automatic".to_owned(),
        "uncapped" => "no limit".to_owned(),
        _ => value.to_owned(),
    };
    // "Mods are on", "Depth of field is off", "Reflections medium instead of low".
    let named = |gap: &Gap| {
        if gap.key == EXTRA {
            return format!("Advanced switches {}", without_folders(&gap.value));
        }
        let name = label(gap.key);
        let is_switch = |value: &str| ["On", "Off"].iter().any(|v| value.eq_ignore_ascii_case(v));
        if is_switch(&gap.value) && is_switch(gap.want) {
            let is = if name.ends_with('s') && !name.ends_with("ss") {
                "are"
            } else {
                "is"
            };
            return format!("{name} {is} {}", gap.value.to_ascii_lowercase());
        }
        format!("{name} {} instead of {}", say(&gap.value), say(gap.want))
    };
    let picks = about.picks.iter();
    let differ: Vec<String> = gaps(s)
        .iter()
        .map(named)
        .chain(picks.map(|pick| format!("in F10 {pick}")))
        .chain(
            sorted(&about.own).map(|own| format!("{} in the environment", without_folders(&own))),
        )
        .collect();
    let defaults = &schema().defaults;
    let also: Vec<String> = ASIDE
        .into_iter()
        .map(|key| (key, s.get(key)))
        .filter(|(key, value)| {
            let own = defaults.iter().find(|(own, _)| own == key);
            !value.is_empty() && own.is_some_and(|(_, own)| !own.eq_ignore_ascii_case(value))
        })
        .map(|(key, value)| format!("{} {value}", label(key)))
        .collect();
    let list = |parts: &[String]| {
        let said = parts.iter().filter(|part| !part.is_empty());
        said.map(String::as_str).collect::<Vec<_>>().join(", ")
    };
    let when = |text: &str, line: String| if text.is_empty() { String::new() } else { line };
    let memory = match hw.classic_vram_gb {
        None | Some(0) if hw.vram_gb > 0 => format!("{} GB", hw.vram_gb),
        _ => String::new(),
    };
    let lines = [
        list(&[
            format!("BUNT {}", about.version),
            when(&about.commit, format!("commit {}", about.commit)),
            when(&about.engine, format!("engine {}", about.engine)),
        ]),
        format!(
            "Graphics card: {}",
            list(&[
                hw.gpu.clone(),
                memory,
                when(&hw.driver, format!("driver {}", hw.driver)),
            ])
        ),
        format!(
            "Processor: {} ({} threads), memory: {} GB",
            hw.cpu, hw.threads, hw.ram_gb
        ),
        format!("Picture: {}", about.headline),
        format!(
            "Resolution: {}, screen: {}, console: {}",
            about.size, about.screen, about.console
        ),
        when(&also.join(", "), format!("Also set: {}", also.join(", "))),
        format!(
            "{NAME}: {}",
            match differ.is_empty() {
                true => "yes".to_owned(),
                false => format!("no: {}", differ.join("; ")),
            }
        ),
    ];
    let lines = lines.into_iter().filter(|line| !line.is_empty());
    lines.collect::<Vec<_>>().join("\r\n")
}

/// `name=value`, by name.
fn sorted(pairs: &Pairs) -> impl Iterator<Item = String> {
    let mut list: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    list.sort();
    list.into_iter()
}

/// The commit a package was built from, which newer packages name beside their version, in short. One that another
/// package left says nothing about this one. A `+`: some files were not as in it.
fn commit(text: &str, version: &str) -> String {
    let Some((own, hash)) = text.trim_end().split_once(' ') else {
        return String::new();
    };
    let (hash, changed) = hash
        .strip_suffix('+')
        .map_or((hash, ""), |hash| (hash, "+"));
    let is_hash = hash.len() == 40 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match own == version && is_hash {
        true => format!("{}{changed}", &hash[..8]),
        false => String::new(),
    }
}

fn size(plan: &Plan) -> String {
    match (plan.game.text("ultrawide"), plan.game.text("resolution")) {
        ("" | "off", "default") => "the game's own".to_owned(),
        ("" | "off", size) => size.to_owned(),
        (wide, _) => wide.to_owned(),
    }
}

/// `Copy-TestInfo`.
pub fn test_info(ctx: &Ctx) -> String {
    let settings = ctx.settings();
    let hw = ctx.machine.for_rules(&settings);
    let plan = super::plan(ctx, &hw, &settings, Run::Preview, None);
    let engine = engine::select(&ctx.install, &hw, &settings, Run::Preview);
    let hash = files::sha256(&engine).unwrap_or_default();
    let data = title::current(&ctx.install, &settings)
        .map(|(_, title)| saves::data_root(ctx).join(title.id));
    let read = |name: &str| {
        let bytes = fs::read(data.as_ref()?.join(name)).ok()?;
        Some(crate::ini::decode_text(&bytes))
    };
    let text = read("settings.ini").unwrap_or_default();
    let wrote = read("launcher-wrote.ini").unwrap_or_default();
    let screen = ctx.machine.screen();
    let about = About {
        version: ctx.install.version(),
        commit: commit(
            &fs::read_to_string(ctx.install.root.join("commit.txt")).unwrap_or_default(),
            &ctx.install.version(),
        ),
        engine: hash
            .chars()
            .take(8)
            .collect::<String>()
            .to_ascii_uppercase(),
        headline: plan.headline.clone(),
        size: size(&plan),
        screen: format!("{}x{}", screen.width, screen.height),
        console: match plan.cmd.get(1).map(String::as_str) {
            Some("series-s") => "Xbox Series S",
            Some("ps5-pro") => "PS5 Pro",
            _ => "Xbox Series X",
        },
        picks: game_picks(&text, &wrote, &plan.game),
        own: holds::own(),
    };
    protect_secrets(&info(&hw, &settings, &about))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware::Gen;
    use crate::ini::Document;
    use crate::launch::Surroundings;
    use crate::testing;

    /// The settings of *Console match*, all set.
    fn matched() -> Settings {
        let mut s = Settings::read(&Document::default());
        for (key, value) in &schema().console_match {
            s.set(key, value);
        }
        s
    }

    #[test]
    fn all_of_it_is_a_match_and_one_other_value_is_none() {
        let s = matched();
        assert!(is_whole(&s));
        assert_eq!(quality::level_text(&s), NAME);
        for (key, want) in &schema().console_match {
            let mut s = s.clone();
            s.set(key, "something else");
            let gaps = gaps(&s);
            assert_eq!(gaps.len(), 1, "{key}: {gaps:?}");
            assert_eq!((gaps[0].key, gaps[0].want), (&**key, &**want));
        }
        assert!(!is_whole(&Settings::read(&Document::default())));
    }

    #[test]
    fn a_switch_is_a_gap_and_the_choices_of_this_pc_or_of_taste_are_none() {
        let mut s = matched();
        s.set("Extra", "JAXE_A=1");
        assert_eq!(gaps(&s)[0].key, EXTRA);
        assert_ne!(quality::level_text(&s), NAME);
        s.set("Extra", "JAXE_INPUT_SCRIPT=x");
        assert!(is_whole(&s), "a script of the launcher's own for one start");
        for (key, value) in [
            ("Resolution", "4K"),
            ("Theme", "Gold"),
            ("Overlay", "On"),
            ("Hdr", "On"),
            ("Kerosene", "On"),
        ] {
            s.set(key, value);
            assert!(is_whole(&s), "{key}");
        }
    }

    #[test]
    fn what_was_saved_for_a_row_that_is_gone_stays_and_is_no_pick_of_it() {
        let test = testing::ctx("match-unread");
        let unread = &schema().unread;
        assert!(unread.iter().any(|key| key == "D_grass_lod"));
        for key in unread {
            assert!(schema().choices(key).is_empty(), "{key} has a row");
            assert!(!schema().console_match.iter().any(|(own, _)| own == key));
        }
        test.file("jaxe/jaxe.ini", "Quality=High\r\nD_grass_lod=1.5\r\n");
        let grass = || {
            let settings = test.settings();
            let hw = test.machine.for_rules(&settings);
            let plan = crate::launch::plan(&test, &hw, &settings, Run::Preview, None);
            plan.game.text("grass_lod").to_owned()
        };
        // As before for whoever had picked something, also after another setting changed.
        test.ctx.change(&[("D_lod_scale", "1")]).unwrap();
        assert_eq!(test.settings().get("D_grass_lod"), "1.5");
        assert_eq!(grass(), "1.5");
        let changes = schema().console_match.iter();
        let changes: Vec<(&str, &str)> = changes.map(|(k, v)| (&**k, &**v)).collect();
        test.ctx.change(&changes).unwrap();
        assert_eq!(grass(), "default");
        assert_eq!(test.settings().get("D_grass_lod"), "1.5");
        assert!(is_whole(&test.settings()));
    }

    #[test]
    fn a_level_counts_where_it_has_the_consoles_value_but_not_for_the_suns_shadows() {
        let mut s = matched();
        // High leaves these to the game, which has the console's value.
        for key in [
            "D_lod_scale",
            "D_small_cull_threshold",
            "D_local_shadow_quality",
        ] {
            s.set(key, "Profile");
            assert!(is_whole(&s), "{key}");
        }
        s.set("D_reflection_quality", "Profile");
        assert_eq!(gaps(&s).len(), 1, "High has more than the console");
        s.set("D_reflection_quality", "low");
        s.set("D_directional_shadow_quality", "Profile");
        assert_eq!(gaps(&s).len(), 1, "held at medium on some cards");
    }

    #[test]
    fn picks_from_f10_that_no_row_has_are_named_and_what_is_no_picture_is_not() {
        let text = "[Video]\r\nlod_scale = 1\r\nfur_display_quality = high\r\nvolumetric_x = default\r\n\
            language = de\r\ngame_radar_size = big\r\ngame_ped_density = 2\r\ndualsense = on\r\nempty =\r\n";
        let game = Pairs::from_iter([("lod_scale", "1")]);
        assert_eq!(
            game_picks(text, "", &game),
            ["fur_display_quality = high", "game_ped_density = 2"]
        );
    }

    /// The launcher writes these and has no row for them, or F10 changed them since.
    #[test]
    fn a_pick_from_f10_over_what_the_launcher_writes_is_named() {
        let game = Pairs::from_iter([
            ("grass_lod", "default"),
            ("bvh_quality", "default"),
            ("lod_scale", "1"),
        ]);
        let wrote = "grass_lod=default\r\nbvh_quality=default\r\nlod_scale=1\r\n";
        let picks = |text: &str, wrote: &str| game_picks(text, wrote, &game);
        assert_eq!(picks("grass_lod = 1.5", wrote), ["grass_lod = 1.5"]);
        assert_eq!(picks("lod_scale = default", wrote), ["lod_scale = default"]);
        assert_eq!(
            picks("bvh_quality = low", "bvh_quality=low"),
            ["bvh_quality = low"]
        );
        // The same in the game's spelling, and a value of the last start that the next one writes over.
        for (text, wrote) in [
            ("lod_scale = 1.0", wrote),
            ("grass_lod = 1.5", "grass_lod=1.5"),
            ("grass_lod = 1.5", ""),
        ] {
            assert_eq!(
                picks(text, wrote),
                Vec::<String>::new(),
                "{text} over {wrote}"
            );
        }
    }

    /// What reaches the engine from a setting that is not of it is known, and named where it can change a result.
    #[test]
    fn no_other_setting_gets_into_a_start_unseen() {
        let test = testing::ctx("match-others");
        let mut s = matched();
        s.set("Resolution", "1440p");
        // Changed: then it counts just the same.
        s.set("D_reflection_quality", "medium");
        let around = Surroundings {
            matched: true,
            ..Surroundings::default()
        };
        let all = |hw: &Hardware, s: &Settings| {
            let plan = crate::launch::plan_in(&test, hw, s, Run::Play, None, &around);
            let env = plan.env.iter().map(|(k, v)| format!("{k}={v}"));
            let game = plan.game.iter().map(|(k, v)| format!("game {k}={v}"));
            env.chain(game)
                .chain(plan.cmd.iter().cloned())
                .collect::<Vec<_>>()
        };
        let card = |gpu: &str, generation, vram_gb| Hardware {
            gpu: gpu.to_owned(),
            generation,
            is_amd: gpu.contains("Radeon"),
            vram_gb,
            ram_gb: 32,
            threads: 16,
            ..Hardware::default()
        };
        let cards = [
            card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16),
            card("AMD Radeon RX 7600", Gen::Rdna3, 8),
            card("AMD Radeon RX 6700 XT", Gen::Rdna2, 12),
            card("NVIDIA GeForce GTX 1650", Gen::Other, 4),
        ];
        let mut seen = std::collections::BTreeSet::new();
        for (key, _) in &schema().defaults {
            if key == EXTRA || schema().console_match.iter().any(|(own, _)| own == key) {
                continue;
            }
            let hidden: &[&str] = match key.as_str() {
                "RayTracing" => &["Off", "High"],
                "NativeFsrExact" => &["On"],
                "D_grass_lod" => &["0.25", "1.5"],
                "D_volumetrics_quality" => &["low", "high"],
                _ if key.starts_with("AmdNr") => &["On", "Auto"],
                _ => &[],
            };
            for hw in &cards {
                let base = all(hw, &s);
                let choices = schema().choices(key).iter().map(String::as_str);
                for value in choices.chain(hidden.iter().copied()) {
                    let mut s = s.clone();
                    s.set(key, value);
                    if all(hw, &s) != base {
                        seen.insert(key.as_str());
                    }
                }
            }
        }
        // Named in the text, or no part of the picture and its speed in play: controls, sound, the looks of the FPS
        // display, limits in menus, and threads that only make shaders. ProfileRules: how Auto picks a size, which is named.
        let known = [
            "BackgroundFps",
            "CompileThreads",
            "Controls",
            "HdrPaperWhite",
            "LoadingFps",
            "Overlay",
            "OverlayCorner",
            "PauseFps",
            "ProfileRules",
            "Prompts",
            "Resolution",
            "Theme",
            "Ultimate",
            "UpscaleQuality",
        ];
        seen.retain(|key| !known.contains(key) && !key.starts_with("Ds") && !ASIDE.contains(key));
        assert!(seen.is_empty(), "{seen:?}");
    }

    #[test]
    fn more_ray_tracing_than_the_console_has_is_named() {
        let mut s = matched();
        assert!(is_whole(&s));
        s.set("RayLevel", "PS5 Pro");
        let text = info(&Hardware::default(), &s, &About::default());
        let last = text.split("\r\n").last().unwrap();
        assert_eq!(
            last,
            "Console match: no: Ray tracing PS5 Pro instead of With the level"
        );
    }

    #[test]
    fn the_text_says_whether_it_compares_and_names_no_folder() {
        let hw = Hardware {
            gpu: "AMD Radeon RX 9070 XT".to_owned(),
            vram_gb: 16,
            driver: "32.0.1".to_owned(),
            cpu: "AMD Ryzen 7".to_owned(),
            threads: 16,
            ram_gb: 32,
            ..Hardware::default()
        };
        let about = About {
            version: "2027.01.02.1".to_owned(),
            engine: "0A1B2C3D".to_owned(),
            headline: "Console match".to_owned(),
            size: "2560x1440".to_owned(),
            screen: "2560x1440".to_owned(),
            console: "Xbox Series X",
            ..About::default()
        };
        let mut s = matched();
        let text = info(&hw, &s, &about);
        assert_eq!(
            text.split("\r\n").collect::<Vec<_>>(),
            [
                "BUNT 2027.01.02.1, engine 0A1B2C3D",
                "Graphics card: AMD Radeon RX 9070 XT, 16 GB, driver 32.0.1",
                "Processor: AMD Ryzen 7 (16 threads), memory: 32 GB",
                "Picture: Console match",
                "Resolution: 2560x1440, screen: 2560x1440, console: Xbox Series X",
                "Console match: yes",
            ]
        );
        s.set("D_reflection_quality", "medium");
        s.set("Mods", "On");
        s.set("Extra", r"JAXE_A=C:\Users\someone\x;JAXE_B=2");
        let about = About {
            commit: "85f77af3".to_owned(),
            picks: vec!["fur_display_quality = high".to_owned()],
            ..about
        };
        let text = info(&hw, &s, &about);
        assert!(text.starts_with("BUNT 2027.01.02.1, commit 85f77af3, engine 0A1B2C3D\r\n"));
        let last = text.split("\r\n").last().unwrap();
        assert!(
            last.starts_with("Console match: no: Reflections medium instead of low; "),
            "{last}"
        );
        for part in [
            "; Mods are on; ",
            "; Advanced switches JAXE_A=...;JAXE_B=2; ",
            "; in F10 fur_display_quality = high",
        ] {
            assert!(last.contains(part), "{part} in {last}");
        }
        assert!(!text.contains("someone"));
    }

    #[test]
    fn the_copied_text_reads_this_install() {
        let test = testing::ctx("test-info");
        let changes: Vec<(&str, &str)> = schema()
            .console_match
            .iter()
            .map(|(k, v)| (&**k, &**v))
            .collect();
        test.ctx.change(&changes).unwrap();
        let hash = "85f77af3c0de85f77af3c0de85f77af3c0de85f7";
        let text = format!("{} {hash}+", test.install.version());
        test.file("jaxe/commit.txt", &text);
        let text = test_info(&test);
        assert!(text.contains(", commit 85f77af3+"), "{text}");
        assert!(
            text.contains("\r\nPicture: Console match \u{b7} "),
            "{text}"
        );
        assert!(text.ends_with("\r\nConsole match: yes"), "{text}");
        assert_eq!(commit(&format!("2.0 {hash}"), "2.0"), "85f77af3");
        for other in ["", hash, "2.0 85f77af3", "2.0 main", &format!("1.0 {hash}")] {
            assert_eq!(commit(other, "2.0"), "", "{other}");
        }
    }
}
