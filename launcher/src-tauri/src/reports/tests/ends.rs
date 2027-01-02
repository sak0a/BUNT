//! Which end is a crash, and what the player is asked about it.

use super::*;
use crate::hardware::Gen;
use crate::reports::crash::ask;
use crate::reports::look::{Check, Look, look, ticks};
use crate::ui::Script;

const CLEAN: &str = "INFO title: suspending (window closed)\r\n";
const LOGS: &[Option<&str>] = &[
    None,
    Some(""),
    Some("INFO started\r\n"),
    Some(CLEAN),
    Some("INFO title: suspending (quit)\r\nERROR title: calls terminate\r\n"),
    Some(DEVICE_REMOVED),
    Some(
        "WARN host device removed; ordinary diagnostics\r\nbunt: unhandled exception 0xc0000005\r\n",
    ),
    Some("Error: no replacement shaders: x\r\n"),
    Some("WARN bunt: unhandled exception 0xc0000005 seen first\r\n"),
    Some(
        "INFO started\r\nbunt: unhandled exception 0xc0000005 at ntdll.dll+0x1A2b (first)\r\n\
         bunt: unhandled exception 0x887A0006 at ntdll.dll+0x1\r\n",
    ),
    Some(
        "bunt: unhandled exception 0x80000003 at x.dll+0x1\r\n\
         bunt: unhandled exception 0xc0000005 at bunt-engine.exe+0x1A2b thread 4\r\nINFO after\r\n",
    ),
    Some(
        "INFO drive bench: the done file is written (STOP: the world was not reached in 600 s)\r\n",
    ),
    Some("INFO drive bench: the done file is written (drive benchmark done)\r\nINFO 60.0 fps\r\n"),
    Some(
        "INFO drive bench: the done file is written (drive benchmark done)\r\nbunt: panic on thread main\r\n",
    ),
    Some("unreadable"),
];
const HISTORIES: &[Option<&str>] = &[
    None,
    Some("bunt: host GPU failure: x (0x887A0006)\r\n"),
    Some("bunt: host GPU responding again: after 5 s\r\n"),
    Some("bunt: unhandled exception\r\n"),
    Some(""),
];

fn world(
    log: usize,
    history: usize,
    title: Option<u64>,
) -> (Test, Option<PathBuf>, Option<testing::Held>) {
    let test = install(&format!("crash-world-{log}-{history}-{title:?}"));
    test.machine.set(Hardware {
        is_amd: true,
        generation: Gen::Rdna3,
        ..Hardware::default()
    });
    let run = "bunt/logs/run-20261217-205432.log.err";
    let path = LOGS[log].map(|content| put(&test, run, content, at(100)));
    let is_unreadable = |_: &&PathBuf| LOGS[log] == Some("unreadable");
    let unreadable = path.as_ref().filter(is_unreadable);
    let unreadable = unreadable.map(|path| testing::unreadable(path));
    let data = "local/BUNT/data/ABCD";
    fs::create_dir_all(test.dir().join(data)).unwrap();
    if let Some(record) = HISTORIES[history] {
        let time = 1_797_000_101;
        // The last of these is a file without records.
        let text = if history == 4 {
            "nothing\r\n".to_owned()
        } else {
            format!("unix time {time}, process 44\r\n{record}")
        };
        put(&test, &format!("{data}/crashes.log"), text, at(101));
    }
    if let Some(seconds) = title {
        put(
            &test,
            &format!("{data}/temp/game.crash.log"),
            "game",
            at(seconds),
        );
    }
    (test, path, unreadable)
}

struct Case {
    world: usize,
    check: Check,
    seen: i64,
    reports: &'static str,
    capture: &'static str,
}

/// An end for the run of each world, and not every one with every world.
fn cases(paths: &[Option<PathBuf>]) -> Vec<Case> {
    const REMOVED: i32 = 0x887A_0006_u32.cast_signed();
    let codes = [
        None,
        Some(0),
        Some(1),
        Some(-1),
        Some(-1_073_741_510),
        Some(-1_073_741_819),
        Some(REMOVED),
    ];
    let runs = [
        (None, None),
        (Some(90), None),
        (Some(90), Some(500)),
        (Some(100), Some(101)),
        (Some(400), None),
    ];
    let mut dice = Dice(20_261_224);
    let mut case = |world: usize, path: &Option<PathBuf>| {
        let (started, before) = runs[dice.below(runs.len())];
        let startup = started.is_none();
        let session = Session {
            path: path.clone().filter(|_| !startup && dice.below(4) > 0),
            started: started.map(at),
            before: before.map(at),
            process: started.filter(|_| dice.below(3) > 0).map(|_| 44),
        };
        Case {
            world,
            check: Check {
                id: 1,
                session,
                code: codes[dice.below(codes.len())].filter(|_| !startup),
                attempts: 1 + dice.below(3) as u32,
                startup,
            },
            seen: [0, 0, ticks(at(50)), ticks(at(100)), ticks(at(5000))][dice.below(5)],
            reports: dice.pick(&["Ask", "Never", "Always"]),
            capture: dice.pick(&["Off", "Off", "Next game"]),
        }
    };
    let mut cases: Vec<_> = paths
        .iter()
        .enumerate()
        .map(|(world, path)| case(world, path))
        .collect();
    // The last chance for a log that cannot be read, which the dice hardly give.
    let world = (LOGS.len() - 1) * HISTORIES.len() * 3;
    let mut last = case(world, &paths[world]);
    last.check = Check {
        id: 1,
        attempts: 3,
        ..Check::default()
    };
    (last.check.session.started, last.seen) = (Some(at(90)), 0);
    cases.push(last);
    cases
}

