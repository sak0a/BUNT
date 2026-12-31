//! The saves here are made up, as in the other tests of this area. Nothing outside the test's own folder is touched.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::sources::{self, Homes};
use super::super::tests::{Files, TITLE, account_in, content, install, put, set_runs, slot};
use super::super::tools;
use super::super::tree::harm::{self, Harm};
use super::*;
use crate::launch::Run;
use crate::start::{How, start};
use crate::testing::{self, Test};
use crate::text::Text;
use crate::ui::{Console, Pick, Script};

const SECOND: &str = "0123456789abcdef0123456789abcdef";

/// A PC on which Jaxe or an older BUNT was used: something of every kind, and a cache.
pub(crate) fn used(name: &str) -> Test {
    let test = install(name);
    let old = test.dir().join("local/jaxe");
    let title = old.join("data").join(TITLE);
    slot(&account_in(&title.join("saves")), "SARC0001", 3, "my story");
    slot(
        &account_in(&title.join("saves")),
        "Player",
        1,
        "my settings",
    );
    for (file, text) in [
        ("storage/state", "mine"),
        ("settings.ini", "choices"),
        ("launcher-wrote.ini", "record"),
        ("hud.ini", "hud"),
        ("pad.ini", "pad"),
        ("save-labels.txt", "SARC0001=Heist"),
    ] {
        put(title.join(file), text);
    }
    put(old.join("data/translation-workers.txt"), "4");
    let backup = old
        .join("backups")
        .join(TITLE)
        .join("auto/save-20261201-120000-000");
    slot(&account_in(&backup.join("saves")), "SARC0001", 2, "earlier");
    let second = old.join("save-identities").join(SECOND);
    put(second.join("name.txt"), "Second");
    slot(
        &account_in(&second.join("data").join(TITLE).join("saves")),
        "SARC0002",
        1,
        "other",
    );
    put(old.join("save-identities/active.txt"), "default");
    put(old.join("bindings.ini"), "Jump = Space");
    put(old.join("mods/night.asi"), "mod");
    put(old.join("mfg/winmm.dll"), "tool");
    put(old.join("themes/mine.json"), "{}");
    put(old.join("backgrounds/kept.json"), "{}");
    put(old.join("last-cache.txt"), "D:\\cache");
    put(old.join("cache/pipelines/drawn-pipelines.txt"), "gigabytes");
    put(old.join("notes of mine.txt"), "not ours");
    // The layouts of the Play page are in the new folder since the first release.
    put(
        test.dir().join("local/BUNT/play-layouts/layouts.json"),
        "[]",
    );
    test
}

/// Every file of the old folder with its content and time.
pub(crate) fn old(test: &Test) -> Vec<(String, Vec<u8>, std::time::SystemTime)> {
    let root = test.dir().join("local/jaxe");
    let files = content(&root).into_iter();
    files
        .map(|(name, data)| {
            let changed = fs::metadata(root.join(&name)).unwrap().modified().unwrap();
            (name, data.unwrap_or_default(), changed)
        })
        .collect()
}

fn own(test: &Test) -> Files {
    let mut files = content(&test.dir().join("local/BUNT"));
    assert_eq!(
        files.remove("play-layouts/layouts.json"),
        Some(Some(b"[]".to_vec()))
    );
    without_times(files)
}

/// Without the one file that is not a copy: when the last story save of each profile was made in the old folder.
fn without_times(mut files: Files) -> Files {
    if let Some(times) = files.remove("data/jaxe-saves.txt").flatten() {
        let times = String::from_utf8(times).unwrap();
        for line in times.lines() {
            let words: Vec<_> = line.split(' ').collect();
            let [id, title, time] = words[..] else {
                panic!("{times}")
            };
            assert!(
                ["default", SECOND].contains(&id) && title == TITLE,
                "{times}"
            );
            assert!(time.parse::<u64>().is_ok(), "{times}");
        }
    }
    files
}

/// What the new folder has to have: everything of the old one but the cache and what is not ours.
fn wanted(test: &Test) -> Files {
    let mut files = content(&test.dir().join("local/jaxe"));
    files.retain(|name, _| !name.starts_with("cache/") && name != "notes of mine.txt");
    assert!(files.len() > 20, "{files:?}");
    files
}

