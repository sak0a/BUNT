//! Starts with a stand-in for the engine, and what is left when something on the way fails. What each start gives the
//! engine is in `known`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

use bunt_names::home::SHARED;

use crate::addons::Prepared;
use crate::files;
use crate::hardware::engine::{LENS, knows};
use crate::hardware::{Gen, Hardware};
use crate::ini::Document;
use crate::launch::holds::rdna4;
use crate::launch::policy::LIGHTING;
use crate::launch::{self as plans, Menus, Opti, Plan, Run};
use crate::pairs::Pairs;
use crate::settings::Settings;
use crate::testing::{self, Test};
use crate::title::Title;
use crate::tune::bench;
use crate::ui::{Script, Stop};

use super::command::Launch;
use super::engine::fetch;
use super::game_settings::{Rules, resolve};
use super::recovery::{self, Proof};
use super::run::{Basis, How, finish_update, free_stamp};

const FILE: &str = "[a]\r\nfov_scale = 1.1\r\nunknown = 1\r\n";
pub(super) const SETTINGS: &str = "local/jaxe/data/AB12/settings.ini";

/// An install with a game and its settings.
pub(super) fn place(name: &str) -> Test {
    let test = testing::ctx(name);
    test.file("jaxe/bin/jaxe.exe", "engine lens_flare_intensity");
    test.file("game/Game.exe", "game");
    test.file(
        "game/MicrosoftGame.Config",
        r#"<Game><Executable Name="Game.exe"/><TitleId>AB12</TitleId></Game>"#,
    );
    test.file(SETTINGS, FILE);
    let game = test.dir().join("game");
    test.change(&[("GameDir", game.to_str().unwrap())]).unwrap();
    test
}

pub(super) fn basis(test: &Test, settings: Settings) -> Basis {
    let engine = test.install.engine();
    Basis {
        dir: test.dir().join("game"),
        title: Title {
            exe: "Game.exe".to_owned(),
            id: "AB12".to_owned(),
        },
        settings,
        hardware: Default::default(),
        addons: Prepared {
            menus: Menus {
                vise: false,
                kerosene: false,
            },
            vise_wanted: false,
            deployed_mods: vec![],
        },
        engine_hash: files::sha256(&engine).unwrap(),
        engine,
        recovery: None,
        unsaved: vec![],
    }
}

pub(super) fn plan() -> Plan {
    Plan {
        env: [("JAXE_LOG", "info"), ("JAXE_EMPTY", "")]
            .into_iter()
            .collect(),
        cmd: vec!["--gpu".to_owned(), "--console".to_owned(), "ps5".to_owned()],
        game: [("frame_gen", "off"), ("fov_scale", "1.3")]
            .into_iter()
            .collect(),
        ..Plan::default()
    }
}

fn launch(test: &Test, ui: &Script, how: &How) -> Result<Option<Launch>, Stop> {
    basis(test, test.settings()).launch(&test.ctx, ui, how, plan())
}

fn in_folder(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// A stand-in that writes down how it was started, and ends with this code.
fn recorder(test: &Test, code: i32) {
    let engine = test.install.engine();
    #[cfg(unix)]
    testing::program(
        &engine,
        &format!(
            "pwd -P > \"$JAXE_GAME_DIR/folder.txt\"\ncd \"$JAXE_GAME_DIR\"\nenv > env.txt\n\
             printf '%s\\n' \"$@\" > args.txt\necho out\necho err >&2\nexit {code}"
        ),
    );
    #[cfg(windows)]
    crate::process::stand_in::put(
        &engine,
        &format!("record\nout out\\n\nerr err\\n\nexit {code}"),
    );
}

#[test]
fn the_engine_gets_its_own_switches_and_none_that_are_left_over() {
    if std::env::var_os("JAXE_STALE").is_none() {
        // Once more, as a launcher that has switches of another start.
        let name = "start::tests::the_engine_gets_its_own_switches_and_none_that_are_left_over";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .envs([
                ("JAXE_STALE", "1"),
                ("JAXE_LOG", "trace"),
                ("jaxe_lower", "1"),
            ])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && said.contains("1 passed"),
            "{said}"
        );
        return;
    }
    let test = place("start-recorder");
    recorder(&test, 3);
    test.change(&[("Intro", "Skip")]).unwrap();
    let launch = launch(&test, &Script::default(), &How::new(Run::Play))
        .unwrap()
        .unwrap();
    let expected = launch.env.clone();
    let mut started = launch.go(&test.ctx, &Script::default()).unwrap();
    assert_eq!(started.child.wait().unwrap().code(), Some(3));

    let game = test.dir().join("game");
    let seen = fs::read_to_string(game.join("env.txt")).unwrap();
    let mut seen: Vec<_> = seen
        .lines()
        .filter(|line| {
            line.get(..5)
                .is_some_and(|start| start.eq_ignore_ascii_case("jaxe_"))
        })
        .map(str::to_owned)
        .collect();
    let mut expected: Vec<_> = expected.iter().map(|(k, v)| format!("{k}={v}")).collect();
    seen.sort();
    expected.sort();
    assert_eq!(seen, expected);
    assert!(seen.contains(&"JAXE_LOG=info".to_owned()));

    let args = fs::read_to_string(game.join("args.txt")).unwrap();
    let program = game.join("Game.exe").display().to_string();
    let words = [
        "run",
        &program,
        "--execute",
        "--gpu",
        "--console",
        "ps5",
        "--",
        "-skipToIIS",
    ];
    assert_eq!(args.lines().collect::<Vec<_>>(), words);
    let folder = fs::read_to_string(game.join("folder.txt")).unwrap();
    let real = |path: &Path| fs::canonicalize(path).unwrap();
    assert_eq!(real(Path::new(folder.trim_end())), real(&test.install.root));
    assert_eq!(fs::read_to_string(&started.log).unwrap(), "err\n");
    assert_eq!(
        fs::read_to_string(started.log.with_extension("")).unwrap(),
        "out\n"
    );
    let history =
        fs::read_to_string(test.install.logs().join("launcher/play-history.csv")).unwrap();
    assert!(history.contains("\"started\""), "{history}");
}

fn card(gpu: &str, generation: Gen, vram_gb: u32) -> Hardware {
    Hardware {
        gpu: gpu.to_owned(),
        generation,
        is_amd: generation != Gen::Other || gpu.contains("Radeon"),
        vram_gb,
        ram_gb: 32,
        threads: 16,
        ..Hardware::default()
    }
}

