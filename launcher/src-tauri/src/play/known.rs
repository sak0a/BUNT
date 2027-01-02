//! The Play page on made-up PCs, logs, installs and setups. What it does is in `tests/known/play-*.txt`, written while the
//! PowerShell launcher's own functions did the same.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use super::presence::State;
use super::{before, presence, profiles, session, slots, status};
use crate::cli::Options;
use crate::ctx::{Ctx, NoWindow};
use crate::hardware::{Gen, Hardware};
use crate::ini::Document;
use crate::install::Install;
use crate::launch::console_match;
use crate::pairs::Pairs;
use crate::schema::schema;
use crate::settings::Settings;
use crate::testing::{self, Test};

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

// ---- the last session ----

fn at(second: u32) -> String {
    format!("2026-12-24T18:{:02}:{:02}.250000", second / 60, second % 60)
}

fn fps(second: u32, fps: f64, draws: u32) -> String {
    let at = at(second);
    format!(
        "\u{1b}[2m{at}Z\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m \u{1b}[2mbunt_gpu::host\u{1b}[0m: {fps:.1} fps, 16.6 ms, {draws} draws/frame\n"
    )
}

fn gap(second: u32, longest: f64) -> String {
    let at = at(second);
    format!(
        "{at}Z  INFO bunt_gpu::host: times between presents: usual 16.6, longest {longest:.1}\n"
    )
}

fn sessions(test: &Test) -> Vec<String> {
    let steady: String = (0..60).map(|i| fps(i * 5, 59.5, 3000 + i * 100)).collect();
    let totals =
        "2026-12-24T18:05:00.0Z  INFO bunt_gpu::host: hitch totals ge100_ms=12 ge500_ms=3\n";
    let cases: Vec<(&str, String)> = vec![
        ("steady", steady.clone()),
        ("counted", gap(40, 900.0) + &steady + totals),
        // Only the gaps after half a minute of play count.
        (
            "gaps",
            fps(10, 60.0, 5000)
                + &gap(20, 700.0)
                + &gap(40, 500.0)
                + &gap(50, 499.9)
                + &gap(60, 1500.0)
                + &fps(100, 30.0, 8000),
        ),
        // Halves are rounded to the even number, and the middle of an even number of values is the upper one.
        (
            "halves",
            [40.5, 41.5, 42.5, 43.5]
                .iter()
                .zip(0..)
                .map(|(f, i)| fps(i * 30, *f, 7000))
                .collect(),
        ),
        ("menu", fps(5, 240.0, 40) + &fps(10, 238.0, 999)),
        (
            "quiet",
            "2026-12-24T18:00:00.1Z  INFO bunt: started\n".into(),
        ),
        ("empty", String::new()),
        (
            "windows-line-ends",
            steady.replace('\n', "\r\n") + &totals.replace('\n', "\r\n"),
        ),
    ];
    let mut folders = vec![text(&test.dir().join("no-logs")).to_owned()];
    for (name, log) in cases {
        let folder = format!("sessions/{name}");
        test.file(&format!("{folder}/logs/run-20261224-183000.log.err"), log);
        folders.push(text(&test.dir().join(folder)).to_owned());
    }
    folders
}

#[test]
fn the_last_session_is_read_as_known() {
    let test = testing::ctx("play-sessions");
    let mut all = vec![];
    for folder in sessions(&test) {
        let logs = Path::new(&folder).join("logs");
        let session = session::newest(&logs).and_then(|log| session::read(&log.path));
        let ours = session.map(|session| {
            assert!(!session.samples.is_empty() && session.samples.len() <= 96);
            assert!(session.samples.iter().all(|fps| *fps <= session.peak));
            let mut view = json!(session);
            view.as_object_mut().unwrap().remove("samples");
            view
        });
        all.push((
            Path::new(&folder)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned(),
            ours.into(),
        ));
    }
    assert_eq!(
        all.iter()
            .filter(|(_, session): &&(String, Value)| !session.is_null())
            .count(),
        5
    );
    testing::known_values("play-sessions", &[(test.dir(), "")], all);
}

// ---- profiles ----

