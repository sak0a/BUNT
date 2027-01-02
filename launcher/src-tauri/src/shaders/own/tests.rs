//! Everything here is made up, as in the other tests. The rule itself is tested in `crates/bunt-names/src/home.rs`.

use serde_json::json;

use super::super::merge::tests::{OTHER_DRIVE, all};
use super::super::tests::IDLE;
use super::super::{cache, folder};
use super::*;
use crate::cli::Options;
use crate::process::tests::OTHER;
use crate::saves::home::tests::{old, used};
use crate::saves::home::{Made, make};
use crate::saves::tree::harm::{self, Harm};
use crate::testing::{self, Test};
use crate::ui::{Console, Script};
use bunt_names::home::{OWN, SHARED};

const FILES: [&str; 3] = [
    "pipelines/drawn-pipelines.txt",
    "pipelines/created-pipelines.bin",
    "dstorage/data.bin",
];

/// A PC on which BUNT has its folder since this start, and still uses the cache of Jaxe.
fn open(name: &str) -> Test {
    let test = used(name);
    for file in FILES {
        test.file(&format!("local/jaxe/cache/{file}"), file);
    }
    assert_eq!(make(&test.install, &Console), Ok(Made::Copied));
    test
}

/// The caches of Jaxe and of BUNT, by their files.
fn both(test: &Test) -> [usize; 2] {
    [SHARED, OWN].map(|name| all(&test.dir().join("local").join(name).join("cache")).len())
}

/// The cache of Jaxe, as `in_use` names it.
fn theirs() -> String {
    format!("{SHARED}/cache")
}

fn in_use(test: &Test) -> String {
    let cache = test.install.cache(&test.settings());
    let path = cache.strip_prefix(test.dir().join("local")).unwrap();
    path.to_string_lossy().replace('\\', "/")
}

fn asked(test: &Test) -> String {
    let question = question(test);
    let question: Vec<_> = question.iter().map(Text::english).collect();
    question.join("\n")
}

#[test]
fn nothing_moves_without_an_answer_and_the_question_comes_again() {
    let test = open("own-closed");
    let before = old(&test);
    for _ in 0..2 {
        let ui = Script::answering(&[None]);
        ask(&test.ctx, &ui).unwrap();
        assert_eq!(ui.told(), [asked(&test)]);
        assert_eq!(
            (in_use(&test).as_str(), look(&test)),
            (&*theirs(), Now::Open)
        );
        assert_eq!(old(&test), before);
        assert!(!note(&test.install).exists());
    }
    // Before the saves have their folder there is nothing to ask.
    let test = used("own-too-early");
    assert_eq!(look(&test), Now::Settled);
    assert!(!note(&test.install).exists());
}

/// With a log of BUNT's that is newer than every save, and no Jaxe anywhere near.
#[test]
fn where_only_bunt_played_the_cache_moves_without_a_question() {
    let test = open("own-alone");
    let cache = all(&test.dir().join("local/jaxe/cache"));
    test.file("bunt/logs/run-20270102-180000.log.err", "the last line");
    let ui = Script::default();
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), in_use(&test).as_str()), (0, "BUNT/cache"));
    assert_eq!(all(&test.dir().join("local/BUNT/cache")), cache);
}

/// The same, and something is in the way. Nothing is said, and the next start does it.
#[test]
fn a_move_without_a_question_that_does_not_work_is_done_by_the_next_start() {
    let test = open("own-alone-busy");
    test.file("bunt/logs/run-20270102-180000.log.err", "the last line");
    IDLE.set(Some(false));
    let ui = Script::default();
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), look(&test)), (0, Now::Open));
    IDLE.set(Some(true));
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), in_use(&test).as_str()), (0, "BUNT/cache"));
}

#[test]
fn whatever_shows_that_bunt_is_used_too_brings_the_question() {
    for why in [
        "a later save",
        "a later setting of a profile",
        "a Jaxe beside it",
        "no log at all",
    ] {
        let test = open(&format!("own-shared-{}", why.replace(' ', "-")));
        let log = test.file("bunt/logs/run-20270102-180000.log.err", "the last line");
        let hour = Duration::from_secs(3600);
        let later = |file: &Path| {
            let time = SystemTime::now() + hour;
            fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        match why {
            "a later save" => later(&test.file("local/jaxe/data/AB12/saves/x", "theirs")),
            "a later setting of a profile" => {
                later(&test.file("local/jaxe/save-identities/x/data/AB12/hud.ini", ""))
            }
            "a Jaxe beside it" => {
                test.file(&format!("Games/bin/{ENGINE}"), "MZ");
            }
            _ => fs::remove_file(log).unwrap(),
        }
        let ui = Script::answering(&[None]);
        ask(&test.ctx, &ui).unwrap();
        assert_eq!(
            (ui.told(), look(&test)),
            (vec![asked(&test)], Now::Open),
            "{why}"
        );
    }
    // Another BUNT beside this one has the same folder as this one.
    let test = open("own-shared-two-bunts");
    test.file("bunt/logs/run-20270102-180000.log.err", "the last line");
    test.file(&format!("Games/bin/{ENGINE}"), "MZ");
    test.file("Games/BUNT.exe", "MZ");
    let ui = Script::default();
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), in_use(&test).as_str()), (0, "BUNT/cache"));
}