/// The `JAXE_*` variables of the engine's process when this card's game starts, with this in Advanced.
fn switches(test: &Test, card: &Hardware, extra: &str) -> BTreeMap<String, String> {
    let mut settings = test.settings();
    settings.set("Extra", extra);
    // The default rules are Classic's, which also look at what the launcher knows of this PC.
    test.machine.set(card.clone());
    let plan = plans::plan(&test.ctx, card, &settings, Run::Play, None);
    let mut basis = basis(test, settings);
    basis.hardware = card.clone();
    let how = How::new(Run::Play);
    let launch = basis.launch(&test.ctx, &Script::default(), &how, plan);
    let mut started = (launch.unwrap().unwrap())
        .go(&test.ctx, &Script::default())
        .unwrap();
    started.child.wait().unwrap();
    let seen = fs::read_to_string(test.dir().join("game/env.txt")).unwrap();
    seen.lines()
        .filter(|line| line.starts_with("JAXE_"))
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// The first game after an installation can last for hours, and to record what the card does costs frames. So only a
/// request turns that on, for one game or for all.
#[test]
fn a_first_play_records_no_crash_data_and_next_game_records_it_once() {
    const NAMES: [&str; 3] = ["JAXE_D3D12_DRED", "JAXE_CULL_TRACE", "JAXE_UPLOAD_JOURNAL"];
    for (gpu, generation, gb) in [
        ("AMD Radeon RX 9070 XT", Gen::Rdna4, 16),
        ("AMD Radeon RX 6600", Gen::Rdna2, 8),
        ("NVIDIA GeForce RTX 4070", Gen::Other, 12),
    ] {
        let test = place(&format!("start-crash-data-{generation:?}"));
        recorder(&test, 0);
        let card = card(gpu, generation, gb);
        let play = |extra| {
            let sent = switches(&test, &card, extra);
            NAMES.map(|name| sent.get(name).is_some_and(|value| !value.is_empty()))
        };
        // As a new installation has them.
        assert!(test.settings().is("SmoothOnce", "7") && test.settings().is("CrashData", "Off"));
        assert_eq!(play(""), [false; 3], "{gpu}: the first Play");
        assert_eq!(play(""), [false; 3], "{gpu}");
        assert!(!test.install.logs().join("dred-once").exists(), "{gpu}");

        test.change(&[("CrashData", "Next game")]).unwrap();
        // What only shows or prepares, a step of Tune and a lap do not spend it.
        for run in [Run::Preview, Run::Tune, Run::Bench { custom: false }] {
            let plan = plans::plan(&test.ctx, &card, &test.settings(), run, None);
            assert!(
                plan.env.text(NAMES[0]).is_empty() && !plan.capture_once,
                "{gpu}: {run:?}"
            );
        }
        assert_eq!(play(""), [true; 3], "{gpu}: Next game");
        assert!(test.settings().is("CrashData", "Off"), "{gpu}");
        assert_eq!(play(""), [false; 3], "{gpu}: the game after it");

        for key in ["CrashData", "DebugMode"] {
            test.change(&[(key, "On")]).unwrap();
            assert_eq!(play(""), [true; 3], "{gpu}: {key}");
            assert_eq!(play(""), [true; 3], "{gpu}: {key} stays");
            // The engine takes any value for on, so this one must not be sent.
            assert!(
                !play("JAXE_D3D12_DRED=0")[0],
                "{gpu}: {key}, turned off by hand"
            );
            test.change(&[(key, "Off")]).unwrap();
        }
    }
}

/// F10 writes graphics rows into the game's file that the launchers have no setting for.
#[test]
fn a_pick_in_f10_without_a_setting_of_the_launcher_survives_every_play() {
    const PICKS: [&str; 12] = [
        "ambient_lighting_quality = high",
        "anisotropic_filtering = 16x",
        "hair_quality = high",
        "terrain_quality = ultra",
        "terrain_shadow_quality = low",
        "water_reflection_quality = high",
        "water_refraction_quality = medium",
        "particle_lighting_quality = high",
        "scattering_volume_quality = low",
        "sharpen_enabled = off",
        "fsr_sharpen = 0.4",
        "fsr_quality = 4",
    ];
    let test = place("start-f10-rows");
    recorder(&test, 0);
    let new = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
    switches(&test, &new, "");
    let file = test.dir().join(SETTINGS);
    let text = fs::read_to_string(&file).unwrap();
    // One that nobody picked is the title's business: no line is needed for it.
    for pick in PICKS {
        let key = pick.split(' ').next().unwrap();
        assert!(!text.lines().any(|line| line.starts_with(key)), "{key}");
    }
    fs::write(&file, format!("{text}{}\r\n", PICKS.join("\r\n"))).unwrap();
    for play in 1..=2 {
        switches(&test, &new, "");
        let text = fs::read_to_string(&file).unwrap();
        let lost: Vec<_> = PICKS
            .iter()
            .filter(|pick| !text.lines().any(|line| line == **pick))
            .collect();
        assert!(lost.is_empty(), "Play {play} discarded {lost:?}");
        // What the launcher has a setting for is still its own.
        assert!(text.contains("reflection_quality = medium"), "{text}");
    }
}

/// A start without the window, as for F10's restart, has no list of the rows. For these two F10's own steps stand in.
#[test]
fn a_restart_keeps_only_a_step_of_f10_beside_the_same_preset() {
    const PRESET: [(&str, &str); 3] = [
        ("tex_lod_scale_global", "1.5"),
        ("local_shadow_quality", "medium"),
        ("particle_quality", "low"),
    ];
    let hardware = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
    let settings = Settings::read(&Document::parse(""));
    let wanted: Pairs = PRESET.into_iter().collect();
    for (console, distance, shadows, stays) in [
        ("Profile", "1", "high", true),
        ("Series S", "1", "high", false),
        ("Profile", "3", "odd", false),
    ] {
        let wrote: Pairs = PRESET
            .into_iter()
            .chain([("pick_Console", console)])
            .collect();
        let text = format!(
            "tex_lod_scale_global = {distance}\r\nlocal_shadow_quality = {shadows}\r\nparticle_quality = high\r\n"
        );
        let rules = Rules {
            hardware: &hardware,
            fixed: false,
            old_engine: false,
            window: false,
            unsaved: &[],
        };
        let after = resolve(&text, &wrote, &wanted, &settings, &rules);
        let value = |key| after.game.text(key);
        let found = (value(PRESET[0].0), value(PRESET[1].0));
        let due = if stays {
            (distance, shadows)
        } else {
            ("1.5", "medium")
        };
        assert_eq!(found, due, "{console} {distance} {shadows}");
        assert!(
            after
                .text
                .contains(&format!("local_shadow_quality = {}\r\n", due.1))
        );
        // Every other row keeps its edit, and the next Play from the window takes it.
        assert_eq!(
            (value("particle_quality"), &after.kept[..]),
            ("high", &["particle_quality".to_owned()][..])
        );
    }
}

/// A window in front of the game would hold a lap at the player's 30 FPS.
#[test]
fn a_benchmark_keeps_its_speed_behind_another_window() {
    const NAME: &str = "JAXE_BACKGROUND_FPS";
    let test = place("start-background");
    let card = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
    let sent = |settings: &Settings, run| {
        let plan = plans::plan(&test.ctx, &card, settings, run, None);
        plan.env.text(NAME).to_owned()
    };
    let mut saved = test.settings();
    assert_eq!(saved.get("BackgroundFps"), "30");
    for rate in ["30", "15", "60", "Off"] {
        saved.set("BackgroundFps", rate);
        // The game is limited in play, as the player has it.
        let played = if rate == "Off" { "" } else { rate };
        assert_eq!(sent(&saved, Run::Play), played);
        let (lap, run) = bench::settings(&saved, "");
        assert_eq!(sent(&lap, run), "", "{rate}");
    }
    // One side of a comparison can still ask for it.
    let (lap, run) = bench::settings(&saved, "BackgroundFps=30");
    assert_eq!(sent(&lap, run), "30");
}

/// The PCI ids of a card, which is all the engine goes by.
const RX_9070_XT: &str = "1002:7550";

/// `JAXE_RDNA4` as the engine reads it on an RX 9070 XT, in a process of its own.
fn trials(value: &str) -> u32 {
    trials_on(RX_9070_XT, Some(value))
}

/// The trials that a card runs, by its PCI ids, with this value sent or none.
fn trials_on(ids: &str, value: Option<&str>) -> u32 {
    let name = "start::tests::features_without_a_measurement_stay_off_until_someone_turns_them_on";
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .envs([("JAXE_ASKED", "engine"), ("JAXE_ASKED_CARD", ids)])
        .env_remove("JAXE_RDNA4")
        .envs(value.map(|value| ("JAXE_RDNA4", value)))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let trials = said.lines().find_map(|line| line.split_once("trials "));
    trials.expect(&said).1.trim().parse().unwrap()
}

/// Held: `JAXE_ALIAS_SHARE` from 16 GB on where the card is no Radeon, `JAXE_NATIVE_RENDER`, `JAXE_MIP_TILES`,
/// `JAXE_VRR_HZ`, `JAXE_DYNAMIC_ASYNC`, `JAXE_BC7_DISK`, `JAXE_FOG_DEFAULT`, the six of Jaxe 4db77fe9, the five of
/// 6b96ab05, the seven of 680cd344, four parts of `JAXE_RDNA4` and the adaptive FSR scale.
#[test]
fn features_without_a_measurement_stay_off_until_someone_turns_them_on() {
    const LIST: &str = "tiles,probe,limit,mips,prebuild";
    const OFF: [&str; 22] = [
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
        "JAXE_FAST_SIM",
        "JAXE_PIECES_DIRECT",
    ];
    let new = card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16);
    let asked = std::env::var("JAXE_ASKED").unwrap_or_default();
    if asked == "engine" {
        let ids = std::env::var("JAXE_ASKED_CARD").unwrap();
        let (vendor, device) = ids.split_once(':').unwrap();
        let number = |id| u32::from_str_radix(id, 16).unwrap();
        println!(
            "trials {}",
            rdna4::configure(number(vendor), number(device), false)
        );
        return;
    }
    if !asked.is_empty() {
        // The launcher's own environment has a choice for each.
        let test = place(&format!("start-holds-{asked}"));
        recorder(&test, 0);
        let got = switches(&test, &new, "");
        assert_eq!(got["JAXE_ALIAS_SHARE"], "0");
        assert_eq!(got["JAXE_NATIVE_RENDER"], "workers-callbacks");
        assert_eq!(got["JAXE_RDNA4"], "all");
        assert_eq!(got["JAXE_DYNAMIC_ASYNC"], "1");
        assert_eq!(got["JAXE_BC7_DISK"], "1");
        assert_eq!(got["JAXE_FOG_DEFAULT"], "75");
        assert_eq!(got["JAXE_PREPARE_AHEAD"], "1");
        assert_eq!(got["JAXE_TRANSLATE_DEMAND"], "auto");
        assert_eq!(got["JAXE_TRANSFER_LANES"], "1");
        assert_eq!(got["JAXE_COPY_SHARED_BUDGET"], "1");
        assert_eq!(got["JAXE_MIP_SAMPLE_SHADER"], "df939974040ca239");
        assert_eq!(got["JAXE_SPARSE_UNMAP_BATCH"], "16");
        assert_eq!(got["JAXE_RELAY_COPY_QUEUE"], "1");
        assert_eq!(got["JAXE_WORLD_LIGHTING"], "1");
        assert_eq!(got["JAXE_UPSCALER_BIAS"], "1");
        assert_eq!(got["JAXE_BATCH_SIGNALS"], "1");
        assert_eq!(got["JAXE_FED_HEAP_HIGH"], "1");
        assert_eq!(got["JAXE_GROUP_BARRIER_LISTS"], "1");
        assert_eq!(got["JAXE_RECENT_PIPELINES"], "1");
        assert_eq!(got["JAXE_SMEM_VEC"], "1");
        assert_eq!(got["JAXE_RETAIN_GEOMETRY"], "1");
        // Concrete goes with it, unless the later choice takes it back.
        assert_eq!(got["JAXE_ROAD_GRADIENTS"], "protected");
        let soft = switches(&test, &new, "JAXE_UPSCALER_BIAS=0");
        assert_eq!(soft["JAXE_ROAD_GRADIENTS"], "auto");
        // The steps of Auto Tune have them too.
        let step = plans::plan(&test.ctx, &new, &test.settings(), Run::Tune, None);
        assert_eq!(step.env.text("JAXE_SPARSE_UNMAP_BATCH"), "16");
        // The lap has them too, and is no standard one.
        let (settings, run) = bench::settings(&test.settings(), "");
        assert_eq!(run, Run::Bench { custom: true });
        let lap = plans::plan(&test.ctx, &new, &settings, run, None);
        assert_eq!(lap.env.text("JAXE_RDNA4"), "all");
        // Advanced is the later choice.
        assert_eq!(switches(&test, &new, "JAXE_RDNA4=0")["JAXE_RDNA4"], "0");
        return;
    }
    let test = place("start-holds");
    recorder(&test, 0);
    for (card, shares) in [
        (&new, "1"),
        // What Windows can call an RX 9070 XT: nothing at all, its fallback driver, and a name without the model.
        (&card("", Gen::Other, 0), "1"),
        (&card("Microsoft Basic Display Adapter", Gen::Other, 0), "1"),
        (&card("AMD Radeon Graphics", Gen::Other, 16), "1"),
        (&card("AMD Radeon RX 9060 XT", Gen::Rdna4, 8), "1"),
        (&card("AMD Radeon RX 7900 XTX", Gen::Rdna3, 24), "1"),
        (&card("AMD Radeon RX 7600", Gen::Rdna3, 8), "1"),
        (&card("NVIDIA GeForce RTX 4080", Gen::Other, 16), "0"),
        (&card("NVIDIA GeForce RTX 3060", Gen::Other, 12), "1"),
        (&card("Intel(R) Arc(TM) A770 Graphics", Gen::Other, 16), "0"),
        (&card("Intel(R) Arc(TM) B580 Graphics", Gen::Other, 12), "1"),
    ] {
        // Nothing chosen, and names without a value, which the engine would read as everything.
        let blank = "JAXE_RDNA4=;JAXE_NATIVE_RENDER= ;JAXE_MIP_TILES=;JAXE_VRR_HZ=;JAXE_ALIAS_SHARE=;\
                     JAXE_DYNAMIC_ASYNC=;JAXE_BC7_DISK= ;JAXE_FOG_DEFAULT=;JAXE_PREPARE_AHEAD=;\
                     JAXE_TRANSLATE_DEMAND= ;JAXE_TRANSFER_LANES=;JAXE_COPY_SHARED_BUDGET=;\
                     JAXE_MIP_SAMPLE_SHADER=;JAXE_SPARSE_UNMAP_BATCH= ;JAXE_RELAY_COPY_QUEUE=;\
                     JAXE_WORLD_LIGHTING= ;JAXE_UPSCALER_BIAS=;JAXE_ROAD_GRADIENTS= ;\
                     JAXE_BATCH_SIGNALS=;JAXE_FED_HEAP_HIGH= ;JAXE_GROUP_BARRIER_LISTS=;\
                     JAXE_RECENT_PIPELINES=;JAXE_SMEM_VEC= ;JAXE_RETAIN_GEOMETRY=;\
                     JAXE_FAST_SIM=;JAXE_PIECES_DIRECT= ";
        for extra in ["", blank] {
            let got = switches(&test, card, extra);
            assert_eq!(got["JAXE_ALIAS_SHARE"], shares, "{} {extra}", card.gpu);
            for name in OFF {
                assert_eq!(got[name], "0", "{} {name} {extra}", card.gpu);
            }
            assert_eq!(got["JAXE_FOG_DEFAULT"], "title", "{} {extra}", card.gpu);
            assert_eq!(got["JAXE_ROAD_GRADIENTS"], "auto", "{} {extra}", card.gpu);
            // Whatever Windows calls the card, the engine knows it, and without a list runs every trial on an RX 9000.
            let sent = got.get("JAXE_RDNA4").map(String::as_str);
            let told = format!("{} {extra}, sent {sent:?}", card.gpu);
            assert_eq!(trials_on(RX_9070_XT, sent), trials(LIST), "{told}");
            assert_eq!(sent, Some(LIST), "{told}");
            for name in ["JAXE_UPSCALER_SCALE", "JAXE_FSR_LEARN_PROFILE"] {
                assert_eq!(got.get(name), None, "{} {name}", card.gpu);
            }
            // A default beside them stays.
            assert_eq!(got["JAXE_SUBMIT_AHEAD"], "1");
            assert_eq!(got.get("JAXE_PIECES_QUEUE"), None);
        }
    }
    // Either side of a comparison, in play and in the benchmark.
    for choice in [
        "JAXE_ALIAS_SHARE=0",
        "JAXE_ALIAS_SHARE=1",
        "JAXE_NATIVE_RENDER=workers-callbacks",
        "JAXE_MIP_TILES=1",
        "JAXE_VRR_HZ=auto",
        "JAXE_VRR_HZ=144",
        "JAXE_DYNAMIC_ASYNC=1",
        "JAXE_BC7_DISK=1",
        "JAXE_FOG_DEFAULT=100",
        "JAXE_FOG_DEFAULT=card",
        "JAXE_RDNA4=all",
        "JAXE_RDNA4=0",
        "JAXE_PREPARE_AHEAD=1",
        "JAXE_TRANSLATE_DEMAND=auto",
        "JAXE_TRANSFER_LANES=1",
        "JAXE_COPY_SHARED_BUDGET=1",
        "JAXE_MIP_SAMPLE_SHADER=auto",
        "JAXE_SPARSE_UNMAP_BATCH=16",
        "JAXE_RELAY_COPY_QUEUE=1",
        "JAXE_WORLD_LIGHTING=1",
        "JAXE_UPSCALER_BIAS=1",
        "JAXE_ROAD_GRADIENTS=0",
        "JAXE_BATCH_SIGNALS=1",
        "JAXE_FED_HEAP_HIGH=1",
        "JAXE_GROUP_BARRIER_LISTS=1",
        "JAXE_RECENT_PIPELINES=1",
        "JAXE_SMEM_VEC=1",
        "JAXE_RETAIN_GEOMETRY=1",
        "JAXE_PIECES_DIRECT=1",
    ] {
        let (name, value) = choice.split_once('=').unwrap();
        assert_eq!(switches(&test, &new, choice)[name], value);
        let own = format!("Extra={choice}");
        let (settings, run) = bench::settings(&test.settings(), &own);
        let plan = plans::plan(&test.ctx, &new, &settings, run, None);
        assert_eq!(plan.env.text(name), value);
    }
    for (extra, road) in [
        ("JAXE_UPSCALER_BIAS=1", "protected"),
        ("JAXE_UPSCALER_BIAS=1;JAXE_ROAD_GRADIENTS=auto", "auto"),
    ] {
        assert_eq!(switches(&test, &new, extra)["JAXE_ROAD_GRADIENTS"], road);
    }
    let (settings, run) = bench::settings(&test.settings(), "");
    let lap = plans::plan(&test.ctx, &new, &settings, run, None);
    assert_eq!(lap.env.text("JAXE_RDNA4"), LIST);
    assert_eq!(lap.env.text("JAXE_ALIAS_SHARE"), "1");
    // What a player chose on a card that shares nothing by itself.
    let other = card("NVIDIA GeForce RTX 4080", Gen::Other, 16);
    assert_eq!(
        switches(&test, &other, "JAXE_ALIAS_SHARE=1")["JAXE_ALIAS_SHARE"],
        "1"
    );
    let step = plans::plan(&test.ctx, &new, &test.settings(), Run::Tune, None);
    for name in OFF {
        assert_eq!(lap.env.text(name), "0", "{name} in a lap");
        assert_eq!(step.env.text(name), "0", "{name} in a step of Auto Tune");
    }

    // The engine reads the list as exactly these. An empty value and `all` are every trial, a wrong name is none.
    use rdna4::*;
    assert_eq!(trials(LIST), TILES | PROBE | LIMIT | MIPS | PREBUILD);
    let held = DISPATCH | MESH | PLACE | DXC;
    assert_eq!(trials(""), trials(LIST) | held);
    assert_eq!(trials("all"), trials(LIST) | held);
    assert_eq!(trials(&format!("{LIST},")), 0);
    // No other card reads it: an RX 9060 XT does, an RX 7900 XTX, an RX 6700 XT and an RTX 4080 do not.
    for (ids, runs) in [
        ("1002:7590", trials(LIST)),
        ("1002:744c", 0),
        ("1002:73df", 0),
        ("10de:2704", 0),
    ] {
        assert_eq!(trials_on(ids, Some(LIST)), runs, "{ids}");
        assert_eq!(trials_on(ids, None) != 0, runs != 0, "{ids}");
    }

    let own = [
        ("JAXE_ALIAS_SHARE", "0"),
        ("JAXE_NATIVE_RENDER", " workers-callbacks "),
        ("JAXE_RDNA4", "all"),
        ("JAXE_DYNAMIC_ASYNC", "1"),
        ("JAXE_BC7_DISK", "1"),
        ("JAXE_FOG_DEFAULT", "75"),
        ("JAXE_PREPARE_AHEAD", "1"),
        ("JAXE_TRANSLATE_DEMAND", "auto"),
        ("JAXE_TRANSFER_LANES", "1"),
        ("JAXE_COPY_SHARED_BUDGET", "1"),
        ("JAXE_MIP_SAMPLE_SHADER", "df939974040ca239"),
        ("JAXE_SPARSE_UNMAP_BATCH", "16"),
        ("JAXE_RELAY_COPY_QUEUE", "1"),
        ("JAXE_WORLD_LIGHTING", "1"),
        ("JAXE_UPSCALER_BIAS", "1"),
        ("JAXE_BATCH_SIGNALS", "1"),
        ("JAXE_FED_HEAP_HIGH", "1"),
        ("JAXE_GROUP_BARRIER_LISTS", "1"),
        ("JAXE_RECENT_PIPELINES", "1"),
        ("JAXE_SMEM_VEC", "1"),
        ("JAXE_RETAIN_GEOMETRY", "1"),
    ];
    let name = "start::tests::features_without_a_measurement_stay_off_until_someone_turns_them_on";
    // Opened by itself, and by `jaxe Launcher.cmd`, whose script always waits for the window.
    for (asked, ready) in [("own", ""), ("script", r"Local\JaxeReady-0")] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name])
            .envs(own)
            .envs([("JAXE_ASKED", asked), ("JAXE_LAUNCHER_READY", ready)])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert!(said.contains("1 passed"), "{said}");
    }
}