#[test]
fn the_first_start_copies_everything_and_leaves_the_old_folder_as_it_was() {
    let test = used("home-first");
    let (before, wanted) = (old(&test), wanted(&test));
    let [new, shared] = ["BUNT", "jaxe"].map(|name| test.dir().join("local").join(name));
    assert_eq!(test.install.shared(), shared);

    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    assert_eq!(own(&test), wanted);
    assert_eq!(old(&test), before);
    assert_eq!(test.install.shared(), new);
    // Everything asks there from now on: the saves, a profile, and the cache where it was.
    assert_eq!(super::super::data_root(&test), new.join("data"));
    assert_eq!(profiles::all(&test.install).unwrap().len(), 2);
    assert_eq!(test.install.cache(&test.settings()), shared.join("cache"));
    // The game shows when a save was made.
    let save = |home: &Path| {
        let account = account_in(&home.join("data").join(TITLE).join("saves"));
        fs::metadata(account.join("SARC0001~f3a9/v3/manifest"))
            .unwrap()
            .modified()
            .unwrap()
    };
    assert_eq!(save(&new), save(&shared));

    // A later start changes nothing, whatever happens in the old folder.
    let story = account_in(&shared.join("data").join(TITLE).join("saves"));
    slot(&story, "SARC0001", 4, "played on in Jaxe");
    assert_eq!(make(&test.install, &Console), Ok(Made::Before));
    assert_eq!(own(&test), wanted);
}

#[test]
fn a_copy_that_fails_anywhere_leaves_everybody_with_the_old_folder() {
    let try_all = |harm: Harm| {
        for at in 1.. {
            let test = used(&format!("home-fault-{harm:?}"));
            let (before, wanted) = (old(&test), wanted(&test));
            harm::plan(at, harm);
            let result = make(&test.install, &Console);
            if !harm::came() {
                assert_eq!(result, Ok(Made::Copied));
                assert!(at > 40, "{at}");
                break;
            }
            assert_eq!(old(&test), before, "{harm:?} {at}");
            if result.is_ok() {
                // Only what comes after the last step can fail without a word.
                assert_eq!(result, Ok(Made::Copied));
                assert!(test.install.has_own_home());
            } else {
                assert_eq!(
                    test.install.shared(),
                    test.dir().join("local/jaxe"),
                    "{harm:?} {at}"
                );
                assert!(!test.dir().join("local/BUNT/data").exists());
                if harm != Harm::Forever {
                    assert_eq!(own(&test), Files::new(), "{harm:?} {at}");
                }
            }
            // As after a crash, a power cut or a full drive: the next start does it, from what is there then.
            assert!(make(&test.install, &Console).is_ok(), "{harm:?} {at}");
            let mut now = own(&test);
            now.remove(NOTE);
            now.retain(|_, data| data.is_some());
            assert_eq!(now, wanted, "{harm:?} {at}");
            assert_eq!(old(&test), before);
            assert_eq!(make(&test.install, &Console), Ok(Made::Before));
            assert!(!test.dir().join("local/BUNT").join(NOTE).exists());
        }
    };
    std::thread::scope(|scope| {
        for harm in [Harm::Once, Harm::Forever, Harm::Half, Harm::Wrong] {
            scope.spawn(move || try_all(harm));
        }
    });
}

/// Does something once, when so many of the folders are copied.
struct Meanwhile<F: Fn()>(AtomicUsize, F);

