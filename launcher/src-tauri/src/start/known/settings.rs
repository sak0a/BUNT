//! The game's own settings file: what a start writes, and what F10's changes in it become.

use serde_json::{Value, json};

use super::*;
use crate::start::game_settings::{self, Files, Rules};
use crate::start::sync;

const DETAILS: [(&str, &[&str]); 17] = [
    ("tex_lod_scale_global", &["default", "0.5", "1.5", "4", "3"]),
    ("local_shadow_quality", &["default", "low", "ultra", "odd"]),
    (
        "reflection_quality",
        &["default", "low", "medium", "high", "ultra", "Ultra"],
    ),
    ("full_size_reflections", &["on", "off"]),
    (
        "global_illumination_quality",
        &["default", "low", "medium", "high"],
    ),
    (
        "directional_shadow_quality",
        &["default", "low", "medium", "high"],
    ),
    (
        "rt_directional_shadows",
        &["default", "low", "medium", "high"],
    ),
    ("rt_dynamic_shadows", &["default", "off", "on"]),
    ("texture_detail", &["full", "1 level down", "2 levels down"]),
    ("full_size_glass", &["on", "off", "default"]),
    ("full_size_water", &["on", "off", "default"]),
    (
        "screen_lighting",
        &["default", "off", "low", "medium", "high", "odd"],
    ),
    (
        "upscaler_sharpening",
        &["off", "0", "0.0", "0.3", "1", "1.0", "default", "2"],
    ),
    (
        "lens_flare_intensity",
        &["0.0", "0.5", "1.0", "Profile", "7"],
    ),
    ("bvh_quality", &["default", "low", "ultra", "odd"]),
    ("rt_local_shadows", &["default", "medium", "odd"]),
    ("rt_lod_light_shadows", &["default", "on", "off"]),
];
const SHARED: [(&str, &str, &[&str]); 9] = [
    (
        "upscaler_mode",
        "UpscaleQuality",
        &["native", "quality", "Balanced", "odd"],
    ),
    (
        "fsr_version",
        "FsrVersion",
        &["default", "off", "4.1", "3.1", "9"],
    ),
    (
        "frame_gen",
        "FrameGen",
        &["off", "xess 2x", "fsr 3.1 2x", "default"],
    ),
    (
        "resolution",
        "Resolution",
        &["default", "3840x2160", "1920x1080", "800x600"],
    ),
    ("ultrawide", "Ultrawide", &["off", "auto", "3440x1440"]),
    ("fov_scale", "CameraFov", &["default", "1.1", "1.7"]),
    (
        "display_mode",
        "Window",
        &["windowed", "borderless", "fullscreen"],
    ),
    ("frame_rate", "FrameRate", &["0", "15", "20", "60", "61"]),
    ("anti_lag", "AntiLag", &["on", "off"]),
];

/// Both files as a run, the player and F10 may have left them, and the settings then.
struct Left {
    file: Option<String>,
    wrote: Option<String>,
    game: Pairs,
    settings: Settings,
}

fn left(dice: &mut Dice) -> Left {
    let mut settings = defaults(&[]);
    let mut lines = vec!["[untested]".to_owned()];
    let mut wrote = vec![];
    let mut game = Pairs::default();
    let details = DETAILS
        .iter()
        .map(|(key, values)| (*key, format!("D_{key}"), *values));
    let shared = SHARED
        .iter()
        .map(|(key, pick, values)| (*key, (*pick).to_owned(), *values));
    for (key, pick, values) in details.chain(shared) {
        let choices = schema().choices(&pick);
        if !choices.is_empty() && dice.chance(60) {
            settings.set(&pick, &choices[dice.next(choices.len())]);
        }
        let was = dice.one(values);
        if dice.chance(85) {
            wrote.push(format!("{key}={was}"));
        }
        if dice.chance(75) {
            let noted = match choices.len() {
                n if n > 0 && dice.chance(25) => choices[dice.next(n)].as_str(),
                _ => settings.get(&pick),
            };
            wrote.push(format!("pick_{pick}={noted}"));
        }
        if dice.chance(85) {
            let now = if dice.chance(50) {
                was
            } else {
                dice.one(values)
            };
            let (before, between) = (dice.one(&["", " ", "\t"]), dice.one(&[" = ", "=", "  =\t"]));
            lines.push(format!(
                "{before}{key}{between}{now}{}",
                dice.one(&["", "  "])
            ));
        }
        if dice.chance(90) {
            let wanted = if dice.chance(60) {
                was
            } else {
                dice.one(values)
            };
            game.set(key, format!("{}{wanted}", dice.one(&["", "", "★ "])));
        }
    }
    settings.set("AmdNrFgMode", dice.one(&["Off", "XeFG 3x", "XeFG 4x"]));
    for (key, value) in [
        ("Console", "PS5 Pro"),
        ("ProfileRules", "Classic"),
        ("Quality", "High"),
    ] {
        if dice.chance(30) {
            settings.set(key, value);
        }
    }
    if dice.chance(25) {
        wrote.push("pick_Console=Series S".to_owned());
    }
    if dice.chance(25) {
        wrote.push("pick_Profile=Low".to_owned());
    }
    if dice.chance(25) {
        wrote.push("pick_Quality=Ultra".to_owned());
    }
    for line in [
        "; a note",
        "",
        "[video]",
        "unknown_key = keep $1 me",
        "upscaler_mode_x = 3",
        "a line of text",
    ] {
        let at = dice.next(lines.len() + 1);
        lines.insert(at, line.to_owned());
    }
    let end = dice.one(&["\r\n", "\n"]);
    let whole = lines.join(end) + dice.one(&["", "\r\n", "\r\n\r\n"]);
    Left {
        file: (!dice.chance(8)).then_some(whole),
        wrote: (!dice.chance(10)).then(|| wrote.join("\r\n") + "\r\n"),
        game,
        settings,
    }
}

