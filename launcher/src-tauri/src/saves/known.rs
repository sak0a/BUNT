//! The save functions at work on made-up folders. What they say and what they leave is in `tests/known/saves.txt`. It was
//! written while the PowerShell launcher did the same work on twins of these folders and left the same.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use chrono::{DateTime, Datelike, Local, Utc};
use regex::Regex;

use super::sources::{Homes, Source};
use super::tests::{Files, TITLE, account_in, content, set_runs, slot, with_game};
use super::tree::Lock;
use super::*;
use crate::testing::{self, Test};
use crate::text::Arg;
use crate::ui::{Console, Script, Stop};

mod cases;
pub use cases::PICKED;
use cases::{FIRST, SECOND, cases, data, unfinished};

/// Does a step and returns what the player reads.
fn ours(test: &Test, step: &str) -> String {
    // Two backups in one millisecond would count as one, as their names are times.
    std::thread::sleep(std::time::Duration::from_millis(2));
    let mut words = step.splitn(3, ' ');
    let (word, one, two) = (
        words.next().unwrap_or_default(),
        words.next().unwrap_or_default(),
        words.next(),
    );
    let rest = step
        .split_once(' ')
        .map(|(_, rest)| rest)
        .unwrap_or_default();
    let ui = Script::default();
    let result = match word {
        "import" => place(test)
            .and_then(|p| import::run(&p, Path::new(one), false, &ui))
            .inspect(|()| home::see_import(test, Path::new(one))),
        "restore" => place(test).and_then(|p| import::run(&p, Path::new(one), true, &ui)),
        "restore-newest" => place(test).and_then(|p| {
            let newest = sources::backups(&p)
                .into_iter()
                .max_by_key(|s| s.path.clone());
            import::run(&p, &newest.unwrap().path, true, &ui)
        }),
        "bundled" => install_bundled(test),
        "backup" => backup_before_start(test).flatten(),
        "migrate" => initialize_title(test, TITLE),
        "export" => place(test).and_then(|p| portable::export(&p, Path::new(one), &ui)),
        "benchmark" => initialize_benchmark(test, Path::new(one)),
        "reset-game" => tools::reset_game(test, &ui),
        "runs" => {
            set_runs(one == "yes");
            Ok(())
        }
        "profile" => set_identity(test, &active_identity(test), false),
        "new" => profiles::create(&test.install, rest, None, &ui)
            .and_then(|id| set_identity(test, &id, true)),
        "copy" => profiles::create(&test.install, one, Some(&place(test).unwrap()), &ui)
            .and_then(|id| set_identity(test, &id, true)),
        "rename" => profiles::rename(&test.install, one, two.unwrap())
            .and_then(|()| set_identity(test, one, true)),
        "select" => set_identity(test, one, true),
        "list" => return identity_list(test),
        "names" => {
            let all = profiles::all(&test.install).unwrap();
            let all: Vec<_> = all.iter().map(|p| format!("{}={}", p.id, p.name)).collect();
            return all.join("|");
        }
        "account" => return account(test),
        "seen" => {
            home::see_import(test, &test.install.former_home());
            Ok(())
        }
        "newer" => {
            return home::newer(test).map_or_else(
                || "nothing".to_owned(),
                |newer| {
                    let date = chrono::DateTime::<chrono::Local>::from(newer.date);
                    let date = date.format("%Y-%m-%d %H:%M:%S");
                    let path = newer.from.join("saves");
                    format!("{}; {}; {date}", newer.profile, path.display())
                },
            );
        }
        "sources" => {
            let dir = test.dir();
            let homes = Homes {
                known: vec![dir.join("jaxe"), dir.to_owned()],
                around: Some(dir.to_owned()),
                apps: ["local", "roaming", "LocalLow"].map(|n| dir.join(n)).into(),
            };
            return listed(sources::others(&place(test).unwrap(), &homes), true);
        }
        "backups" => return listed(sources::backups(&place(test).unwrap()), false),
        _ => panic!("no such step: {step}"),
    };
    match result {
        Ok(()) => ui.told().pop().unwrap_or_else(|| "nothing".to_owned()),
        Err(Stop::Cancelled) => "cancelled".to_owned(),
        Err(Stop::Failed(lines)) => {
            let lines: Vec<_> = lines.iter().map(Text::english).collect();
            let shown = matches!(word, "import" | "restore" | "restore-newest" | "reset-game");
            format!("{}{}", if shown { "" } else { "error: " }, lines.join("\n"))
        }
    }
}

