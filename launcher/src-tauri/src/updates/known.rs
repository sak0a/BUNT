//! Versions, releases, checks, notes and updates on made-up cases. What comes of them is in `tests/known/updates*.txt`. It
//! was written while the PowerShell launcher did the same with the same cases.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::releases::{Release, Version, listed};
use super::{check, notes, swap};
use crate::testing::{self, Test};
use crate::text;
use crate::text::Text;
use crate::ui::{Script, Stop};

const VERSIONS: &[&str] = &[
    "2026.12.24.1",
    "v2026.12.24.1",
    "V2026.12.9.2",
    "2026.12.09.2",
    "2026.12.24",
    "2026.12",
    "2026",
    "",
    "1.0",
    "1.0.0",
    "1.0.0.0",
    "1.0.0.1",
    "1.10",
    "1.9",
    "0.0",
    "1.2.3.4.5",
    "2026.12.24-beta",
    "2026.12.24.1 \n",
    " 1.2",
    "v.1.2",
    "vv1.2",
    "1..2",
    "1.2.",
    "1.99999999999",
    "1.2147483647",
    "1.2147483648",
    "bunt-v1.2",
    "x1.2",
];

const HASH: &str = "sha256:27042f4e6eca7d0b2a7ee4026df2ecfa51d3339e6d122aa099118ecd8563bad9";
const GITHUB: &str = "https://github.com/sak0a/BUNT/releases/download";
const BACKUP: &str = "https://example.invalid/Other/BUNT/releases/download";

fn asset(name: &str, url: &str) -> Value {
    json!({ "name": name, "browser_download_url": url, "size": 80_000_000, "digest": HASH })
}

fn release_at(server: &str, tag: &str, number: &str) -> Value {
    let name = format!("BUNT-v{number}.zip");
    json!({
        "tag_name": tag,
        "name": format!("BUNT {tag}"),
        "body": "## Fixed\r\n- One\n\n- Two\r\n",
        "published_at": "2026-12-20T11:00:00Z",
        "draft": false,
        "prerelease": false,
        "assets": [
            asset(&name, &format!("{server}/{tag}/{name}")),
            asset("SHA256SUMS.txt", &format!("{server}/{tag}/SHA256SUMS.txt")),
        ],
    })
}

/// A test version as `tools/bunt_release.py` drafts it: its title, its four files, and no pre-release.
fn test_version(number: &str) -> Value {
    let tag = format!("v{number}");
    let files = [
        format!("BUNT-Setup-v{number}.exe"),
        format!("BUNT-shaders-v{number}.zip"),
        format!("BUNT-v{number}.zip"),
        "SHA256SUMS.txt".to_owned(),
    ];
    let assets = files.map(|name| asset(&name, &format!("{GITHUB}/{tag}/{name}")));
    json!({
        "tag_name": tag,
        "name": format!("BUNT test version {number}"),
        "body": "**This is a test version of BUNT for Windows x64.**\n",
        "published_at": "2026-12-31T11:00:00Z",
        "draft": false,
        "prerelease": false,
        "assets": assets,
    })
}