fn put(place: &Place, root: &str, left: &Left) {
    for (name, content) in [
        ("settings.ini", &left.file),
        ("launcher-wrote.ini", &left.wrote),
    ] {
        if let Some(content) = content {
            place.file(&format!("{root}/AB12/{name}"), content);
        }
    }
}

/// How many of each. They are random, so more of them would only make the files longer.
const CASES: usize = 60;

fn written(place: &Place, folder: &str) -> Value {
    let names = [
        "settings.ini",
        "launcher-wrote.ini",
        "settings-recovery.ini",
    ];
    let files = names.iter().filter_map(|name| {
        let text = text(&place.at(&format!("{folder}/AB12/{name}")))?;
        Some(((*name).to_owned(), text.lines().collect()))
    });
    Value::Object(files.collect())
}

#[test]
fn the_games_settings_are_written_as_known() {
    let place = Place::new("start-write");
    let ctx = place.ctx(Options::default());
    let cards = [
        hardware("Radeon RX 9070 XT", Gen::Rdna4, 16, 32),
        hardware("Radeon RX 6600", Gen::Rdna2, 8, 16),
        hardware("NVIDIA GeForce RTX 4070 Laptop GPU", Gen::Other, 12, 32),
        hardware("AMD Radeon RX 580 2048SP", Gen::Polaris, 8, 16),
    ];
    let mut dice = Dice(1);
    let mut all = vec![];
    for n in 0..CASES {
        let left = left(&mut dice);
        let hw = &cards[dice.next(cards.len())];
        let (tune, window) = (dice.chance(10), dice.chance(80));
        let (recovery, preview) = (dice.chance(6), dice.chance(10));
        put(&place, &n.to_string(), &left);
        let before = written(&place, &n.to_string());
        let files = Files::new(&place.at(&n.to_string()), "AB12");
        let rules = Rules {
            hardware: hw,
            fixed: tune,
            old_engine: false,
            window,
            unsaved: &[],
        };
        let (mut game, mut settings) = (left.game.clone(), left.settings.clone());
        match (recovery, preview) {
            (true, true) => game = game_settings::plain_values(&game),
            (true, false) => files.write_recovery(&game).unwrap(),
            (false, true) => game = files.preview(&game, &settings, &rules).unwrap(),
            (false, false) => files
                .write(&ctx, &mut game, &mut settings, &rules, false)
                .unwrap(),
        }
        let how = json!({ "card": hw.gpu, "tune": tune, "window": window, "recovery": recovery, "preview": preview });
        all.extend([
            (format!("{n} is"), how),
            (format!("{n} asks for"), pairs(left.game.iter())),
            (format!("{n} found"), before),
            (format!("{n} starts with"), pairs(game.iter())),
            (format!("{n} saves"), changed(&left.settings, &settings)),
            (format!("{n} leaves"), written(&place, &n.to_string())),
        ]);
    }
    // The cases do have changes from F10.
    let taken = all
        .iter()
        .filter(|(what, value)| what.ends_with(" saves") && *value != json!([]));
    assert!(taken.count() > CASES / 4);
    testing::known_values("start-game-settings", &[], all);
}

#[test]
fn changes_from_f10_are_taken_over_as_known() {
    let mut dice = Dice(2);
    let mut all = vec![];
    let mut some = 0;
    for n in 0..CASES {
        let left = left(&mut dice);
        let (Some(file), Some(wrote)) = (&left.file, &left.wrote) else {
            continue;
        };
        let taken = sync::compare(file, wrote, &left.settings, || left.game.clone());
        for (key, _) in &taken.picks {
            // Or a start would put the old value back.
            assert!(sync::is_picked(key), "{key}");
        }
        some += usize::from(!taken.picks.is_empty());
        let notes = sync::with_notes(wrote, &taken.noted);
        all.extend([
            (format!("{n} found"), file.lines().collect()),
            (format!("{n} wrote"), wrote.lines().collect()),
            (
                format!("{n} takes"),
                pairs(taken.picks.iter().map(|(key, value)| (key, value))),
            ),
            (format!("{n} notes"), notes.lines().collect()),
        ]);
    }
    assert!(some > CASES / 4, "{some}");
    testing::known_values("start-f10", &[], all);
}