/// Classic can take a card of 16 GB for one of 4, the most a 32-bit reading of Windows says. What the launcher knows of
/// the card itself decides about shared memory where the card is no Radeon or the engine the older one, about the reset
/// after a load, which is off below 12 GB, and with Radeon lighting about direct uploads of objects, which are on from
/// 16 GB.
#[test]
fn what_depends_on_the_memory_of_the_card_goes_by_its_corrected_size() {
    let test = place("start-share");
    test.file("jaxe/bin/jaxe-rx6000.exe", "MZ");
    test.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
    for (gpu, generation) in [
        ("AMD Radeon RX 9070 XT", Gen::Rdna4),
        ("AMD Radeon RX 6800", Gen::Rdna2),
        ("NVIDIA GeForce RTX 4080", Gen::Other),
    ] {
        // Classic GB, corrected GB (0 when the engine was not asked yet, or runs on a chip without memory of its own),
        // the engine that runs, what is sent.
        for (classic, corrected, engine, wants) in [
            (4, 16, "Newest", "0"),
            (4, 12, "Newest", "1"),
            (4, 0, "Newest", "1"),
            (16, 0, "Newest", "1"),
            (16, 8, "Newest", "1"),
            (24, 24, "Newest", "0"),
            (4, 16, "RX 6000 build", "0"),
            (4, 0, "RX 6000 build", ""),
            (16, 0, "RX 6000 build", ""),
            (16, 8, "RX 6000 build", ""),
        ] {
            test.machine.set(card(gpu, generation, corrected));
            let mut settings = test.settings();
            settings.set("Engine", engine);
            let sent = |rules: &str, seen: u32, name: &str, extra: &str| {
                let mut settings = settings.clone();
                settings.set("ProfileRules", rules);
                settings.set("Extra", extra);
                let hardware = card(gpu, generation, seen);
                let plan = plans::plan(&test.ctx, &hardware, &settings, Run::Play, None);
                plan.env.text(name).to_owned()
            };
            let share = |rules, seen| sent(rules, seen, "JAXE_ALIAS_SHARE", "");
            // The newest engine shares on every Radeon.
            let radeon = generation != Gen::Other && engine == "Newest";
            let wants = if radeon { "1" } else { wants };
            let told = format!("{gpu}, Classic {classic} GB, corrected {corrected} GB, {engine}");
            assert_eq!(share("Classic", classic), wants, "{told}");
            // The Updated rules have the corrected one alone.
            let updated = match (corrected, engine) {
                _ if radeon => "1",
                (16.., _) => "0",
                (_, "Newest") => "1",
                _ => "",
            };
            assert_eq!(share("Updated", corrected), updated, "{told}");

            for (rules, seen) in [("Classic", classic), ("Updated", corrected)] {
                let reset = if corrected < 12 { "0" } else { "" };
                let told = format!("{told}, {rules}");
                assert_eq!(sent(rules, seen, "JAXE_LOAD_RESET", ""), reset, "{told}");
                if generation == Gen::Rdna4 && engine == "Newest" {
                    let lit = |name| sent(rules, seen, name, "JAXE_RADEON_LIGHTING=1");
                    let direct = if corrected >= 16 { "1" } else { "" };
                    assert_eq!(lit("JAXE_RADEON_LIGHTING"), "1", "{told}");
                    assert_eq!(lit("JAXE_OBJECT_DIRECT"), direct, "{told}");
                }
            }
        }
    }
}

