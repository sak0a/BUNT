//! What a start gives the engine and writes for it.

use regex::Regex;
use serde_json::Value;

use super::*;
use crate::addons::Prepared;
use crate::files;
use crate::launch::policy::LIGHTING;
use crate::launch::{Menus, Plan};
use crate::saves::tests::slot;
use crate::settings::DX12;
use crate::start::run::{Basis, How};
use crate::start::{irradiance, recovery};
use crate::title::Title;
use crate::ui::{Console, Script, Ui};

#[test]
fn the_irradiance_test_starts_with_the_known_switches() {
    let mut plan = Plan {
        env: [
            ("JAXE_SHADER_REPLACE", "x"),
            ("JAXE_LIGHTING_TAA", "1"),
            ("JAXE_SMART_TRIM", "1"),
            ("JAXE_RT_FAST_TRACE", "1"),
            ("JAXE_OTHER", "kept"),
            ("JAXE_UPSCALER", "fsr"),
        ]
        .into_iter()
        .collect(),
        game: [
            ("frame_rate", "60"),
            ("local_shadow_quality", "low"),
            ("fov_scale", "1.1"),
        ]
        .into_iter()
        .collect(),
        summary: "High, 60 fps, FSR 4".to_owned(),
        ..Plan::default()
    };
    irradiance::apply(&mut plan);
    let all = [
        ("env", pairs(plan.env.iter())),
        ("game", pairs(plan.game.iter())),
        ("summary", plan.summary.into()),
    ];
    testing::known_values(
        "start-irradiance",
        &[],
        all.map(|(name, value)| (name.to_owned(), value)),
    );
}

/// A start with a plan made up here. `{at}` stands for the folder that holds the install and the game.
struct Given {
    settings: &'static [(&'static str, &'static str)],
    run: Run,
    env: &'static [(&'static str, &'static str)],
    game: &'static [(&'static str, &'static str)],
    cmd: &'static [&'static str],
    options: fn(&mut Options),
    change: fn(&mut Plan),
    old: bool,
    input: bool,
    /// The player picked something in F10 since the last start.
    f10: bool,
}

impl Default for Given {
    fn default() -> Self {
        Self {
            settings: &[],
            run: Run::Play,
            env: &[],
            game: &[
                ("frame_gen", "off"),
                ("frame_rate", "60"),
                ("lens_flare_intensity", "0.5"),
            ],
            cmd: &["--gpu", "--window", "1920x1080"],
            options: |_| {},
            change: |_| {},
            old: false,
            input: false,
            f10: false,
        }
    }
}

const BENCH: Run = Run::Bench { custom: false };
const RADV: &[(&str, &str)] = &[("GraphicsDriver", "RADV (Experimental)")];

