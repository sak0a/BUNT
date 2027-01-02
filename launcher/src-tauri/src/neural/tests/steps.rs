//! Runs steps and keeps what they say, change and leave behind.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Map, Value, json};

use super::cases::program_name;
use crate::files::{TempDir, patiently, sha256};
use crate::hardware::{Gen, Hardware};
use crate::ini::Document;
use crate::launch::{Opti, Plan, Run};
use crate::pairs::Pairs;
use crate::settings::Settings;
use crate::testing;
use crate::text::Text;
use crate::ui::{Kind, Pick, Question, Stop, Ui};

use super::super::fetch::{State, Transfer, Transfers};
use super::super::models::walk;
use super::super::packages::{Id, Package};
use super::super::pins::{File, PINS, Pins};
use super::super::prepare::Start;
use super::super::{Kit, exact, opti, sync, under};

pub fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// Of a text with a character for each byte.
pub fn bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| c as u8).collect()
}

/// A folder in the steps. A backslash would mean something else in JSON, and Windows takes both.
fn place(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// A zip with these files.
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(vec![]));
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(&bytes(content)).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// What there is to download, and the pins that name it.
#[derive(Clone)]
pub struct Packages {
    pub files: Vec<(&'static str, Vec<u8>)>,
    /// Of files inside of the packages, and of the player's own DLL.
    pub extractor: &'static str,
    pub input: &'static str,
    /// The DLL of DittoSR, that of NoExcuse-SR, AMD's own upscaler and the two of FSR's Exact files.
    pub ditto: &'static str,
    pub noexcuse: &'static str,
    pub stock: &'static str,
    pub exact: [&'static str; 2],
}

impl Packages {
    /// With another file under the name.
    pub fn with(mut self, name: &'static str, content: Vec<u8>) -> Self {
        self.files.retain(|(n, _)| *n != name);
        self.files.push((name, content));
        self
    }

    pub fn pins(&self, dir: &TempDir, address: &str) -> Pins {
        let sha = |content: &[u8]| {
            let file = dir.path().join("hash");
            fs::write(&file, content).unwrap();
            leak(sha256(&file).unwrap())
        };
        let file = |name: &str, like: File| {
            let (_, content) = self.files.iter().find(|(n, _)| *n == name).unwrap();
            let url = leak(format!("{address}{name}"));
            File {
                url,
                sha: sha(content),
                ..like
            }
        };
        Pins {
            suite: file("suite.zip", PINS.suite),
            mochi: file("mochi.zip", PINS.mochi),
            launcher: file("launcher.exe", PINS.launcher),
            xess: file("xess.zip", PINS.xess),
            anr: file("anr.zip", PINS.anr),
            extractor: sha(&bytes(self.extractor)),
            inputs: [sha(&bytes(self.input)), PINS.inputs[1]],
            ditto: sha(&bytes(self.ditto)),
            noexcuse: sha(&bytes(self.noexcuse)),
            stock: sha(&bytes(self.stock)),
            exact: self.exact.map(|dll| sha(&bytes(dll))),
        }
    }
}

pub struct Case {
    pub name: &'static str,
    pub packages: Packages,
    /// See `Played::step`. `{root}` is the install, `{shared}` the folder with the packages.
    pub steps: Vec<Value>,
}

/// Whoever plays: answers with the labels of buttons and files, and notes what they were told.
struct Player {
    root: PathBuf,
    answers: Mutex<Vec<String>>,
    said: Mutex<Vec<String>>,
    no_gui: bool,
}

impl Player {
    fn next(&self) -> String {
        let mut answers = self.answers.lock().unwrap();
        match answers.is_empty() {
            true => String::new(),
            false => answers.remove(0),
        }
    }

    fn note(&self, line: String) {
        self.said.lock().unwrap().push(line);
    }
}

impl Ui for Player {
    fn step(&self, _: Text, _: Option<f64>) {}

    fn ask(&self, question: Question) -> Option<usize> {
        let lines: Vec<_> = question.lines.iter().map(Text::english).collect();
        let labels: Vec<_> = question.buttons.iter().map(Text::english).collect();
        let names: Vec<_> = labels.iter().map(String::as_str).collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|n| n.to_lowercase());
        let sorted = sorted.join(", ");
        let buttons = match names[..] {
            ["OK"] => "OK",
            ["Yes", "No"] => "YesNo",
            _ => &sorted,
        };
        let kind = match question.kind {
            Kind::Info | Kind::Listing => "Information",
            Kind::Question => "Question",
            Kind::Warning => "Warning",
            Kind::Error => "Error",
        };
        self.note(format!("{kind}|{}|{buttons}", lines.join("\n")));
        if names == ["OK"] {
            return Some(0);
        }
        let answer = self.next();
        names.iter().position(|n| *n == answer)
    }

    fn toast(&self, glyph: &'static str, text: Text) {
        self.note(format!("toast {glyph}|{}", text.english()));
    }

    fn pick(&self, _: Pick) -> Option<PathBuf> {
        Some(self.next())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
    }

    fn cancelled(&self) -> bool {
        // Stands for closing the launcher in the middle of something.
        self.root.join("stop").exists()
    }

    fn is_console(&self) -> bool {
        self.no_gui
    }
}

/// Package, file, address, SHA-256 and state.
type Job = (Id, PathBuf, String, String, String);

/// Background transfers that end when a step says so.
#[derive(Default)]
struct Jobs(Mutex<Vec<Job>>, PathBuf);

impl Transfers for Jobs {
    fn find(&self, id: Id, file: &Path) -> Option<Transfer> {
        let jobs = self.0.lock().unwrap();
        let (_, _, url, sha, state) = jobs.iter().find(|(i, f, ..)| *i == id && f == file)?;
        let state = match state.as_str() {
            "Error" => State::Failed,
            "Transferred" => State::Done,
            _ => State::Running,
        };
        let (url, sha) = (url.clone(), sha.clone());
        Some(Transfer { url, sha, state })
    }