#[test]
fn a_move_takes_the_whole_cache_and_nothing_else_and_is_asked_once() {
    let test = open("own-move");
    let cache = all(&test.dir().join("local/jaxe/cache"));
    let mut before = old(&test);
    before.retain(|(name, ..)| !name.starts_with("cache"));
    let ui = Script::answering(&[Some(0)]);
    ask(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told(), [asked(&test)]);
    assert_eq!(in_use(&test), "BUNT/cache");
    assert_eq!(all(&test.dir().join("local/BUNT/cache")), cache);
    assert!(!test.dir().join("local/jaxe/cache").exists());
    assert_eq!(old(&test), before);
    // An older BUNT or Jaxe makes a new one at the old place. It stays theirs, also when that of BUNT is deleted.
    test.file("local/jaxe/cache/pipelines/created-pipelines.bin", "theirs");
    let ui = Script::default();
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), in_use(&test).as_str()), (0, "BUNT/cache"));
    fs::remove_dir_all(test.dir().join("local/BUNT/cache")).unwrap();
    ask(&test.ctx, &ui).unwrap();
    assert_eq!((ui.told().len(), in_use(&test).as_str()), (0, "BUNT/cache"));
}

#[test]
fn a_cache_that_stays_in_the_former_one_is_not_touched_any_more() {
    let test = open("own-leave");
    let before = old(&test);
    let ui = Script::answering(&[Some(1)]);
    ask(&test.ctx, &ui).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), both(&test)),
        ("BUNT/cache", [3, 0])
    );
    cache::initialize_cache(&test, &Console).unwrap();
    cache::reset(&test, &Script::default()).unwrap();
    ask(&test.ctx, &Script::default()).unwrap();
    assert_eq!(in_use(&test), "BUNT/cache");
    assert_eq!(old(&test), before);
}

#[test]
fn what_runs_or_refuses_leaves_everything_as_it_was_and_can_be_tried_again() {
    let test = open("own-busy");
    let before = old(&test);
    let busy = text!("shaders.ownBusy").english();
    for (idle, other) in [(false, false), (true, true)] {
        IDLE.set(Some(idle));
        OTHER.set(other);
        // Move, try again, not now. The next start asks again. Then the same for the other answer.
        for answers in [[Some(0), Some(0), Some(1)], [Some(1), Some(0), None]] {
            let ui = Script::answering(&answers);
            ask(&test.ctx, &ui).unwrap();
            let told = ui.told();
            assert_eq!(told.len(), 3, "{told:?}");
            assert!(told[1].starts_with(&stays_there(&test.ctx).english()));
            assert!(told[1].ends_with(&busy) && told[2] == told[1], "{told:?}");
            assert_eq!(
                (in_use(&test).as_str(), look(&test)),
                (&*theirs(), Now::Open)
            );
            assert_eq!(old(&test), before);
        }
    }
    IDLE.set(Some(true));
    OTHER.set(false);
    // The program that was in the way ended.
    let ui = Script::answering(&[Some(0)]);
    ask(&test.ctx, &ui).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), both(&test)),
        ("BUNT/cache", [0, 3])
    );
}

/// A full drive, a file in use, a crash or a power cut at every step.
#[test]
fn at_every_moment_there_is_one_whole_cache_and_it_is_found() {
    for harm in [Harm::Once, Harm::Forever] {
        for at in 1.. {
            let test = open("own-fault");
            harm::plan(at, harm);
            let result = bring(&test.ctx, &Console);
            if !harm::came() {
                assert_eq!(result, Ok(()));
                assert!(at > 1);
                break;
            }
            let there = both(&test);
            assert!(
                [[3, 0], [0, 3]].contains(&there),
                "{harm:?} {at}: {there:?}"
            );
            let place = if there[0] == 3 {
                &*theirs()
            } else {
                "BUNT/cache"
            };
            assert_eq!(in_use(&test), place, "{harm:?} {at}");
            // The next start finds it, and asks only when nothing moved.
            let answers = if there[0] == 3 { &[Some(0)][..] } else { &[] };
            ask(&test.ctx, &Script::answering(answers)).unwrap();
            assert_eq!(
                (in_use(&test).as_str(), both(&test)),
                ("BUNT/cache", [0, 3])
            );
            assert!(note(&test.install).is_file());
        }
    }
    // Ended right between the rename and the note.
    let test = open("own-between");
    let [from, to] = [SHARED, OWN].map(|name| test.dir().join("local").join(name).join("cache"));
    fs::rename(from, to).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), look(&test)),
        ("BUNT/cache", Now::Settled)
    );
    assert!(note(&test.install).is_file());
}

#[test]
fn a_cache_that_bunt_has_already_is_never_replaced_or_mixed() {
    let test = open("own-there");
    test.file("local/BUNT/cache/x", "ours");
    let before = old(&test);
    ask(&test.ctx, &Script::default()).unwrap();
    bring(&test.ctx, &Console).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), both(&test)),
        ("BUNT/cache", [3, 1])
    );
    assert_eq!(old(&test), before);
    // A file with the name is not one, and is not overwritten either.
    let test = open("own-file-there");
    test.file("local/BUNT/cache", "somebody's");
    let ui = Script::answering(&[Some(0), Some(1)]);
    ask(&test.ctx, &ui).unwrap();
    assert_eq!(ui.told().len(), 2);
    assert_eq!(in_use(&test), &*theirs());
    assert_eq!(all(&former_cache(&test.install)).len(), 3);
}

