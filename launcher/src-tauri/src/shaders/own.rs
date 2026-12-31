//! The cache moves from Jaxe's folder to BUNT's, once, if the player wants that. Until they have answered, BUNT goes on
//! with it where it is, as `home::cache` says.
//!
//! A move is a rename: it takes no time and no room, and whenever something ends it there is one whole cache at one of
//! the two places, which the rule finds. Many have moved Jaxe's folder to another drive because of the cache. A rename to
//! BUNT's folder does not work there, so the cache stays on its drive and moves beside Jaxe's folder. If a rename is
//! refused nothing is copied instead. That could take very long, and Shader Cache Folder does it when the player asks.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

use regex::Regex;

use super::folder;
use super::history;
use super::merge::{real, same_drive};
use crate::ctx::Ctx;
use crate::files;
use crate::home::{self, CACHE_MOVE, MOVED, OWN_CACHE};
use crate::install::Install;
use crate::saves::tree;
use crate::text;
use crate::text::Text;
use crate::ui::{Done, Kind, Question, Stop, Ui};
use crate::{play, process, saves};

/// What is in the file `OWN_CACHE`, for somebody who finds it.
const WHY: &str =
    "BUNT keeps its prepared shaders and unpacked game data in its own folder, not in Jaxe's.\r\n";
/// How long the count of the cache may still go on, which has its folders open.
const COUNTING: Duration = Duration::from_secs(if cfg!(test) { 5 } else { 60 });

fn note(install: &Install) -> PathBuf {
    install.own_home().join(OWN_CACHE)
}

fn moving(install: &Install) -> PathBuf {
    install.own_home().join(CACHE_MOVE)
}

fn jaxes(install: &Install) -> PathBuf {
    install.jaxe_home().join("cache")
}

/// From here on BUNT has a cache of its own, whatever happens to its folder.
pub(super) fn keep(install: &Install) -> io::Result<()> {
    if note(install).is_file() {
        return Ok(());
    }
    let beside = install.own_home().join("cache");
    write(
        install,
        home::own_cache(install.local()).filter(|own| *own != beside),
    )
}

fn write(install: &Install, moved: Option<PathBuf>) -> io::Result<()> {
    let folder = moved.map_or_else(String::new, |moved| format!("{}\r\n", moved.display()));
    files::write_whole(&note(install), format!("{WHY}{folder}").as_bytes())?;
    // It says no more than the other one now.
    let _ = fs::remove_file(moving(install));
    Ok(())
}

/// Finds a cache on another drive again when `OWN_CACHE` is gone or spoiled: the folder last played with is written down
/// too. Without that BUNT would begin a new one, and nobody would know of the gigabytes over there.
pub(super) fn mend(ctx: &Ctx) {
    let install = &ctx.install;
    if !install.has_own_home() || !ctx.settings().get("CacheDir").is_empty() {
        return;
    }
    let is_named = home::own_cache(install.local()).is_some_and(|now| home::is_moved(&now));
    let last = history::last(ctx).filter(|last| home::is_moved(last));
    if let Some(last) = last.filter(|last| !is_named && history::played(last).is_some()) {
        // Without it the next start tries again.
        let _ = write(install, Some(last));
    }
}

/// Before a new cache is begun where the player had one: another drive can have its letter, or its file and folder can
/// both be gone. Only the player knows, and a new one makes this start long. In the launchers' own folders somebody
/// deleted it, and after *Fix Shaders* it is meant to be new. A cache that the game does not use is not missed either.
pub(super) fn check_there(ctx: &Ctx, cache: &Path, ui: &dyn Ui) -> Done {
    if is_in_switches(ctx) {
        return Ok(());
    }
    let is_empty = fs::read_dir(cache).map_or(true, |mut entries| entries.next().is_none());
    let Some(last) = history::last(ctx).filter(|_| is_empty) else {
        return Ok(());
    };
    let is_chosen = !ctx.settings().get("CacheDir").is_empty();
    let had = [cache, &last].into_iter().find(|had| match is_chosen {
        true => last == cache,
        false => home::is_moved(had),
    });
    let Some(had) = had else {
        return Ok(());
    };
    let text = text!("shaders.gone", &had.display());
    if ui.is_console() || ctx.options.no_gui {
        ui.toast("E7BA", text);
        return Ok(());
    }
    let answer = ui.ask(Question {
        kind: Kind::Warning,
        lines: vec![text],
        buttons: vec![text!("shaders.beginNew"), text!("ui.btn.Cancel")],
    });
    match answer {
        Some(0) => Ok(()),
        _ => Err(Stop::Cancelled),
    }
}

/// Where the cache goes: into BUNT's folder, or on another drive beside Jaxe's, to a name that nothing has.
fn target(install: &Install) -> io::Result<PathBuf> {
    let (own, jaxe) = (install.own_home(), install.jaxe_home());
    if same_drive(&jaxe, &own).unwrap_or(true) {
        return Ok(own.join("cache"));
    }
    let jaxe = real(&jaxe)?;
    // Without one the folder is the drive itself.
    let around = jaxe.parent().unwrap_or(&jaxe);
    let numbered = (2..100).map(|n| format!("{MOVED}-{n}"));
    let mut names = [MOVED.to_owned()].into_iter().chain(numbered);
    let free = names.find(|name| !tree::is_there(&around.join(name)));
    Ok(around.join(free.ok_or(io::ErrorKind::AlreadyExists)?))
}

/// Whether Advanced switches name a folder for the cache. Those come last, so the game uses that one and never fills the
/// launcher's own.
fn is_in_switches(ctx: &Ctx) -> bool {
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:^|;)\s*(?:JAXE|BUNT)_CACHE_DIR=\s*[^\s;]").expect("a valid pattern")
    });
    FOLDER.is_match(ctx.settings().get("Extra"))
}