/// Windows can name the processor's graphics while the engine runs on the card: that one's maker decides.
#[test]
fn shared_memory_goes_by_the_card_the_engine_runs_on() {
    let test = place("start-share-beside");
    for (named, runs, wants) in [
        (
            card("AMD Radeon(TM) Graphics", Gen::Other, 0),
            card("NVIDIA GeForce RTX 4080", Gen::Other, 16),
            "0",
        ),
        (
            card("Intel(R) UHD Graphics 770", Gen::Other, 0),
            card("AMD Radeon RX 9070 XT", Gen::Rdna4, 16),
            "1",
        ),
    ] {
        test.machine.set(runs.clone());
        let mut settings = test.settings();
        settings.set("ProfileRules", "Classic");
        let plan = plans::plan(&test.ctx, &named, &settings, Run::Play, None);
        let told = format!("{} beside {}", runs.gpu, named.gpu);
        assert_eq!(plan.env.text("JAXE_ALIAS_SHARE"), wants, "{told}");
    }
}

#[test]
fn a_folder_with_spaces_and_quotes_stays_one_argument() {
    let test = place("start-words");
    recorder(&test, 0);
    let dir = test.dir().join("Jörg's 'Game' $HOME & 100% (1)");
    fs::create_dir_all(&dir).unwrap();
    for name in ["Game.exe", "MicrosoftGame.Config"] {
        fs::copy(test.dir().join("game").join(name), dir.join(name)).unwrap();
    }
    test.change(&[("GameDir", dir.to_str().unwrap())]).unwrap();
    let mut basis = basis(&test, test.settings());
    basis.dir = dir.clone();
    let how = How::new(Run::Play);
    let launch = basis
        .launch(&test.ctx, &Script::default(), &how, plan())
        .unwrap()
        .unwrap();
    assert_eq!(
        launch.arguments[1],
        format!("\"{}\"", dir.join("Game.exe").display())
    );
    launch
        .go(&test.ctx, &Script::default())
        .unwrap()
        .child
        .wait()
        .unwrap();
    let args = fs::read_to_string(dir.join("args.txt")).unwrap();
    assert_eq!(args.lines().nth(1), dir.join("Game.exe").to_str());
}