#[test]
fn a_folder_the_player_chose_is_no_question() {
    let test = open("own-chosen");
    let before = old(&test);
    let chosen = test.dir().join("chosen").to_string_lossy().into_owned();
    for (key, value) in [
        ("CacheDir", chosen.clone()),
        ("Extra", format!("BUNT_VSYNC=0; bunt_cache_dir={chosen}")),
    ] {
        test.change(&[(key, &value)]).unwrap();
        ask(&test.ctx, &Script::default()).unwrap();
        bring(&test.ctx, &Console).unwrap();
        leave(&test.ctx, &Console).unwrap();
        assert_eq!(old(&test), before, "{value}");
        assert!(!note(&test.install).exists(), "{value}");
        // Without it the question comes.
        test.change(&[(key, "")]).unwrap();
        assert_eq!(look(&test), Now::Open);
    }
    test.change(&[("Extra", "BUNT_CACHE_DIR=;BUNT_VSYNC=0")])
        .unwrap();
    assert_eq!(look(&test), Now::Open);
    // In the environment, which belongs to a whole process.
    const NAME: &str = "BUNT_CACHE_DIR";
    const ALONE: &str = "BUNT_TEST_OWN_CACHE";
    if std::env::var_os(ALONE).is_none() {
        let own = std::env::current_exe().unwrap();
        for value in [&*chosen, "", "former_cache"] {
            let output = std::process::Command::new(&own)
                .args([
                    "--exact",
                    "shaders::own::tests::a_folder_the_player_chose_is_no_question",
                ])
                .env(ALONE, value)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && said.contains("1 passed"),
                "{said}"
            );
        }
        return;
    }
    let value = std::env::var(ALONE).unwrap();
    // What the last game before an update leaves is the standard one.
    let (value, expected) = match &*value {
        "" => (String::new(), Now::Open),
        "former_cache" => (
            former_cache(&test.install).to_string_lossy().into_owned(),
            Now::Open,
        ),
        _ => (value, Now::Settled),
    };
    // SAFETY: this process runs only this test.
    unsafe { std::env::set_var(NAME, value) };
    assert_eq!(look(&test), expected);
}

/// Jaxe's folder is a link to another drive, as many have made it because of the cache.
fn on_a_drive(name: &str) -> (Test, PathBuf) {
    let test = open(name);
    let [former, drive] = ["local/jaxe", "drive"].map(|name| test.dir().join(name));
    fs::create_dir(&drive).unwrap();
    fs::rename(&former, drive.join(SHARED)).unwrap();
    testing::link(&drive.join(SHARED), &former);
    OTHER_DRIVE.set(Some(drive.clone()));
    (test, testing::real(&drive))
}

#[test]
fn a_cache_on_another_drive_moves_there_beside_the_former_folder() {
    let (test, drive) = on_a_drive("own-drive");
    let to = drive.join("BUNT-cache");
    let mut before = old(&test);
    let ui = Script::answering(&[None]);
    ask(&test.ctx, &ui).unwrap();
    let question = asked(&test);
    assert!(question.contains(&to.display().to_string()), "{question}");
    assert_eq!(ui.told(), [&*question]);
    assert_eq!(old(&test), before, "nothing moves without a yes");
    let ui = Script::answering(&[Some(0)]);
    ask(&test.ctx, &ui).unwrap();
    assert_eq!(all(&to).len(), 3);
    assert_eq!(test.install.cache(&test.settings()), to);
    // It is no choice of this one install. Another one, and the engine alone, find it by the same rule.
    assert_eq!(test.settings().get("CacheDir"), "");
    assert_eq!(home::cache(test.install.local()), to);
    before.retain(|(name, ..)| !name.starts_with("cache"));
    assert_eq!(old(&test), before);
    assert!(!moving(&test.install).exists());

    // Jaxe makes a new one. The tools act on BUNT's alone, also right after it was set aside.
    test.file(
        &format!("drive/{}/pipelines/created-pipelines.bin", theirs()),
        "theirs",
    );
    let before = old(&test);
    ask(&test.ctx, &Script::default()).unwrap();
    cache::initialize_cache(&test, &Console).unwrap();
    cache::reset(&test, &Script::default()).unwrap();
    assert!(!to.exists());
    assert_eq!(
        (test.install.cache(&test.settings()), look(&test)),
        (to.clone(), Now::Settled)
    );
    cache::initialize_cache(&test, &Console).unwrap();
    assert!(to.is_dir());
    assert_eq!(old(&test), before);
    // The drive is away. Nothing else takes its place, and the text says what to do.
    fs::remove_dir_all(&to).unwrap();
    test.file("drive/BUNT-cache", "in the way");
    let stop = cache::initialize_cache(&test, &Console).unwrap_err();
    assert!(format!("{stop:?}").contains("shaders.away"), "{stop:?}");
    assert_eq!(test.install.cache(&test.settings()), to);

    // Left with Jaxe, BUNT begins its own in its folder.
    let (test, drive) = on_a_drive("own-drive-leave");
    let before = old(&test);
    ask(&test.ctx, &Script::answering(&[Some(1)])).unwrap();
    assert_eq!((in_use(&test).as_str(), old(&test)), ("BUNT/cache", before));
    assert!(!drive.join("BUNT-cache").exists());
    OTHER_DRIVE.set(None);
}