    fn start(&self, package: &Package, file: &Path) -> Result<(), String> {
        let File { url, sha, .. } = package.file;
        let state = "Transferring".to_owned();
        let job = (package.id, file.into(), url.into(), sha.into(), state);
        self.0.lock().unwrap().push(job);
        Ok(())
    }

    fn complete(&self, id: Id, file: &Path) -> Result<(), String> {
        let url = self.find(id, file).unwrap().url;
        let name = url.rsplit('/').next().unwrap();
        fs::copy(self.1.join(name), file).map_err(|e| e.to_string())?;
        self.cancel(id, file)
    }

    fn cancel(&self, id: Id, _: &Path) -> Result<(), String> {
        self.0.lock().unwrap().retain(|(i, ..)| *i != id);
        Ok(())
    }
}

/// Serves the files of `dir`, or nothing while `online` is off. Ends with the test's process.
fn serve(dir: PathBuf, online: Arc<AtomicBool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut request = [0; 4096];
            let n = stream.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..n]).into_owned();
            let name = request.split(' ').nth(1).unwrap_or("/")[1..].to_owned();
            let body = fs::read(dir.join(name))
                .ok()
                .filter(|_| online.load(Ordering::Relaxed));
            let status = if body.is_some() { "200 OK" } else { "503 No" };
            let body = body.unwrap_or_default();
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    address
}