/// Paragraphs as lines.
fn flat(text: &str) -> String {
    let lines: Vec<_> = text.lines().filter(|line| !line.is_empty()).collect();
    lines.join("\n")
}

/// What comes of an end, and what the player is asked and told.
fn outcome(test: &Test, case: &Case) -> Value {
    let ini = format!(
        "CrashSeen={}\r\nCrashReports={}\r\nCrashData={}\r\nCrashFix=Auto\r\n",
        case.seen, case.reports, case.capture
    );
    // Old enough to be read at once.
    put(test, "bunt/bunt.ini", ini, at(0));
    let look = look(&test.ctx, &case.check);
    let (decision, told) = match &look {
        Look::Nothing(reason) => (format!("nothing: {reason}"), vec![]),
        Look::Wait(reason) => (format!("wait: {reason}"), vec![]),
        Look::Crash(crash) => {
            let mut answers = [Some(1); 8];
            answers[0] = Some(if case.reports == "Never" { 0 } else { 1 });
            let ui = Script::answering(&answers);
            let asked = ask(&test.ctx, &ui, crash);
            // Without the time in the archive's name.
            let archive = regex::Regex::new(r"bunt-logs-[0-9-]+\.zip").unwrap();
            let plain = |text: &String| {
                archive
                    .replace_all(&flat(text), "bunt-logs-*.zip")
                    .into_owned()
            };
            let mut told: Vec<_> = ui.told().iter().map(plain).collect();
            // The log that cannot be read cannot be saved either.
            told.extend(asked.err().map(|_| "(stopped)".to_owned()));
            let exit = match (&crash.exit, &crash.code) {
                (Some(_), Some(code)) => format!(", exit {code}"),
                _ => String::new(),
            };
            let logs = if crash.exit == Some(false) {
                ", without logs"
            } else {
                ""
            };
            (format!("crash: {}{exit}{logs}", crash.reason), told)
        }
    };
    let seen = test.settings().get("CrashSeen").to_owned();
    let was = case.seen.to_string();
    json!({ "decision": decision, "told": told, "marks it": seen != was })
}

#[test]
fn the_known_ends_are_crashes() {
    let mut worlds = vec![];
    let mut paths_of = vec![];
    let mut named = vec![];
    let mut unreadable = vec![];
    for (log, content) in LOGS.iter().enumerate() {
        for (history, record) in HISTORIES.iter().enumerate() {
            for title in [None, Some(60), Some(102)] {
                let (test, path, held) = world(log, history, title);
                unreadable.extend(held);
                outside(&test, |_| {});
                worlds.push(test);
                paths_of.push(path);
                named.push(format!("{content:?}, {record:?}, {title:?}"));
            }
        }
    }
    let cases = cases(&paths_of);
    let all: Vec<_> = cases
        .iter()
        .map(|case| {
            let session = &case.check.session;
            let after = |time| millis(time).map(|ms| ms / 1000 - 1_797_000_000);
            let of = format!(
                "{}{} | {}{}, started {:?}, before {:?}, process {:?}, code {:?}, try {}{}, {} {}",
                named[case.world],
                if session.path.is_some() {
                    ""
                } else {
                    " (not named)"
                },
                ["nothing seen", "seen before"][usize::from(case.seen != 0)],
                if case.seen == ticks(at(5000)) {
                    " and after"
                } else {
                    ""
                },
                after(session.started),
                after(session.before),
                session.process,
                case.check.code,
                case.check.attempts,
                if case.check.startup {
                    " at the start"
                } else {
                    ""
                },
                case.reports,
                case.capture,
            );
            (of, outcome(&worlds[case.world], case))
        })
        .collect();
    let decisions: std::collections::BTreeSet<_> = all
        .iter()
        .map(|(_, outcome)| outcome["decision"].as_str().unwrap())
        .collect();
    // Each kind of end is among them.
    assert!(decisions.len() >= 9, "{decisions:?}");
    testing::known_values("reports-ends", &[], all);
}