#[test]
fn on_another_drive_there_is_one_whole_cache_at_every_moment_too() {
    for harm in [Harm::Once, Harm::Forever] {
        for at in 1.. {
            let (test, drive) = on_a_drive("own-drive-fault");
            let to = drive.join("BUNT-cache");
            harm::plan(at, harm);
            let result = bring(&test.ctx, &Console);
            let came = harm::came();
            let there = [&former_cache(&test.install), &to].map(|path| all(path).len());
            let moved = there == [0, 3];
            assert!(moved || there == [3, 0], "{harm:?} {at}: {there:?}");
            let place = if moved {
                to.clone()
            } else {
                former_cache(&test.install)
            };
            assert_eq!(test.install.cache(&test.settings()), place, "{harm:?} {at}");
            let answers = if moved { &[][..] } else { &[Some(0)] };
            ask(&test.ctx, &Script::answering(answers)).unwrap();
            assert_eq!(
                (all(&to).len(), test.install.cache(&test.settings())),
                (3, to)
            );
            assert!(note(&test.install).is_file() && !moving(&test.install).exists());
            if !came {
                assert_eq!(result, Ok(()));
                assert!(at > 2, "{at}");
                break;
            }
        }
    }
    // Ended right after the rename. Both launchers and the engine go by the file that was written before it.
    let (test, drive) = on_a_drive("own-drive-between");
    let to = drive.join("BUNT-cache");
    fs::write(moving(&test.install), format!("{}\r\n", to.display())).unwrap();
    assert_eq!(look(&test), Now::Open, "not moved yet");
    fs::rename(drive.join(&*theirs()), &to).unwrap();
    assert_eq!(test.install.cache(&test.settings()), to);
    assert_eq!(look(&test), Now::Settled);
    fs::remove_dir_all(&to).unwrap();
    assert_eq!(
        test.install.cache(&test.settings()),
        to,
        "it is written down"
    );
    OTHER_DRIVE.set(None);
}

#[test]
fn a_name_beside_the_former_folder_that_somebody_uses_is_left_to_them() {
    let (test, drive) = on_a_drive("own-drive-taken");
    test.file("drive/BUNT-cache/theirs", "somebody's");
    ask(&test.ctx, &Script::answering(&[Some(0)])).unwrap();
    let to = drive.join("BUNT-cache-2");
    assert_eq!(
        (test.install.cache(&test.settings()), all(&to).len()),
        (to, 3)
    );
    assert_eq!(all(&drive.join("BUNT-cache")).len(), 1);
    // A refused move leaves nothing behind, and says why.
    let (test, drive) = on_a_drive("own-drive-busy");
    IDLE.set(Some(false));
    let before = old(&test);
    let ui = Script::answering(&[Some(0), Some(1)]);
    ask(&test.ctx, &ui).unwrap();
    IDLE.set(Some(true));
    assert!(ui.told()[1].ends_with(&text!("shaders.ownBusy").english()));
    assert_eq!((old(&test), look(&test)), (before, Now::Open));
    assert!(!drive.join("BUNT-cache").exists() && !moving(&test.install).exists());
    OTHER_DRIVE.set(None);
}

/// The cache has moved to the other drive, and the game was played with it there.
fn moved_there(name: &str) -> (Test, PathBuf) {
    let (test, drive) = on_a_drive(name);
    ask(&test.ctx, &Script::answering(&[Some(0)])).unwrap();
    cache::initialize_cache(&test, &Script::default()).unwrap();
    let to = drive.join("BUNT-cache");
    assert_eq!(history::last(&test).as_ref(), Some(&to));
    (test, to)
}

fn gone(folder: &Path) -> String {
    text!("shaders.gone", &folder.display()).english()
}

#[test]
fn a_cache_whose_drive_is_away_or_another_one_is_not_replaced_in_silence() {
    let (test, to) = moved_there("own-gone");
    let drive = to.parent().unwrap().to_owned();
    let away = test.dir().join("away");
    fs::rename(&drive, &away).unwrap();
    // No drive has the letter. Nothing is asked, and the text says what to do.
    fs::write(&drive, "not a drive").unwrap();
    for _ in 0..2 {
        let stop = cache::initialize_cache(&test, &Script::default()).unwrap_err();
        let Stop::Failed(why) = stop else {
            panic!("{stop:?}");
        };
        let why = why[0].english();
        let text = text!("shaders.away", &to.display(), &"").english();
        assert!(why.starts_with(&text), "{why}");
    }
    // Another one has it.
    fs::remove_file(&drive).unwrap();
    fs::create_dir(&drive).unwrap();
    for answer in [Some(1), None] {
        let ui = Script::answering(&[answer]);
        let result = cache::initialize_cache(&test, &ui);
        assert_eq!((result, ui.told()), (Err(Stop::Cancelled), vec![gone(&to)]));
        assert!(!to.exists());
    }
    // The right one is back.
    fs::remove_dir(&drive).unwrap();
    fs::rename(&away, &drive).unwrap();
    let ui = Script::default();
    cache::initialize_cache(&test, &ui).unwrap();
    assert_eq!((ui.told().len(), all(&to).len()), (0, 3));
    // Deleted, and the player goes on. Then it is a cache like any other.
    fs::remove_dir_all(&to).unwrap();
    let ui = Script::answering(&[Some(0)]);
    cache::initialize_cache(&test, &ui).unwrap();
    assert_eq!(ui.told(), [gone(&to)]);
    test.file("drive/BUNT-cache/shaders/0a/one", "made");
    cache::initialize_cache(&test, &Script::default()).unwrap();
    // After Fix Shaders it is meant to be new.
    cache::reset(&test, &Script::default()).unwrap();
    let ui = Script::default();
    cache::initialize_cache(&test, &ui).unwrap();
    assert_eq!(ui.told().len(), 0);
    OTHER_DRIVE.set(None);

    // A folder of the player's choice is no different. One in the launchers' own folders was deleted by somebody.
    let test = open("own-gone-chosen");
    let chosen = test.dir().join("drive/bunt-cache");
    for (folder, expected) in [(chosen.to_str().unwrap(), 1), ("", 0)] {
        test.ctx.change(&[("CacheDir", folder)]).unwrap();
        let cache = test.install.cache(&test.settings());
        test.file(cache.join(FILES[0]).to_str().unwrap(), "made");
        cache::initialize_cache(&test, &Script::default()).unwrap();
        fs::remove_dir_all(&cache).unwrap();
        let ui = Script::answering(&[Some(0)]);
        cache::initialize_cache(&test, &ui).unwrap();
        assert_eq!(ui.told().len(), expected, "{folder}");
    }
    // Nobody is there to answer.
    test.ctx
        .change(&[("CacheDir", chosen.to_str().unwrap())])
        .unwrap();
    fs::remove_dir_all(&chosen).unwrap();
    test.file("drive/bunt-cache/pipelines/drawn-pipelines.txt", "made");
    cache::initialize_cache(&test, &Console).unwrap();
    fs::remove_dir_all(&chosen).unwrap();
    cache::initialize_cache(&test, &Console).unwrap();
}