impl<F: Fn() + Send + Sync> Ui for Meanwhile<F> {
    fn step(&self, _: Text, part: Option<f64>) {
        if part == Some(1.0) && self.0.fetch_sub(1, Ordering::Relaxed) == 1 {
            self.1();
        }
    }
    fn ask(&self, _: Question) -> Option<usize> {
        None
    }
    fn toast(&self, _: &'static str, _: Text) {}
    fn pick(&self, _: Pick) -> Option<PathBuf> {
        None
    }
    fn cancelled(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Game,
    Save,
}

/// Lets a game start, or somebody save, once everything is copied. The last question whether to go on comes then.
struct Late(PathBuf, Change, AtomicUsize);

impl Ui for Late {
    fn step(&self, _: Text, _: Option<f64>) {}
    fn ask(&self, _: Question) -> Option<usize> {
        None
    }
    fn toast(&self, _: &'static str, _: Text) {}
    fn pick(&self, _: Pick) -> Option<PathBuf> {
        None
    }
    fn cancelled(&self) -> bool {
        let entries = fs::read_dir(self.0.join("BUNT")).unwrap();
        let mut paths = entries.map(|entry| entry.unwrap().path());
        let stage = paths.find(|path| name_of(path).starts_with(STAGE));
        let files = |data: PathBuf| {
            let files = content(&data);
            files
                .keys()
                .filter(|name| *name != SEEN && files[*name].is_some())
                .count()
        };
        let is_copied = stage.is_some_and(|stage| {
            stage.join(DATA).is_dir() && files(stage.join(DATA)) == files(self.0.join("jaxe/data"))
        });
        if is_copied && self.2.fetch_add(1, Ordering::Relaxed) == 0 {
            match self.1 {
                Change::Game => set_runs(true),
                Change::Save => put(
                    self.0.join("jaxe/data").join(TITLE).join("saves/more"),
                    "now",
                ),
            }
        }
        false
    }
}

#[test]
fn a_save_made_during_the_copy_or_a_game_that_starts_makes_it_start_over() {
    let test = used("home-meanwhile");
    let backup = test
        .dir()
        .join("local/jaxe/backups")
        .join(TITLE)
        .join("auto/more");
    // In the folder that is being copied, and in one that was done before.
    for (n, file) in [(1, "one"), (3, "three")] {
        let ui = Meanwhile(AtomicUsize::new(n), || put(backup.join(file), "now"));
        let said = make(&test.install, &ui);
        assert_eq!(said, Err(text!("saves.changed").into()), "{file}");
        assert!(backup.join(file).is_file());
        assert!(!test.install.has_own_home());
        assert_eq!(own(&test), Files::new());
    }

    let ui = Meanwhile(AtomicUsize::new(3), || set_runs(true));
    assert_eq!(make(&test.install, &ui), Err(text!("saves.close").into()));
    set_runs(false);
    // Right before the last step, when all other parts are in their places already.
    for (change, why) in [
        (Change::Game, text!("saves.close")),
        (Change::Save, text!("saves.changed")),
    ] {
        let ui = Late(test.dir().join("local"), change, AtomicUsize::new(0));
        assert_eq!(make(&test.install, &ui), Err(why.into()), "{change:?}");
        assert_eq!(ui.2.load(Ordering::Relaxed), 1);
        assert_eq!(test.install.shared(), test.dir().join("local/jaxe"));
        assert_eq!(own(&test), Files::new());
        set_runs(false);
    }
    set_runs(true);
    assert_eq!(make(&test.install, &Console), Ok(Made::Later));
    assert_eq!(own(&test), Files::new());
    set_runs(false);
    let more = test
        .dir()
        .join("local/jaxe/data")
        .join(TITLE)
        .join("saves/more");
    fs::remove_file(more).unwrap();
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    assert_eq!(own(&test), wanted(&test));
}

#[test]
fn what_somebody_put_there_is_never_overwritten() {
    let test = used("home-taken");
    let theirs = test.file("local/BUNT/backups/mine", "keep");
    let said = make(&test.install, &Console).unwrap_err();
    let path = test.dir().join("local/BUNT/backups");
    assert_eq!(said, text!("saves.homeTaken", &path.display()).into());
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "keep");
    // Nor when a note of an earlier start names it, as it is not as that start left it.
    let mods = test.file("local/BUNT/mods/night.asi", "mod");
    let copied = mark(&entries(mods.parent().unwrap()).unwrap()).unwrap();
    let note = test.file(
        &format!("local/BUNT/{NOTE}"),
        format!("0123 backups\r\n{copied} mods"),
    );
    for _ in 0..2 {
        assert_eq!(make(&test.install, &Console).unwrap_err(), said);
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "keep");
        assert!(!mods.exists(), "a copy nobody uses");
        assert!(note.exists());
        assert!(!test.install.has_own_home());
    }
    fs::rename(path, test.dir().join("away")).unwrap();
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    assert_eq!(own(&test), wanted(&test));

    // An install in the folder has mods of its own there. To move those away would be the wrong advice.
    let test = used("home-taken-install");
    test.file("local/BUNT/mods/own.asi", "");
    let root = test.dir().join("local/BUNT");
    let install = Install::new(root.clone(), test.dir().join("local"));
    let said = make(&install, &Console).unwrap_err();
    assert_eq!(said, text!("saves.homeInstall", &root.display()).into());
}

/// Every place at which a crash or a power cut can end the last steps, with the player going on in an older version
/// before the next start: that one makes a new backup and takes the oldest away.
#[test]
fn what_a_power_cut_leaves_heals_by_itself_whatever_happened_since() {
    let mut half = 0;
    for at in 1.. {
        let test = used("home-cut");
        harm::plan(at, Harm::Forever);
        let _ = make(&test.install, &Console);
        if !harm::came() || test.install.has_own_home() {
            break;
        }
        half += usize::from(test.dir().join("local/BUNT/backups").exists());
        let backups = test
            .dir()
            .join("local/jaxe/backups")
            .join(TITLE)
            .join("auto");
        fs::remove_dir_all(backups.join("save-20261201-120000-000")).unwrap();
        put(backups.join("save-20261202-120000-000/x"), "newer");
        fs::remove_file(test.dir().join("local/jaxe/mods/night.asi")).unwrap();
        assert_eq!(make(&test.install, &Console), Ok(Made::Copied), "{at}");
        assert_eq!(own(&test), wanted(&test), "{at}");
    }
    // `backups` comes first, so all other parts and `data` were missing at one time.
    assert!(half >= PARTS.len(), "{half}");
}

#[test]
fn two_launchers_that_start_together_make_one_copy() {
    let test = used("home-together");
    let (before, wanted) = (old(&test), wanted(&test));
    let made: Vec<_> = std::thread::scope(|scope| {
        let all: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| make(&test.install, &Console)))
            .collect();
        all.into_iter()
            .map(|one| one.join().unwrap().unwrap())
            .collect()
    });
    assert_eq!(
        made.iter().filter(|one| **one == Made::Copied).count(),
        1,
        "{made:?}"
    );
    assert_eq!(
        made.iter().filter(|one| **one == Made::Before).count(),
        3,
        "{made:?}"
    );
    assert_eq!(own(&test), wanted);
    assert_eq!(old(&test), before);
}