fn starts() -> Vec<Given> {
    let play = Given::default;
    let without_window = |options: &mut Options| options.no_gui = true;
    vec![
        play(),
        Given {
            options: without_window,
            env: &[
                ("JAXE_LOG", "info"),
                ("JAXE_FRAME_RATE", "60"),
                ("JAXE_EMPTY", ""),
            ],
            ..play()
        },
        Given {
            settings: &[
                ("Intro", "Skip"),
                ("Extra", "JAXE_SHADER_REPLACE={at}/own; JAXE_LOG=debug"),
            ],
            env: &[("JAXE_SHADER_REPLACE", "{at}/own"), ("JAXE_LOG", "debug")],
            game: &[
                ("frame_gen", "fsr 3.1 2x"),
                ("reflection_quality", "★ high"),
            ],
            change: |plan| {
                plan.env.set("JAXE_FRAME_GENERATOR", "fsr");
                plan.env.set("JAXE_FRAME_GENERATION", "2x");
            },
            ..play()
        },
        Given {
            settings: &[("Extra", "JAXE_DATA_DIR={at}/own")],
            env: &[
                ("JAXE_DATA_DIR", "{at}/own"),
                ("JAXE_CACHE_DIR", "{at}/own cache"),
            ],
            ..play()
        },
        Given {
            settings: &[("DebugMode", "On")],
            env: &[
                ("JAXE_CULL_TRACE", "{at}/mine.bin"),
                ("JAXE_LINES", "a\r\nb"),
            ],
            change: |plan| plan.release = "2026.01.02.3".to_owned(),
            ..play()
        },
        Given {
            settings: &[("CrashData", "On")],
            env: &[
                ("JAXE_ULTRAWIDE", "auto"),
                ("JAXE_INPUT_SCRIPT", "{at}/keys.txt"),
            ],
            change: |plan| plan.capture_once = true,
            ..play()
        },
        Given {
            old: true,
            env: &[("JAXE_SHADER_REPLACE", "{at}/jaxe/bin/shader-replace-rx6000")],
            ..play()
        },
        Given {
            run: BENCH,
            settings: &[("Intro", "Skip")],
            env: &[
                ("JAXE_DATA_DIR", "{at}/bench/data"),
                ("JAXE_DRIVE_DIR", "{at}/bench"),
            ],
            ..play()
        },
        // Another launcher can save a driver that is not offered here.
        Given {
            settings: RADV,
            ..play()
        },
        Given {
            settings: RADV,
            options: without_window,
            ..play()
        },
        Given {
            settings: RADV,
            run: BENCH,
            env: &[
                ("JAXE_DATA_DIR", "{at}/bench/data"),
                ("JAXE_DRIVE_DIR", "{at}/bench"),
            ],
            ..play()
        },
        Given {
            run: BENCH,
            env: &[
                ("JAXE_DATA_DIR", "{at}/bench/data"),
                ("JAXE_DRIVE_DIR", "{at}/bench"),
            ],
            game: PRESET,
            f10: true,
            ..play()
        },
        Given {
            game: PRESET,
            f10: true,
            ..play()
        },
        Given {
            run: Run::Tune,
            input: true,
            settings: &[("Intro", "Skip")],
            env: &[
                ("JAXE_STARTUP_PROFILE", "old"),
                ("JAXE_SAVE_IDENTITIES", "old"),
            ],
            game: &[("frame_gen", "off"), ("reflection_quality", "low")],
            ..play()
        },
        Given {
            options: |options| {
                options.no_gui = true;
                options.irradiance_limit = true;
            },
            env: &[("JAXE_SHADER_REPLACE", "old")],
            change: |plan| plan.summary = "High, 60 fps".to_owned(),
            ..play()
        },
    ]
}

/// The game's settings before a start.
const OWN: &str = "[a]\r\nkept = 1\r\nfov_scale = 1.1\r\n";

/// What the launcher asks for, what it had written, and what is there since the player looked at F10.
const PRESET: &[(&str, &str)] = &[
    ("screen_lighting", "off"),
    ("reflection_quality", "low"),
    ("lens_flare_intensity", "0.5"),
    ("bvh_quality", "default"),
    ("local_shadow_quality", "medium"),
];
const WROTE: &str = "screen_lighting=off\r\npick_D_screen_lighting=Profile\r\nreflection_quality=low\r\n\
    pick_D_reflection_quality=Profile\r\nlens_flare_intensity=0.5\r\npick_D_lens_flare_intensity=Profile\r\n\
    bvh_quality=default\r\nlocal_shadow_quality=medium\r\n";
const F10: &str = "[a]\r\nkept = 1\r\nscreen_lighting = high\r\nreflection_quality = ultra\r\n\
    lens_flare_intensity = 0.9\r\nbvh_quality = ultra\r\nlocal_shadow_quality = ultra\r\n";

/// Without what is another one each time: the folder, the times and the log's own time.
fn plain(text: &str, place: &Place) -> String {
    let stamp = Regex::new(r"[0-9]{8}-[0-9]{6}").unwrap();
    let time = Regex::new(r"startedUtc=\S+").unwrap();
    let text = text.replace(place.dir.path().to_str().unwrap(), "{at}");
    let text = stamp.replace_all(&text, "{stamp}").into_owned();
    time.replace_all(&text, "startedUtc=").into_owned()
}