/// Releases as the servers have them, and with one thing wrong each.
fn releases() -> Vec<Value> {
    let good = || release_at(GITHUB, "v2026.12.24.1", "2026.12.24.1");
    let with = |change: &dyn Fn(&mut Value)| {
        let mut release = good();
        change(&mut release);
        release
    };
    let package = |field: &'static str, value: Value| {
        with(&|release| release["assets"][0][field] = value.clone())
    };
    vec![
        good(),
        release_at(GITHUB, "v2026.12.9.3", "2026.12.9.3"),
        release_at(GITHUB, "v2026.12.24.10", "2026.12.24.10"),
        release_at(GITHUB, "bunt-v2026.11.30", "2026.11.30"),
        release_at(BACKUP, "v2026.12.20", "2026.12.20"),
        release_at(BACKUP, "v2027.1.1", "2027.1.1"),
        // Known by its tag alone.
        json!({ "tag_name": "v2027.2", "assets": [
            { "name": "BUNT-v2027.2.zip", "browser_download_url": format!("{GITHUB}/v2027.2/BUNT-v2027.2.zip") },
        ] }),
        // Twice in the list.
        good(),
        with(&|release| release["name"] = json!("v2026.12.24.1")),
        with(&|release| {
            release["body"] = Value::Null;
            release["published_at"] = Value::Null;
        }),
        with(&|release| release["draft"] = json!(true)),
        with(&|release| release["prerelease"] = json!(true)),
        with(&|release| release["assets"] = json!([])),
        with(&|release| {
            let twice = release["assets"][0].clone();
            release["assets"].as_array_mut().unwrap().push(twice);
        }),
        release_at(GITHUB, "linux-v2026.12.24.1", "2026.12.24.1"),
        release_at(GITHUB, "v2026.12.24.1-beta", "2026.12.24.1"),
        release_at(GITHUB, "v2026.12.24.1", "2026.12.23.1"),
        release_at(GITHUB, "v2026.99999999999", "2026.99999999999"),
        release_at(
            "https://github.com/Other/BUNT/releases/download",
            "v2026.12.24.1",
            "2026.12.24.1",
        ),
        package("name", json!("bunt-v2026.12.24.1.zip")),
        package(
            "browser_download_url",
            json!(format!("{GITHUB}/v1/BUNT-v2026.12.24.1.zip")),
        ),
        package(
            "browser_download_url",
            json!(format!("{GITHUB}/v2026.12.24.1/BUNT-v2026.12.24.1.zip?x")),
        ),
        package("size", json!(0)),
        package("size", Value::Null),
        package("digest", Value::Null),
        package("digest", json!("sha512:00")),
        package("digest", json!(format!("{HASH}0"))),
        package("digest", json!(HASH.to_uppercase())),
        test_version("2026.12.31.1"),
        {
            let mut release = test_version("2026.12.31.2");
            release["prerelease"] = json!(true);
            release
        },
    ]
}

/// The index of the test version in `releases()`. The one after it was published as a pre-release.
const TEST_VERSION: usize = 28;

struct CheckCase {
    version: &'static str,
    /// The index in `releases()`, or an error.
    release: Result<usize, &'static str>,
    play: bool,
    press: &'static str,
}

fn checks() -> Vec<CheckCase> {
    let mut cases = vec![];
    for (version, release) in [
        ("2026.12.24.1", Ok(0)),
        ("2026.12.24", Ok(0)),
        ("2027.1", Ok(0)),
        ("", Ok(0)),
        ("a build", Ok(0)),
        ("2026.12.24.1", Ok(4)),
        ("2026.12.1", Ok(4)),
        ("2026.12.24.1", Ok(6)),
        ("2026.12.24.1", Ok(14)),
        ("2026.12.24.1", Err("No such host is known.")),
        // One test version after the other.
        ("2026.12.30.4", Ok(TEST_VERSION)),
        ("2026.12.31.1", Ok(TEST_VERSION)),
        ("2026.12.30.4", Ok(TEST_VERSION + 1)),
    ] {
        for play in [false, true] {
            for press in ["Yes", "No", "Cancel"] {
                cases.push(CheckCase {
                    version,
                    release,
                    play,
                    press,
                });
            }
        }
    }
    cases
}

type Files = &'static [(&'static str, &'static str)];

struct InstallCase {
    installed: Files,
    package: Files,
    build: &'static str,
    /// The new launcher does not start.
    fail: bool,
}

const INSTALLED: Files = &[
    ("BUNT.exe", "old"),
    ("jaxe Launcher.exe", "old"),
    ("version.txt", "1.0"),
    ("bunt.ini", "Theme=Red"),
    ("gone from the release.md", "old"),
    ("optiscaler/own.ini", "mine"),
    ("bin/bunt-engine.exe", "old"),
    ("bin/bindings.ini", "mine"),
    ("bin/shader-replace/a.dxil", "old"),
    ("bin/shader-replace/own/b.dxil", "mine"),
    ("mods/own.txt", "mine"),
];
const BARE: Files = &[("BUNT.exe", "old"), ("bin/bunt-engine.exe", "old")];
const PACKAGE: Files = &[
    ("BUNT.exe", "new"),
    ("jaxe Launcher.exe", "new"),
    ("release-notes.md", "new"),
    ("version.txt", "0.9"),
    ("bunt.ini", "Theme=Gold"),
    ("profiles.json", "{}"),
    ("winpos.json", "{}"),
    ("data/x", "new"),
    ("backups/x", "new"),
    ("cache/x", "new"),
    ("logs/x", "new"),
    ("ultrawide/x", "new"),
    ("mods/readme.txt", "new"),
    ("bin/mods/x", "new"),
    ("optiscaler/new.dll", "new"),
    ("launcher/01-start.ps1", "new"),
    ("bin/bunt-engine.exe", "new"),
    ("bin/bindings.ini", "new"),
    ("bin/shader-replace/a.dxil", "new"),
    ("bin/shader-replace/c/d.dxil", "new"),
];
const NO_ENGINE: Files = &[("BUNT.exe", "new"), ("release-notes.md", "new")];
const NO_PROGRAM: Files = &[("release-notes.md", "new"), ("bin/bunt-engine.exe", "new")];
const IN_THE_WAY: Files = &[
    ("BUNT.exe", "old"),
    ("version.txt", "1.0"),
    ("release-notes.md/x", "mine"),
];

