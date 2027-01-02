//! BUNT's own folder, `%LOCALAPPDATA%\BUNT`. The first start copies everything of the player's there from the folder it
//! shared with Jaxe until then. That one is only read, so Jaxe and older versions of BUNT go on with it as before.
//!
//! `crates/bunt-names/src/home.rs` says which of the two counts: BUNT's own as soon as it has `data`. So all work here
//! is preparation, without an effect on anybody, up to the one step that puts `data` in place.
//! - The copy is made in a folder of its own beside its place, and every file of it is read again.
//! - What was there is looked at once more after the last file: a save made meanwhile starts it over.
//! - The other parts go in place first. A note says which, so that the next start can take them away again.
//!
//! The cache is not copied, as it can have more than a hundred gigabytes. `shaders/own.rs` asks whether it moves.

use std::fs::{self, File, FileTimes};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::slots::{self, has_saves, name_of};
use super::tree::{self, Entry, Links, Lock, Stage, is_dead, is_there, unreachable};
use super::{Place, closed, import, place, profiles, runs, tools};
use crate::ctx::Ctx;
use crate::files::is_link;
use crate::install::Install;
use crate::job;
use crate::shaders::own;
use crate::text;
use crate::text::Text;
use crate::ui::{Done, Kind, Question, Stop, Ui};

/// What comes last and makes the folder BUNT's: the saves and in-game settings of the default profile, with slot labels,
/// `hud.ini` and `pad.ini`.
const DATA: &str = "data";
/// Everything else the engine and the launchers keep there. The tests look for it in their sources.
const PARTS: [&str; 8] = [
    "backups",
    "save-identities",
    "bindings.ini",
    "mods",
    "mfg",
    "themes",
    "backgrounds",
    "last-cache.txt",
];
/// The ones with saves in them, beside `data`.
const WITH_SAVES: [&str; 2] = ["backups", "save-identities"];
/// The folder a copy is made in, with a number behind it.
const STAGE: &str = ".from-before-";
/// The parts that are on their way from there to their place.
const NOTE: &str = ".from-before.txt";
/// In `data`, so that it comes in place with it: when the last story save in Jaxe's folder was made that BUNT has, or
/// that the player did not want. A line for each save profile and title.
const SEEN: &str = "former-saves.txt";
/// Some drives keep the time of a file only to two seconds. A copy on one of those is not another save.
const ROUNDED: u128 = 2000;
/// How long another launcher may take for its copy.
const LONGEST: Duration = Duration::from_secs(if cfg!(test) { 20 } else { 1800 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    /// It was there already.
    Before,
    /// Nobody had anything to copy.
    New,
    Copied,
    /// The game runs. It uses the old folder, and so does everybody until the next start.
    Later,
}

/// Makes the folder, if it is not there yet. An error leaves everything as it was.
pub fn make(install: &Install, ui: &dyn Ui) -> Done<Made> {
    let (own, shared) = (install.own_home(), install.former_home());
    if install.has_own_home() {
        reachable(install)?;
        // It says nothing any more, and must never be taken for something.
        if is_there(&own.join(NOTE)) {
            let _ = remove(&own.join(NOTE));
        }
        return Ok(Made::Before);
    }
    if runs() {
        return Ok(Made::Later);
    }
    // First of all, so that nothing at all is made when nobody can say what the player has.
    old_parts(&shared)?;
    let _lock = wait(&own, ui)?;
    if install.has_own_home() {
        // Another launcher was faster.
        return Ok(Made::Before);
    }
    clear(&own)?;
    let Some(parts) = old_parts(&shared)? else {
        tree::make(&own.join(DATA))?;
        return Ok(Made::New);
    };
    let taken = parts.iter().map(|part| own.join(part));
    if let Some(taken) = taken.into_iter().find(|path| is_there(path)) {
        let is_install = tree::is_inside(&install.root, &own);
        return Err(match is_install {
            true => text!("saves.homeInstall", &install.root.display()),
            false => text!("saves.homeTaken", &taken.display()),
        }
        .into());
    }

    let stage = Stage::new(&own, STAGE)?;
    let before = look(&shared, &parts)?;
    for part in parts.iter().copied().chain([DATA]) {
        let (from, to) = (shared.join(part), stage.path().join(part));
        if from.is_dir() {
            tree::copy(&from, &to, Links::Follow, ui)?;
            // Only for show: a backup is listed with the day it was made.
            let _ = keep_dates(&from, &to);
        } else if from.is_file() {
            tree::copy_file(&from, &to)?;
        } else {
            tree::make(&to)?;
        }
    }
    // Whatever is made in the old folder from here on is new.
    tree::write(&stage.path().join(DATA).join(SEEN), seen_in(&shared)?)?;
    ui.check()?;

    let moved = publish(stage.path(), &own, &parts, || {
        if look(&shared, &parts)? != before {
            return Err(text!("saves.changed").into());
        }
        closed(text!("saves.close"))
    });
    if install.has_own_home() {
        // Nothing after this step can undo it.
        let _ = remove(&own.join(NOTE));
        return Ok(Made::Copied);
    }
    let _ = clear(&own);
    moved.map(|()| Made::Copied)
}

/// The parts of the old folder there are, or `None` when a player has nothing in it. An empty folder is only made for
/// one of whom that is certain: a link to a drive that is not connected, or a folder that cannot be looked into, is an
/// error. With a folder of their own once made, nobody would look for the old saves again.
fn old_parts(shared: &Path) -> Done<Option<Vec<&'static str>>> {
    if !known(shared)? || !shared.is_dir() {
        return Ok(None);
    }
    fs::read_dir(shared).map_err(|error| unread(shared, &error))?;
    let mut parts = vec![];
    for part in PARTS {
        if known(&shared.join(part))? {
            parts.push(part);
        }
    }
    let is_used = known(&shared.join(DATA))? || !parts.is_empty();
    Ok(is_used.then_some(parts))
}

