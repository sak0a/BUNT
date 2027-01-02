//! Tune and the benchmark on made-up logs with a simulated clock. What they do is in `tests/known/tune-*.txt`, written
//! while the PowerShell launcher's own functions did the same.

mod cases;
mod ends;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use serde_json::{Value, json};

use cases::{Folder, List, OWN, Run, Tune, laps, list, logs, presets, tunes, write_lap};

use super::game::{Game, Launcher};
use super::steps::{Display, Steps};
use super::{agrees, auto, bench, display, measure, offered};
use crate::ctx::Ctx;
use crate::files::TempDir;
use crate::pairs::Pairs;
use crate::settings::Settings;
use crate::testing;
use crate::text;
use crate::ui::{Done, Script, Stop, Ui};

/// One that is missing, and all the others.
fn write_logs(folder: &Path) -> Vec<PathBuf> {
    let mut paths = vec![folder.join("missing.log.err")];
    for (i, text) in logs().iter().enumerate() {
        let path = folder.join(format!("run-{i}.log.err"));
        fs::write(&path, text).unwrap();
        paths.push(path);
    }
    paths
}

fn write_laps(folder: &Path) -> Vec<Folder> {
    let laps = laps();
    let laps = laps.iter().enumerate();
    laps.map(|(i, lap)| write_lap(lap, folder.join(i.to_string())))
        .collect()
}

/// What the stand-in for the game did.
#[derive(Default)]
struct Seen {
    settings: Vec<List>,
    killed: Vec<Cell<bool>>,
    time: Cell<Duration>,
}

struct Played {
    run: Run,
    log: PathBuf,
    at: Duration,
    late: bool,
    closed: bool,
    number: usize,
    seen: Rc<RefCell<Seen>>,
}

impl Game for Played {
    fn ended(&mut self) -> bool {
        let exits = self.run.exits_at.map(Duration::from_secs);
        self.closed || exits.is_some_and(|at| self.elapsed() >= at)
    }

    fn ask_to_close(&mut self) {
        self.closed = !self.run.deaf;
    }

    fn kill(&mut self) {
        self.closed = true;
        self.seen.borrow().killed[self.number].set(true);
    }

    fn elapsed(&self) -> Duration {
        self.seen.borrow().time.get() - self.at
    }

    fn sleep(&mut self, time: Duration) {
        let now = self.seen.borrow().time.get() + time;
        self.seen.borrow().time.set(now);
        if !self.late && self.elapsed() >= Duration::from_secs(self.run.late_at) {
            self.late = true;
            if let Some(late) = &self.run.late {
                let log = fs::read_to_string(&self.log).unwrap();
                fs::write(&self.log, log + late).unwrap();
            }
        }
    }
}

struct Stand<'a> {
    case: &'a Tune,
    dir: TempDir,
    seen: Rc<RefCell<Seen>>,
    /// Runs when the game starts, for what the player does meanwhile.
    meanwhile: Box<dyn Fn() + 'a>,
}

impl Launcher for Stand<'_> {
    /// What matters here of a start with these settings.
    fn plan(&self, settings: &Settings) -> Pairs {
        let quality = match settings.get("UpscaleQuality") {
            q if q.eq_ignore_ascii_case("Profile") => self.case.profile().0,
            q => q,
        };
        let quality = match quality {
            "Monitor" | "" => "default".to_owned(),
            q => q.to_lowercase(),
        };
        let fsr = if settings.get("FsrVersion").starts_with("3.1") {
            "3.1"
        } else {
            "4.1"
        };
        let mut game =
            Pairs::from_iter([("upscaler_mode", quality.as_str()), ("fsr_version", fsr)]);
        for (name, profile) in ["lod_scale", "grass_lod", "small_cull_threshold"]
            .iter()
            .zip(self.case.profile().2)
        {
            let own = settings.get(&format!("D_{name}"));
            game.set(
                name,
                if own.eq_ignore_ascii_case("Profile") {
                    profile
                } else {
                    own
                },
            );
        }
        game
    }

    fn start(&self, settings: &Settings) -> Done<Option<(PathBuf, Box<dyn Game>)>> {
        (self.meanwhile)();
        let number = self.seen.borrow().settings.len();
        let run = self
            .case
            .runs
            .get(number)
            .expect("one run more than expected")
            .clone();
        {
            let mut seen = self.seen.borrow_mut();
            seen.settings.push(list(settings));
            seen.killed.push(Cell::new(false));
        }
        match run.start {
            Some("fails") => return Err(text!("app.actionFailed").into()),
            Some(_) => return Ok(None),
            None => {}
        }
        let log = self.dir.path().join(format!("run-{}.log.err", number + 1));
        if let Some(text) = &run.log {
            fs::write(&log, text).unwrap();
        }
        let at = self.seen.borrow().time.get();
        let game = Played {
            run,
            log: log.clone(),
            at,
            late: false,
            closed: false,
            number,
            seen: self.seen.clone(),
        };
        Ok(Some((log, Box::new(game))))
    }
}