fn installs() -> Vec<InstallCase> {
    let case = |installed, package, build, fail| InstallCase {
        installed,
        package,
        build,
        fail,
    };
    vec![
        case(INSTALLED, PACKAGE, "2.0.0", false),
        case(INSTALLED, PACKAGE, "2.0.0", true),
        case(BARE, PACKAGE, "2.0", false),
        case(BARE, PACKAGE, "2.0", true),
        case(INSTALLED, NO_ENGINE, "2.0", false),
        case(INSTALLED, NO_PROGRAM, "2.0", false),
        case(INSTALLED, PACKAGE, "2", false),
        case(IN_THE_WAY, PACKAGE, "2.0", false),
    ]
}

fn put_files(dir: &Path, files: Files) {
    for (path, content) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

/// Every file with its content. The folder for shaders that are kept has the time in its name.
fn tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, found: &mut BTreeMap<String, String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
                continue;
            }
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let name = match name.strip_prefix("backups/shaders-") {
                Some(rest) => {
                    let (time, file) = rest.split_once('/').unwrap();
                    assert!(time.len() == 19 && time.split('-').count() == 3, "{time}");
                    format!("backups/shaders-TIME/{file}")
                }
                None => name,
            };
            found.insert(name, fs::read_to_string(&path).unwrap());
        }
    }
    let mut found = BTreeMap::new();
    walk(dir, dir, &mut found);
    found
}

/// Notes of a release (its index in `releases()`), and files beside the launcher.
const NOTES: &[(i32, Files)] = &[
    (0, &[]),
    (8, &[]),
    (9, &[]),
    (
        0,
        &[
            ("RELEASE.md", " \n"),
            ("changelog.txt", "later"),
            ("RELEASE.txt", "\u{feff}# One\r\ntwo\n"),
        ],
    ),
];

fn parsed() -> Vec<Release> {
    let parse = |release| serde_json::from_value(release).unwrap();
    releases().into_iter().map(parse).collect()
}

#[test]
fn versions_are_read_and_ordered_as_known() {
    let own: Vec<_> = VERSIONS.iter().map(|text| Version::parse(text)).collect();
    let shown = |version: &Version| version.to_string();
    let read = VERSIONS
        .iter()
        .zip(&own)
        .map(|(text, version)| (format!("{text:?}"), version.as_ref().map(shown).into()));
    let read: Vec<(String, Value)> = read.collect();
    let mut sorted: Vec<_> = own.iter().flatten().collect();
    sorted.sort();
    let sorted = sorted.into_iter().map(shown).collect::<Vec<_>>();
    let all = read
        .into_iter()
        .chain([("in order".to_owned(), sorted.into())]);
    testing::known_values("updates-versions", &[], all);
}

#[test]
fn the_known_releases_have_a_package_and_are_listed() {
    let releases = parsed();
    let mut all = vec![];
    for (i, release) in releases.iter().enumerate() {
        let url = |catalog| release.package(catalog).map(|p| p.asset.url.clone());
        all.push((
            format!("{i} {}", release.tag_name),
            json!({ "update": url(false), "catalog": url(true) }),
        ));
    }
    let list = listed(releases);
    let list: Vec<_> = list
        .into_iter()
        .map(|l| [l.number, l.day, l.release.page()])
        .collect();
    assert_eq!(list.len(), 5);
    assert_eq!(list[0][0], "2026.12.31.1");
    all.push(("listed".to_owned(), json!(list)));
    testing::known_values("updates-releases", &[], all);
}