/// Another launcher ends its copy between the plan of a start and the start. The game would save to the old folder.
#[test]
fn a_start_with_the_folder_from_before_does_not_go_on() {
    let test = place("start-moved");
    recorder(&test, 0);
    // With a save in the folder from before alone.
    let _ = fs::remove_dir_all(test.dir().join("local/BUNT"));
    test.file(&format!("local/{SHARED}/data/AB12/settings.ini"), FILE);
    let ui = Script::default();
    let begin = || launch(&test, &ui, &How::new(Run::Play)).unwrap().unwrap();
    let before = begin();
    fs::create_dir_all(test.dir().join("local/BUNT/data")).unwrap();
    let moved = crate::text!("saves.homeMoved").into();
    assert_eq!(before.go(&test.ctx, &ui).err(), Some(moved));
    let ran = test.dir().join("game/env.txt");
    assert!(!ran.exists(), "no game ran");
    let mut started = begin().go(&test.ctx, &ui).unwrap();
    assert!(started.child.wait().unwrap().success() && ran.exists());
}

/// Once both the saves and the cache have moved, a start names nothing in Jaxe's folder to the engine, and changes
/// nothing there. The rest of what the window does is in `shaders/own/tests.rs`.
#[test]
fn a_start_after_the_move_leaves_the_former_folder_alone() {
    let test = place("start-own");
    recorder(&test, 0);
    let title = "local/BUNT/data/AB12";
    for (file, text) in [
        (&*format!("{title}/settings.ini"), FILE),
        ("local/BUNT/own-cache.txt", ""),
        (
            &*format!("local/{SHARED}/cache/pipelines/drawn-pipelines.txt"),
            "theirs",
        ),
        (&*format!("local/{SHARED}/bindings.ini"), "theirs"),
    ] {
        test.file(file, text);
    }
    let former = test.dir().join("local").join(SHARED);
    let before = crate::saves::tests::content(&former);
    let ui = Script::default();
    crate::shaders::initialize_cache(&test.ctx, &ui).unwrap();
    let launch = launch(&test, &ui, &How::new(Run::Play)).unwrap().unwrap();
    let mut started = launch.go(&test.ctx, &ui).unwrap();
    assert!(started.child.wait().unwrap().success());
    let env = fs::read_to_string(test.dir().join("game/env.txt")).unwrap();
    let own = test.dir().join("local/BUNT");
    for (name, folder) in [("JAXE_CACHE_DIR", "cache"), ("JAXE_DATA_DIR", "data")] {
        let line = format!("{name}={}", own.join(folder).display());
        assert!(env.lines().any(|found| found == line), "{line}: {env}");
    }
    let path = former.display().to_string();
    assert!(!env.contains(&path), "{env}");
    assert_eq!(crate::saves::tests::content(&former), before);
    let settings = fs::read_to_string(test.dir().join(title).join("settings.ini")).unwrap();
    assert_ne!(
        settings, FILE,
        "BUNT's own settings are the ones that are used"
    );
}

#[test]
fn an_engine_that_cannot_start_is_told_and_noted() {
    let test = place("start-broken");
    let ui = Script::default();
    let launch = launch(&test, &ui, &How::new(Run::Play)).unwrap().unwrap();
    // Gone between the checks and the start.
    fs::remove_file(test.install.engine()).unwrap();
    assert!(matches!(launch.go(&test.ctx, &ui), Err(Stop::Failed(_))));
    let logs = test.install.logs();
    let history = fs::read_to_string(logs.join("launcher/play-history.csv")).unwrap();
    assert!(history.contains("\"failed\""), "{history}");
    assert!(!logs.join("launcher/last-play.json").exists());
}

/// A save of the player's, as far as a backup looks at it.
fn save(test: &Test) {
    let account = crate::saves::account(test).replace('\\', "/");
    let version = format!("local/jaxe/data/AB12/saves/{account}/SARC0001~f3a9/v1");
    let texts = ["SARC0001", "SARC0001", "Save Game Data"];
    let text = |t: &str| [&(t.len() as u32).to_le_bytes(), t.as_bytes()].concat();
    let manifest: Vec<u8> = texts.into_iter().flat_map(text).collect();
    test.file(&format!("{version}/manifest"), manifest);
    test.file(&format!("{version}/0"), "my story");
}

/// The copies of the saves that starts made, oldest first.
fn backups(test: &Test) -> Vec<String> {
    in_folder(&test.dir().join("local/jaxe/backups/AB12/auto"))
}

#[test]
fn a_tune_takes_one_place_among_the_backups_of_the_saves_and_every_play_one() {
    let test = place("start-backups");
    save(&test);
    let ui = Script::default();
    let start = |how: How| {
        assert!(launch(&test, &ui, &how).unwrap().is_some());
        backups(&test)
    };
    let mut before = vec![];
    for _ in 0..3 {
        before = start(How::new(Run::Play));
    }
    assert_eq!(before.len(), 3);

    // Four steps. Three are kept in all, so a copy at each would leave none from before.
    let input = test.dir().join("input.txt");
    let mut after = vec![];
    for step in 0..4 {
        after = start(How::tune(input.clone(), step == 0));
    }
    assert_eq!(after.len(), 3);
    assert_eq!(after[..2], before[1..]);
    assert!(!before.contains(&after[2]));

    let later = start(How::new(Run::Play));
    assert_eq!(later[..2], after[1..]);
    assert_eq!(ui.told(), [""; 0]);
}