thread_local! {
    static IS_RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One case, and the folder it is in.
struct Played {
    dir: TempDir,
    kit: Kit,
    jobs: Jobs,
    online: Arc<AtomicBool>,
}

fn run_of(step: &Value) -> Run {
    match step["run"].as_str() {
        Some("bench") => Run::Bench { custom: false },
        Some("tune") => Run::Tune,
        _ => Run::Play,
    }
}

fn pairs(value: &Value) -> Pairs {
    let list = value.as_object().into_iter().flatten();
    list.map(|(k, v)| (k.as_str(), v.as_str().unwrap()))
        .collect()
}

pub fn plan(value: &Value) -> Plan {
    let opti = &value["opti"];
    Plan {
        env: pairs(&value["env"]),
        game: pairs(&value["game"]),
        opti: opti.is_object().then(|| Opti {
            mode: opti["Mode"].as_str().unwrap().into(),
            count: opti["Count"].as_u64().unwrap() as u32,
            upscaler: opti["Upscaler"].as_str().unwrap().into(),
            fsr31: opti["Fsr31"].as_bool().unwrap(),
            sr_mode: opti["SrMode"].as_u64().unwrap() as u32,
        }),
        amdnr: value["amdnr"].is_object().then(|| pairs(&value["amdnr"])),
        summary: value["summary"].as_str().unwrap_or_default().to_owned(),
        ..Plan::default()
    }
}

impl Played {
    fn new(case: &Case) -> Self {
        let dir = TempDir::new("neural").unwrap();
        let real = testing::real(dir.path());
        for name in ["packages", "b/bin", "b-local"] {
            fs::create_dir_all(real.join(name)).unwrap();
        }
        for (name, content) in &case.packages.files {
            fs::write(real.join("packages").join(name), content).unwrap();
        }
        let online = Arc::new(AtomicBool::new(true));
        let address = serve(real.join("packages"), online.clone());
        let root = real.join("b");
        let kit = Kit {
            bin: root.join("bin"),
            amdnr: root.join("amdnr"),
            local: real.join("b-local"),
            pins: case.packages.pins(&dir, &address),
            is_running: |_| IS_RUNNING.get(),
            root,
        };
        Self {
            dir,
            kit,
            jobs: Jobs(Mutex::default(), real.join("packages")),
            online,
        }
    }

    fn step(&self, step: &Value) -> Value {
        let text = |name: &str| step[name].as_str().unwrap_or("");
        let flag = |name: &str| step[name].as_bool().unwrap_or(false);
        let kit = &self.kit;
        let place = if flag("local") { &kit.local } else { &kit.root };
        let path = under(place, &text("path").replace('/', "\\"));
        let answers = step["answers"].as_array().into_iter().flatten();
        // Its stand-in runs on its own time.
        let opens = |answer: &Value| {
            answer
                .as_str()
                .is_some_and(|a| a.contains("Download & open") || a == "Open AMD-NR Launcher")
        };
        let is_opened = answers.clone().any(opens) && kit.amdnr.join("AMDNR-Launcher.exe").exists();
        let ui = Player {
            root: kit.root.clone(),
            answers: Mutex::new(answers.map(|a| a.as_str().unwrap().to_owned()).collect()),
            said: Mutex::default(),
            no_gui: flag("no_gui"),
        };
        let id = || serde_json::from_value::<Id>(step["id"].clone()).unwrap();
        let value = match text("op") {
            "write" => {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, bytes(text("text"))).unwrap();
                Value::Null
            }
            "remove" => {
                if path.is_dir() {
                    fs::remove_dir_all(path).unwrap();
                } else if path.exists() {
                    // Windows keeps the file of a program for a moment after it ended.
                    patiently(|| fs::remove_file(&path)).unwrap();
                }
                Value::Null
            }
            "age" => {
                let ago = Duration::from_secs(step["hours"].as_u64().unwrap() * 3600);
                let file = fs::File::options().write(true).open(path).unwrap();
                file.set_modified(SystemTime::now() - ago).unwrap();
                Value::Null
            }
            "online" => {
                self.online.store(flag("on"), Ordering::Relaxed);
                Value::Null
            }
            "running" => {
                IS_RUNNING.set(flag("on"));
                Value::Null
            }
            "transfer" => {
                for job in self.jobs.0.lock().unwrap().iter_mut() {
                    if job.0 == id() {
                        job.4 = text("state").to_owned();
                        if !text("url").is_empty() {
                            job.2 = text("url").to_owned();
                        }
                    }
                }
                Value::Null
            }
            "newer" => json!(kit.package(id()).is_newer()),
            "request" => json!(kit.request(&ui, &self.jobs, id()).unwrap()),
            "update" => {
                kit.update(&ui, &self.jobs, id()).unwrap();
                Value::Null
            }
            "repair" => {
                let mut settings = Settings::read(&Document::parse(""));
                settings.set("FixOwnOpti", text("fix"));
                json!(opti::repair_own(kit, &settings).unwrap().join(", "))
            }
            "frames" => json!(opti::makes_frames(&kit.opti_ini())),
            "sync" => {
                let retry = sync::run(&kit.amdnr, &kit.bin, &|| false, &|| Ok(())).unwrap();
                json!(format!("{} failed", retry.len()))
            }
            "prepare" => self.prepare(&ui, step),
            other => panic!("no step {other}"),
        };
        let said = ui.said.into_inner().unwrap();
        let mut seen = json!({ "value": value, "said": said });
        if ["request", "update", "repair", "sync", "prepare"].contains(&text("op")) {
            let jobs = self.jobs.0.lock().unwrap();
            let jobs = jobs
                .iter()
                .map(|(id, _, _, sha, state)| format!("BUNT {} {state} {sha}", id.name()));
            seen["jobs"] = json!(jobs.collect::<Vec<_>>());
            let begin = Instant::now();
            let file = kit.amdnr.join("opened");
            while is_opened && !file.exists() && begin.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
            seen["files"] = json!(files(&kit.root));
        }
        seen
    }

    fn prepare(&self, ui: &Player, step: &Value) -> Value {
        let mut plan = plan(&step["plan"]);
        let gpu = step["gpu"].as_str().unwrap_or_default();
        let hardware = Hardware {
            generation: match step["gen"].as_str().unwrap() {
                "RDNA4" => Gen::Rdna4,
                "RDNA2" => Gen::Rdna2,
                _ => Gen::Rdna3,
            },
            is_amd: gpu.contains("Radeon"),
            gpu: gpu.to_owned(),
            ..Hardware::default()
        };
        let mut settings = Settings::read(&Document::parse(""));
        for (key, field) in [
            ("Upscaler", "upscaler"),
            ("NoExcuseMode", "sr_mode"),
            ("Multiplayer", "multiplayer"),
        ] {
            if let Some(value) = step[field].as_str() {
                settings.set(key, value);
            }
        }
        let start = Start {
            kit: &self.kit,
            ui,
            transfers: &self.jobs,
            hardware: &hardware,
            settings: &settings,
            engine: "bunt-engine.exe",
            run: run_of(step),
        };
        let result = start.prepare(&mut plan);
        match result {
            Err(Stop::Cancelled) => json!("cancelled"),
            Err(Stop::Failed(lines)) => json!(format!("failed: {lines:?}")),
            Ok(is_own) => {
                let fsr = exact::resolve(&self.kit, ui, &hardware, &settings, &mut plan, is_own);
                let all = |pairs: &Pairs| -> Map<_, _> {
                    let list = pairs.iter();
                    list.map(|(k, v)| (k.to_owned(), json!(v))).collect()
                };
                let opti = plan.opti.as_ref().map(|o| {
                    json!({ "Mode": o.mode, "Count": o.count, "Upscaler": o.upscaler, "Fsr31": o.fsr31, "SrMode": o.sr_mode })
                });
                json!({ "fsr": fsr, "plan": {
                    "Env": all(&plan.env),
                    "Game": all(&plan.game),
                    "Summary": plan.summary,
                    "Opti": opti,
                    "AmdNr": plan.amdnr.as_ref().map(all),
                } })
            }
        }
    }
}