/// Whether there is something with this name, or an error when that cannot be said. For a folder that can have saves the
/// text does not advise to remove a link: without it the player would get the old saves, or none.
fn known(path: &Path) -> Done<bool> {
    if is_dead(path) {
        let others = PARTS.iter().filter(|part| !WITH_SAVES.contains(part));
        return Err(
            match others.into_iter().any(|part| name_of(path) == **part) {
                true => unreachable(path),
                false => text!("saves.homeDrive", &path.display()).into(),
            },
        );
    }
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(unread(path, &e)),
    }
}

fn unread(path: &Path, error: &io::Error) -> Stop {
    text!("saves.homeUnread", &path.display(), error).into()
}

/// Fails when the folder that counts cannot be used now, as it is a link to a drive that is not connected. Nobody may
/// begin a game then: it would find no saves, or make new ones in a place where they are not looked for later.
pub fn reachable(install: &Install) -> Done {
    let home = install.shared();
    for path in [&home, &home.join(DATA)] {
        known(path)?;
    }
    match fs::read_dir(&home) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(unread(&home, &e)),
        _ => Ok(()),
    }
}

/// The lock on the folder, for whoever puts something in place there.
pub(crate) fn lock(install: &Install, ui: &dyn Ui) -> Done<Lock> {
    wait(&install.own_home(), ui)
}

/// Another launcher that is at it now is waited for: to go on with the old folder meanwhile would leave what is played
/// from here on behind.
fn wait(own: &Path, ui: &dyn Ui) -> Done<Lock> {
    let since = Instant::now();
    loop {
        match Lock::take(own) {
            Err(stop) if stop == text!("saves.locked").into() && since.elapsed() < LONGEST => {
                ui.step(text!("saves.homeWaiting"), None);
                ui.check()?;
                thread::sleep(Duration::from_millis(100));
            }
            taken => return taken,
        }
    }
}

/// Puts the copy in place. Nobody sees anything of it before the last step, so `still` has the last word right before
/// that one: whether what was copied is what is there, and nobody plays in the old folder.
fn publish(stage: &Path, own: &Path, parts: &[&str], still: impl Fn() -> Done) -> Done {
    let mut note = vec![];
    for part in parts {
        note.push(format!("{} {part}", mark(&entries(&stage.join(part))?)?));
    }
    tree::write(&own.join(NOTE), note.join("\r\n"))?;
    for part in parts {
        tree::place(&stage.join(part), &own.join(part))?;
    }
    still()?;
    Ok(tree::place(&stage.join(DATA), &own.join(DATA))?)
}