#[test]
fn a_backup_that_failed_is_still_to_be_made() {
    let test = place("start-backup-failed");
    save(&test);
    let ui = Script::default();
    let how = How::tune(test.dir().join("input.txt"), true);
    // Something is in the way of the first copy: the game starts all the same.
    let taken = test.dir().join("local/jaxe/backups");
    fs::write(&taken, "").unwrap();
    assert!(launch(&test, &ui, &how).unwrap().is_some());
    assert!(how.backup.get());

    fs::remove_file(&taken).unwrap();
    assert!(launch(&test, &ui, &how).unwrap().is_some());
    assert!(!how.backup.get());
    assert_eq!(backups(&test).len(), 1);
    assert!(launch(&test, &ui, &how).unwrap().is_some());
    assert_eq!(backups(&test).len(), 1);
}

#[test]
fn a_declined_preview_leaves_everything_as_it_was() {
    for replay in [false, true] {
        let test = place(&format!("start-declined-{replay}"));
        let how = How {
            review: true,
            replay,
            ..How::new(Run::Play)
        };
        let ui = Script::answering(&[None]);
        assert!(launch(&test, &ui, &how).unwrap().is_none());
        assert_eq!(ui.told().len(), 1);
        assert_eq!(fs::read_to_string(test.dir().join(SETTINGS)).unwrap(), FILE);
        assert_eq!(
            in_folder(&test.dir().join("local/jaxe/data/AB12")),
            ["settings.ini"]
        );
        assert_eq!(in_folder(&test.install.logs()), [""; 0]);
    }
}

#[test]
fn a_resumed_launch_does_not_touch_the_games_own_settings() {
    let test = place("start-resumed");
    let how = How {
        replay: true,
        ..How::new(Run::Play)
    };
    let launch = launch(&test, &Script::answering(&[Some(0)]), &how)
        .unwrap()
        .unwrap();
    assert_eq!(launch.env.text("JAXE_RECOVERY_SESSION"), "1");
    assert!(!launch.repeatable);
    let data = test.dir().join("local/jaxe/data/AB12");
    assert_eq!(fs::read_to_string(data.join("settings.ini")).unwrap(), FILE);
    let once = fs::read_to_string(data.join("settings-recovery.ini")).unwrap();
    assert_eq!(once, "[untested]\r\nframe_gen = off\r\nfov_scale = 1.3\r\n");
}

#[test]
fn a_resumed_launch_does_without_the_plugin_that_may_have_ended_the_last_one() {
    for (replay, said) in [
        (true, ", NoExcuse-SR skipped (recovery)"),
        // It is not installed here.
        (false, "NoExcuse-SR unavailable (regular FSR)"),
    ] {
        let test = place(&format!("start-plugin-{replay}"));
        let mut plan = plan();
        plan.summary = "RX, NoExcuse-SR requested (Quality)".to_owned();
        plan.opti = Some(Opti {
            mode: "noexcuse".to_owned(),
            upscaler: "fsr".to_owned(),
            ..Opti::default()
        });
        let how = How {
            replay,
            ..How::new(Run::Play)
        };
        let ui = Script::answering(&[Some(0)]);
        let launch = basis(&test, test.settings()).launch(&test.ctx, &ui, &how, plan);
        let plan = launch.unwrap().unwrap().plan;
        assert!(plan.summary.contains(said), "{}", plan.summary);
        assert_eq!(plan.opti, None);
        assert!(plan.env.text("JAXE_UPSCALER_VARIANT").is_empty());
    }
}

#[test]
#[cfg(unix)]
fn a_folder_that_cannot_be_written_stops_the_start_and_keeps_the_settings_whole() {
    use std::os::unix::fs::PermissionsExt;
    let test = place("start-readonly");
    let data = test.dir().join("local/jaxe/data/AB12");
    let allow = |mode| fs::set_permissions(&data, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    let result = launch(&test, &Script::default(), &How::new(Run::Play));
    allow(0o755);
    assert!(matches!(result, Err(Stop::Failed(_))));
    assert_eq!(fs::read_to_string(data.join("settings.ini")).unwrap(), FILE);
    assert_eq!(in_folder(&data), ["settings.ini"]);
}

#[test]
fn the_lighting_fix_needs_all_of_its_shaders() {
    let test = place("start-lighting");
    let start = || {
        let mut plan = plan();
        plan.env.set("JAXE_RADEON_LIGHTING", "1");
        let ui = Script::default();
        let how = How::new(Run::Play);
        let launch = basis(&test, test.settings()).launch(&test.ctx, &ui, &how, plan);
        (launch.unwrap().is_some(), ui.told().len())
    };
    let file = |name: &str| format!("jaxe/bin/shader-replace/{name}.compute.dxil");
    LIGHTING
        .iter()
        .for_each(|name| drop(test.file(&file(name), "")));
    assert_eq!(start(), (true, 0));
    fs::remove_file(test.dir().join(file(LIGHTING[10]))).unwrap();
    assert_eq!(start(), (false, 1));
}

#[test]
fn a_switch_of_several_lines_is_not_written_to_the_log() {
    let test = place("start-lines");
    let mut plan = plan();
    plan.env.set("JAXE_LINES", "a\r\nsecond");
    let (ui, how) = (Script::default(), How::new(Run::Play));
    let basis = basis(&test, test.settings());
    let launch = basis.launch(&test.ctx, &ui, &how, plan).unwrap().unwrap();
    assert_eq!(launch.env.text("JAXE_LINES"), "a\r\nsecond");
    let notes = test
        .install
        .logs()
        .join(format!("settings-{}.txt", launch.stamp));
    let notes = fs::read_to_string(notes).unwrap();
    assert!(notes.contains("\r\nJAXE_LINES=<redacted>\r\n") && !notes.contains("second"));
}

#[test]
fn two_starts_in_a_second_have_files_of_their_own() {
    let test = place("start-stamps");
    let logs = test.install.logs();
    fs::create_dir_all(&logs).unwrap();
    let mut stamps = vec![];
    for n in 0..4 {
        let stamp = free_stamp(&logs);
        let name = match n % 2 {
            0 => format!("settings-{stamp}.txt"),
            _ => format!("run-{stamp}.log.err"),
        };
        fs::write(logs.join(name), "").unwrap();
        assert!(!stamps.contains(&stamp));
        stamps.push(stamp);
    }
}

#[test]
fn an_engine_put_beside_the_running_one_takes_its_place() {
    let test = place("start-newer");
    let engine = test.install.engine();
    finish_update(&engine).unwrap();
    test.file("jaxe/bin/jaxe.exe.new", "newer JAXE_STARBURST");
    assert!(!knows(&engine, LENS));
    finish_update(&engine).unwrap();
    assert!(knows(&engine, LENS));
    assert_eq!(in_folder(&test.install.bin()), ["jaxe.exe"]);
}

/// A package, and a server that has it.
fn package(test: &Test, files: &[(&str, &str)]) -> (String, String) {
    let path = test.dir().join("package.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, content) in files {
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(*name, options).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    let bytes = fs::read(path).unwrap();
    let sha = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().take(2) {
            let mut stream = stream.unwrap();
            let _ = stream.read(&mut [0; 2048]);
            let length = bytes.len();
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = stream
                .write_all(head.as_bytes())
                .and_then(|()| stream.write_all(&bytes));
        }
    });
    (url, sha)
}

const PACKAGE: [(&str, &str); 3] = [
    ("jaxe-rx6000.exe", "new"),
    ("shader-replace-rx6000/a.dxil", "new"),
    ("shader-replace-rx6000/deep/b.dxil", "new"),
];

/// An install with version 2 of the package.
fn with_older(name: &str) -> Test {
    let test = place(name);
    test.file("jaxe/bin/jaxe-rx6000.exe", "old");
    test.file("jaxe/bin/jaxe-rx6000.ver", "2");
    test.file("jaxe/bin/shader-replace-rx6000/old.dxil", "old");
    test
}

fn read(test: &Test, name: &str) -> Option<String> {
    fs::read_to_string(test.install.bin().join(name)).ok()
}