/// With `BUNT_CACHE_DIR` in Advanced switches the game never fills the launcher's own folder. So that one stays empty once
/// the player has deleted it, and the question came at every Play.
#[test]
fn a_cache_that_the_game_does_not_use_is_not_missed() {
    let (test, to) = moved_there("own-gone-switch");
    let elsewhere = test.dir().join("elsewhere").display().to_string();
    fs::remove_dir_all(&to).unwrap();
    for switch in ["BUNT_CACHE_DIR", "bunt_cache_dir"] {
        let extra = format!("BUNT_VSYNC=0; {switch}={elsewhere}");
        test.ctx.change(&[("Extra", &extra)]).unwrap();
        for _ in 0..3 {
            let ui = Script::default();
            cache::initialize_cache(&test, &ui).unwrap();
            assert_eq!(ui.told().len(), 0, "{extra}");
        }
    }
    // Neither of these sends the game to another folder.
    for extra in ["", "BUNT_CACHE_DIR= ; BUNT_VSYNC=0", "MY_BUNT_CACHE_DIR=x"] {
        test.ctx.change(&[("Extra", extra)]).unwrap();
        let ui = Script::answering(&[Some(0)]);
        cache::initialize_cache(&test, &ui).unwrap();
        assert_eq!(ui.told(), [gone(&to)], "{extra}");
    }
    OTHER_DRIVE.set(None);
}