/// Every file of the parts, with its size and time.
fn look(shared: &Path, parts: &[&str]) -> Done<Vec<Vec<Entry>>> {
    let all = parts.iter().chain(&[DATA]);
    all.map(|part| entries(&shared.join(part))).collect()
}

/// Every file of one part. It can be a file itself, or not be there.
fn entries(part: &Path) -> Done<Vec<Entry>> {
    if !known(part)? {
        return Ok(vec![]);
    }
    if part.is_dir() {
        return tree::list(part, Links::Follow);
    }
    let about = fs::metadata(part)?;
    Ok(vec![Entry {
        path: PathBuf::new(),
        size: Some(about.len()),
        changed: about.modified().ok(),
    }])
}

/// By which a part is known again: the names, sizes and times of its files.
fn mark(entries: &[Entry]) -> io::Result<String> {
    let mut lines = String::new();
    for Entry {
        path,
        size,
        changed,
    } in entries
    {
        let time = changed.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
        let time = time.map_or(0, |time| time.as_nanos());
        lines.push_str(&format!("{} {size:?} {time}\n", path.display()));
    }
    tree::hash(&mut lines.as_bytes(), |_| Ok(()))
}

/// Takes away what a start that was ended half way left, by a crash or a power cut. Nothing reads it, as there is no
/// `data`, and it is only a copy. A part that is not as the note says it was put there is somebody's, and stays.
///
/// It is not compared with the old folder: the player went on in that one, and by now it has other backups.
fn clear(own: &Path) -> Done {
    for entry in fs::read_dir(own)? {
        let path = entry?.path();
        if name_of(&path).starts_with(STAGE) && path.is_dir() && !is_link(&path) {
            tree::discard(&path)?;
        }
    }
    let note = own.join(NOTE);
    let Ok(moved) = fs::read_to_string(&note) else {
        return Ok(());
    };
    let mut is_done = true;
    for (was, part) in moved.lines().filter_map(|line| line.split_once(' ')) {
        let path = own.join(part);
        if !PARTS.contains(&part) || !is_there(&path) {
            continue;
        }
        let is_ours = !is_link(&path)
            && entries(&path).is_ok_and(|now| mark(&now).is_ok_and(|now| now == was));
        if !is_ours {
            is_done = false;
        } else if path.is_dir() {
            // Out of the way in one step. The next start takes away what is left of it.
            let gone = own.join(format!("{STAGE}{}", tree::new_id()));
            tree::place(&path, &gone)?;
            tree::discard(&gone)?;
        } else {
            remove(&path)?;
        }
    }
    if is_done {
        remove(&note)?;
    }
    Ok(())
}

fn remove(file: &Path) -> io::Result<()> {
    tree::harm::change()?;
    fs::remove_file(file)
}

/// Gives the folders of a copy the dates of those they were made from.
fn keep_dates(from: &Path, to: &Path) -> Done {
    let folders = tree::list(from, Links::Follow)?;
    let folders = folders.into_iter().filter(|entry| entry.size.is_none());
    for folder in folders.map(|entry| entry.path).chain([PathBuf::new()]) {
        date(&from.join(&folder), &to.join(&folder))?;
    }
    Ok(())
}

fn date(from: &Path, to: &Path) -> io::Result<()> {
    let about = fs::metadata(from)?;
    let times = FileTimes::new().set_modified(about.modified()?);
    let mut options = File::options();
    #[cfg(windows)]
    let times = {
        use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};
        // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS, without which no folder is opened.
        options.access_mode(0x100).custom_flags(0x0200_0000);
        times.set_created(about.created()?)
    };
    #[cfg(not(windows))]
    options.read(true);
    options.open(to)?.set_times(times)
}