#[test]
fn a_pc_without_jaxe_begins_with_the_own_folder() {
    let test = install("home-new");
    assert_eq!(make(&test.install, &Console), Ok(Made::New));
    let new = test.dir().join("local/BUNT");
    assert_eq!(test.install.shared(), new);
    assert_eq!(test.install.cache(&test.settings()), new.join("cache"));
    assert!(!test.dir().join("local/jaxe").exists());
    // Jaxe comes later, with a cache of its own. BUNT stays with what it has.
    test.file("local/jaxe/data/x", "");
    test.file("local/BUNT/cache/x", "");
    test.file("local/jaxe/cache/x", "");
    assert_eq!(test.install.shared(), new);
    assert_eq!(test.install.cache(&test.settings()), new.join("cache"));
}

/// Many move the whole folder to another drive with a junction, because of the cache.
#[test]
fn an_old_folder_out_of_reach_is_never_taken_for_none() {
    let test = used("home-away");
    let wanted = wanted(&test);
    let [local, drive, away] = ["local", "drive", "away"].map(|name| test.dir().join(name));
    let jaxe = local.join("jaxe");
    fs::rename(&jaxe, &away).unwrap();
    testing::link(&drive, &jaxe);
    fs::remove_dir_all(local.join("BUNT")).unwrap();
    let dead = out_of_reach(&jaxe);
    assert_eq!(make(&test.install, &Console), Err(dead.clone()));
    assert!(!local.join("BUNT").exists(), "nothing is made");
    // The player hears why, can try again, and nobody starts a game without the saves.
    let ui = Script::answering(&[Some(0), Some(1)]);
    first_start(&test.ctx, &ui).unwrap();
    let told = ui.told();
    assert_eq!(told.len(), 2, "{told:?}");
    let first = text!("saves.homeAway").english();
    let path = jaxe.display().to_string();
    assert!(
        told.iter()
            .all(|told| told.starts_with(&first) && told.contains(&path))
    );
    assert_eq!(told_quietly(&test), 1);
    let settings = test.settings();
    let start = start(
        &test.ctx,
        &Script::default(),
        &settings,
        &How::new(Run::Play),
    );
    assert_eq!(start.map(|_| ()), Err(dead));
    // The drive is back.
    fs::rename(&away, &drive).unwrap();
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    let copied = without_times(content(&local.join("BUNT")));
    assert_eq!(copied, wanted);
    let is_link = fs::symlink_metadata(&jaxe)
        .unwrap()
        .file_type()
        .is_symlink();
    assert!(is_link && jaxe.join("data").is_dir(), "the link stays");
}

/// To remove the link, which the text for one inside a folder advises, would begin a game without the saves.
fn out_of_reach(path: &Path) -> Stop {
    let text = text!("saves.homeDrive", &path.display());
    assert!(!text.english().contains("remove"));
    text.into()
}

fn told_quietly(test: &Test) -> u8 {
    let (said, code) = told(&test.install, &Console);
    assert_eq!(said.len(), 2);
    code
}

#[test]
fn a_part_out_of_reach_or_without_the_right_to_look_stops_the_copy() {
    // A folder nobody can look into. Windows tests hold only files, so there it is one of those.
    for (n, part) in ["", "save-identities", "data"].iter().enumerate() {
        let test = used(&format!("home-denied-{n}"));
        let path = test.dir().join("local/jaxe").join(part);
        let path = match cfg!(windows) {
            true => test
                .dir()
                .join("local/jaxe/data")
                .join(TITLE)
                .join("hud.ini"),
            false => path,
        };
        let held = testing::unreadable(&path);
        assert!(make(&test.install, &Console).is_err(), "{part}");
        assert!(!test.install.has_own_home());
        drop(held);
        assert_eq!(make(&test.install, &Console), Ok(Made::Copied), "{part}");
        assert_eq!(own(&test), wanted(&test));
    }
    // One part is a link to a drive that is away. Without the link of one that has no saves the copy is right.
    for part in PARTS.iter().chain(&[DATA]) {
        let test = used("home-dead-part");
        let path = test.dir().join("local/jaxe").join(part);
        fs::rename(&path, test.dir().join("away")).unwrap();
        testing::link(&test.dir().join("drive"), &path);
        let dead = match ["data", "backups", "save-identities"].contains(part) {
            true => out_of_reach(&path),
            false => unreachable(&path),
        };
        assert_eq!(make(&test.install, &Console), Err(dead));
        assert!(!test.install.has_own_home());
    }
}