/// Every file of an install, a character for each byte.
fn files(root: &Path) -> BTreeMap<String, String> {
    walk(root, 20)
        .into_iter()
        .map(|path| {
            let name = path.strip_prefix(root).unwrap().display().to_string();
            let bytes = fs::read(path).unwrap();
            (name, bytes.iter().map(|b| *b as char).collect())
        })
        .collect()
}

/// A result with slashes, without the install's place and without times.
fn plain(value: &Value, root: &str) -> Value {
    match value {
        Value::String(s) => {
            if let Some(name) = program_name(s) {
                return json!(name);
            }
            let s = s.replace("\r\n", "\n").replace('\\', "/");
            json!(s.replace(&root.replace('\\', "/"), "{root}"))
        }
        Value::Array(list) => list.iter().map(|v| plain(v, root)).collect(),
        Value::Object(map) => {
            let mut map: BTreeMap<_, _> = map
                .iter()
                .map(|(k, v)| (k.replace('\\', "/"), plain(v, root)))
                .collect();
            hide_times(&mut map);
            json!(map)
        }
        other => other.clone(),
    }
}

/// The list of compared files has their times.
fn hide_times(files: &mut BTreeMap<String, Value>) {
    if let Some(list) = files.get_mut("amdnr/.bunt-sync-v1") {
        let mut lines: Vec<_> = list
            .as_str()
            .unwrap()
            .lines()
            .map(|l| l.splitn(3, '|').take(2).collect::<Vec<_>>().join("|"))
            .collect();
        lines.sort();
        *list = json!(lines);
    }
}

/// The mark: whether its hash is that of the ini, and the rest of its line. The second line is the hash of the proxy.
fn check_mark(seen: &mut Value, raw: &Value, dir: &TempDir) {
    let bytes = |name: &str| -> Option<Vec<u8>> {
        let files = raw["files"].as_object()?;
        let (_, text) = files.iter().find(|(k, _)| k.replace('\\', "/") == name)?;
        Some(text.as_str().unwrap().chars().map(|c| c as u8).collect())
    };
    let (Some(ini), Some(mark)) = (bytes("bin/OptiScaler.ini"), bytes("bin/OptiScaler.bunt"))
    else {
        return;
    };
    let hash = |content| {
        let file = dir.path().join("hash");
        fs::write(&file, content).unwrap();
        sha256(&file).unwrap()
    };
    let mark = String::from_utf8(mark).unwrap();
    let mut lines = mark.lines();
    let mark = lines.next().unwrap_or("").trim_end();
    if let Some(dll) = lines.next() {
        let name = mark.split_once('|').map_or("winmm.dll", |(_, name)| name);
        assert_eq!(dll, hash(bytes(&format!("bin/{name}")).unwrap()));
    }
    seen["files"]["bin/OptiScaler.bunt"] = json!(mark.replace(&hash(ini), "(the ini)"));
}

