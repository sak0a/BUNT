//! The files that remember the last starts: recovery, the last Play's settings and the history.

use serde_json::{Value, json};

use super::*;
use crate::files;
use crate::launch::Plan;
use crate::start::recovery::Proof;
use crate::start::{history, recipe, recovery};
use crate::ui::{Script, Stop};

const BOOT: &str =
    "2026-01-01T10:00:00.1Z  INFO bunt_gpu::session: boot stage=device elapsed_ms=1200\n";

/// The engine saw the player in the world.
const WORLD: &str = "2026-01-01T10:00:00.4Z  INFO bunt_hle::benchfly: play world confirmed\n";

/// What the engine says at its end when the card hung.
const HANG: &str = "2026-01-01T10:00:09Z ERROR bunt_gpu::host: queue failed; device removed: GPU hung (0x887A0006); guard: 0\n";

/// A log of a player in the world, with a full picture drawn at so many different times.
fn drew(times: usize) -> String {
    let line = |n| {
        format!(
            "2026-01-01T10:00:0{n}.5Z  INFO bunt_gpu::host: 61.5 fps, 16.2 ms, x, 2100 draws/frame\n"
        )
    };
    BOOT.to_owned() + WORLD + &(0..times).map(line).collect::<String>()
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The only file of this kind, which is the one of these settings.
fn play_file(place: &Place) -> Option<PathBuf> {
    let logs = fs::read_dir(place.at("bunt/logs/launcher")).ok()?;
    let mut found = logs.map(|e| e.unwrap().path()).filter(|path| {
        let name = path.file_name().unwrap().to_str().unwrap();
        name.starts_with("play-") && name.ends_with(".json")
    });
    let first = found.next();
    assert_eq!(found.next(), None);
    first
}

#[test]
fn a_failed_start_is_offered_the_known_settings() {
    let good = [("Upscaler", "FSR"), ("UpscaleQuality", "Quality")];
    let bad = [("Upscaler", "Off"), ("UpscaleQuality", "Native")];
    // The file before, the run's settings, its log and its exit code.
    let picks = |place: &Place, changes: &[(&str, &str)]| -> Value {
        let ctx = place.ctx(Options::default());
        let (settings, engine) = (at_game(place, changes), ctx.install.engine());
        let hash = files::sha256(&engine).unwrap();
        let hw = ctx.machine.get();
        let found =
            recovery::look(&ctx, &Script::default(), &settings, &hw, &engine, &hash).unwrap();
        found.complete(Proof::default(), &drew(3), Some(0));
        let path = play_file(place).unwrap();
        let picks = read_json(&path).unwrap()["Good"].clone();
        fs::remove_file(path).unwrap();
        picks
    };
    let some = Place::new("start-recovery-picks");
    let (works, fails) = (picks(&some, &good), picks(&some, &bad));
    let mut foreign = works.clone();
    foreign["Upscaler"] = "Odd".into();
    let mut short = works.clone();
    short.as_object_mut().unwrap().remove("Window");
    let long = "x".repeat(17_000);
    // The card hung so many seconds ago.
    let hang = |good: &Value, failed: &Value, ago: i64| {
        let now = std::time::UNIX_EPOCH
            .elapsed()
            .unwrap()
            .as_secs()
            .cast_signed();
        Some(json!({ "Good": good, "Failed": failed, "HangUtc": now - ago }).to_string())
    };
    let befores = [
        None,
        Some(json!({ "Good": works, "Failed": null }).to_string()),
        Some(json!({ "Good": works, "Failed": fails }).to_string()),
        Some(json!({ "Good": fails, "Failed": fails }).to_string()),
        Some(json!({ "Good": works, "Failed": works }).to_string()),
        Some(json!({ "Good": foreign, "Failed": fails }).to_string()),
        Some(json!({ "Good": short, "Failed": fails }).to_string()),
        Some(json!({ "Good": null, "Failed": null }).to_string()),
        Some(json!({ "Good": works, "Failed": fails, "x": long }).to_string()),
        Some("{ \"Good\": {".to_owned()),
        Some(String::new()),
        hang(&works, &fails, 100),
        hang(&works, &works, 100),
        hang(&foreign, &fails, 100),
        hang(&works, &fails, 90_000),
        hang(&works, &fails, -900),
        Some(json!({ "Good": works, "Failed": fails, "HangUtc": "today" }).to_string()),
    ];
    let runs = [
        (drew(3), Some(0)),
        (drew(3), Some(-1_073_741_819)),
        (drew(2), Some(1)),
        (BOOT.to_owned(), Some(1)),
        (BOOT.to_owned(), Some(0)),
        (BOOT.to_owned(), None),
        ("nothing".to_owned(), Some(1)),
        (drew(1).repeat(4), Some(1)),
        (drew(4).replace("2100", "1499"), Some(1)),
        // A loading screen draws as much as the world.
        (drew(3).replace(WORLD, ""), Some(0)),
        (drew(3).replace(WORLD, ""), Some(1)),
        (drew(3).replace("confirmed\n", "confirmed\r\n"), Some(0)),
        (drew(3).replace("confirmed", "confirmed soon"), Some(0)),
        (drew(3).replace("bunt_hle::benchfly", "bunt_hle"), Some(0)),
        (BOOT.to_owned() + WORLD, Some(1)),
        (drew(3) + HANG, Some(1)),
        (drew(3) + HANG, Some(0)),
    ];
    let mut all = vec![];
    let mut offered = 0;
    for (n, before) in befores.iter().enumerate() {
        for (m, (log, code)) in runs.iter().enumerate() {
            // The rest of the choices says the same for every file.
            if n > 2 && m > 3 {
                continue;
            }
            let place = Place::new(&format!("start-recovery-{n}-{m}"));
            let ctx = place.ctx(Options::default());
            let settings = at_game(&place, &bad);
            let (engine, hw) = (ctx.install.engine(), ctx.machine.get());
            let hash = files::sha256(&engine).unwrap();
            let look = |ui: &Script| {
                recovery::look(&ctx, ui, &settings, &hw, &engine, &hash).expect("an ordinary Play")
            };
            // The name of the file has all that it belongs to.
            look(&Script::default()).complete(Proof::default(), &drew(3), Some(0));
            let path = play_file(&place).unwrap();
            match before {
                Some(text) => fs::write(&path, text).unwrap(),
                None => fs::remove_file(&path).unwrap(),
            }
            let ui = Script::answering(&[Some(0)]);
            let found = look(&ui);
            let retry = found.retry.as_ref().map(|now| changed(&settings, now));
            found.complete(Proof::default(), log, *code);
            // As a launch after it.
            look(&Script::answering(&[Some(0)]));
            offered += ui.told().len();
            let mut left = read_json(&path).unwrap_or_default();
            if let Some(time) = left.get_mut("HangUtc").filter(|time| time.is_i64()) {
                *time = "now".into();
            }
            // Only what tells the two apart: the files have every choice.
            for side in ["Good", "Failed"] {
                if let Some(upscaler) = left.pointer(&format!("/{side}/Upscaler")).cloned() {
                    left[side] = upscaler;
                }
            }
            all.push((
                format!("file {n}, run {m}"),
                json!({ "asks": ui.told(), "retries with": retry, "leaves": left }),
            ));
        }
    }
    // After a failed start, and four times each after a hang with the same settings.
    assert_eq!(offered, runs.len() + 2 * 4);
    testing::known_values("start-recovery", &[], all);
}

#[test]
fn a_calm_start_takes_the_known_switches_out_of_advanced() {
    let extras = [
        "",
        "BUNT_LOG=debug; BUNT_RDNA4 = 0 ;BUNT_NATIVE_RENDER=1",
        "BUNT_RDNA4=off;BUNT_ALIAS_SHARE=0;BUNT_BC7_DISK=1",
        "bunt_rdna4=Tiles, DXC,mips",
        "BUNT_RDNA4=dxc,mesh",
        "BUNT_RDNA4=tiles,none",
        "BUNT_RDNA4=tiles,,dxc",
        "BUNT_RDNA4=tiles,1",
        "BUNT_RDNA4=all;BUNT_RDNA4=0",
        "BUNT_RDNA4=;BUNT_VRR_HZ= ;;BUNT_RDNA4",
        "BUNT_RDNA4=auto;BUNT_GPU_RECOVERY=1",
        "BUNT_NATIVE_RENDER=1;BUNT_GPU_RECOVERY=Off",
        "BUNT_FRAME_RATE=90",
    ];
    let mut all: Vec<(String, Value)> = vec![];
    for (n, extra) in extras.iter().enumerate() {
        let place = Place::new(&format!("start-recovery-calm-{n}"));
        let ctx = place.ctx(Options::default());
        let settings = at_game(&place, &[("Extra", extra)]);
        let (engine, hw) = (ctx.install.engine(), ctx.machine.get());
        let hash = files::sha256(&engine).unwrap();
        let look = |ui: &Script| {
            recovery::look(&ctx, ui, &settings, &hw, &engine, &hash).expect("an ordinary Play")
        };
        look(&Script::default()).complete(Proof::default(), &(drew(3) + HANG), Some(1));
        let retry = look(&Script::answering(&[Some(0)])).retry;
        let retry = retry.map(|now| changed(&settings, &now));
        all.push((format!("{extra:?}"), retry.into()));
    }
    assert_eq!(all.iter().filter(|(_, retry)| !retry.is_null()).count(), 11);
    testing::known_values("start-calm", &[], all);
}

#[test]
fn a_previous_launch_is_resumed_as_known() {
    let addons = [
        ("AddProne", "Off"),
        ("AddEmotes", "On"),
        ("AddContractor", "On"),
        ("AddGarage", "Off"),
    ];
    let picks = [("Upscaler", "XeSS"), ("FrameRate", "60"), ("Hdr", "On")];
    let with = |place: &Place, more: &[(&str, &str)]| {
        at_game(place, &[&addons[..], &picks[..], more].concat())
    };
    // The settings now, and what somebody did to the file.
    type Edit = fn(&mut Value);
    let cases: [(&[(&str, &str)], Edit); 12] = [
        (&[], |_| {}),
        (&[("Upscaler", "FSR"), ("Resolution", "1920x1080")], |_| {}),
        (&[("Extra", "BUNT_LOG=debug")], |_| {}),
        (&[("AddEmotes", "Off")], |_| {}),
        (&[("Multiplayer", "On")], |_| {}),
        (&[], |r| r["Values"]["Upscaler"] = "Odd".into()),
        (&[], |r| r["Values"]["Extra"] = "BUNT_LOG=debug".into()),
        (&[], |r| r["Values"]["FrameRate"] = 60.into()),
        (&[], |r| r["Values"] = json!({})),
        (&[], |r| r["Version"] = 2.into()),
        (&[], |r| r["Identity"] = Value::Null),
        (&[("Upscaler", "Odd")], |_| {}),
    ];
    let mut all = vec![];
    for (n, (now, edit)) in cases.iter().enumerate() {
        let place = Place::new(&format!("start-recipe-{n}"));
        let ctx = place.ctx(Options::default());
        let hw = ctx.machine.get();
        let before = with(&place, &[]);
        fs::create_dir_all(saves::data_root(&ctx)).unwrap();
        fs::create_dir_all(ctx.install.cache(&before)).unwrap();
        let hash = files::sha256(&ctx.install.engine()).unwrap();
        recipe::save(&ctx, &before, &hw, &hash).unwrap();
        let path = place.at("bunt/logs/launcher/last-play.json");
        let mut record = read_json(&path).unwrap();
        edit(&mut record);
        fs::write(&path, record.to_string()).unwrap();
        let settings = with(&place, now);
        let restored = match recipe::restore(&ctx, &settings, &hw) {
            Ok(restored) => json!({ "resumes with": changed(&settings, &restored) }),
            Err(Stop::Failed(lines)) => lines[0].english().into(),
            Err(Stop::Cancelled) => panic!("case {n}"),
        };
        all.push((format!("{n} {now:?}"), restored));
    }
    let resumed = all.iter().filter(|(_, value)| value.is_object()).count();
    assert!((2..6).contains(&resumed), "{resumed}");
    testing::known_values("start-resume", &[], all);
}

#[test]
fn the_history_of_starts_is_the_known_one() {
    let ours = Place::new("start-history");
    let ctx = ours.ctx(Options::default());
    let mut dice = Dice(3);
    let noise = "2026-01-01T10:00:00.1Z  INFO bunt_gpu::device: a report about a device\n";
    let logs = [
        BOOT.to_owned(),
        drew(4) + "bunt_gpu::host: hitch totals ge100_ms=12 ge500_ms=3\n",
        format!("{BOOT}{}{}", noise.repeat(9000), drew(5)),
        format!(
            "\u{1b}[32m{}\u{1b}[0mbunt_gpu::session: boot stage=first_scene elapsed_ms=\u{1b}[1m9000",
            noise.repeat(9000)
        ),
        "nothing \"quoted\", here".to_owned(),
    ];
    let env = |dice: &mut Dice| {
        [
            (
                "BUNT_UPSCALER",
                dice.one(&["fsr", "FSR", "xess", "off", "dlss", "own", ""]),
            ),
            ("BUNT_XESS_FG", dice.one(&["", "", "", "2", "4", "10"])),
            (
                "BUNT_FRAME_GENERATOR",
                dice.one(&["", "fsr", "dlss", "own"]),
            ),
            (
                "BUNT_FRAME_GENERATION",
                dice.one(&["", "2x", "4x", "4X", "auto"]),
            ),
        ]
    };
    for n in 0..90_usize {
        let run = dice.next(28);
        let name = match n % 11 {
            10 => format!("run-odd-{run}.log.err"),
            _ => format!("run-20260101-1000{run:02}.log.err"),
        };
        // Each run keeps its one log.
        if let Some(text) = logs.get(run % (logs.len() + 1)) {
            ours.file(&format!("bunt/logs/{name}"), text);
        }
        let env = env(&mut dice);
        let game = [("frame_rate", dice.one(&["60", "0", "", "12345", "x"]))];
        let state = dice.one(&["started", "started", "failed", "exited", "exited"]);
        let code = [None, Some(0), Some(-1_073_741_819), Some(3)][dice.next(4)];
        let log = ours.at(&format!("bunt/logs/{name}"));
        match state {
            "exited" => history::ended(&ctx.install, &log, code, None),
            _ => {
                let plan = Plan {
                    env: env.into_iter().collect(),
                    game: game.into_iter().collect(),
                    ..Plan::default()
                };
                history::began(&ctx.install, &log, state, &plan);
            }
        }
    }
    let found = text(&ours.at("bunt/logs/launcher/play-history.csv")).unwrap();
    assert_eq!(found.lines().count(), 21, "{found}");
    testing::known("start-history", &found);
}

/// The lines of a second in the world: the frame rate, and what else the engine says at its default level.
fn second(at: u32, draws: u32, rate: usize) -> String {
    let time = |ms: u32| {
        let (h, m, s) = (10 + at / 3600, at / 60 % 60, at % 60);
        format!("2026-01-01T{h:02}:{m:02}:{s:02}.{ms:03}Z")
    };
    let mut text = format!(
        "{}  INFO bunt_gpu::host: 61.5 fps, 16.2 ms, x, {draws} draws/frame\n",
        time(100)
    );
    let mut n = 0;
    while text.len() < rate {
        n += 1;
        text += &format!(
            "{}  INFO bunt_gpu::host: queue {n} {}\n",
            time(200 + n),
            "x".repeat(180)
        );
    }
    text
}

/// A run as the engine logs it with `BUNT_PLAY_ENTRY=1`: `(seconds, draws a frame, in the world)` one after the other.
fn session(parts: &[(u32, u32, bool)], rate: usize) -> String {
    let mut log = BOOT.to_owned();
    let mut at = 0;
    for (seconds, draws, world) in parts {
        for n in 0..*seconds {
            log += &second(at, *draws, rate);
            if *world && n >= 2 && (n - 2) % 30 == 0 {
                log += &WORLD.replace(
                    "10:00:00.4",
                    &format!("{:02}:{:02}:{:02}.9", 10 + at / 3600, at / 60 % 60, at % 60),
                );
            }
            at += 1;
        }
    }
    log
}

#[test]
fn a_long_run_keeps_its_settings_wherever_its_log_says_that_they_worked() {
    const MENU: (u32, u32, bool) = (240, 300, false);
    let coloured = |log: String| {
        let coloured = log.lines().map(|line| match line.split_once("  INFO ") {
            Some((time, rest)) => {
                format!("\u{1b}[2m{time}\u{1b}[0m \u{1b}[32m INFO\u{1b}[0m {rest}\n")
            }
            None => format!("{line}\n"),
        });
        coloured.collect::<String>()
    };
    let cases = [
        // The engine says it every half a minute, and the last 64 KiB are 14 seconds here. The game ends or is killed.
        ("played", session(&[MENU, (600, 2100, true)], 4600), 0, true),
        ("killed", session(&[MENU, (621, 2100, true)], 4600), 1, true),
        (
            "coloured",
            coloured(session(&[MENU, (600, 2100, true)], 4600)),
            0,
            true,
        ),
        // Back in the menu before the end.
        (
            "menu",
            session(&[MENU, (120, 2100, true), MENU], 4600),
            0,
            true,
        ),
        // Never in the world, though something was drawn as much, or in the world without a full picture.
        (
            "loading",
            session(&[MENU, (600, 2100, false)], 4600),
            0,
            false,
        ),
        ("dark", session(&[MENU, (600, 1200, true)], 4600), 0, false),
        (
            "quiet",
            session(&[(5, 300, false), (60, 2100, true)], 0),
            0,
            true,
        ),
        (
            "short",
            session(&[(5, 300, false), (60, 2100, false)], 0),
            0,
            false,
        ),
    ];
    let mut wrong = vec![];
    for (name, log, code, works) in &cases {
        let place = Place::new(&format!("start-ended-{name}"));
        place.file("bunt/logs/run-20260101-100000.log.err", log);
        let ctx = place.ctx(Options::default());
        let settings = at_game(&place, &[]);
        let hash = files::sha256(&ctx.install.engine()).unwrap();
        let log = place.at("bunt/logs/run-20260101-100000.log.err");
        history::began(&ctx.install, &log, "started", &Plan::default());
        let (engine, hw) = (ctx.install.engine(), ctx.machine.get());
        let found = recovery::look(&ctx, &Script::default(), &settings, &hw, &engine, &hash);
        history::ended(&ctx.install, &log, Some(*code), found);
        let kept =
            play_file(&place).is_some_and(|path| !read_json(&path).unwrap()["Good"].is_null());
        if kept != *works {
            wrong.push(name);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}