fn stand<'a>(case: &'a Tune, meanwhile: Box<dyn Fn() + 'a>) -> (Stand<'a>, Display<'a>) {
    let (quality, above, _) = case.profile();
    let stand = Stand {
        case,
        dir: TempDir::new("tune-stand").unwrap(),
        seen: Rc::default(),
        meanwhile,
    };
    (stand, display(quality, above))
}

fn install(name: &str, settings: &List) -> testing::Test {
    let test = testing::ctx(name);
    let settings: Vec<_> = settings
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    test.ctx.change(&settings).unwrap();
    test
}

/// The settings that are different now.
fn changed(before: &List, now: &List) -> Value {
    let before: BTreeMap<_, _> = before.iter().map(|(key, value)| (key, value)).collect();
    let now = now
        .iter()
        .filter(|(key, value)| before.get(key) != Some(&value));
    now.map(|(key, value)| format!("{key}={value}")).collect()
}

/// The report without the time in its file's name.
fn untimed(report: &str) -> String {
    let stamp = regex::Regex::new(r"tune-\d{8}-\d{6}\.txt").unwrap();
    let report = stamp.replace_all(report, "tune-*.txt");
    report.replace("\r\n", "\n").trim_end().to_owned()
}

#[test]
fn a_log_has_the_known_reading() {
    let dir = TempDir::new("tune-logs").unwrap();
    let mut read = 0;
    let all = write_logs(dir.path()).into_iter().map(|path| {
        let (started, fps) = (measure::started(&path), measure::fps(&path));
        read += usize::from(fps.is_some());
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        (name, json!({ "started": started, "fps": fps }))
    });
    let all: Vec<_> = all.collect();
    assert!(read > 10);
    testing::known_values("tune-logs", &[], all);
}

/// The choice of `Frame rate in background`.
fn background(settings: &List) -> &str {
    let entry = settings.iter().find(|(key, _)| key == "BackgroundFps");
    &entry.unwrap().1
}