fn listed(mut sources: Vec<Source>, dates: bool) -> String {
    sources.sort_by_key(|source| source.path.to_string_lossy().to_lowercase());
    let line = |source: &Source| {
        let name = match &source.name {
            Arg::Plain(name) => name.clone(),
            Arg::Text(text) => text.english(),
        };
        let date = chrono::DateTime::<chrono::Utc>::from(source.date);
        let date = date.format("; %Y-%m-%d %H:%M:%S").to_string();
        let date = if dates { date.as_str() } else { "" };
        format!("{name}; {}; {}{date}", source.path.display(), source.slots)
    };
    sources.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// What a case said and left, without what is another one each time: the folder, ids and times.
#[derive(Debug, PartialEq)]
struct Outcome {
    said: Vec<String>,
    /// Several can have one name once the ids are taken out.
    files: BTreeMap<String, Vec<String>>,
}

fn outcome(dir: &Path, said: Vec<String>, loose: bool) -> Outcome {
    let patterns = [
        (
            r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}",
            "GUID",
        ),
        (r"\b[0-9a-f]{32}\b", "ID"),
    ]
    .map(|(pattern, name)| (Regex::new(pattern).unwrap(), name));
    let mut files: Vec<(String, String)> = vec![];
    for (name, data) in expanded(dir) {
        let data = data.map_or_else(
            || "(empty)".to_owned(),
            |d| String::from_utf8_lossy(&d).into(),
        );
        let time = if name.ends_with("manifest") && !name.contains(".zip") {
            let time = fs::metadata(dir.join(&name)).unwrap().modified().unwrap();
            let time = DateTime::<Utc>::from(time);
            // The cases have moments of their own. A ZIP has the time of the clock on the wall.
            if time.year() == 2023 {
                time.format(" at %F %T").to_string()
            } else {
                time.with_timezone(&Local).format(" at %F %T").to_string()
            }
        } else {
            String::new()
        };
        files.push((name, data + &time));
    }
    // New backups by their order.
    let stamp = Regex::new(r"save-20[^0]\d{5}-\d{6}-\d{3}|save-202[1-9]\d{4}-\d{6}-\d{3}").unwrap();
    let texts = files.iter().map(|(name, _)| name).chain(&said);
    let mut stamps: Vec<String> = texts
        .flat_map(|text| stamp.find_iter(text).map(|m| m.as_str().to_owned()))
        .collect();
    stamps.sort();
    stamps.dedup();
    let known = [FIRST, SECOND];
    let plain = |text: &str| {
        let mut text = text.replace(&*dir.to_string_lossy(), "@");
        for (i, stamp) in stamps.iter().enumerate() {
            text = text.replace(stamp, &format!("save-#{i}"));
        }
        for (pattern, name) in &patterns {
            let replaced = pattern.replace_all(&text, |m: &regex::Captures| {
                let same = m[0].bytes().all(|b| b == m[0].as_bytes()[0]);
                let fixed = same || known.contains(&&m[0]) || m[0].starts_with("00000000-");
                if fixed {
                    m[0].to_owned()
                } else {
                    (*name).to_owned()
                }
            });
            text = replaced.into_owned();
        }
        text
    };
    let say = |text: String| {
        let text = plain(&text).replace('\\', "/").replace("\r\n", "\n");
        match text.split_once(' ') {
            Some((first, _)) if loose => first.to_owned(),
            _ => text,
        }
    };
    let mut same: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, data) in &files {
        same.entry(plain(name)).or_default().push(plain(data));
    }
    same.values_mut().for_each(|all| all.sort());
    Outcome {
        said: said.into_iter().map(say).collect(),
        files: same,
    }
}