/// Once the window is up. Until it is done nothing else of any length can start, the game included.
pub fn begin(ctx: &Arc<Ctx>) {
    let is_quiet = ctx.install.has_own_home() && reachable(&ctx.install).is_ok();
    if is_quiet && !begins_anew(ctx) && own::look(ctx) == own::Now::Settled {
        return;
    }
    let _ = job::start(ctx, "saves.home", |ctx, ui| {
        first_start(ctx, ui)?;
        own::ask(ctx, ui)?;
        Ok(None)
    });
}

/// What to say first when it did not work. Without the folder that counts there is nothing to go on with.
fn trouble(install: &Install) -> Text {
    match reachable(install) {
        Ok(()) => text!("saves.homeFailed"),
        Err(_) => text!("saves.homeAway"),
    }
}

/// Makes the folder and tells the player. When it does not work they can try again, or go on with the old one.
pub(super) fn first_start(ctx: &Arc<Ctx>, ui: &dyn Ui) -> Done {
    loop {
        match make(&ctx.install, ui) {
            Ok(Made::Copied) => {
                ui.say(
                    Kind::Info,
                    vec![text!("saves.homeCopied"), text!("saves.homeMore")],
                );
                return Ok(());
            }
            Ok(Made::Before) => return offer(ctx, ui),
            Ok(Made::New | Made::Later) => return Ok(()),
            Err(Stop::Cancelled) => return Err(Stop::Cancelled),
            Err(Stop::Failed(why)) => {
                let first = trouble(&ctx.install);
                let later = match first == text!("saves.homeAway") {
                    true => text!("saves.homeNotNow"),
                    false => text!("saves.homeLater"),
                };
                let question = Question {
                    kind: Kind::Warning,
                    lines: [first].into_iter().chain(why).collect(),
                    buttons: vec![text!("app.retry"), later],
                };
                if ui.ask(question) != Some(0) {
                    return Ok(());
                }
            }
        }
    }
}

/// The game must not begin anew while the player has a story in Jaxe's folder, one that began after the copy was made.
fn offer(ctx: &Ctx, ui: &dyn Ui) -> Done {
    if begins_anew(ctx)
        && let Some(theirs) = theirs(ctx)
        && ui.confirm(vec![text!("saves.homeOffer")])
    {
        import::run(&theirs.place, &theirs.from, false, ui)?;
        see(ctx, &theirs);
    }
    Ok(())
}

/// Whether there is no save in BUNT and a story in Jaxe's folder. What cannot be read is no reason to ask.
fn begins_anew(ctx: &Ctx) -> bool {
    let is_empty = |theirs: Theirs| has_saves(&theirs.place.saves()).is_ok_and(|has| !has);
    theirs(ctx).is_some_and(is_empty)
}

/// The story of the active profile in Jaxe's folder.
pub(super) struct Theirs {
    pub place: Place,
    /// The title's folder there, of the profile with the same id.
    pub from: PathBuf,
    id: String,
    /// The name of that profile.
    pub profile: String,
    /// When its last save was made.
    pub date: SystemTime,
}

fn theirs(ctx: &Ctx) -> Option<Theirs> {
    if !ctx.install.has_own_home() || runs() {
        return None;
    }
    // Without BUNT's folder nobody knows what is new.
    reachable(&ctx.install).ok()?;
    let place = place(ctx).ok()?;
    let id = profiles::active_id(&ctx.install);
    let theirs = profiles::all_in(&ctx.install.former_home()).ok()?;
    let theirs = theirs.into_iter().find(|profile| profile.id == id)?;
    let from = theirs.data.join(&place.title);
    if tree::real(&from) == tree::real(&place.here()) {
        // A player can have made one folder of the two with a link.
        return None;
    }
    let date = last_played(&from.join("saves").join(place.account()))??;
    Some(Theirs {
        place,
        from,
        id,
        profile: theirs.name,
        date,
    })
}

/// What somebody played in Jaxe or in an older version of BUNT since the copy, or since the player last answered.
///
/// It is not compared with BUNT's own saves: those are the newer ones as soon as the game has made an autosave of the
/// old story, and nobody would hear about the others.
pub(super) fn newer(ctx: &Ctx) -> Option<Theirs> {
    let theirs = theirs(ctx)?;
    let seen = seen(ctx, &theirs.id, &theirs.place.title);
    (millis(theirs.date) > seen + ROUNDED).then_some(theirs)
}