/// Whether the player keeps the cache in a folder of their choice: in the settings, in Advanced switches or in the
/// environment. `BUNT_CACHE_DIR` is `JAXE_CACHE_DIR` here, and the game before an update leaves the standard one there.
fn is_chosen(ctx: &Ctx, jaxes: &Path) -> bool {
    let named = std::env::var_os("JAXE_CACHE_DIR").map(PathBuf::from);
    !ctx.settings().get("CacheDir").is_empty()
        || is_in_switches(ctx)
        || named.is_some_and(|named| !named.as_os_str().is_empty() && named != jaxes)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Now {
    /// There is nothing to say.
    Settled,
    /// Jaxe's cache is in use, and the player has not said yet what should become of it.
    Open,
}

/// Whether there is something to ask. Where there is not, that is written down.
pub fn look(ctx: &Ctx) -> Now {
    let install = &ctx.install;
    // What Shader Cache Folder has not ended yet is somewhere on its way. Play brings that to an end first.
    if !install.has_own_home() || saves::reachable(ctx).is_err() || folder::is_pending(ctx) {
        return Now::Settled;
    }
    mend(ctx);
    let jaxes = jaxes(install);
    let is_empty = match fs::read_dir(&jaxes) {
        Ok(mut entries) => entries.next().is_none(),
        // Out of reach is not gone: it or Jaxe's whole folder can be a link to a drive that is away.
        Err(e) => {
            let is_away = [&jaxes, &install.jaxe_home()].map(|path| tree::is_dead(path));
            e.kind() == io::ErrorKind::NotFound && is_away == [false, false]
        }
    };
    if home::own_cache(install.local()).is_some() || is_empty {
        // The next start does it when it does not work now.
        let _ = keep(install);
        return Now::Settled;
    }
    if !jaxes.is_dir() || is_chosen(ctx, &jaxes) {
        return Now::Settled;
    }
    Now::Open
}

/// The question, in paragraphs.
pub fn question(ctx: &Ctx) -> Vec<Text> {
    let beside = ctx.install.own_home().join("cache");
    let first = match target(&ctx.install) {
        Ok(to) if to != beside => text!("shaders.ownAskBeside", &to.display()),
        _ => text!("shaders.ownAsk"),
    };
    vec![first, text!("shaders.ownAskMore")]
}

/// What to say first when it did not work.
pub fn stays_there(ctx: &Ctx) -> Text {
    text!("shaders.ownStays", &jaxes(&ctx.install).display())
}

/// At a start with a window, once the saves have their folder. A closed question comes again at the next start.
pub fn ask(ctx: &Ctx, ui: &dyn Ui) -> Done {
    if look(ctx) == Now::Settled {
        return Ok(());
    }
    let answer = ui.ask(Question {
        kind: Kind::Question,
        lines: question(ctx),
        buttons: vec![text!("shaders.ownMove"), text!("shaders.ownLeave")],
    });
    let act: fn(&Ctx, &dyn Ui) -> Done = match answer {
        Some(0) => bring,
        Some(1) => leave,
        _ => return Ok(()),
    };
    while let Err(stop) = act(ctx, ui) {
        let Stop::Failed(why) = stop else {
            return Err(stop);
        };
        let again = ui.ask(Question {
            kind: Kind::Warning,
            lines: [stays_there(ctx)].into_iter().chain(why).collect(),
            buttons: vec![text!("app.retry"), text!("saves.homeNotNow")],
        });
        if again != Some(0) {
            break;
        }
    }
    ctx.touch();
    Ok(())
}

/// Moves the whole cache, or nothing. An error leaves it where it was, and in use.
pub fn bring(ctx: &Ctx, ui: &dyn Ui) -> Done {
    let install = &ctx.install;
    let _lock = saves::home::lock(install, ui)?;
    if look(ctx) != Now::Open {
        return Ok(());
    }
    let since = Instant::now();
    while play::is_counting(ctx) && since.elapsed() < COUNTING {
        ui.check()?;
        sleep(Duration::from_millis(50));
    }
    check_closed()?;
    let (mut from, to) = (jaxes(install), target(install)?);
    if to != install.own_home().join("cache") {
        // Before the move, so that it is found whenever something ends this.
        tree::write(&moving(install), format!("{}\r\n", to.display()))?;
        // On that drive, and not through the link that leads there.
        from = real(&install.jaxe_home())?.join("cache");
    }
    tree::place(&from, &to).map_err(|error| {
        let _ = fs::remove_file(moving(install));
        text!("shaders.ownRefused", &error)
    })?;
    if !to.is_dir() {
        // A link that is only right at its old place.
        tree::place(&to, &from)?;
        return Err(text!("shaders.linked", &from.display()).into());
    }
    // The rule finds it without this too. This is for when the folder is gone.
    let _ = keep(install);
    Ok(())
}

/// Leaves the cache with Jaxe. BUNT gets a new one, which begins with the lists of pipelines from there.
pub fn leave(ctx: &Ctx, ui: &dyn Ui) -> Done {
    let _lock = saves::home::lock(&ctx.install, ui)?;
    if look(ctx) == Now::Open {
        check_closed()?;
        keep(&ctx.install)?;
    }
    Ok(())
}

/// The game and the compiler write to the cache. Another launcher knows its place from when it was opened, and would
/// make a new one there with the next start of the game.
fn check_closed() -> Done {
    match super::idle() && !process::other_launcher() {
        true => Ok(()),
        false => Err(text!("shaders.ownBusy").into()),
    }
}

#[cfg(test)]
mod tests;