#[test]
fn a_moved_cache_is_found_again_without_its_file() {
    let wide = |text: &str| -> Vec<u8> {
        let units = text.encode_utf16().flat_map(u16::to_le_bytes);
        [0xff, 0xfe].into_iter().chain(units).collect()
    };
    for case in ["deleted", "another encoding", "a slip"] {
        let (test, to) = moved_there("own-no-file");
        let file = note(&test.install);
        let text = fs::read_to_string(&file).unwrap();
        match case {
            "deleted" => fs::remove_file(&file).unwrap(),
            "a slip" => fs::write(&file, text.replace("BUNT-cache", "BUNT-cach")).unwrap(),
            _ => fs::write(&file, wide(&text)).unwrap(),
        }
        assert_ne!(test.install.cache(&test.settings()), to, "{case}");
        let ui = Script::default();
        cache::initialize_cache(&test, &ui).unwrap();
        assert_eq!(
            (test.install.cache(&test.settings()), ui.told().len()),
            (to.clone(), 0),
            "{case}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), text, "{case}");
        // Both are gone.
        fs::remove_file(&file).unwrap();
        fs::remove_dir_all(&to).unwrap();
        let ui = Script::answering(&[Some(1)]);
        let result = cache::initialize_cache(&test, &ui);
        assert_eq!((result, ui.told()), (Err(Stop::Cancelled), vec![gone(&to)]));
        assert!(!test.dir().join("local/BUNT/cache").exists());
    }
    OTHER_DRIVE.set(None);
}

#[test]
fn whatever_its_file_names_nothing_of_the_players_is_deleted() {
    for name in ["Games", "BUNT-cache-3", "BUNT-cache-x", ""] {
        let (test, to) = moved_there("own-edited");
        let folder = to.with_file_name(name);
        test.file(folder.join("Other/game.exe").to_str().unwrap(), "not ours");
        test.file("local/BUNT/data/7952987A/saves/x", "a save");
        let mine = || {
            let drive = all(&test.dir().join("drive")).into_iter();
            // Wherever it is now, it is there.
            let mine =
                drive.filter(|(name, text)| name.ends_with("game.exe") && text == "not ours");
            (mine.count(), all(&test.dir().join("local/BUNT/data")))
        };
        let before = mine();
        let named = [folder.clone(), test.dir().join("local/BUNT/data")];
        for path in &named {
            fs::write(note(&test.install), format!("{WHY}{}\r\n", path.display())).unwrap();
            let cache = test.install.cache(&test.settings());
            let is_moved = name == "BUNT-cache-3" && path == &folder;
            assert_eq!(cache == *path, is_moved, "{name}");
            // With the name that we give it is set aside, but not deleted: there is something of the player's in it.
            for _ in 0..3 {
                test.file(cache.join("shaders/0a/one").to_str().unwrap(), "made");
                cache::reset(&test, &Script::default()).unwrap();
                assert_eq!(mine(), before, "{name}");
                sleep(Duration::from_millis(1100));
            }
        }
    }
    OTHER_DRIVE.set(None);
}

/// *Shader Cache Folder* with Jaxe's folder picked, before BUNT had its own.
#[test]
fn a_chosen_folder_in_the_former_one_can_be_repaired_and_moved_away() {
    for (n, keeps) in [true, false].into_iter().enumerate() {
        let test = open(&format!("own-chosen-inside-{n}"));
        let chosen = test.dir().join("local/jaxe/bunt-cache");
        test.file("local/jaxe/bunt-cache/shaders/0a/one", "mine");
        if !keeps {
            fs::remove_dir_all(former_cache(&test.install)).unwrap();
        }
        test.change(&[("CacheDir", &chosen.to_string_lossy())])
            .unwrap();
        ask(&test.ctx, &Script::default()).unwrap();
        cache::initialize_cache(&test, &Console).unwrap();
        cache::check_place(&test.install, &chosen, true).unwrap();
        // Nobody picks it anew: Jaxe's folder is Jaxe's now.
        let new = |folder: &str| cache::check_place(&test.install, &test.dir().join(folder), false);
        assert!(new("local/jaxe/bunt-cache").is_err() && new("local/jaxe/cache").is_err());
        assert!(new("local/BUNT/bunt-cache").is_ok() && new("drive/bunt-cache").is_ok());
        cache::reset(&test, &Script::default()).unwrap();
        cache::initialize_cache(&test, &Console).unwrap();
        fs::create_dir(test.dir().join("drive")).unwrap();
        folder::move_to(
            &test,
            &Console,
            &chosen,
            &test.dir().join("drive/bunt-cache"),
        )
        .unwrap();
        let moved = test.settings().get("CacheDir").to_owned();
        assert_eq!(Path::new(&moved), test.dir().join("drive/bunt-cache"));
        assert!(!chosen.exists());
        // The saves are never a cache, chosen or not.
        for folder in [
            "local/jaxe",
            "local/jaxe/data",
            "local/BUNT/data",
            "local/BUNT",
        ] {
            let place = test.dir().join(folder);
            assert!(
                cache::check_place(&test.install, &place, true).is_err(),
                "{folder}"
            );
        }
    }
}

#[test]
fn where_the_former_one_has_no_cache_there_is_nothing_to_ask() {
    // None, or an empty folder. A cache that Jaxe makes later is Jaxe's.
    for (n, is_there) in [false, true].into_iter().enumerate() {
        let test = open(&format!("own-none-{n}"));
        fs::remove_dir_all(test.dir().join("local/jaxe/cache")).unwrap();
        if is_there {
            fs::create_dir(test.dir().join("local/jaxe/cache")).unwrap();
        }
        ask(&test.ctx, &Script::default()).unwrap();
        test.file("local/jaxe/cache/pipelines/created-pipelines.bin", "theirs");
        assert_eq!(
            (in_use(&test).as_str(), look(&test)),
            ("BUNT/cache", Now::Settled)
        );
    }
    // One on a drive that is away is not gone. The question comes when it is back.
    for link in ["local/jaxe", "local/jaxe/cache"] {
        let test = open("own-away");
        let link = test.dir().join(link);
        let [drive, away] = ["drive", "away"].map(|name| test.dir().join(name));
        fs::rename(&link, &away).unwrap();
        testing::link(&drive, &link);
        ask(&test.ctx, &Script::default()).unwrap();
        assert!(!note(&test.install).exists());
        fs::rename(&away, &drive).unwrap();
        assert_eq!(look(&test), Now::Open);
    }
    let test = open("own-linked");
    let former_cache = former_cache(&test.install);
    let drive = test.dir().join("drive");
    fs::rename(&former_cache, &drive).unwrap();
    testing::link(&drive, &former_cache);
    // The link itself moves, and what it shows stays on its drive.
    ask(&test.ctx, &Script::answering(&[Some(0)])).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), both(&test)),
        ("BUNT/cache", [0, 3])
    );
    assert!(files::is_link(&test.dir().join("local/BUNT/cache")) && !files::is_link(&former_cache));
    assert_eq!(all(&drive).len(), 3);
}

#[test]
fn an_unfinished_move_to_another_folder_comes_first() {
    let test = open("own-pending");
    let work = json!({ "from": former_cache(&test.install), "to": test.dir().join("drive/bunt-cache"), "id": "1" });
    test.file("bunt/cache-move.json", work.to_string());
    fs::create_dir_all(test.dir().join("drive")).unwrap();
    fs::rename(
        former_cache(&test.install),
        test.dir().join("drive/bunt-cache.1.ready"),
    )
    .unwrap();
    ask(&test.ctx, &Script::default()).unwrap();
    assert!(!note(&test.install).exists());
    folder::settle(&test.ctx, &Console).unwrap();
    assert_eq!(
        (in_use(&test).as_str(), both(&test), look(&test)),
        (&*theirs(), [3, 0], Now::Open)
    );
}