#[test]
fn a_new_folder_out_of_reach_never_brings_the_old_saves_back() {
    let test = used("home-own-away");
    make(&test.install, &Console).unwrap();
    let own = test.dir().join("local/BUNT");
    let [drive, away] = ["drive", "away"].map(|name| test.dir().join(name));
    let mine = own.join("data").join(TITLE).join("saves");
    slot(&account_in(&mine), "SARC0001", 7, "newer in BUNT");
    // The whole folder, and only `data`.
    for link in [own.clone(), own.join("data")] {
        fs::rename(&link, &drive).unwrap();
        testing::link(&drive, &link);
        assert_eq!(make(&test.install, &Console), Ok(Made::Before));
        assert_eq!(reachable(&test.install), Ok(()));
        fs::rename(&drive, &away).unwrap();
        assert_eq!(test.install.shared(), own, "{}", link.display());
        assert_eq!(make(&test.install, &Console), Err(out_of_reach(&link)));
        assert!(newer(&test.ctx).is_none());
        let ui = Script::answering(&[Some(1)]);
        first_start(&test.ctx, &ui).unwrap();
        let first = text!("saves.homeAway").english();
        assert!(ui.told()[0].starts_with(&first), "{:?}", ui.told());
        testing::unlink(&link);
        fs::rename(&away, &link).unwrap();
    }
    assert_eq!(make(&test.install, &Console), Ok(Made::Before));
}

#[test]
fn what_the_old_folder_has_decides_what_is_copied() {
    // Never used without a profile: that counts too.
    let test = used("home-nodata");
    fs::remove_dir_all(test.dir().join("local/jaxe/data")).unwrap();
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    assert_eq!(profiles::all(&test.install).unwrap().len(), 2);
    assert!(test.install.shared().join("data").is_dir());
    // Only a cache, or a file with the name.
    let test = install("home-only-cache");
    test.file("local/jaxe/cache/x", "");
    assert_eq!(make(&test.install, &Console), Ok(Made::New));
    let test = install("home-only-file");
    test.file("local/jaxe", "");
    assert_eq!(make(&test.install, &Console), Ok(Made::New));
    // `data` is there already, and empty: the player is asked for the story, and nothing is copied by itself.
    let test = used("home-data-there");
    fs::create_dir_all(test.dir().join("local/BUNT/data")).unwrap();
    let ui = Script::answering(&[Some(1)]);
    first_start(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told(), [text!("saves.homeOffer").english()]);
    assert_eq!(own(&test), Files::from([("data".to_owned(), None)]));
}

#[test]
fn links_in_the_old_folder_are_copied_as_what_they_show() {
    let test = used("home-links");
    let (drive, mods) = (test.dir().join("drive"), test.dir().join("local/jaxe/mods"));
    put(drive.join("a.asi"), "x");
    testing::link(&drive, &mods.join("linked"));
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    let copy = test.dir().join("local/BUNT/mods/linked");
    assert!(!is_link(&copy) && copy.join("a.asi").is_file());
    // One that leads nowhere, or back to where it is, is named.
    for (n, to) in ["nowhere", "local/jaxe"].iter().enumerate() {
        let test = used(&format!("home-links-{n}"));
        let link = test.dir().join("local/jaxe/mods/linked");
        testing::link(&test.dir().join(to), &link);
        let Err(Stop::Failed(why)) = make(&test.install, &Console) else {
            panic!("{to}")
        };
        assert!(
            why[0].english().contains(&link.display().to_string()),
            "{why:?}"
        );
        assert!(!test.install.has_own_home());
    }
    // The player's own way to keep one folder for both.
    let test = used("home-one-for-both");
    let local = test.dir().join("local");
    fs::remove_dir_all(local.join("BUNT")).unwrap();
    testing::link(&local.join("jaxe"), &local.join("BUNT"));
    assert_eq!(make(&test.install, &Console), Ok(Made::Before));
    assert!(newer(&test.ctx).is_none());
}

#[test]
fn a_folder_the_player_chose_for_the_cache_stays() {
    let test = used("home-cache");
    let chosen = test.dir().join("drive");
    test.change(&[("CacheDir", &chosen.to_string_lossy())])
        .unwrap();
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    assert_eq!(test.install.cache(&test.settings()), chosen);
}

#[test]
fn a_file_that_another_program_holds_is_named_and_can_be_tried_again() {
    let test = used("home-held");
    let save = account_in(&test.dir().join("local/jaxe/data").join(TITLE).join("saves"));
    let held = testing::unreadable(&save.join("SARC0001~f3a9/v3/0"));
    let ui = Script::answering(&[Some(0), Some(1)]);
    first_start(&test.ctx, &ui).unwrap();
    let told = ui.told();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(
        told.iter()
            .all(|told| told.starts_with(&text!("saves.homeFailed").english()))
    );
    // The game starts with the saves it had.
    assert_eq!(test.install.shared(), test.dir().join("local/jaxe"));
    drop(held);
    let ui = Script::default();
    first_start(&test.ctx, &ui).unwrap();
    let said = [text!("saves.homeCopied"), text!("saves.homeMore")].map(|text| text.english());
    assert_eq!(ui.told(), [said.join("\n")]);
    // Once.
    let ui = Script::default();
    first_start(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told(), [""; 0]);
}