/// Runs the cases. Every step must say, change and leave what `tests/known/<name>.txt` has, which was written while the
/// PowerShell launcher's own functions did the same.
pub fn run(name: &str, cases: &[Case]) -> BTreeMap<String, Vec<Value>> {
    let mut results = BTreeMap::new();
    let mut all = vec![];
    for case in cases {
        let played = Played::new(case);
        IS_RUNNING.set(false);
        let real = testing::real(played.dir.path());
        let root = played.kit.root.display().to_string();
        let shared = place(&real.join("packages"));
        let mut ours = vec![];
        let hash = |(name, content): &(&str, Vec<u8>)| {
            let file = played.dir.path().join("hash");
            fs::write(&file, content).unwrap();
            (sha256(&file).unwrap(), format!("(the hash of {name})"))
        };
        let hashes: Vec<_> = case.packages.files.iter().map(hash).collect();
        let mut before = Map::new();
        for (i, step) in case.steps.iter().enumerate() {
            let filled = step.to_string().replace("{root}", &place(&played.kit.root));
            let filled: Value = serde_json::from_str(&filled.replace("{shared}", &shared)).unwrap();
            let raw = played.step(&filled);
            let mut seen = plain(&raw, &root);
            check_mark(&mut seen, &raw, &played.dir);
            let seen = named(seen, &hashes);
            all.push((format!("{} {i}", case.name), short(step)));
            for (part, value) in seen.as_object().unwrap() {
                if part != "files" && !value.is_null() && *value != json!([]) {
                    all.push((format!("{} {i} {part}", case.name), value.clone()));
                }
            }
            // Only what the step changed about them.
            if let Some(files) = seen["files"].as_object() {
                let gone: Vec<_> = before
                    .keys()
                    .filter(|name| !files.contains_key(*name))
                    .collect();
                if !gone.is_empty() {
                    all.push((format!("{} {i} takes away", case.name), json!(gone)));
                }
                for (file, text) in files {
                    match before.get(file) {
                        Some(old) if old == text => {}
                        old => all.push((
                            format!("{} {i} writes {file}", case.name),
                            changed(old, text),
                        )),
                    }
                }
                before = files.clone();
            }
            ours.push(seen);
        }
        results.insert(case.name.to_owned(), ours);
    }
    testing::known_values(name, &[], all);
    results
}

/// With names for the hashes of the packages: each system has other programs in them.
fn named(value: Value, hashes: &[(String, String)]) -> Value {
    match value {
        Value::String(mut text) => {
            for (hash, name) in hashes {
                text = text.replace(hash, name);
            }
            text.into()
        }
        Value::Array(list) => list.into_iter().map(|one| named(one, hashes)).collect(),
        Value::Object(map) => map
            .into_iter()
            .map(|(key, one)| (key, named(one, hashes)))
            .collect(),
        other => other,
    }
}

/// The text of a file, or of one that was there before only the lines that are new or gone.
fn changed(old: Option<&Value>, text: &Value) -> Value {
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let (Some(Value::String(old)), Value::String(new)) = (old, text) else {
        return text.clone();
    };
    let (old, new) = (lines(old), lines(new));
    let gone = old
        .iter()
        .filter(|line| !new.contains(line))
        .map(|line| format!("- {line}"));
    let added = new
        .iter()
        .filter(|line| !old.contains(line))
        .map(|line| format!("+ {line}"));
    let all: Vec<_> = gone.chain(added).collect();
    if all.is_empty() || all.len() > new.len() {
        text.clone()
    } else {
        all.into()
    }
}

/// A step without its long texts.
fn short(step: &Value) -> Value {
    let mut step = step.clone();
    if let Some(text) = step["text"].as_str().filter(|text| text.len() > 60) {
        let name = program_name(text).map(str::to_owned);
        step["text"] = name
            .unwrap_or_else(|| format!("{} characters", text.chars().count()))
            .into();
    }
    let map = step.as_object_mut().unwrap();
    map.retain(|_, value| !value.is_null());
    step
}