fn machines() -> Vec<Value> {
    let gpus = [
        ("AMD Radeon RX 9070 XT", "RDNA4"),
        ("AMD Radeon RX 7900M", "RDNA3"),
        ("AMD Radeon RX 7700S", "RDNA3"),
        ("AMD Radeon 780M Graphics", "RDNA3"),
        ("AMD Radeon 890M Graphics", "RDNA3.5"),
        ("AMD Radeon RX 6800 M", "RDNA2"),
        ("AMD Radeon RX 5700 XT", "RDNA1"),
        ("AMD Radeon Graphics", "RDNA3"),
        ("AMD Radeon RX 580 2048SP", "Polaris"),
        // The name alone does not say it, and no name.
        ("AMD Radeon RX 580", "Other"),
        ("", "Polaris"),
        ("NVIDIA GeForce RTX 5080 Laptop GPU", "Other"),
        ("NVIDIA GeForce RTX 4070", "Other"),
        ("NVIDIA GeForce GTX 980 Ti", "Other"),
        ("GeForce GTX 1080 Ti", "Other"),
        ("NVIDIA GeForce GTX 1650 SUPER", "Other"),
        ("NVIDIA GeForce RTX 2060", "Other"),
        ("NVIDIA GeForce RTX 3050 Laptop GPU", "Other"),
        ("NVIDIA TITAN V", "Other"),
        ("Radeon RX Vega 64", "Other"),
        ("Intel(R) Arc(TM) B580 Graphics", "Other"),
        ("Matrox G200", "Other"),
        ("", "Other"),
    ];
    let mut cases = vec![];
    for (gpu, generation) in gpus {
        for (vram, ram) in [(16, 32), (9, 32), (8, 32), (10, 15), (12, 14), (0, 0)] {
            for (rules, profile, generic, legacy) in [
                ("Classic", "Auto", "Off", "Auto"),
                ("Updated", "rx 7000", "Off", "Auto"),
                ("Updated", "RX 6000", "On", "Auto"),
                ("Updated", "Auto", "Off", "Experimental"),
            ] {
                let hw = json!({ "Gpu": gpu, "Gen": generation, "VramGB": vram, "RamGB": ram });
                cases.push(json!({
                    "hw": hw, "rules": rules, "profile": profile, "generic": generic, "legacy": legacy,
                }));
            }
        }
    }
    cases
}

#[test]
fn a_pc_gets_the_known_card_and_detail() {
    let test = testing::ctx("play-profiles");
    let mut names = BTreeSet::new();
    let mut all = vec![];
    for case in machines() {
        let number = |name: &str| case["hw"][name].as_u64().unwrap() as u32;
        let hardware = Hardware {
            gpu: case["hw"]["Gpu"].as_str().unwrap().to_owned(),
            generation: match case["hw"]["Gen"].as_str().unwrap() {
                "RDNA4" => Gen::Rdna4,
                "RDNA3.5" => Gen::Rdna35,
                "RDNA3" => Gen::Rdna3,
                "RDNA2" => Gen::Rdna2,
                "RDNA1" => Gen::Rdna1,
                "Polaris" => Gen::Polaris,
                _ => Gen::Other,
            },
            vram_gb: number("VramGB"),
            ram_gb: number("RamGB"),
            ..Hardware::default()
        };
        let own = |name: &str| case[name].as_str().unwrap();
        let mut settings = test.settings();
        for (key, name) in [
            ("ProfileRules", "rules"),
            ("Profile", "profile"),
            ("GenericProfile", "generic"),
            ("LegacyGpu", "legacy"),
        ] {
            settings.set(key, own(name));
        }
        let mut ours = json!(profiles::read(&hardware, &hardware, &settings));
        // The window has the names of the cards. This PC's has its own.
        names.extend(
            ["model", "family"]
                .iter()
                .find_map(|name| ours[*name].as_str().map(str::to_owned)),
        );
        ours["series"] = crate::launch::profile::series(&hardware).into();
        ours["tier"] = profiles::tier(&hardware, &settings).into();
        let what = format!(
            "{:?} {} {}/{} GB, {} {} generic {} legacy {}",
            hardware.gpu,
            own_text(&case["hw"]["Gen"]),
            hardware.vram_gb,
            hardware.ram_gb,
            own("rules"),
            own("profile"),
            own("generic"),
            own("legacy"),
        );
        all.push((what, ours));
    }
    assert!(names.len() > 12, "{names:?}");
    testing::known_values("play-profiles", &[], all);
}