#[test]
fn progress_made_in_jaxe_comes_over_when_the_player_wants_it_and_with_a_backup() {
    let test = used("home-again");
    make(&test.install, &Console).unwrap();
    let jaxe = test.dir().join("local/jaxe/data").join(TITLE);
    slot(
        &account_in(&jaxe.join("saves")),
        "SARC0001",
        9,
        "played on in Jaxe",
    );
    let before = old(&test);
    let place = super::super::place(&test).unwrap();
    let mine = content(&place.saves());
    // Nothing happens by itself, as BUNT has a story of its own.
    first_start(&test.ctx, &Script::default()).unwrap();
    assert_eq!(content(&place.saves()), mine);
    assert!(newer(&test.ctx).is_some());

    let homes = Homes {
        known: vec![],
        around: None,
        apps: vec![test.dir().join("local")],
    };
    let found = sources::others(&place, &homes);
    // Each of Jaxe's save profiles. BUNT's own ones are in the tool for profiles.
    let [from, second] = &found[..] else {
        panic!("{found:?}")
    };
    assert_eq!(from.name, "Jaxe: Default".into());
    assert_eq!(second.name, "Jaxe: Second".into());
    assert_eq!(from.path, jaxe.join("saves"));
    import::run(&place, &from.path, false, &Script::default()).unwrap();
    assert_eq!(content(&place.saves()), content(&jaxe.join("saves")));
    assert_eq!(old(&test), before);
    let backups = fs::read_dir(place.backups.join(TITLE))
        .unwrap()
        .map(|entry| entry.unwrap().path());
    let kept: Vec<_> = backups.filter(|path| !path.ends_with("auto")).collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(content(&kept[0].join("saves")), mine);
}

/// Played in an older version of BUNT, which knows only the old folder, or in Jaxe.
#[test]
fn saves_that_bunt_does_not_have_are_said_until_the_player_answers() {
    let test = used("home-newer");
    let told = |test: &Test| {
        super::super::refresh(&test.ctx);
        test.facts()["newerSaves"].clone()
    };
    assert!(told(&test).is_null(), "there is only the old folder");
    make(&test.install, &Console).unwrap();
    assert!(told(&test).is_null(), "the copy has them all");
    let jaxe = test.dir().join("local/jaxe/data").join(TITLE);
    let theirs = account_in(&jaxe.join("saves"));
    let place = super::super::place(&test).unwrap();
    let ours = account_in(&place.saves());
    // The settings are no story, and a drive can keep the time to two seconds.
    slot(&theirs, "Player", 9, "other settings");
    slot(&theirs, "SARC0001", 5, "two seconds later");
    assert!(told(&test).is_null());
    slot(&theirs, "SARC0002", 30, "ten hours in the older version");
    let line = told(&test);
    assert_eq!(line["key"], "saves.newer");
    assert_eq!(line["args"][0], "Default");
    assert_eq!(line["args"][1].as_str().unwrap().len(), 16, "{line}");
    set_runs(true);
    assert!(told(&test).is_null(), "a game is just making others");
    set_runs(false);
    // The game makes an autosave of the old story. The ten hours are still not here.
    slot(&ours, "SARC0015", 40, "one autosave");
    assert_eq!(told(&test), line);
    // Without a window it is said too, in the console, and nothing waits for an answer.
    let ui = Script::default();
    quietly(&test, &ui);
    let said = newer(&test).map(|newer| tools::newer_text(&newer).english());
    assert_eq!(ui.told()[0], said.unwrap());

    // The button asks, and names both profiles. A closed question is no answer.
    let (before, mine) = (old(&test), content(&place.saves()));
    let ui = Script::answering(&[None]);
    tools::take_newer(&test.ctx, &ui).unwrap();
    let from = format!("Jaxe: Default ({})", jaxe.display());
    let question = text!("save.importInto", "Default", &from).english();
    assert_eq!(ui.told(), [question]);
    assert_eq!(told(&test), line);
    // A No is one, until something else is saved there.
    let ui = Script::answering(&[Some(1)]);
    tools::take_newer(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told().len(), 2);
    assert_eq!(content(&place.saves()), mine);
    assert!(told(&test).is_null());
    slot(&theirs, "SARC0002", 50, "an hour more");
    assert!(!told(&test).is_null());
    let ui = Script::answering(&[Some(0)]);
    tools::take_newer(&test.ctx, &ui).unwrap();
    assert_eq!(content(&place.saves()), content(&jaxe.join("saves")));
    assert!(told(&test).is_null());
    assert!(tools::take_newer(&test.ctx, &Script::default()).is_err());

    // What came over with one of the import tools counts as well, and what came from elsewhere does not.
    slot(&theirs, "SARC0002", 60, "another hour");
    let after = old(&test);
    let elsewhere = test.dir().join("elsewhere");
    slot(&account_in(&elsewhere.join("saves")), "SARC0009", 70, "x");
    let second = test.dir().join("local/jaxe/save-identities").join(SECOND);
    for from in [&elsewhere, &second] {
        see_import(&test, from);
        assert!(!told(&test).is_null(), "{}", from.display());
    }
    for from in [
        test.dir().join("local/jaxe"),
        jaxe.join("saves"),
        jaxe.clone(),
        theirs.clone(),
    ] {
        see_import(&test, &from);
        assert!(told(&test).is_null(), "{}", from.display());
        fs::remove_file(test.dir().join("local/BUNT/data").join(SEEN)).unwrap();
        assert!(
            !told(&test).is_null(),
            "without the record it is said once more"
        );
    }
    assert_eq!(old(&test), after);
    assert_ne!(after, before);
}