/// An install in Jaxe's folder has Jaxe's cache beside itself, which looked like one from before the shared one.
#[test]
fn an_install_in_the_former_folder_does_not_take_its_cache() {
    let test = open("own-inside");
    leave(&test.ctx, &Console).unwrap();
    test.file("local/jaxe/jaxe.ps1", "");
    test.file("local/jaxe/bunt.ini", "");
    let before = old(&test);
    let install = Install::new(test.dir().join("local/jaxe"), test.dir().join("local"));
    let ctx = Ctx::new(install, Options::default(), Box::new(crate::ctx::NoWindow));
    cache::initialize_cache(&ctx, &Console).unwrap();
    assert_eq!(old(&test), before);
}

/// With a stand-in for the engine, which only this can start.
#[cfg(unix)]
mod watch {
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    use super::*;
    use crate::actions;
    use crate::ctx::Window;
    use crate::saves::tests::{TITLE, account_in, slot};
    use crate::ui::{Pick, Picked};

    /// A window with a player in front of it: picks what lies ready, and presses the first button.
    struct Hands {
        events: Mutex<Vec<Value>>,
        pick: Mutex<Option<PathBuf>>,
    }

    struct Held(Arc<Hands>);

    impl Window for Held {
        fn emit(&self, event: &str, payload: Value) {
            if event == "job" {
                self.0.events.lock().unwrap().push(payload);
            }
        }
        fn pick(&self, pick: Pick) -> Option<PathBuf> {
            let path = self.0.pick.lock().unwrap().clone();
            path.filter(|path| pick.what == Picked::Save || path.exists())
        }
    }

    /// What an action answers, and for a job how it ended.
    fn act(ctx: &Arc<Ctx>, hands: &Hands, name: &str, value: Value) -> String {
        hands.events.lock().unwrap().clear();
        let id = match actions::run(ctx, name, value) {
            Err(refusal) => return format!("{refusal:?}"),
            Ok(answer) => answer.as_u64(),
        };
        let since = Instant::now();
        loop {
            let news: Vec<_> = std::mem::take(&mut *hands.events.lock().unwrap());
            for news in news {
                if news["type"] == "question" {
                    ctx.jobs
                        .answer(id.unwrap(), news["number"].as_u64().unwrap(), Some(0));
                } else if news["type"] == "ended" {
                    return format!("{} {}", news["outcome"].as_str().unwrap(), news["lines"]);
                }
            }
            if !ctx.jobs.busy() && hands.events.lock().unwrap().is_empty() {
                return "done".to_owned();
            }
            assert!(since.elapsed() < Duration::from_secs(60), "{name}");
            sleep(Duration::from_millis(5));
        }
    }

