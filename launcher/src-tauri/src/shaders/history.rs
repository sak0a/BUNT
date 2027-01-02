//! Which pipelines the title drew before, for a cache folder that does not know it. The cache keeps lists of them, by
//! which the engine makes at the start what play will draw. A new installation or a new cache folder is without them,
//! so everything was met for the first time again in play, prepared shaders or not. The engine copies the lists
//! (`take-pipeline-lists`), which are the player's and belong to no version, card or driver. Compiled code is never
//! copied.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use super::merge::overlap;
use crate::ctx::Ctx;
use crate::files;
use crate::launch::Run;
use crate::process;
use crate::settings::Settings;
use crate::start::runs_old_engine;
use crate::ui::{Done, Ui};

/// In the folder that every installation sees: the cache folder last played with. Empty after *Fix
/// Shaders*, which means to begin with nothing.
const LAST: &str = "last-cache.txt";
/// In a cache folder: where its lists came from, so that they are asked for once.
const TAKEN: &str = "lists-taken.txt";
/// `JAXE_TAKE_LISTS=0` in the advanced switches leaves a new folder empty.
const OFF: &str = "JAXE_TAKE_LISTS=0";
/// The engine reads two lists of some 100 MB.
const LIMIT: Duration = Duration::from_secs(120);

/// `JAXE_PREPARE_NEW=1` in the advanced switches: the engine can prepare the shaders before the game ever ran.
const NEW: &str = "JAXE_PREPARE_NEW=1";
/// In a cache folder: all of that is done.
const PREPARED: &str = "prepared.txt";

fn has_switch(settings: &Settings, switch: &str) -> bool {
    settings.get("Extra").split(';').any(|s| s.trim() == switch)
}

/// Whether the shaders are to be offered for preparation: the game was not played with this cache, and there is none
/// whose lists it takes over ([`take_over`]).
pub fn is_new(ctx: &Ctx, settings: &Settings) -> bool {
    let cache = ctx.install.cache(settings);
    // (The older engine for RX 6000 cards has no such list.)
    has_switch(settings, NEW)
        && !runs_old_engine(&ctx.install, &ctx.machine.for_rules(settings), settings, Run::Play)
        && played(&cache).is_none()
        && !cache.join(PREPARED).exists()
        && (has_switch(settings, OFF) || source(ctx, &cache, named(ctx).as_deref()).is_none())
}

/// The compiler is through with all it knows.
pub(super) fn prepared(ctx: &Ctx, settings: &Settings) {
    if is_new(ctx, settings) {
        let _ = files::write_whole(&ctx.install.cache(settings).join(PREPARED), b"");
    }
}

fn named(ctx: &Ctx) -> Option<String> {
    fs::read_to_string(ctx.install.shared().join(LAST)).ok()
}

/// When the cache was last played with: its list of what was drawn is written then.
pub(super) fn played(cache: &Path) -> Option<SystemTime> {
    let drawn = cache.join("pipelines").join("drawn-pipelines.txt");
    fs::metadata(drawn).ok()?.modified().ok()
}

/// The folder last played with. None after *Fix Shaders*.
pub(super) fn last(ctx: &Ctx) -> Option<PathBuf> {
    let text = fs::read_to_string(ctx.install.shared().join(LAST)).ok()?;
    let folder = PathBuf::from(text.trim());
    folder.is_absolute().then_some(folder)
}

/// Gives `cache` the lists of the cache played with before it, if it has none, or notes it as the last one if it has.
/// The game also starts without them.
pub(super) fn take_over(ctx: &Ctx, cache: &Path, ui: &dyn Ui) -> Done {
    let last = ctx.install.shared().join(LAST);
    let named = named(ctx);
    if played(cache).is_some() {
        let path = cache.to_string_lossy();
        if named.as_deref().map(str::trim) != Some(&*path) {
            let _ = files::write_whole(&last, format!("{path}\r\n").as_bytes());
        }
        return Ok(());
    }
    let stamp = cache.join(TAKEN);
    if has_switch(&ctx.settings(), OFF) || stamp.exists() {
        return Ok(());
    }
    if let Some(from) = source(ctx, cache, named.as_deref())
        && copy(ctx, &from, cache, ui)?
    {
        let _ = files::write_whole(&stamp, format!("{}\r\n", from.display()).as_bytes());
    }
    Ok(())
}