fn own_text(value: &Value) -> &str {
    value.as_str().unwrap()
}

// ---- Discord ----

fn presences(test: &Test) -> Vec<Value> {
    let long = "A very long name ".repeat(12);
    let names = [
        (
            "named",
            Some("Night Drive &amp; Co. &#8211; Caf\u{e9} &quot;S&quot;"),
        ),
        ("long", Some(&*long)),
        ("unnamed", None),
    ];
    let mut cases = vec![];
    for (name, display) in names {
        let display = display.map(|d| format!("<DisplayName> {d}\n</DisplayName>"));
        let config = format!(
            "\u{feff}<Game><Executable Name=\"Game.exe\"/>{}</Game>",
            display.unwrap_or_default()
        );
        let file = test.file(&format!("games/{name}/MicrosoftGame.Config"), config);
        let folder = text(file.parent().unwrap()).to_owned();
        for state in ["Waiting", "Playing", "Crashed"] {
            for vram in [16, 8] {
                cases.push(json!({
                    "setting": "On", "folder": folder, "state": state, "running": state == "Playing",
                    "since": 1_798_000_000 + vram, "vram": vram,
                }));
            }
        }
    }
    let mut off = cases[0].clone();
    off["setting"] = "Off".into();
    cases.push(off);
    cases
}

#[test]
fn discord_gets_the_known_lines() {
    let test = testing::ctx("play-presence");
    let mut all = vec![];
    for case in presences(&test) {
        if case["setting"] == "Off" {
            test.change(&[("DiscordPresence", "Off")]).unwrap();
            presence::sync(&test);
            assert_eq!(test.play.presence.wanted(), None);
            continue;
        }
        let state = match case["state"].as_str().unwrap() {
            "Waiting" => State::Waiting,
            "Playing" => State::Playing,
            _ => State::Crashed,
        };
        let folder = Path::new(case["folder"].as_str().unwrap());
        let name = presence::display_name(folder);
        let tier = if case["vram"] == 16 {
            "High end"
        } else {
            "Low end"
        };
        let since = case["since"].as_i64().unwrap();
        let ours = presence::activity(state, since, &name, tier, "2026.12.24.1");
        let what = format!(
            "{} {} {tier}",
            folder.file_name().unwrap().display(),
            own_text(&case["state"])
        );
        all.push((what, ours));
    }
    testing::known_values("play-discord", &[], all);
}

// ---- the cache and the mods ----

fn scans(test: &Test) -> Vec<Value> {
    let files = [
        ("cache/Shaders/a/b/one.bin", 1000),
        ("cache/pipelines/two.bin", 200),
        ("cache/DSTORAGE/three.bin", 30),
        ("cache/keep/four.bin", 4),
        ("cache/five.bin", 5),
        ("mods/one.dll", 1),
        ("mods/two.ASI", 1),
        ("mods/three.dll.off", 1),
        ("mods/sub/four.dll", 1),
        ("bin/scripts/one.luau", 1),
        ("bin/scripts/sub/two.LUAU", 1),
        ("bin/scripts/three.lua", 1),
    ];
    for (name, length) in files {
        test.file(&format!("scan/{name}"), vec![0; length]);
    }
    let root = test.dir().join("scan");
    // Parts of the cache, mods and scripts that lie elsewhere.
    for (to, at) in [
        ("moved", "scan/cache/pipelines/moved"),
        ("moved", "scan/cache/linked"),
        ("moved/six.dll", "scan/mods/linked.dll"),
        ("moved", "scan/mods/folder.dll"),
        ("moved/six.luau", "scan/bin/scripts/linked.luau"),
        ("moved", "scan/bin/scripts/more"),
    ] {
        test.file("moved/deep/five.bin", vec![0; 50_000]);
        test.file("moved/six.dll", "123456");
        test.file("moved/six.luau", "123456");
        testing::link(&test.dir().join(to), &test.dir().join(at));
    }
    let case = |cache: &str| json!({ "cache": text(&root.join(cache)), "root": text(&root), "bin": text(&root.join("bin")) });
    vec![case("cache"), case("not-there")]
}