/// The content of the folder, with that of an exported file in place of the file.
fn expanded(dir: &Path) -> Files {
    let mut files = content(dir);
    let zip = dir.join("out.zip");
    if files.remove("out.zip").is_some() {
        let mut archive = zip::ZipArchive::new(File::open(zip).unwrap()).unwrap();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            let mut data = vec![];
            entry.read_to_end(&mut data).unwrap();
            files.insert(format!("out.zip/{}", entry.name()), Some(data));
        }
    }
    files
}

fn place_for(i: usize) -> Test {
    with_game(testing::ctx(&format!("saves-known-{i}")))
}

fn steps(test: &Test, steps: &[&str]) -> Vec<String> {
    let dir = test.dir().to_string_lossy();
    steps
        .iter()
        .map(|step| ours(test, &step.replace('@', &dir)))
        .collect()
}

#[test]
fn every_step_says_and_leaves_what_is_known() {
    let mut all = vec![];
    for (i, case) in cases().iter().enumerate() {
        let test = place_for(i);
        (case.make)(test.dir());
        let lock = (case.name == "held").then(|| Lock::take(&data(test.dir())).unwrap());
        set_runs(false);
        let said = steps(&test, case.steps);
        set_runs(false);
        drop(lock);
        let outcome = outcome(test.dir(), said, case.loose);
        let said = case.steps.iter().zip(outcome.said);
        all.extend(said.map(|(step, said)| (format!("{} {step}", case.name), said.into())));
        let files = outcome.files.into_iter();
        all.extend(files.map(|(name, data)| (format!("{}   {name}", case.name), data.into())));

        if case.name == "export" {
            // What was exported can be restored.
            let place = place(&test).unwrap();
            slot(&account_in(&place.saves()), "SARC0001", 9, "newer");
            import::run(&place, &test.dir().join("out.zip"), true, &Console).unwrap();
            let now = content(&place.here());
            assert!(now.keys().any(|name| name.ends_with("SARC0001~f3a9/v3/0")));
            assert!(!now.keys().any(|name| name.contains("v9")));
            assert_eq!(now["storage/state"].as_deref(), Some(&b"mine"[..]));
        }
    }
    testing::known_values("saves", &[], all);
}

/// A slot's folder without a version is no slot, as for the engine. The PowerShell launcher took it for a broken save,
/// which stopped the backup before every start, hid the backups that held one and refused an export.
#[test]
fn a_slot_that_never_finished_a_save_stops_nothing() {
    let test = place_for(900);
    unfinished(test.dir());
    set_runs(false);
    let said = steps(&test, &["backups", "backup", "backups", "export @/out.zip"]);
    let ours = outcome(test.dir(), said, false);
    let auto = "@/local/jaxe/backups/7952987A/auto";
    let old = format!("Before launch; {auto}/save-#0/saves; SARC0001");
    let both = format!("{old}\nBefore launch; {auto}/save-#1/saves; SARC0001");
    assert_eq!(ours.said, [&old, "nothing", &both, "nothing"]);

    // A backup and the exported file, each with the whole folder.
    let account = "saves/0009000000000001/00000000-0000-0000-0000-00007952987a";
    let copy = format!("{}/save-#1/{account}", &auto[2..]);
    for name in [
        format!("{copy}/SARC0001~f3a9/v3/0"),
        format!("{copy}/SARC0004~f3a9/v1.new/0"),
        format!("out.zip/{account}/SARC0001~f3a9/v3/0"),
        format!("out.zip/{account}/SARC0004~f3a9/v1.new/0"),
    ] {
        assert!(ours.files.contains_key(&name), "{name}");
    }
}