/// What the player reads, whether the update is installed and whether the game starts.
fn checked(case: &CheckCase, releases: &[Release]) -> (Vec<String>, bool, bool) {
    let latest = || match case.release {
        Ok(i) => Ok(releases[i].clone()),
        Err(error) => Err(std::io::Error::other(error)),
    };
    let button = ["Yes", "No", "Cancel"]
        .iter()
        .position(|name| *name == case.press);
    let ui = Script::answering(&[button]);
    let mut installed = false;
    let play = check::decide(case.version, &ui, case.play, latest(), |_| {
        installed = true;
        Ok(())
    });
    (ui.told(), installed, play.unwrap())
}

#[test]
fn a_check_asks_and_does_what_is_known() {
    let releases = parsed();
    let all = checks().into_iter().map(|case| {
        let (told, installed, play) = checked(&case, &releases);
        let release = match case.release {
            Ok(i) => format!("{} ({i})", releases[i].tag_name),
            Err(error) => error.to_owned(),
        };
        let what = format!(
            "{:?} sees {release}, before play {}, {}",
            case.version, case.play, case.press
        );
        (
            what,
            json!({ "told": told, "installed": installed, "play": play }),
        )
    });
    testing::known_values("updates-checks", &[], all.collect::<Vec<_>>());
}

#[test]
fn one_test_version_leads_to_the_next() {
    let releases = parsed();
    assert_eq!(
        releases[TEST_VERSION].name,
        "BUNT test version 2026.12.31.1"
    );
    let package = releases[TEST_VERSION].package(true).unwrap();
    assert_eq!(package.asset.name, "BUNT-v2026.12.31.1.zip");
    assert!(releases[TEST_VERSION].sums(package).is_some());
    let mut seen = 0;
    for case in checks() {
        let Ok(release @ TEST_VERSION..) = case.release else {
            continue;
        };
        seen += 1;
        let (told, installed, _) = checked(&case, &releases);
        let asks = "New version 2026.12.31.1 (you have 2026.12.30.4)";
        match (case.version, release) {
            ("2026.12.30.4", TEST_VERSION) => {
                assert!(told[0].starts_with(asks), "{told:?}");
                assert_eq!(installed, case.press == "Yes");
            }
            // The one that is there, silent before Play.
            (_, TEST_VERSION) => {
                let latest = "You have the latest version (2026.12.31.1).".to_owned();
                assert_eq!(told, if case.play { vec![] } else { vec![latest] });
                assert!(!installed);
            }
            // Nobody gets a pre-release, which is why a test version is none.
            _ => assert!(!installed && !told[0].starts_with("New version")),
        }
    }
    assert_eq!(seen, 18);
}

#[test]
fn the_known_notes_are_shown() {
    let releases = parsed();
    let mut all = vec![];
    for (n, (i, files)) in NOTES.iter().enumerate() {
        let test = testing::ctx(&format!("updates-notes-{n}"));
        put_files(&test.ctx.install.root, files);
        let notes = notes::local(&test.ctx.install.root)
            .unwrap_or_else(|| notes::of(&releases[*i as usize]));
        let shown = json!({ "title": notes.title, "day": notes.day, "text": notes.text });
        all.push((format!("{n}"), shown));
    }
    testing::known_values("updates-notes", &[], all);
}

fn installed(i: usize, case: &InstallCase) -> (Test, String) {
    let test = testing::ctx(&format!("updates-known-{i}"));
    let root = &test.ctx.install.root;
    fs::remove_dir_all(root).unwrap();
    put_files(root, case.installed);
    let source = swap::prepare(root).unwrap();
    put_files(&source, case.package);
    let restart = || match case.fail {
        true => Err(text!("updates.noWindow").into()),
        false => Ok(()),
    };
    let result = swap::replace(root, &source, case.build, &|| Ok(()), &restart);
    let _ = swap::settle(root);
    let told = match result {
        Err(Stop::Failed(lines)) => lines.iter().map(Text::english).collect(),
        _ => String::new(),
    };
    (test, told)
}

#[test]
fn an_update_leaves_the_known_files_and_says_what_is_known() {
    let mut all = vec![];
    for (i, case) in installs().iter().enumerate() {
        let (test, told) = installed(i, case);
        let files = tree(&test.ctx.install.root);
        all.push((format!("{i} says"), told.replace('\\', "/").into()));
        all.extend(
            files
                .into_iter()
                .map(|(name, content)| (format!("{i} {name}"), content.into())),
        );
    }
    testing::known_values("updates-installs", &[], all);
}