#[test]
fn the_cache_is_measured_and_mods_are_counted() {
    let test = testing::ctx("play-scans");
    let found = scans(&test).into_iter().map(|case| {
        let path = |name: &str| Path::new(case[name].as_str().unwrap()).to_owned();
        let ours = status::find(&path("cache"), &path("root"), &path("bin"));
        json!({ "cache": ours.cache, "dll": ours.dll, "luau": ours.luau })
    });
    let names = ["cache", "no cache"].map(str::to_owned);
    testing::known_values("play-scans", &[], names.into_iter().zip(found));
}

// ---- saved setups and picking a profile ----

const PICKED: &str = "Theme=Gold\r\nProfile=RX 7000\r\nProfileRules=Updated\r\nResolution=1440P\r\nConsole=Series X\r\n\
    D_texture_detail=full\r\nD_lod_scale=\u{2605} 1.5\r\nStreamBudget=1650\r\nUpscaler=Nonsense\r\nCrashData=Next game\r\n\
    Extra=BUNT_A=1;;BUNT_INPUT_SCRIPT=x;BUNT_B=2\r\nFrameGen=xess 2x\r\nOverlay=On\r\nShaderOptimizer=PLACE\r\n\
    AmdNrQuickNr=native mochi\r\nAmdNrEnabled=On\r\nLensExposure=Upscaler auto exposure\r\n";

const STORED: &str = r#"{
    "Slot1": { "Profile": "RX 6000", "Extra": "BUNT_C=3;;BUNT_INPUT_SCRIPT=y", "Saved": "2026-11-01T10:00:00",
        "Settings": { "Resolution": "4K", "Theme": "Synth", "Language": "Deutsch", "AutoHideHelp": "On", "console": "\u2605 Series S",
            "D_texture_detail": "FULL", "StreamBudget": "1750 mb", "Upscaler": "DLSS", "Overlay": "Off", "Newer": "1", "ProfileRules": "Updated" } },
    "slot2": { "Profile": "Ultra", "Settings": { "StreamBudget": "0", "ShaderOptimizer": "Combined", "AmdNrQuickNr": "On", "LensExposure": "both" }, "Name": "Old one" },
    "Slot3": { "Profile": "auto", "Extra": null, "Settings": { "AmdNrQuickNr": "Native mochi", "AmdNrEnabled": "On", "LensExposure": "Stabilize transitions" } },
    "Slot4": null,
    "Other": { "kept": [1, 2.5, "x"] }
}"#;

/// The Exact files of FSR were a setting of their own.
const STORED_EXACT: &str = r#"{
    "Slot1": { "Settings": { "Upscaler": "FSR", "FsrVersion": "Auto", "NativeFsrExact": "On" } },
    "Slot2": { "Settings": { "Upscaler": "Profile", "FsrVersion": "4.1 (FSR 4)", "nativefsrexact": "on" } },
    "Slot3": { "Settings": { "Upscaler": "FSR", "FsrVersion": "3.1 (FSR 3)", "NativeFsrExact": "On" } },
    "Slot4": { "Settings": { "Upscaler": "XeSS", "FsrVersion": "Auto", "NativeFsrExact": "On" } },
    "Slot5": { "Settings": { "Upscaler": "FSR", "FsrVersion": "Auto", "NativeFsrExact": "Auto" } }
}"#;

/// For the installs with `wide` in their name.
const WIDE: &str = "Ultrawide=3440x1440 (21:9)\r\n";

const STORED_WIDE: &str = r#"{
    "Slot1": { "Settings": { "Resolution": "4K" } },
    "Slot2": { "Settings": { "Resolution": "5120x1440 (32:9)" } },
    "Slot3": { "Settings": { "Resolution": "Auto (this monitor)", "Console": "PS5 Pro" } },
    "Slot4": { "Settings": { "Console": "PS5 Pro" } }
}"#;