#[test]
fn the_rx_6000_engine_takes_the_place_of_an_older_one() {
    let test = with_older("start-package");
    let (url, sha) = package(&test, &PACKAGE);
    fetch(&test.install, &Script::default(), &[&url], &sha).unwrap();
    assert_eq!(read(&test, "jaxe-rx6000.exe").unwrap(), "new");
    assert_eq!(read(&test, "jaxe-rx6000.ver").unwrap(), "3");
    // Shaders of the two versions must not mix.
    let shaders = test.install.bin().join("shader-replace-rx6000");
    assert_eq!(in_folder(&shaders), ["a.dxil", "deep"]);
    assert_eq!(in_folder(&test.install.root), ["bin", "jaxe.ini"]);
}

#[test]
fn repair_uses_only_a_verified_bundled_package_without_the_network() {
    let test = with_older("start-package-offline");
    let (_, sha) = package(&test, &PACKAGE);
    let bundle = test.install.bin().join("BUNT-RX6000.zip");
    fs::copy(test.dir().join("package.zip"), bundle).unwrap();
    let ui = Script::default();
    assert!(fetch(&test.install, &ui, &[], &"0".repeat(64)).is_err());
    assert_eq!(read(&test, "jaxe-rx6000.ver").unwrap(), "2");
    fetch(&test.install, &ui, &[], &sha).unwrap();
    assert_eq!(read(&test, "jaxe-rx6000.ver").unwrap(), "3");
    assert_eq!(read(&test, "shader-replace-rx6000/a.dxil").unwrap(), "new");
}

#[test]
fn a_wrong_or_incomplete_package_changes_nothing() {
    let test = with_older("start-package-wrong");
    let (url, sha) = package(&test, &PACKAGE[1..]);
    let ui = Script::default();
    assert!(fetch(&test.install, &ui, &[&url], &sha).is_err());
    assert!(fetch(&test.install, &ui, &[&url], &"0".repeat(64)).is_err());
    let (url, sha) = package(&test, &PACKAGE[..1]);
    assert!(fetch(&test.install, &ui, &[&url], &sha).is_err());
    assert_eq!(read(&test, "jaxe-rx6000.exe").unwrap(), "old");
    assert_eq!(read(&test, "jaxe-rx6000.ver").unwrap(), "2");
    let shaders = test.install.bin().join("shader-replace-rx6000");
    assert_eq!(in_folder(&shaders), ["old.dxil"]);
    assert_eq!(in_folder(&test.install.root), ["bin", "jaxe.ini"]);
}

#[test]
fn a_package_that_stops_half_way_counts_as_missing_and_keeps_the_older_shaders() {
    let test = with_older("start-package-half");
    // A folder in the engine's place, which a file cannot replace.
    let engine = test.install.rx6000_engine();
    fs::remove_file(&engine).unwrap();
    test.file("jaxe/bin/jaxe-rx6000.exe/x", "");
    let (url, sha) = package(&test, &PACKAGE);
    assert!(fetch(&test.install, &Script::default(), &[&url], &sha).is_err());
    assert_eq!(read(&test, "jaxe-rx6000.ver"), None);
    let shaders = test.install.bin().join("shader-replace-rx6000");
    assert_eq!(in_folder(&shaders), ["old.dxil"]);
}

fn look(test: &Test, ui: &Script, upscaler: &str) -> recovery::Recovery {
    let mut settings = test.settings();
    settings.set("Upscaler", upscaler);
    let hash = "A".repeat(64);
    let engine = test.install.engine();
    recovery::look(
        &test.ctx,
        ui,
        &settings,
        &Default::default(),
        &engine,
        &hash,
    )
    .unwrap()
}

/// A log with a full picture, and one of a start that only came to the device.
fn logs() -> (String, &'static str) {
    let frame =
        |n| format!("2026-01-01T10:00:0{n}Z  INFO jaxe_gpu::host: 60.0 fps, x, 2000 draws/frame\n");
    let world = "2026-01-01T10:00:09Z  INFO jaxe_hle::benchfly: play world confirmed\n";
    (
        (0..3).map(frame).collect::<String>() + world,
        "jaxe_gpu::session: boot stage=device elapsed_ms=9\n",
    )
}

#[test]
fn settings_that_worked_are_offered_once_after_a_failure() {
    let test = place("start-recovery");
    let before = test.settings();
    let (worked, failed) = logs();
    look(&test, &Script::default(), "FSR").complete(Proof::default(), &worked, Some(0));
    look(&test, &Script::default(), "Off").complete(Proof::default(), failed, Some(1));
    let ui = Script::answering(&[None]);
    assert_eq!(look(&test, &ui, "Off").retry, None);
    assert_eq!(ui.told().len(), 1);
    // Used up, though the player said no.
    assert_eq!(look(&test, &Script::default(), "Off").retry, None);

    look(&test, &Script::default(), "Off").complete(Proof::default(), failed, Some(1));
    let retry = look(&test, &Script::answering(&[Some(0)]), "Off")
        .retry
        .unwrap();
    // A loading screen draws as much: what never came into the world is not kept as settings that worked.
    let loading: String = worked
        .lines()
        .take(3)
        .map(|line| format!("{line}\n"))
        .collect();
    look(&test, &Script::default(), "XeSS").complete(Proof::default(), &loading, Some(0));
    look(&test, &Script::default(), "Off").complete(Proof::default(), failed, Some(1));
    let after = look(&test, &Script::answering(&[Some(0)]), "Off")
        .retry
        .unwrap();
    assert_eq!(after.get("Upscaler"), "FSR");
    assert_eq!(retry.get("Upscaler"), "FSR");
    assert_eq!(test.settings().get("Upscaler"), before.get("Upscaler"));
}

/// The last words of a session on a card that hung, after it was played.
fn hung() -> String {
    logs().0
        + "2026-01-01T10:00:10Z ERROR jaxe_gpu::host: queue failed; device removed: GPU hung (0x887A0006); guard: 0\n"
}

#[test]
fn a_hang_offers_one_calm_start_without_the_trials() {
    let test = place("start-recovery-hang");
    let set = |extra: &str| {
        let picks = [
            ("FrameRate", "60"),
            ("FrameGen", "FSR 2x"),
            ("AmdNrFgMode", "FSR 2x"),
            ("Extra", extra),
        ];
        test.ctx.change(&picks).unwrap();
    };
    let hang = |log: &str, code| {
        look(&test, &Script::default(), "FSR").complete(Proof::default(), log, Some(code));
    };
    let next = || {
        let ui = Script::answering(&[Some(0)]);
        (look(&test, &ui, "FSR").retry, ui.told().len())
    };
    set("JAXE_DS_TRIGGERS=0; jaxe_rdna4 = all;JAXE_NATIVE_RENDER=workers-callbacks;JAXE_LOG=debug");
    hang(&hung(), 1);
    let (calm, asked) = next();
    let calm = calm.unwrap();
    let said =
        ["FrameRate", "FrameGen", "AmdNrFgMode", "Extra", "Upscaler"].map(|key| calm.get(key));
    assert_eq!(
        said,
        [
            "30",
            "Off",
            "Off",
            "JAXE_DS_TRIGGERS=0;JAXE_LOG=debug",
            "FSR"
        ]
    );
    assert_eq!((asked, test.settings().get("FrameRate")), (1, "60"));
    // Used up.
    assert_eq!(next(), (None, 0));

    // What the process says of a hang without the log's own line counts too.
    hang(
        "jaxe: host GPU failure: a fence; device removed: 0x887A0006\r\n",
        1,
    );
    assert!(next().0.is_some());
    // No hang of the card, or no failure.
    for (log, code) in [
        (hung(), 0),
        (hung().replace("0x887A0006", "0x887A0005"), 1),
        (
            "a mod: device removed: GPU hung (0x887A0006)\n".to_owned(),
            1,
        ),
    ] {
        hang(&log, code);
        assert_eq!(next(), (None, 0), "{log}");
    }
    for extra in [
        "JAXE_GPU_RECOVERY=0",
        "JAXE_FRAME_RATE=90",
        "JAXE_XESS_FG=2",
    ] {
        set(extra);
        hang(&hung(), 1);
        assert_eq!(next(), (None, 0), "{extra}");
    }
    // Nothing is left to calm, but for a trial.
    let slow = [
        ("FrameRate", "30"),
        ("FrameGen", "Off"),
        ("AmdNrFgMode", "Off"),
    ];
    for (extra, asks) in [("", 0), ("JAXE_RDNA4=0", 0), ("JAXE_RDNA4=all", 1)] {
        set(extra);
        test.ctx.change(&slow).unwrap();
        hang(&hung(), 1);
        assert_eq!(next().1, asks, "{extra}");
    }
}