/// With "Second" active, what is in Jaxe's default profile must not take its place without a word.
#[test]
fn an_import_names_the_profile_it_replaces_and_the_one_it_comes_from() {
    let test = used("home-named");
    put(
        test.dir().join("local/jaxe/save-identities/active.txt"),
        SECOND,
    );
    make(&test.install, &Console).unwrap();
    let jaxe = test.dir().join("local/jaxe");
    let second = jaxe.join("save-identities").join(SECOND).join("data");
    let second = second.join(TITLE);
    assert!(newer(&test.ctx).is_none());
    // Jaxe's default profile went on, and that is not this one.
    let default = jaxe.join("data").join(TITLE);
    slot(
        &account_in(&default.join("saves")),
        "SARC0001",
        8,
        "default",
    );
    assert!(newer(&test.ctx).is_none());
    slot(&account_in(&second.join("saves")), "SARC0002", 8, "second");
    let found = newer(&test.ctx).unwrap();
    assert_eq!((&*found.profile, &found.from), ("Second", &second));

    let place = super::super::place(&test).unwrap();
    let homes = Homes {
        known: vec![],
        around: None,
        apps: vec![test.dir().join("local")],
    };
    let mut found = sources::others(&place, &homes);
    found.sort_by_key(|source| source.path.clone());
    let names: Vec<_> = found.iter().map(|source| source.name.clone()).collect();
    assert_eq!(
        names,
        ["BUNT", "Jaxe: Default", "Jaxe: Second"].map(Into::into)
    );
    for (item, source) in found.clone().into_iter().enumerate() {
        let list = serde_json::to_value(sources::show(place.clone(), false, found.clone()));
        let choice = serde_json::json!({ "list": list.unwrap()["list"], "item": item });
        let ui = Script::answering(&[Some(1)]);
        tools::from_list(&test.ctx, &ui, &serde_json::from_value(choice).unwrap()).unwrap();
        let crate::text::Arg::Plain(name) = source.name else {
            panic!("{source:?}")
        };
        let from = format!("{name} ({})", source.path.display());
        assert_eq!(
            ui.told(),
            [text!("save.importInto", "Second", &from).english()]
        );
    }
}

#[test]
fn a_story_begun_in_jaxe_after_the_copy_is_offered_before_the_game_begins_anew() {
    let test = install("home-offer");
    make(&test.install, &Console).unwrap();
    let jaxe = test.dir().join("local/jaxe/data").join(TITLE);
    slot(
        &account_in(&jaxe.join("saves")),
        "SARC0001",
        1,
        "begun in Jaxe",
    );
    let place = super::super::place(&test).unwrap();
    let ui = Script::answering(&[Some(1)]);
    first_start(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told(), [text!("saves.homeOffer").english()]);
    // The window asks as well, in a job. Without a reason there is none.
    begin(&test.ctx);
    assert!(test.ctx.jobs.busy());
    test.ctx.jobs.cancel();
    assert!(!has_saves(&place.saves()).unwrap());
    let ui = Script::answering(&[Some(0)]);
    first_start(&test.ctx, &ui).unwrap();
    assert_eq!(content(&place.saves()), content(&jaxe.join("saves")));
    while test.ctx.jobs.busy() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let events = test.events().len();
    begin(&test.ctx);
    assert_eq!((test.ctx.jobs.busy(), test.events().len()), (false, events));
}