#[test]
fn the_engine_gets_the_known_environment_and_arguments() {
    let mut all = vec![];
    for (n, start) in starts().into_iter().enumerate() {
        let place = &Place::new(&format!("start-start-{n}"));
        {
            place.file("jaxe/bin/jaxe-rx6000.exe", "older");
            place.file("jaxe/bin/shader-replace-rx6000/test.dxil", "shader");
            place.file("jaxe/bin/jaxe-rx6000.ver", "2\r\n");
            place.file(
                "local/jaxe/data/AB12/settings.ini",
                if start.f10 { F10 } else { OWN },
            );
            if start.f10 {
                place.file("local/jaxe/data/AB12/launcher-wrote.ini", WROTE);
            }
            place.file("own/AB12/settings.ini", "before");
            place.file("jaxe/bin/radv/jaxe.exe", "with another driver");
            let ini = start
                .settings
                .iter()
                .filter(|(key, _)| *key == "GraphicsDriver");
            let ini: String = ini
                .map(|(key, value)| format!("{key}={value}\r\n"))
                .collect();
            place.file("jaxe/jaxe.ini", &ini);
            for name in LIGHTING {
                place.file(&format!("jaxe/bin/shader-replace/{name}.compute.dxil"), "");
            }
        }
        let mut options = Options::default();
        (start.options)(&mut options);
        let filled =
            |place: &Place, text: &str| text.replace("{at}", place.dir.path().to_str().unwrap());
        let made = |place: &Place| {
            let ctx = place.ctx(options.clone());
            let mut settings = at_game(place, &[]);
            for (key, value) in start.settings {
                settings.set(key, &filled(place, value));
            }
            let mut plan = Plan {
                env: start
                    .env
                    .iter()
                    .map(|(k, v)| (*k, filled(place, v)))
                    .collect(),
                game: start.game.iter().copied().collect(),
                cmd: start.cmd.iter().map(|&word| word.to_owned()).collect(),
                summary: "Balanced, FSR 4".to_owned(),
                cpu_policy: "auto".to_owned(),
                ..Plan::default()
            };
            (start.change)(&mut plan);
            let engine = match start.old {
                true => ctx.install.rx6000_engine(),
                false => ctx.install.engine(),
            };
            (ctx, settings, plan, engine)
        };

        let (ctx, settings, plan, engine) = made(place);
        if start.run.is_bench() {
            let account: PathBuf = saves::account(&ctx).split('\\').collect();
            slot(
                &place.at("jaxe/bench/save").join(account),
                "SARC0015",
                4,
                "bench",
            );
        }
        let hash = files::sha256(&engine).unwrap();
        // As `Basis::new`: an ordinary Play from the window remembers what worked.
        let recovery = (start.run == Run::Play && !options.no_gui && !start.old)
            .then(|| {
                recovery::look(
                    &ctx,
                    &Script::default(),
                    &settings,
                    &ctx.machine.get(),
                    &engine,
                    &hash,
                )
            })
            .flatten();
        let basis = Basis {
            dir: place.at("game"),
            title: Title {
                exe: "Game.exe".to_owned(),
                id: "AB12".to_owned(),
            },
            settings: settings.clone(),
            hardware: Hardware::clone(&ctx.machine.get()),
            addons: Prepared {
                menus: Menus {
                    vise: false,
                    kerosene: false,
                },
                vise_wanted: false,
                deployed_mods: vec![],
            },
            engine_hash: hash,
            engine,
            recovery,
            unsaved: vec![],
        };
        let how = How {
            input: start.input.then(|| place.at("jaxe/tune.txt")),
            ..How::new(start.run)
        };
        let ui = Script::default();
        let shown: &dyn Ui = if options.no_gui { &Console } else { &ui };
        let launch = basis.launch(&ctx, shown, &how, plan).unwrap().unwrap();
        let driver = ctx.settings().get("GraphicsDriver").to_owned();
        let (run, told) = (start.run, ui.told());
        // The engine is never the one in `bin/radv`. The player hears once that it runs with DX12.
        let is_radv = start.settings == RADV;
        let hears = is_radv && run == Run::Play && !options.no_gui;
        assert_eq!(
            told.iter().filter(|text| text.contains("DX12")).count(),
            usize::from(hears),
            "case {n}: {told:?}"
        );
        assert_eq!(
            driver.starts_with("DX12"),
            hears || !is_radv,
            "case {n}: {driver}"
        );

        let plain = |text: &str| plain(text, place).replace('\\', "/");
        // An empty variable is one that is not set.
        let env = launch.env.iter().filter(|(_, value)| !value.is_empty());
        let env: Vec<_> = env
            .map(|(name, value)| format!("{name}={}", plain(value)))
            .collect();
        let arguments: Vec<_> = launch.arguments.iter().map(|word| plain(word)).collect();
        let logs = fs::read_dir(place.at("jaxe/logs"))
            .unwrap()
            .map(|e| e.unwrap().path());
        let notes = logs.filter(|p| p.extension().is_some_and(|e| e == "txt"));
        let notes = notes
            .map(|file| plain(&text(&file).unwrap()))
            .next()
            .unwrap();
        let mut add = |name: &str, value: Value| all.push((format!("{n} {name}"), value));
        add(
            "is",
            format!("{run:?} {:?} {:?}", start.settings, start.env).into(),
        );
        add("told", told.into());
        add("env", env.into());
        add("arguments", arguments.into());
        add("engine", plain(launch.engine.to_str().unwrap()).into());
        add("log", plain(launch.log.to_str().unwrap()).into());
        add("notes", notes.lines().collect());
        for file in [
            "local/jaxe/data/AB12/settings.ini",
            "local/jaxe/data/AB12/launcher-wrote.ini",
            "local/jaxe/data/AB12/settings-recovery.ini",
            "own/AB12/settings.ini",
            "bench/data/AB12/settings.ini",
            "bench/data/AB12/launcher-wrote.ini",
        ] {
            let left = text(&place.at(file));
            add(
                file,
                left.map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
                    .into(),
            );
        }
        // A lap has its own settings. Those of F10 are taken over by a Play alone.
        if start.f10 {
            let lap = run.is_bench();
            let file = place
                .at(if lap { "bench/data" } else { "local/jaxe/data" })
                .join("AB12/settings.ini");
            let written = text(&file).unwrap();
            for ((key, preset), line) in PRESET.iter().zip(F10.lines().skip(2)) {
                let expected = if lap {
                    format!("{key} = {preset}")
                } else {
                    line.to_owned()
                };
                assert!(
                    written.lines().any(|line| line == expected),
                    "case {n}: {expected} in {written}"
                );
            }
        }
    }
    testing::known_values("start-engine-gets", &[], all);
}