    /// From the move on BUNT writes nothing into Jaxe's folder. Every action of the window that has to do with saves, the
    /// cache and what else is kept there runs here, with an engine that writes where it is told to. The others do not know
    /// the folder: see the test below. A start of the game is in `start/tests.rs`.
    #[test]
    fn no_action_writes_into_the_former_folder_after_the_move() {
        let made = open("own-watch");
        bring(&made.ctx, &Console).unwrap();
        // Jaxe is used again: a new cache, and newer saves.
        for file in FILES {
            made.file(&format!("local/jaxe/cache/{file}"), "theirs");
        }
        made.file(
            "local/jaxe/cache/images/bunt-image-0123456789abcdef.dll",
            "theirs",
        );
        made.file(
            "local/BUNT/cache/images/bunt-image-0123456789abcdef.dll",
            "ours",
        );
        let theirs = made.dir().join("local/jaxe/data").join(TITLE).join("saves");
        slot(&account_in(&theirs), "SARC0001", 40, "played on in Jaxe");
        testing::program(
            &made.install.engine(),
            "echo \"$*\" >> \"$0.args\"\n[ -n \"$BUNT_CACHE_DIR\" ] && echo x >> \"$BUNT_CACHE_DIR/engine\"\n\
         echo 'Pipelines checked 1  damaged 0  isolated 0  skipped 0'",
        );
        let hands = Arc::new(Hands {
            events: Mutex::default(),
            pick: Mutex::default(),
        });
        let install = Install::new(made.install.root.clone(), made.dir().join("local"));
        let window = Box::new(Held(hands.clone()));
        let ctx = Ctx::new(install, Options::default(), window);
        ctx.change(&[("GameDir", &made.dir().to_string_lossy())])
            .unwrap();
        let before = old(&made);
        let from = made.dir().join("other/data").join(TITLE);
        slot(
            &account_in(&from.join("saves")),
            "SARC0007",
            1,
            "another one's",
        );
        fs::create_dir_all(made.dir().join("drive")).unwrap();
        let folder = |name: &str| Some(made.dir().join(name));
        let theme = json!({ "name": "Mine" });

        let list = |value: Value| json!({ "list": value["list"], "item": 0 });
        let sources = actions::run(&ctx, "saves.sources", json!({ "restore": false })).unwrap();
        let mut ran = vec!["saves.sources"];
        for (name, value, pick, expected) in [
            ("saves.profiles", json!(null), None, "done"),
            ("saves.takeNewer", json!(null), None, "done"),
            // The player has them now.
            ("saves.takeNewer", json!(null), None, "failed"),
            ("saves.import", list(sources), None, "done"),
            ("saves.folder", json!(null), folder("other"), "done"),
            ("saves.browse", json!(null), folder("other"), "done"),
            ("saves.file", json!(null), None, "done"),
            ("saves.preset", json!(null), None, "done"),
            ("saves.resetGame", json!(null), None, "done"),
            (
                "saves.profile",
                json!({ "what": "copy", "id": "", "name": "New" }),
                None,
                "done",
            ),
            ("saves.folder", json!(null), folder("other"), "done"),
            (
                "saves.profile",
                json!({ "what": "select", "id": "default", "name": "" }),
                None,
                "done",
            ),
            ("shaders.inventory", json!(null), None, "done"),
            ("shaders.recycle", json!({ "group": 0 }), None, ""),
            ("shaders.repair", json!(null), None, "done"),
            (
                "shaders.archive",
                json!(null),
                folder("out.buntshaders"),
                "",
            ),
            ("shaders.compile", json!(null), None, ""),
            ("shaders.rollback", json!(null), None, ""),
            ("shaders.reset", json!(null), None, "done"),
            ("shaders.folder", json!(null), folder("drive"), "done"),
            ("play.look", json!({ "again": true }), None, "done"),
            (
                "transfer.profile",
                json!(null),
                folder("out.buntprofile"),
                "",
            ),
            (
                "transfer.exportBindings",
                json!(null),
                folder("keys.ini"),
                "",
            ),
            (
                "transfer.importBindings",
                json!(null),
                folder("keys.ini"),
                "",
            ),
            (
                "transfer.export",
                json!(null),
                folder("mine.bunt.ini"),
                "done",
            ),
            ("transfer.reset", json!(null), None, "done"),
            ("controls.look", json!(null), None, "done"),
            ("controls.repair", json!(null), None, "done"),
            ("controls.reset", json!(null), None, "done"),
            ("controls.mouse", json!({ "invertY": true }), None, "done"),
            ("controls.keys", json!([]), None, ""),
            ("controls.pad", json!({ "vibration": 50 }), None, ""),
            (
                "themes.save",
                json!({ "id": null, "was": {}, "now": theme, "over": false }),
                None,
                "done",
            ),
            ("themes.delete", json!({ "id": "mine" }), None, "done"),
            ("themes.reset", json!(null), None, "done"),
            ("backdrops.set", json!({ "glass": 40 }), None, "done"),
            ("backdrops.reset", json!(null), None, "done"),
        ] {
            *hands.pick.lock().unwrap() = pick;
            let end = act(&ctx, &hands, name, value);
            assert!(end.starts_with(expected), "{name}: {end}");
            assert_eq!(old(&made), before, "{name}");
            ran.push(name);
            if name == "shaders.folder" {
                assert!(!all(&made.dir().join("drive/bunt-cache")).is_empty());
                ctx.change(&[("CacheDir", "")]).unwrap();
            }
            if name.starts_with("shaders.") {
                // As at the next start of the game.
                cache::initialize_cache(&ctx, &Console).unwrap();
                assert_eq!(old(&made), before, "{name}, and a start");
                made.file("local/BUNT/cache/shaders/x", "ours");
            }
        }
        // They did work, and in BUNT's folder.
        let ours = made.dir().join("local/BUNT");
        let entries = fs::read_dir(&ours).unwrap().flatten();
        let names: Vec<_> = entries
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        assert!(
            names.iter().any(|name| name.starts_with("cache-old-")),
            "{names:?}"
        );
        assert_eq!(in_use(&made), "BUNT/cache");

        // An action of these areas that is new has to be tried here too. These work on the install or the net alone.
        let elsewhere = [
            "shaders.update",
            "shaders.install",
            "transfer.shortcut",
            "transfer.import",
            "themes.use",
            "themes.keep",
            "themes.back",
            "themes.read",
            "themes.check",
            "themes.duplicate",
            "themes.rename",
            "themes.image",
            "themes.folder",
            "themes.import",
            "themes.export",
        ];
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for (area, file) in [
            ("saves", "saves/tools.rs"),
            ("shaders", "shaders/mod.rs"),
            ("transfer", "transfer/mod.rs"),
            ("controls", "controls/mod.rs"),
            ("themes", "themes/mod.rs"),
        ] {
            let text = fs::read_to_string(source.join(file)).unwrap();
            let text = text.split_once("pub fn action(").unwrap().1;
            let text = text.split_once("\n}\n").unwrap().0;
            let names = Regex::new(r#"(?m)^ {8}"(\w+)" =>"#).unwrap();
            let mut found = 0;
            for name in names.captures_iter(text) {
                let name = format!("{area}.{}", &name[1]);
                assert!(
                    ran.contains(&&*name) || elsewhere.contains(&&*name),
                    "{name}"
                );
                found += 1;
            }
            assert!(found > 5, "{area}");
        }
    }
}

/// The only ones that know Jaxe's folder: who copies the saves and reads which are newer, who moves the cache, and who
/// reads the lists of pipelines for a new one. Whatever else writes gets its folder from the rule.
#[test]
fn nobody_else_knows_the_former_folder() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut knows = vec![];
    let mut folders = vec![source.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let text = fs::read_to_string(&path).unwrap_or_default();
            let text = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            let is_test = path.ends_with("tests.rs") || path.ends_with("known.rs");
            if !is_test && (text.contains("former_home()") || text.contains("home::SHARED")) {
                let path = path.strip_prefix(&source).unwrap();
                knows.push(path.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    knows.sort();
    let known = [
        "install.rs",
        "saves/home.rs",
        "saves/sources.rs",
        "shaders/cache.rs",
        "shaders/history.rs",
        "shaders/own.rs",
    ];
    assert_eq!(knows, known);
}