fn millis(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis())
}

/// What is said about newer saves: which ones BUNT has, or the player did not want.
fn seen(ctx: &Ctx, id: &str, title: &str) -> u128 {
    let file = ctx.install.own_home().join(DATA).join(SEEN);
    let text = fs::read_to_string(file).unwrap_or_default();
    let line = |line: &str| {
        let time = line.strip_prefix(id)?.strip_prefix(' ')?;
        time.strip_prefix(title)?.trim().parse().ok()
    };
    text.lines().find_map(line).unwrap_or_default()
}

/// The answer to what `newer` found holds until something else is saved there.
pub(super) fn see(ctx: &Ctx, theirs: &Theirs) {
    let file = ctx.install.own_home().join(DATA).join(SEEN);
    let name = format!("{} {} ", theirs.id, theirs.place.title);
    let text = fs::read_to_string(&file).unwrap_or_default();
    let others = text.lines().filter(|line| !line.starts_with(&name));
    let mut lines: Vec<_> = others.map(str::to_owned).collect();
    lines.push(format!("{name}{}", millis(theirs.date)));
    // Without it the player is only told once more.
    let _ = tree::write(&file, lines.join("\r\n"));
}

/// After an import from this folder, if that was the active profile's in Jaxe's folder.
pub(super) fn see_import(ctx: &Ctx, from: &Path) {
    let Some(theirs) = theirs(ctx) else { return };
    let title = &theirs.place.title;
    // Where `import` looks for the saves in what was picked.
    let base = [
        from.join("data").join(title),
        from.join(title),
        from.to_owned(),
    ];
    let saves = base.map(|folder| folder.join("saves"));
    let saves = saves.into_iter().find(|saves| saves.is_dir());
    if tree::is_inside(
        &saves.unwrap_or_else(|| from.to_owned()),
        &theirs.from.join("saves"),
    ) {
        see(ctx, &theirs);
    }
}

/// The same for all that a folder has: every save profile with every title.
fn seen_in(shared: &Path) -> Done<String> {
    let mut lines = vec![];
    for profile in profiles::all_in(shared)? {
        let Ok(titles) = fs::read_dir(&profile.data) else {
            continue;
        };
        for title in titles.flatten().map(|entry| name_of(&entry.path())) {
            let place = Place {
                name: String::new(),
                data: profile.data.clone(),
                backups: PathBuf::new(),
                title,
            };
            // What cannot be read now may be read later, and is said then.
            let date = last_played(&place.saves().join(place.account())).flatten();
            if let Some(date) = date {
                lines.push(format!("{} {} {}", profile.id, place.title, millis(date)));
            }
        }
    }
    Ok(lines.join("\r\n"))
}

/// When the newest story save of an account was made: `None` within when there is none, and without when that cannot be
/// said.
fn last_played(account: &Path) -> Option<Option<SystemTime>> {
    if !known(account).ok()? {
        return Some(None);
    }
    let slots = slots::read(account, false).ok()?;
    let story = slots.iter().filter(|slot| slots::is_story(&slot.name));
    Some(story.map(|slot| slot.date).max())
}

/// What to tell a player who has no window of this launcher in front of them, and the exit code: 1 when it did not work.
pub fn told(install: &Install, ui: &dyn Ui) -> (Vec<Text>, u8) {
    match make(install, ui) {
        Ok(Made::Copied) => (vec![text!("saves.homeCopied"), text!("saves.homeMore")], 0),
        Ok(_) | Err(Stop::Cancelled) => (vec![], 0),
        Err(Stop::Failed(why)) => {
            let said = [trouble(install)].into_iter().chain(why).collect();
            (said, 1)
        }
    }
}

/// A start without a window does not wait for an answer, and goes on with the folder that counts.
pub fn quietly(ctx: &Ctx, ui: &dyn Ui) {
    let (mut said, _) = told(&ctx.install, ui);
    if let Some(newer) = newer(ctx) {
        said.extend([tools::newer_text(&newer), text!("saves.newerKept")]);
    }
    for line in said {
        ui.toast("E8B7", line);
    }
}

#[cfg(test)]
pub(crate) mod tests;