/// Play then downloads and runs what others release. Only the player's yes to a question turns that on.
const STORED_CHANNEL: &str = r#"{
    "Slot1": { "Settings": { "Kerosene": "On", "KeroseneChannel": "Latest upstream" } },
    "Slot2": { "Settings": { "Kerosene": "Off", "KeroseneChannel": "BUNT managed" } }
}"#;

/// What a player had before Console match.
const STORED_BEFORE: &str = r#"{
    "Slot1": { "Profile": "Auto", "Settings": { "Console": "PS5 Pro" }, "Name": "Evening" },
    "SlotBefore": { "Profile": "RX 7000", "Extra": "BUNT_MINE=1", "Saved": "2026-11-01T10:00:00",
        "Settings": { "Quality": "Ultra", "ProfileRules": "Updated", "Mods": "On", "ModMenu": "On", "Multiplayer": "On", "FrameRate": "60", "Resolution": "4K",
            "Upscaler": "FSR", "FsrVersion": "Auto", "D_reflection_quality": "ultra", "CrashData": "Next game", "ShaderOptimizer": "Auto" } }
}"#;

/// An install with settings and maybe setups.
fn install(test: &Test, name: &str, setups: Option<&str>) -> Arc<Ctx> {
    let more = if name.contains("wide") { WIDE } else { "" };
    test.file(
        &format!("installs/{name}/bunt.ini"),
        format!("\u{feff}{PICKED}{more}"),
    );
    if let Some(setups) = setups {
        test.file(&format!("installs/{name}/profiles.json"), setups);
    }
    let install = Install::new(
        test.dir().join("installs").join(name),
        test.dir().join("local"),
    );
    Ctx::new(install, Options::default(), Box::new(NoWindow))
}