#[test]
fn tune_runs_saves_and_reports_what_is_known() {
    let mut all = vec![];
    for case in &tunes() {
        let name = case.name;
        let test = install(
            &format!("tune-known-{}", name.replace(' ', "-")),
            &case.settings,
        );
        let (stand, display) = stand(case, Box::new(|| {}));
        let ui = Script::answering(&[Some(0)]);
        assert!(agrees(&ui, case.target));
        let settings = test.settings();
        let steps = Steps::new(&settings, case.generation, &display);
        let runs = auto::run(&ui, &stand, steps, case.target);
        let seen = stand.seen.borrow();

        for (i, here) in seen.settings.iter().enumerate() {
            // The engine would hold a step at the player's 15 FPS while another window is in front.
            assert_eq!(background(here), "Off", "{name}");
            let killed = if seen.killed[i].get() { ", ended" } else { "" };
            all.push((
                format!("{name}, run {}{killed}", i + 1),
                changed(&case.settings, here),
            ));
        }
        all.push((
            format!("{name}, seconds"),
            seen.time.get().as_secs_f64().into(),
        ));
        all.push((format!("{name}, asks"), ui.told()[0].as_str().into()));
        let Ok(runs) = runs else {
            assert_eq!(list(&test.settings()), case.settings, "{name}");
            all.push((format!("{name}, fails"), true.into()));
            continue;
        };
        let report = auto::finish(&test.ctx, runs, case.target);
        let shown: Vec<_> = report.lines.iter().map(|line| line.english()).collect();
        let paragraphs = report.english.split('\n').filter(|line| !line.is_empty());
        assert_eq!(shown, paragraphs.collect::<Vec<_>>(), "{name}: shown");
        let files = fs::read_dir(test.install.logs()).unwrap().flatten();
        let files: Vec<_> = files
            .map(|file| fs::read_to_string(file.path()).unwrap())
            .collect();
        assert_eq!(files.len(), 1, "{name}");
        let logs = stand.dir.path().to_string_lossy().into_owned();
        let report = untimed(&report.english).replace(&logs, "@");
        let file = untimed(&files[0]).replace(&logs, "@");
        let root = test.install.root.to_string_lossy().into_owned();
        let plain = |text: String| text.replace(&root, "@").replace('\\', "/");
        all.push((format!("{name}, reports"), plain(report).lines().collect()));
        all.push((format!("{name}, writes"), plain(file).lines().collect()));
        let now = list(&test.settings());
        let saved = changed(&case.settings, &now);
        assert_eq!(background(&now), "30", "{name}: saved");
        let undo = test.facts()["tune"]["changes"].as_array().unwrap().len();
        assert_eq!(undo, saved.as_array().unwrap().len(), "{name}: undo");
        all.push((format!("{name}, saves"), saved));
    }
    testing::known_values("tune-runs", &[], all);
}

#[test]
fn every_cap_can_be_a_target_and_nothing_else() {
    let rates = crate::schema::schema().choices("FrameRate");
    let targets: Vec<u32> = rates.iter().filter_map(|rate| rate.parse().ok()).collect();
    assert_eq!(targets, [15, 20, 30, 40, 45, 60, 70, 75, 90, 120, 240]);
    for target in 0..=1000 {
        assert_eq!(offered(target), targets.contains(&target), "{target}");
    }
}

#[test]
fn the_benchmark_runs_with_the_known_settings() {
    let mut all: Vec<(String, Value)> = bench::PRESET
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).into()))
        .collect();
    for case in presets() {
        // The engine would hold a lap at the player's 30 FPS while another window is in front.
        assert_eq!(background(&case.settings), "30");
        let test = install(&format!("tune-preset-{}", case.own.len()), &case.settings);
        let (settings, run) = bench::settings(&test.settings(), case.own);
        let now = list(&settings);
        assert_eq!(background(&now), "Off");
        all.push((
            format!("{:?} over {:?}", run, case.own),
            changed(&case.settings, &now),
        ));
    }
    testing::known_values("tune-benchmark", &[], all);
}

#[test]
fn a_lap_is_scored_as_known() {
    let dir = TempDir::new("tune-laps").unwrap();
    let mut all = vec![];
    for (i, folder) in write_laps(dir.path()).iter().enumerate() {
        let name = laps()[i].name;
        let logs = folder.root.join("logs");
        let seen = Rc::<RefCell<Seen>>::default();
        seen.borrow_mut().killed.push(Cell::new(false));
        let mut game = Played {
            run: Run {
                exits_at: folder.exits,
                ..Run::default()
            },
            log: PathBuf::new(),
            at: Duration::ZERO,
            late: true,
            closed: false,
            number: 0,
            seen: seen.clone(),
        };
        bench::watch(&Script::default(), &mut game, &folder.dir).unwrap();
        // Here it also ends what the game started.
        assert!(seen.borrow().killed[0].get());

        let lines: Vec<_> = bench::result(&logs, &folder.dir)
            .iter()
            .map(|line| line.english())
            .collect();
        let written = fs::read_to_string(folder.dir.join("result.txt")).unwrap();
        let written: Vec<_> = written.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(written, lines, "{name}: result.txt");
        let balance = fs::read_to_string(logs.join("cpu-balance.json")).ok();
        let balance: Option<Value> =
            balance.map(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap());
        let seconds = game.elapsed().as_secs_f64();
        all.push((
            name.to_owned(),
            json!({ "seconds": seconds, "result": lines, "balance": balance }),
        ));
    }
    testing::known_values("tune-laps", &[(dir.path(), "")], all);
}