/// `-Rx6700Test` plays with a few settings of its own. What the notice about RADV saves are the player's.
#[test]
fn a_test_run_saves_dx12_for_a_radv_choice_and_none_of_its_own_settings() {
    let kept = [
        ("GraphicsDriver", "RADV (Experimental)"),
        ("Engine", "Newest"),
        ("Profile", "High end"),
        ("ModMenu", "Off"),
        ("StreamBudget", "9000 MB"),
    ];
    let place = Place::new("start-radv-test");
    let options = Options {
        rx6700_test: true,
        ..Options::default()
    };
    let ctx = place.ctx(options);
    ctx.change(&kept).unwrap();
    let before = ctx.settings();
    let engine = ctx.install.engine();
    // As `Basis::new` leaves them.
    let mut settings = before.clone();
    for (key, value) in [
        ("Engine", "Auto"),
        ("Profile", "RX 6000"),
        ("ModMenu", "On"),
        ("StreamBudget", "Auto"),
    ] {
        settings.set(key, value);
    }
    let basis = Basis {
        dir: place.at("game"),
        title: Title {
            exe: "Game.exe".to_owned(),
            id: "AB12".to_owned(),
        },
        settings,
        hardware: Hardware::clone(&ctx.machine.get()),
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
    };
    let ui = Script::default();
    basis
        .launch(&ctx, &ui, &How::new(Run::Play), Plan::default())
        .unwrap()
        .unwrap();

    let mut expected = before.clone();
    expected.set("GraphicsDriver", DX12);
    assert_eq!(ctx.settings(), expected);
    assert!(ui.told().iter().any(|text| text.contains("DX12")));
}