/// The install's name, its setups, what is done and with which one.
const SETUPS: [(&str, Option<&str>, &str, u8); 34] = [
    ("save-first", None, "save", 1),
    ("save-over", Some(STORED), "save", 2),
    ("save-damaged", Some("{ \"Slot1\": "), "save", 1),
    ("load-1", Some(STORED), "load", 1),
    ("load-2", Some(STORED), "load", 2),
    ("load-3", Some(STORED), "load", 3),
    ("load-4", Some(STORED), "load", 4),
    ("load-5", Some(STORED), "load", 5),
    ("load-none", None, "load", 1),
    ("load-damaged", Some("{"), "load", 1),
    ("save-wide", None, "save", 1),
    ("load-size", Some(STORED_WIDE), "load", 2),
    ("load-auto", Some(STORED_WIDE), "load", 3),
    ("wide-to-4k", Some(STORED_WIDE), "load", 1),
    ("wide-to-another", Some(STORED_WIDE), "load", 2),
    ("wide-to-none", Some(STORED_WIDE), "load", 4),
    ("channel-on", Some(STORED_CHANNEL), "load", 1),
    ("channel-off", Some(STORED_CHANNEL), "load", 2),
    ("exact-1", Some(STORED_EXACT), "load", 1),
    ("exact-2", Some(STORED_EXACT), "load", 2),
    ("exact-3", Some(STORED_EXACT), "load", 3),
    ("exact-4", Some(STORED_EXACT), "load", 4),
    ("exact-5", Some(STORED_EXACT), "load", 5),
    ("match-first", None, "match", 0),
    ("match-beside", Some(STORED), "match", 0),
    ("match-wide", None, "match", 0),
    ("match-again", Some(STORED_BEFORE), "match", 0),
    ("match-damaged", Some("{"), "match", 0),
    (
        "match-broken",
        Some(r#"{ "SlotBefore": { "Extra": "" } }"#),
        "match",
        0,
    ),
    ("back", Some(STORED_BEFORE), "back", 0),
    ("back-wide", Some(STORED_BEFORE), "back", 0),
    ("back-broken", Some(r#"{ "SlotBefore": 1 }"#), "back", 0),
    ("back-none", Some(STORED), "back", 0),
    ("keep", Some(STORED_BEFORE), "keep", 0),
];

fn ini(root: &Path) -> Document {
    Document::decode(&fs::read(root.join("bunt.ini")).unwrap())
}

/// What is different in the file, to the letter.
fn changed(ctx: &Ctx, before: &Document) -> Value {
    let (after, before) = (ini(&ctx.install.root), before.clone());
    let after = Settings::read(&after);
    let before = Settings::read(&before);
    let now = after
        .iter()
        .filter(|(key, value)| before.get(key) != *value);
    now.map(|(key, value)| json!([key, value])).collect()
}

/// `profiles.json` without the time of the setup just saved, which must be there.
fn stored(root: &Path, saved: Option<&str>) -> Value {
    let text = fs::read_to_string(root.join("profiles.json")).unwrap_or_default();
    let Ok(Value::Object(mut slots)) = serde_json::from_str(text.trim_start_matches('\u{feff}'))
    else {
        return text.into();
    };
    let name = saved.and_then(|slot| {
        let name = format!("slot{slot}");
        slots
            .keys()
            .find(|key| key.eq_ignore_ascii_case(&name))
            .cloned()
    });
    // A refused one has nothing of its own.
    if let Some(time) = name.and_then(|name| slots[&name].get_mut("Saved")) {
        let time = time.take();
        assert_eq!(
            time.as_str().map(str::len),
            Some("2026-12-24T18:30:00".len())
        );
    }
    slots.into()
}

#[test]
fn setups_are_saved_and_loaded_as_known() {
    let test = testing::ctx("play-setups");
    let mut all = vec![];
    for (name, stored_before, act, slot) in SETUPS {
        let ctx = install(&test, name, stored_before);
        let before = ini(&ctx.install.root);
        let reply = match act {
            "save" => slots::save(&ctx, slot),
            "match" => before::start(&ctx),
            "back" | "keep" => before::stop(&ctx, act == "keep"),
            _ => slots::load(&ctx, slot),
        };
        let reply = reply.unwrap();
        let settings = ctx.settings();
        if act == "match" && reply.is_null() {
            assert!(console_match::is_whole(&settings), "{name}");
        }
        assert!(!settings.is("KeroseneChannel", "Latest upstream"), "{name}");
        let saved = match act {
            "save" => Some(slot.to_string()),
            "match" if name != "match-again" => Some("before".to_owned()),
            _ => None,
        };
        let root = &ctx.install.root;
        all.extend([
            (format!("{name} says"), reply),
            (format!("{name} changes"), changed(&ctx, &before)),
            (format!("{name} keeps"), stored(root, saved.as_deref())),
        ]);
    }
    testing::known_values("play-setups", &[], all);
}

/// What Console match kept before, this launcher brings back whole.
#[test]
fn what_console_match_took_the_place_of_comes_back() {
    let test = testing::ctx("play-match");
    for name in ["match-first", "match-wide"] {
        let ctx = install(&test, name, None);
        before::start(&ctx).unwrap();
        assert!(console_match::is_whole(&ctx.settings()), "{name}");
        assert_eq!(before::stop(&ctx, false).unwrap(), Value::Null);
        let more = if name.contains("wide") { WIDE } else { "" };
        let own = Document::decode(format!("{PICKED}{more}").as_bytes());
        let (now, own) = (ctx.settings(), Settings::read(&own));
        for key in schema()
            .visible()
            .filter(|key| !schema().choices(key).is_empty())
        {
            assert_eq!(
                slots::shown(&now, key),
                slots::shown(&own, key),
                "{name}: {key}"
            );
        }
        assert_eq!(now.get("Extra"), "BUNT_A=1;BUNT_B=2");
    }
}

// ---- what goes with a result ----

fn infos() -> Vec<Value> {
    let matched: Vec<(&str, &str)> = schema()
        .console_match
        .iter()
        .map(|(key, value)| (&**key, &**value))
        .collect();
    let with = |more: &[(&'static str, &'static str)]| [&matched[..], more].concat();
    let defaults: Vec<(&str, &str)> = schema()
        .defaults
        .iter()
        .map(|(key, value)| (&**key, &**value))
        .collect();
    let wrote = [
        ("lod_scale", "1"),
        ("grass_lod", "default"),
        ("upscaler_sharpening", "off"),
        ("frame_rate", "0"),
        ("pick_X", "a=b"),
    ];
    let game = [
        ("lod_scale", "1"),
        ("grass_lod", "default"),
        ("bvh_quality", "default"),
        ("upscaler_sharpening", "off"),
        ("frame_rate", "60"),
        ("hair", "\u{2605} low"),
    ];
    let case = |settings: Vec<(&str, &str)>, gpu: &str, commit: &str, text: &str| {
        json!({
            "wrote": wrote, "game": game, "own": if commit.is_empty() { json!([]) } else { json!([["BUNT_RDNA4", "all"], ["BUNT_BC7_DISK", r"C:\Users\someone"]]) },
            "settings": settings, "version": "2027.01.02.1", "commit": commit, "engine": "0A1B2C3D",
            "headline": "High", "size": "2560x1440", "screen": "3840x2160", "console": "Xbox Series X",
            "text": text,
            "hw": { "Gpu": gpu, "VramGB": 16, "ClassicVramGB": if gpu.is_empty() { json!(4) } else { Value::Null },
                "DriverVersion": if gpu.is_empty() { "" } else { "32.0.1" }, "Cpu": "AMD Ryzen 7", "Threads": 16, "RamGB": 32 },
        })
    };
    let card = "AMD Radeon RX 9070 XT";
    vec![
        case(with(&[]), card, "", ""),
        case(
            with(&[]),
            "",
            "85f77af3",
            "lod_scale = 2\r\nlanguage = de\r\nfur_display_quality = high\r\n game_fov=70\ngame_hud = off",
        ),
        case(
            with(&[
                ("D_lod_scale", "Profile"),
                ("D_reflection_quality", "Profile"),
                ("D_directional_shadow_quality", "Profile"),
            ]),
            card,
            "",
            "",
        ),
        case(
            with(&[
                (
                    "Extra",
                    r"BUNT_A=C:\Users\someone;;BUNT_INPUT_SCRIPT=y;BUNT_B=2",
                ),
                ("Mods", "On"),
            ]),
            card,
            "",
            "x = default",
        ),
        case(defaults, card, "", ""),
        // What the launcher writes, and F10 behind its back: changed, the same another way, kept, and not started yet.
        case(
            with(&[("LegacyGpu", "Experimental"), ("Hdr", "On"), ("Window", "")]),
            card,
            "",
            "lod_scale = 1.0\r\ngrass_lod = 1.5\r\nbvh_quality = low\r\nupscaler_sharpening = 0.0\r\nframe_rate = 0\r\nhair = low\r\nrain_fix = off\r\nreflex = on",
        ),
        case(
            with(&[("WeatherFix", "Off"), ("RainFix", "off")]),
            card,
            "",
            "lod_scale = default\r\nbvh_quality = default\r\nrain_fix = on\r\nhair = high",
        ),
    ]
}

#[test]
fn a_results_text_is_the_known_one() {
    let list =
        |of: &Value| -> Vec<(String, String)> { serde_json::from_value(of.clone()).unwrap() };
    let pairs = |of: &Value| -> Pairs {
        let list = list(of);
        list.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
    };
    let lines = |of: &Value| {
        let list = list(of).into_iter().map(|(k, v)| format!("{k}={v}\r\n"));
        list.collect::<String>()
    };
    let mut all = vec![];
    for (n, case) in infos().iter().enumerate() {
        let mut settings = Settings::read(&Document::default());
        for pair in case["settings"].as_array().unwrap() {
            settings.set(pair[0].as_str().unwrap(), pair[1].as_str().unwrap());
        }
        let text = |of: &Value| of.as_str().unwrap_or_default().to_owned();
        let hw = Hardware {
            gpu: text(&case["hw"]["Gpu"]),
            vram_gb: 16,
            classic_vram_gb: case["hw"]["ClassicVramGB"].as_u64().map(|gb| gb as u32),
            driver: text(&case["hw"]["DriverVersion"]),
            cpu: "AMD Ryzen 7".to_owned(),
            threads: 16,
            ram_gb: 32,
            ..Hardware::default()
        };
        let about = console_match::About {
            version: text(&case["version"]),
            commit: text(&case["commit"]),
            engine: text(&case["engine"]),
            headline: text(&case["headline"]),
            size: text(&case["size"]),
            screen: text(&case["screen"]),
            console: "Xbox Series X",
            picks: console_match::game_picks(
                &text(&case["text"]),
                &lines(&case["wrote"]),
                &pairs(&case["game"]),
            ),
            own: pairs(&case["own"]),
        };
        let info = console_match::info(&hw, &settings, &about);
        all.extend(info.lines().map(|line| (n.to_string(), line.into())));
    }
    testing::known_values("play-results", &[], all);
}

#[test]
fn picking_a_card_changes_the_known_settings() {
    let test = testing::ctx("play-picks");
    let mut all = vec![];
    for (name, series, is_own) in [
        ("pick-new", "RX 9000", false),
        ("pick-other", "Other", false),
        ("pick-wide", "RX 6000", false),
        ("pick-own", "RX 6000", true),
    ] {
        let ctx = install(&test, name, None);
        ctx.machine.set(Hardware {
            gpu: "Matrox G200".to_owned(),
            generation: if is_own { Gen::Rdna2 } else { Gen::Other },
            ..Hardware::default()
        });
        let before = ini(&ctx.install.root);
        profiles::pick(&ctx, series).unwrap();
        if !is_own {
            let saved = if series == "Other" { "Auto" } else { series };
            assert_eq!(ini(&ctx.install.root).get("Profile"), Some(saved));
        }
        all.push((format!("{name} {series}"), changed(&ctx, &before)));
    }
    testing::known_values("play-picks", &[], all);
}

// ---- an install that only the PowerShell launcher ran ----

/// `tests/former` has the three files as that launcher's own functions wrote them: a setup saved, then *Console match*.
#[test]
fn an_install_from_before_this_launcher_has_its_settings_setups_theme_and_window_here() {
    let test = testing::ctx("former-install");
    for (name, text) in [
        ("bunt.ini", include_str!("../../tests/former/bunt.ini")),
        (
            "profiles.json",
            include_str!("../../tests/former/profiles.json"),
        ),
        (
            "winpos.json",
            include_str!("../../tests/former/winpos.json"),
        ),
    ] {
        // As that launcher writes on Windows.
        test.file(
            &format!("bunt/{name}"),
            text.replace("\r\n", "\n").replace('\n', "\r\n"),
        );
    }
    test.file("bunt/version.txt", "2027.01.02.2");
    let root = test.install.root.clone();
    let before = fs::read(root.join("bunt.ini")).unwrap();

    let settings = test.settings();
    for (key, value) in [
        ("Theme", "Santos"),
        ("Language", "Deutsch"),
        ("UiScale", "125%"),
        ("GameDir", r"D:\Games\GTA"),
        ("DiscordPresence", "Off"),
        ("Console", "Series X"),
        ("Extra", ""),
    ] {
        assert_eq!(settings.get(key), value, "{key}");
    }
    slots::tell(&test);
    let facts = test.facts();
    assert_eq!(facts["setups"][0]["full"], true);
    assert_eq!(facts["setups"][1]["full"], false);
    assert_eq!(facts["consoleMatch"]["saved"], "yes");
    let place = super::place::read(&root.join("winpos.json")).unwrap();
    assert_eq!(
        (place.x, place.y, place.width, place.height),
        (312.0, 48.0, 1320.0, 900.0)
    );
    assert!(place.maximized);
    // Looking at it all changes nothing.
    assert_eq!(fs::read(root.join("bunt.ini")).unwrap(), before);

    // Back from Console match, and the setup: what was set in the other window.
    before::stop(&test, false).unwrap();
    let settings = test.settings();
    assert_eq!(
        (settings.get("VSync"), settings.get("Extra")),
        ("On", "BUNT_ANISO=8")
    );
    assert_eq!(settings.get("Theme"), "Santos");
    test.change(&[("VSync", "Off"), ("Extra", "")]).unwrap();
    slots::load(&test, 1).unwrap();
    let settings = test.settings();
    assert_eq!(
        (settings.get("VSync"), settings.get("Extra")),
        ("On", "BUNT_ANISO=8")
    );
}