/// Somebody may have turned it off because of a hang.
#[test]
fn a_calm_start_keeps_off_what_the_player_turned_off() {
    let test = place("start-recovery-off");
    recorder(&test, 0);
    let small = card("AMD Radeon RX 9060 XT", Gen::Rdna4, 8);
    for (extra, name, value) in [
        ("JAXE_RDNA4=0", "JAXE_RDNA4", "0"),
        ("JAXE_RDNA4=Off", "JAXE_RDNA4", "Off"),
        ("JAXE_RDNA4=tiles", "JAXE_RDNA4", "tiles"),
        ("JAXE_RDNA4=tiles, dxc,mips", "JAXE_RDNA4", "tiles,mips"),
        ("JAXE_RDNA4=dxc", "JAXE_RDNA4", "0"),
        // The engine turns every part off for a name it does not know.
        ("JAXE_RDNA4=tiles,none", "JAXE_RDNA4", "tiles,none"),
        ("JAXE_RDNA4=tiles,,dxc", "JAXE_RDNA4", "tiles,,dxc"),
        (
            "JAXE_RDNA4=all",
            "JAXE_RDNA4",
            "tiles,probe,limit,mips,prebuild",
        ),
        (
            "JAXE_RDNA4=tiles,all",
            "JAXE_RDNA4",
            "tiles,probe,limit,mips,prebuild",
        ),
        ("JAXE_ALIAS_SHARE=0", "JAXE_ALIAS_SHARE", "0"),
        ("JAXE_NATIVE_RENDER=1", "JAXE_NATIVE_RENDER", "0"),
        ("JAXE_FOG_DEFAULT=100", "JAXE_FOG_DEFAULT", "title"),
    ] {
        let changes = [("FrameRate", "60"), ("Extra", extra)];
        test.ctx.change(&changes).unwrap();
        look(&test, &Script::default(), "FSR").complete(Proof::default(), &hung(), Some(1));
        let calm = look(&test, &Script::answering(&[Some(0)]), "FSR").retry;
        let sent = switches(&test, &small, calm.unwrap().get("Extra"));
        assert_eq!(sent[name], value, "{extra}");
    }
}

#[test]
#[cfg(unix)]
fn settings_are_not_offered_when_the_offer_cannot_be_used_up() {
    use std::os::unix::fs::PermissionsExt;
    let test = place("start-recovery-readonly");
    let (worked, failed) = logs();
    look(&test, &Script::default(), "FSR").complete(Proof::default(), &worked, Some(0));
    look(&test, &Script::default(), "Off").complete(Proof::default(), failed, Some(1));
    let dir = test.install.logs().join("launcher");
    let allow = |mode| fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    let found = look(&test, &Script::default(), "Off");
    allow(0o755);
    assert_eq!(found.retry, None);
}

#[test]
fn resuming_without_a_usable_file_says_so() {
    let test = place("start-recipe-none");
    let restore = || {
        let error = super::recipe::restore(&test.ctx, &test.settings(), &Default::default());
        let Err(Stop::Failed(lines)) = error else {
            panic!("it was resumed")
        };
        lines[0].english()
    };
    let none = restore();
    let long = "x".repeat(70_000);
    for content in ["", "{", "\u{0}\u{1}", &long] {
        test.file("jaxe/logs/launcher/last-play.json", content);
        assert_eq!(restore(), none, "{:.9}", content);
    }
    for content in [
        "[]",
        "{}",
        "7",
        r#"{"Version":1,"Identity":"x","Values":[]}"#,
    ] {
        test.file("jaxe/logs/launcher/last-play.json", content);
        assert_ne!(restore(), none, "{content}");
    }
}

#[test]
fn a_history_that_is_no_table_does_not_stop_a_start() {
    let test = place("start-history-odd");
    let log = test.install.logs().join("run-20260101-100000.log.err");
    let table = "jaxe/logs/launcher/play-history.csv";
    for content in ["", "\u{0}", "Run\r\n\"2026", "a,b\r\n1,2,3\r\n"] {
        test.file(table, content);
        super::history::began(&test.install, &log, "started", &plan());
        super::history::ended(&test.install, &log, Some(0), None);
        let now = fs::read_to_string(test.dir().join(table)).unwrap();
        assert!(
            now.contains("\"20260101-100000\",\"exited\",\"0\""),
            "{now}"
        );
    }
    // A folder in its place.
    fs::remove_file(test.dir().join(table)).unwrap();
    fs::create_dir_all(test.dir().join(table)).unwrap();
    super::history::began(&test.install, &log, "started", &plan());
}

#[test]
fn a_game_without_a_title_id_gets_no_files_in_the_folder_of_all_games() {
    let test = place("start-no-id");
    let data = test.dir().join("local/jaxe/data");
    let start = |how: How, answers: &[Option<usize>]| {
        let mut basis = basis(&test, test.settings());
        basis.title.id.clear();
        let ui = Script::answering(answers);
        let launch = basis.launch(&test.ctx, &ui, &how, plan()).unwrap().unwrap();
        assert_eq!(in_folder(&data), ["AB12"]);
        assert_eq!(launch.plan.game, plan().game);
    };
    start(How::new(Run::Play), &[]);
    let how = How {
        review: true,
        ..How::new(Run::Play)
    };
    start(how.clone(), &[Some(0)]);
    start(
        How {
            replay: true,
            ..how
        },
        &[Some(0)],
    );
    assert_eq!(fs::read_to_string(test.dir().join(SETTINGS)).unwrap(), FILE);
}

#[test]
fn story_quicksave_uses_the_deployed_menu_instead_of_the_requested_one() {
    let test = place("story");
    test.file("jaxe/mods/quicksave.dll", "story");
    test.change(&[("Mods", "On"), ("ModMenu", "On"), ("Multiplayer", "Off")])
        .unwrap();
    for deployed in [false, true] {
        let mut basis = basis(&test, test.settings());
        basis.addons.vise_wanted = true;
        basis.addons.menus.vise = deployed;
        let launch = basis
            .launch(&test.ctx, &Script::default(), &How::new(Run::Play), plan())
            .unwrap()
            .unwrap();
        assert_eq!(
            launch.env.text("JAXE_QUICKSAVE"),
            if deployed { "" } else { "1" }
        );
    }
}

#[test]
fn settings_log_names_only_deployed_mods_with_numeric_versions() {
    let test = place("deployed");
    let ui = Script::default();
    test.file("jaxe/addons/AddPandaMart/files/mods/legacy.asi", "phone");
    test.change(&[
        ("Mods", "On"),
        ("AddPandaMart", "On"),
        ("AddAutoUpdate", "Off"),
        ("ModMenu", "Off"),
    ])
    .unwrap();
    let live = test.install.root.join("mods/legacy.asi");
    for (tag, on, log) in [
        ("v7.1", true, true),
        ("v7.1", false, false),
        ("v8\r\nprivate", true, false),
        ("1234567", true, false),
    ] {
        test.file("jaxe/addons/AddPandaMart/version.txt", tag);
        let mut settings = test.settings();
        settings.set("AddPandaMart", if on { "On" } else { "Off" });
        let mut basis = basis(&test, settings.clone());
        basis.addons = crate::addons::prepare_offline(&test.install.root, &ui, &settings).unwrap();
        assert_eq!(live.exists(), on);
        let launch = basis
            .launch(&test.ctx, &ui, &How::new(Run::Play), plan())
            .unwrap()
            .unwrap();
        let notes = fs::read_to_string(
            test.install
                .logs()
                .join(format!("settings-{}.txt", launch.stamp)),
        )
        .unwrap();
        assert_eq!(notes.contains("deployed mod: PandaMart v7.1"), log);
        assert_eq!(notes.contains("deployed mod:"), log);
        assert!(!notes.contains("private"));
    }
}