/// The cache folder played with last, of those there are. `named`: the content of [`LAST`].
fn source(ctx: &Ctx, cache: &Path, named: Option<&str>) -> Option<PathBuf> {
    let named = named.map(str::trim);
    if named == Some("") {
        return None;
    }
    let named = named.map(PathBuf::from).filter(|path| path.is_absolute());
    let known = [
        ctx.install.shared().join("cache"),
        ctx.install.former_home().join("cache"),
        ctx.install.root.join("cache"),
    ];
    named
        .into_iter()
        .chain(known)
        .filter(|from| !overlap(from, cache).unwrap_or(true))
        .filter_map(|from| Some((played(&from)?, from)))
        .max_by_key(|(when, _)| *when)
        .map(|(_, from)| from)
}

fn copy(ctx: &Ctx, from: &Path, to: &Path, ui: &dyn Ui) -> Done<bool> {
    let started = process::hidden(&ctx.install.engine())
        .arg("take-pipeline-lists")
        .args([from, to])
        .current_dir(&ctx.install.root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = started else {
        return Ok(false);
    };
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        let stopped = ui.check();
        if stopped.is_err() || start.elapsed() > LIMIT {
            // It writes each list whole and only ever adds, so it can end at any point.
            let _ = child.kill();
            let _ = child.wait();
            return stopped.map(|()| false);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// *Fix Shaders*: the next cache begins with nothing, also where another folder has lists.
pub(super) fn forget(ctx: &Ctx) {
    let last = ctx.install.shared().join(LAST);
    let caches = [ctx.install.shared(), ctx.install.former_home()].map(|home| home.join("cache"));
    if last.exists() || caches.iter().any(|cache| played(cache).is_some()) {
        let _ = files::write_whole(&last, b"");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testing::{self, Test};
    use crate::ui::Script;

    const DRAWN: &str = "pipelines/drawn-pipelines.txt";

    /// An engine that notes what it was asked for and copies the one list.
    fn engine(t: &Test) {
        testing::program(
            &t.install.engine(),
            "echo \"$1 $2 $3\" >> \"$0.args\"\nmkdir -p \"$3/pipelines\"\n\
             cp \"$2/pipelines/drawn-pipelines.txt\" \"$3/pipelines/\"",
        );
    }

    fn asked(t: &Test) -> Vec<String> {
        let args = t.dir().join("jaxe/bin/jaxe.exe.args");
        let text = fs::read_to_string(args).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    /// Sets the player's cache folder, and starts as a play does.
    fn start(t: &Test, cache: &Path) {
        t.change(&[("CacheDir", cache.to_str().unwrap())]).unwrap();
        super::super::cache::initialize_cache(t, &Script::default()).unwrap();
    }

    #[test]
    fn a_new_cache_folder_starts_with_the_history_of_the_last_one() {
        let t = testing::ctx("history");
        engine(&t);
        let [old, new, newest] = ["one", "two", "three"].map(|name| t.dir().join(name));
        fs::create_dir_all(&old).unwrap();
        // Nothing was played yet, so there is nothing to ask for.
        start(&t, &old);
        assert_eq!(asked(&t), [""; 0]);
        fs::create_dir_all(old.join("pipelines")).unwrap();
        fs::write(old.join(DRAWN), "key\n").unwrap();
        start(&t, &old);
        let last = t.dir().join("local/BUNT/last-cache.txt");
        assert_eq!(
            fs::read_to_string(&last).unwrap().trim(),
            old.to_str().unwrap()
        );
        assert_eq!(asked(&t), [""; 0], "it has its own");

        start(&t, &new);
        let expected = format!("take-pipeline-lists {} {}", old.display(), new.display());
        assert_eq!(asked(&t), [expected]);
        assert_eq!(fs::read_to_string(new.join(DRAWN)).unwrap(), "key\n");
        assert_eq!(
            fs::read_to_string(new.join(TAKEN)).unwrap().trim(),
            old.to_str().unwrap()
        );
        // The next one is asked for from there, whichever installation that is.
        start(&t, &new);
        start(&t, &newest);
        assert_eq!(asked(&t).len(), 2);
        assert!(asked(&t)[1].contains(&format!("{} ", new.display())));
    }

    #[test]
    fn nothing_is_taken_twice_after_a_reset_or_against_the_players_switch() {
        let t = testing::ctx("history-not");
        engine(&t);
        t.file("local/jaxe/cache/pipelines/drawn-pipelines.txt", "key\n");
        let new = t.dir().join("new");
        t.change(&[("Extra", "JAXE_A=1; JAXE_TAKE_LISTS=0")])
            .unwrap();
        start(&t, &new);
        assert_eq!(asked(&t), [""; 0]);
        // The control: without the switch the shared cache is found, with no note of the last one.
        t.change(&[("Extra", "JAXE_A=1")]).unwrap();
        start(&t, &new);
        assert_eq!(asked(&t).len(), 1);
        fs::remove_file(new.join(DRAWN)).unwrap();
        start(&t, &new);
        assert_eq!(asked(&t).len(), 1, "asked for once");

        forget(&t);
        start(&t, &t.dir().join("clean"));
        assert_eq!(asked(&t).len(), 1, "Fix Shaders begins with nothing");
    }

    #[test]
    fn the_shaders_are_offered_before_the_first_game_and_until_they_are_done() {
        let t = testing::ctx("history-new");
        let new = || is_new(&t, &t.settings());
        assert!(!new(), "the switch is off");
        t.change(&[("Extra", "JAXE_A=1; JAXE_PREPARE_NEW=1")]).unwrap();
        assert!(new());
        // What a compiler that was stopped leaves is no reason to stop offering it.
        t.file("local/jaxe/cache/pipelines/blobs/ab/cd", "");
        assert!(new());
        prepared(&t, &t.settings());
        assert!(!new(), "all are made");
        // Another folder gets the lists of the one that was played with.
        t.change(&[("CacheDir", t.dir().join("other").to_str().unwrap())])
            .unwrap();
        assert!(new());
        t.file("local/jaxe/cache/pipelines/drawn-pipelines.txt", "key\n");
        assert!(!new());
        t.change(&[("Extra", "JAXE_PREPARE_NEW=1;JAXE_TAKE_LISTS=0")])
            .unwrap();
        assert!(new(), "which the player does not want");
        t.change(&[("CacheDir", "")]).unwrap();
        fs::remove_file(t.dir().join("local/jaxe/cache/prepared.txt")).unwrap();
        assert!(!new(), "played with");
        fs::remove_file(t.dir().join("local/jaxe/cache").join(DRAWN)).unwrap();
        assert!(new());
        t.file("jaxe/bin/jaxe-rx6000.exe", "");
        t.file("jaxe/bin/shader-replace-rx6000/x.dxil", "");
        t.change(&[("Engine", "RX 6000 build")]).unwrap();
        assert!(!new(), "an engine without the list");
    }

    #[test]
    fn an_engine_that_fails_does_not_hold_up_the_game() {
        let t = testing::ctx("history-fails");
        t.file("local/jaxe/cache/pipelines/drawn-pipelines.txt", "key\n");
        let new = t.dir().join("new");
        start(&t, &new);
        testing::program(&t.install.engine(), "exit 1");
        start(&t, &new);
        assert!(!new.join(TAKEN).exists(), "tried again at the next start");
        assert!(new.is_dir());
    }
}