/// Everything that is kept beside `data` is in `PARTS`, or the first start would leave it behind. And nobody goes by the
/// name of the old folder, as code that comes from Jaxe will.
#[test]
fn nothing_is_kept_in_the_folder_that_the_first_start_does_not_copy() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut names = BTreeSet::new();
    let mut past_the_rule = vec![];
    let mut read = |path: &Path, patterns: &[&str]| {
        let text = fs::read_to_string(path).unwrap();
        // Not what tests make up.
        let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        // The cache of Jaxe is one that BUNT may use.
        let old = r#"\.join\("jaxe"\)|LOCALAPPDATA\W{1,4}jaxe(\\cache)?\b"#;
        let old = regex::Regex::new(old).unwrap();
        let is_code = |line: &&str| !line.trim_start().starts_with(['/', '#']);
        for line in text.lines().filter(is_code) {
            if old.captures_iter(line).any(|found| found.get(1).is_none()) {
                past_the_rule.push((name_of(path), line.trim().to_owned()));
            }
        }
        for pattern in patterns {
            let pattern = regex::Regex::new(pattern).unwrap();
            names.extend(pattern.captures_iter(text).map(|found| found[1].to_owned()));
        }
    };
    let mut folders = vec![
        root.join("launcher/src-tauri/src"),
        root.join("crates"),
        root.join("apps/jaxe/src"),
    ];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = name_of(&path);
            if path.is_dir() && !["tests", "key-sources", "target"].contains(&&*name) {
                folders.push(path);
            } else if name.ends_with(".rs")
                && !name.starts_with("test")
                && name != "parity.rs"
                && name != "home.rs"
            {
                read(
                    &path,
                    &[
                        r#"\.shared\(\)\s*\.join\("([^"]+)"\)"#,
                        r#"home::home\(&\w+\)\s*\.join\("([^"]+)"\)"#,
                    ],
                );
            }
        }
    }
    read(
        &root.join("release/jaxe.ps1"),
        &[
            r"\(Get-DataHome\) '([\w.-]+)'",
            r"\$DataHome '([\w.-]+)'",
            r"\$\(Get-DataHome\)\\([\w.-]+)",
            r"\$DataHome\\([\w.-]+)",
        ],
    );
    // By a name of its own in `shaders/history.rs`.
    names.insert("last-cache.txt".to_owned());
    names.remove("cache");
    let known: BTreeSet<_> = PARTS
        .iter()
        .chain(&[DATA])
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(names, known);
    // The rule itself, in `Get-DataHome`, and Jaxe's folder for what is only read there.
    let known = [
        "Join-Path $env:LOCALAPPDATA 'jaxe'",
        "$JaxeHome = Join-Path $env:LOCALAPPDATA 'jaxe'",
    ];
    assert_eq!(
        past_the_rule,
        known.map(|line| ("jaxe.ps1".to_owned(), line.to_owned()))
    );
}

/// The engine takes the rule from the same file. `release/jaxe.ps1` has its own words for it.
#[test]
fn both_launchers_and_the_engine_agree_on_the_folder() {
    let test = install("home-parity");
    let cases = [
        &[][..],
        &["jaxe/data", "jaxe/cache"],
        &[
            "jaxe/data",
            "BUNT/play-layouts",
            "BUNT/backups",
            "BUNT/cache",
        ],
        &["jaxe/data", "jaxe/cache", "BUNT/data"],
        &["jaxe/data", "jaxe/cache", "BUNT/data", "BUNT/cache"],
        &["BUNT/data"],
        &["jaxe/cache", "BUNT/data", "BUNT/own-cache.txt"],
        // The cache moved to a folder on another drive, is on its way there, or did not go yet.
        &["jaxe/cache", "BUNT/data", "moved BUNT/own-cache.txt"],
        &["jaxe/cache", "BUNT/data", "gone BUNT/own-cache.txt"],
        &["jaxe/cache", "BUNT/data", "moved BUNT/cache-move.txt"],
        &["jaxe/cache", "BUNT/data", "gone BUNT/cache-move.txt"],
        // On a drive that is away, or closed to the player.
        &["jaxe/data", "jaxe/cache", "away BUNT"],
        &["jaxe/data", "BUNT/themes", "away BUNT/data"],
        &["jaxe/data", "BUNT/data", "away jaxe/cache"],
        &["jaxe/data", "BUNT/data", "closed BUNT"],
    ];
    let (mut expected, mut held) = (vec![], vec![]);
    for (n, entries) in cases.iter().enumerate() {
        let local = test.dir().join("cases").join(n.to_string());
        fs::create_dir_all(&local).unwrap();
        for entry in *entries {
            match entry.split_once(' ') {
                Some(("away", name)) => {
                    testing::link(&test.dir().join("drive"), &local.join(name));
                }
                Some((to @ ("moved" | "gone"), name)) => {
                    let folder = test.dir().join(to);
                    if to == "moved" {
                        fs::create_dir_all(&folder).unwrap();
                    }
                    let text = format!("Some words, the player's.\r\n{}\r\n", folder.display());
                    put(local.join(name), &text);
                }
                Some((_, name)) if cfg!(unix) => {
                    held.push(testing::unreadable(&local.join(name)));
                }
                Some(_) => {}
                None if entry.ends_with(".txt") => put(local.join(entry), ""),
                None => fs::create_dir_all(local.join(entry)).unwrap(),
            }
        }
        expected.push(format!(
            "{}|{}",
            crate::home::home(&local).display(),
            crate::home::cache(&local).display()
        ));
    }
    let cases = test.dir().join("cases");
    let real = testing::script("home.ps1", &["-Cases", &cases.to_string_lossy()]);
    let real: Vec<_> = real.lines().map(|line| line.replace('\\', "/")).collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|line| line.replace('\\', "/"))
        .collect();
    assert_eq!(real, expected);
}
