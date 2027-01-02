//! The shader and pipeline cache: one shared folder for every install and version, where `home::cache` says.
//! Entries are named by a hash of the translator that made them, so versions share what did not change and never read
//! another's. An install's old `cache` moves there once; the `cache-pack` a release brings (precompiled shaders and
//! pipeline lists) is merged in once per version.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::folder;
use super::history;
use super::merge::{absorb, copy_newer, is_inside, is_same, overlap, real, same_drive};
use super::own;
use crate::ctx::Ctx;
use crate::files;
use crate::install::Install;
use crate::text;
use crate::transfer::saved;
use crate::ui::{Done, Kind, Stop, Ui};
use bunt_names::home;

/// `Initialize-Cache`: makes the cache folder, and brings an older install's cache over once.
pub fn initialize_cache(ctx: &Ctx, ui: &dyn Ui) -> Done {
    folder::settle(ctx, ui)?;
    let settings = ctx.settings();
    own::mend(ctx);
    let mut cache = ctx.install.cache(&settings);
    let old = ctx.install.root.join("cache");
    // It can be on a drive that is away now, by the player's choice or since it moved to BUNT.
    let away = |error| Stop::from(text!("shaders.away", &cache.display(), &error));
    check_drive(&cache).map_err(away)?;
    own::check_there(ctx, &cache, ui)?;
    fs::create_dir_all(&cache).map_err(away)?;
    let is_near = same_drive(&old, &cache).unwrap_or(true);
    // The one of an install in `former_home` is the cache that `own.rs` moves.
    let is_former = is_same(&old, &ctx.install.former_home().join("cache")).unwrap_or(true);
    let what = match is_former {
        true => Old::None,
        false => old_cache(&old, &cache, settings.get("CacheDir"), is_near),
    };
    match what {
        Old::None => {}
        Old::Use => {
            let path = old.to_string_lossy();
            saved(ctx.change(&[("CacheDir", &path)]))?;
            cache = old;
        }
        // What cannot be moved now stays where it is and is tried again at the next start.
        Old::Move => {
            ui.step(text!("shaders.moving"), None);
            ignore_errors(absorb(&old, &cache, &|| ui.check()))?;
        }
    }
    add_pack(ctx, &cache, ui)?;
    history::take_over(ctx, &cache, ui)
}

/// Whether a folder can be made there: the nearest one that is there has to be a folder, and some drive has to be.
fn check_drive(cache: &Path) -> io::Result<()> {
    for above in std::path::absolute(cache)?.ancestors() {
        match fs::metadata(above) {
            Ok(about) if about.is_dir() => return Ok(()),
            Ok(_) => return Err(ErrorKind::NotADirectory.into()),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::NotFound.into())
}

/// What to do with the `cache` folder of an install from before the shared one.
#[derive(Debug, PartialEq, Eq)]
enum Old {
    None,
    Use,
    Move,
}

fn old_cache(old: &Path, cache: &Path, own: &str, same_drive: bool) -> Old {
    // An install in %LOCALAPPDATA%\BUNT has the shared cache as its own cache folder: moving it into itself deleted
    // the whole cache at every start (minutes of compiling, nothing kept). A link can hide that, and CacheDir can name
    // a folder in the old one.
    if !old.is_dir() || overlap(old, cache).unwrap_or(true) {
        return Old::None;
    }
    // On another drive: used where it is (made the cache folder) instead of copying gigabytes across drives, which sat
    // at 0% for minutes and, left unfinished, started again at every start. Only while the shared cache has no
    // pipelines yet: one with them is kept, so nothing compiled is lost.
    let is_used = list_of(cache).exists();
    let is_filled = fs::read_dir(old).is_ok_and(|mut entries| entries.next().is_some());
    if !same_drive && !is_used && own.is_empty() && is_filled {
        return Old::Use;
    }
    Old::Move
}

/// The list of pipelines, which every used cache has.
fn list_of(cache: &Path) -> PathBuf {
    cache.join("pipelines").join("created-pipelines.bin")
}

fn add_pack(ctx: &Ctx, cache: &Path, ui: &dyn Ui) -> Done {
    let pack = ctx.install.root.join("cache-pack");
    let stamp = cache.join(format!("pack-merged-{}.txt", ctx.install.version()));
    if !pack.is_dir() || stamp.exists() {
        return Ok(());
    }
    ui.step(text!("shaders.adding"), None);
    if ignore_errors(copy_newer(&pack, cache, &|| ui.check())) == Ok(true) {
        let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S\r\n");
        files::write_whole(&stamp, now.to_string().as_bytes())?;
    }
    ui.check()
}

/// The game also starts without what could not be brought over; only the player's own stop ends the work.
fn ignore_errors(result: Done) -> Done<bool> {
    match result {
        Err(Stop::Cancelled) => Err(Stop::Cancelled),
        other => Ok(other.is_ok()),
    }
}

/// The cache folder, when it is one that can be moved. The name in `CacheDir` can be typed by hand. So it has to be one
/// that the launchers give, or the folder has to hold a shader cache and nothing else.
pub(super) fn movable(ctx: &Ctx) -> Done<PathBuf> {
    let install = &ctx.install;
    let cache = install.cache(&ctx.settings());
    check_place(install, &cache, true)?;
    // Where a link leads counts: that folder is what is renamed.
    let place = real(&cache)?;
    if is_ours(install, &place)? || !cache.is_dir() || is_cache(&place)? {
        return Ok(cache);
    }
    Err(text!("shaders.notACache", &cache.display()).into())
}

/// The folders of the engine right in the cache (`cache_subdir`).
const PARTS: [&str; 5] = ["bc7-rows-v1", "dstorage", "images", "pipelines", "shaders"];

/// What the engine and the launchers put right into a cache beside those.
const NOTES: [&str; 3] = ["lists-taken.txt", "minmax-equal-programs.txt", MARK];

/// Whether a folder has nothing in it but a shader cache. The names of the parts are common ones, so what is right in them
/// has to look like the engine's too.
fn is_cache(folder: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (name, path) = (name_of(&entry), entry.path());
        let is_known = if path.is_dir() {
            PARTS.contains(&&*name) && has_only_ours(&name, &path)?
        } else {
            let is_stamp = name.starts_with("pack-merged-") && name.ends_with(".txt");
            is_stamp || NOTES.contains(&&*name) || is_rest(&name)
        };
        if !is_known {
            return Ok(false);
        }
    }
    Ok(true)
}

fn has_only_ours(part: &str, folder: &Path) -> io::Result<bool> {
    let is_ours: fn(&str) -> bool = match part {
        "shaders" => |name| name.len() == 2 && name.bytes().all(|b| b.is_ascii_hexdigit()),
        "images" => |name| name.starts_with("bunt-image-") || bunt_names::is_former_image(name),
        "dstorage" => |name| matches!(name, "data.bin" | "index.bin"),
        "bc7-rows-v1" => |name| name.ends_with(".bc7"),
        _ => |name| {
            let is_folder = name.starts_with("blobs") || name.starts_with("opening-");
            is_folder || name.ends_with(".txt") || name.ends_with(".bin")
        },
    };
    for entry in fs::read_dir(folder)? {
        let name = name_of(&entry?);
        if !is_ours(&name) && !is_rest(&name) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// What an interrupted write leaves, and what Windows puts into any folder.
fn is_rest(name: &str) -> bool {
    let endings = [
        ".bunt-part",
        bunt_names::old_text!(b".bunt-part"),
        ".tmp",
        ".new",
        ".partial",
        ".damaged",
    ];
    matches!(name, "desktop.ini" | "thumbs.db") || endings.iter().any(|end| name.ends_with(end))
}

fn name_of(entry: &fs::DirEntry) -> String {
    entry.file_name().to_string_lossy().to_ascii_lowercase()
}

/// The folder a cache gets in one that the player picked, and the one it got before.
const PICKED: [&str; 2] = ["bunt-cache", bunt_names::old_text!(b"bunt-cache")];

/// Whether the launchers give a cache this place: in their own folders, `bunt-cache` in one that the player picked, or
/// `BUNT-cache` beside Jaxe's folder on another drive.
fn is_ours(install: &Install, place: &Path) -> io::Result<bool> {
    let same = |a: &Path, b: &Path| {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    };
    let own = [
        real(&install.root)?,
        real(&install.shared())?,
        real(&install.former_home())?,
    ];
    let is_picked = place.file_name().is_some_and(|name| {
        PICKED
            .iter()
            .any(|picked| name.eq_ignore_ascii_case(picked))
    });
    let is_named = is_picked || home::is_moved(place);
    Ok(is_named || own.iter().any(|folder| same(place, &folder.join("cache"))))
}

/// Whether a folder can be the cache and nothing else: `CacheDir` typed into `bunt.ini` could be a whole drive or the
/// saves. In former's own folders it has to be one of those that the launcher makes for a cache. One in Jaxe's folder can be
/// `in_use` from before BUNT had its own. Then it can be moved away or begun anew, and no other one goes there.
pub(super) fn check_place(install: &Install, cache: &Path, in_use: bool) -> Done {
    let place = real(cache)?;
    let own = [
        real(&install.root)?,
        real(&install.shared())?,
        real(&install.former_home())?,
    ];
    let same = |a: &Path, b: &Path| {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    };
    let closed = (install.has_own_home() && !in_use).then_some(&own[2]);
    let is_ours = own
        .iter()
        .filter(|folder| Some(*folder) != closed)
        .flat_map(|folder| ["cache", PICKED[0], PICKED[1]].map(|name| folder.join(name)))
        .any(|ours| same(&place, &ours));
    // Jaxe's folder can be a link to a whole drive, and then this one is in it.
    let is_ours = is_ours || in_use && home::is_moved(&place);
    let mut is_right = cache.is_absolute() && place.parent().is_some();
    for folder in &own {
        is_right &= !is_inside(folder, &place)? && (is_ours || !is_inside(&place, folder)?);
    }
    match is_right {
        true => Ok(()),
        false => Err(text!("shaders.notACache", &cache.display()).into()),
    }
}

/// `Reset-Shaders`: the whole cache becomes a backup beside it, and the backup before that goes.
pub(super) fn reset(ctx: &Ctx, ui: &dyn Ui) -> Done {
    if !super::idle() {
        return Err(text!("shaders.closeBeforeReset").into());
    }
    folder::settle(ctx, ui)?;
    let old = set_aside(ctx, ui)?;
    // What a move has left somewhere must not come back into the new cache.
    folder::forget(ctx)?;
    history::forget(ctx);
    ui.say(Kind::Info, vec![text!("msg.shaderReset", &old.display())]);
    Ok(())
}

const BACKUP: &str = "cache-old-";
/// In a backup that the next *Fix Shaders* may delete. Without it one stays, whatever its name and what is in it: it can
/// be from a folder that a slip in `CacheDir` named.
const MARK: &str = "fix-shaders.txt";

/// With the name, so that it says nothing once somebody has renamed the folder or uses it as a cache again.
/// `Reset-Shaders` writes the same.
fn mark(backup: &Path) -> String {
    let name = backup.file_name().unwrap_or_default().to_string_lossy();
    format!(
        "Fix Shaders set this shader cache aside as {name}. The next one deletes this folder.\r\n"
    )
}

fn is_marked(backup: &Path) -> bool {
    fs::read_to_string(backup.join(MARK)).is_ok_and(|text| text == mark(backup))
}

fn set_aside(ctx: &Ctx, ui: &dyn Ui) -> Done<PathBuf> {
    let cache = movable(ctx)?;
    if !cache.is_dir() {
        return Err(text!("shaders.noCache").into());
    }
    if home::own_cache(ctx.install.local()).is_some() {
        // While there is none, the one of BUNT must not take its place.
        own::keep(&ctx.install)?;
    }
    // Renaming a link would leave the cache where it is.
    let is_linked = files::is_link(&cache);
    let is_place_ours = !is_linked && is_ours(&ctx.install, &real(&cache)?)?;
    let cache = if is_linked { real(&cache)? } else { cache };
    let parent = cache.parent().unwrap_or(&cache);
    let old = parent.join(format!("{BACKUP}{}", files::stamp()));
    if old.exists() {
        return Err(io::Error::from(ErrorKind::AlreadyExists).into());
    }
    ui.step(text!("tool.Fix Shaders"), None);
    fs::rename(&cache, &old)?;
    if is_linked {
        // The link still leads to it.
        fs::create_dir(&cache)?;
    }
    // Something of the player's can also be in a folder called `bunt-cache`.
    if is_place_ours && is_cache(&old).unwrap_or(false) {
        // Without it this one stays.
        let _ = files::write_whole(&old.join(MARK), mark(&old).as_bytes());
    }
    for backup in backups(parent) {
        // The backup just made is the only one that counts; one that cannot go now goes the next time.
        if backup != old && is_marked(&backup) {
            let _ = fs::remove_dir_all(backup);
        }
    }
    Ok(old)
}

/// The backups of `Reset-Shaders` in a folder: their names end in a date and a time.
fn backups(parent: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(parent).into_iter().flatten().flatten();
    entries
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.strip_prefix(BACKUP).is_some_and(is_stamp)
        })
        .map(|entry| entry.path())
        .collect()
}

fn is_stamp(text: &str) -> bool {
    text.len() == 15
        && text.bytes().enumerate().all(|(i, b)| match i {
            8 => b == b'-',
            _ => b.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::sync::atomic::Ordering;
    use std::time::{Duration, SystemTime};

    use super::super::merge::tests::all;
    use super::*;
    use crate::testing::{self, Test};
    use crate::ui::Script;

    const LIST: &str = "pipelines/created-pipelines.bin";

    fn text(t: &Test, path: &str) -> Option<String> {
        fs::read_to_string(t.dir().join(path)).ok()
    }

    fn age(path: &Path, minutes: u64) {
        let time = SystemTime::now() - Duration::from_secs(minutes * 60);
        let file = File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[test]
    fn an_old_cache_moves_into_the_shared_one_which_keeps_what_it_has() {
        let t = testing::ctx("cache-move");
        t.file("bunt/cache/shaders/0a/one", "old");
        t.file("bunt/cache/shaders/0b/two", "old");
        t.file(&format!("bunt/cache/{LIST}"), "old");
        t.file("local/jaxe/cache/shaders/0a/one", "shared");
        t.file(&format!("local/jaxe/cache/{LIST}"), "shared");
        initialize_cache(&t, &Script::default()).unwrap();
        assert!(!t.dir().join("bunt/cache").exists());
        let shared = |path: &str| text(&t, &format!("local/jaxe/cache/{path}"));
        assert_eq!(shared("shaders/0a/one").unwrap(), "shared");
        assert_eq!(shared("shaders/0b/two").unwrap(), "old");
        assert_eq!(shared(LIST).unwrap(), "shared");
    }

    #[test]
    fn an_install_whose_own_cache_is_the_shared_one_keeps_it() {
        let t = testing::ctx("cache-same");
        let cache = t.dir().join("bunt/cache");
        t.file("bunt/cache/shaders/0a/one", "kept");
        // Written another way, as an editor may have left it.
        let own = format!("{}/", cache.display()).replace("bunt/cache", "BUNT/./Cache");
        assert_eq!(old_cache(&cache, Path::new(&own), "", true), Old::None);
        t.ctx
            .change(&[("CacheDir", cache.to_str().unwrap())])
            .unwrap();
        initialize_cache(&t, &Script::default()).unwrap();
        assert_eq!(text(&t, "bunt/cache/shaders/0a/one").unwrap(), "kept");
    }

    /// An install whose `cache` and the shared cache are one folder: `link` leads to `folder`.
    fn linked(name: &str, folder: &str, link: &str) -> Test {
        let t = testing::ctx(name);
        t.file(&format!("{folder}/shaders/0a/one"), "kept");
        t.file(&format!("{folder}/{LIST}"), "kept");
        let link = t.dir().join(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        testing::link(&t.dir().join(folder), &link);
        t
    }

    #[test]
    fn an_old_cache_that_is_the_shared_one_through_a_link_loses_nothing() {
        let (old, shared) = ("bunt/cache", "local/jaxe/cache");
        for (folder, link) in [
            (shared, old),
            (old, shared),
            // Only a part of it.
            ("local/jaxe/cache/pipelines", old),
            ("bunt/cache/pipelines", shared),
        ] {
            let t = linked("cache-linked", folder, link);
            initialize_cache(&t, &Script::default()).unwrap();
            assert_eq!(all(&t.dir().join(folder)).len(), 2, "{link} to {folder}");
            assert!(files::is_link(&t.dir().join(link)));
        }
    }

    #[test]
    fn a_cache_inside_the_old_one_or_around_it_is_used_and_nothing_moves() {
        for own in ["bunt/cache/mine", "bunt"] {
            let t = testing::ctx("cache-inside");
            t.file("bunt/cache/shaders/0a/one", "kept");
            let dir = t.dir().join(own);
            t.ctx
                .change(&[("CacheDir", dir.to_str().unwrap())])
                .unwrap();
            initialize_cache(&t, &Script::default()).unwrap();
            assert_eq!(all(&t.dir().join("bunt/cache")).len(), 1, "{own}");
            assert!(dir.is_dir());
        }
    }

    #[test]
    fn an_old_cache_on_another_drive_is_used_there_until_the_shared_one_has_pipelines() {
        let t = testing::ctx("cache-drive");
        let (old, cache) = (t.dir().join("bunt/cache"), t.dir().join("shared"));
        fs::create_dir_all(&old).unwrap();
        assert_eq!(old_cache(&old, &cache, "", false), Old::Move, "empty");
        t.file("bunt/cache/shaders/0a/one", "x");
        assert_eq!(old_cache(&old, &cache, "", false), Old::Use);
        assert_eq!(old_cache(&old, &cache, "", true), Old::Move);
        assert_eq!(old_cache(&old, &cache, "E:\\bunt-cache", false), Old::Move);
        t.file(&format!("shared/{LIST}"), "x");
        assert_eq!(old_cache(&old, &cache, "", false), Old::Move);
    }

    #[test]
    fn a_pack_is_merged_once_per_version_and_newer_files_of_the_cache_stay() {
        let t = testing::ctx("cache-pack");
        t.file("bunt/version.txt", "2026.12.24.1");
        let old = t.file("bunt/cache-pack/lists/older", "pack");
        t.file("bunt/cache-pack/lists/newer", "pack");
        t.file("bunt/cache-pack/shaders/0a/one", "pack");
        t.file("local/jaxe/cache/lists/older", "own");
        let own = t.file("local/jaxe/cache/lists/newer", "own");
        age(&old, 9);
        age(&own, 9);
        initialize_cache(&t, &Script::default()).unwrap();
        let cache = |path: &str| text(&t, &format!("local/jaxe/cache/{path}"));
        assert_eq!(cache("lists/older").unwrap(), "own");
        assert_eq!(cache("lists/newer").unwrap(), "pack");
        assert_eq!(cache("shaders/0a/one").unwrap(), "pack");
        assert!(cache("pack-merged-2026.12.24.1.txt").is_some());
        assert!(t.dir().join("bunt/cache-pack/shaders/0a/one").is_file());

        fs::remove_dir_all(t.dir().join("local/jaxe/cache/shaders")).unwrap();
        initialize_cache(&t, &Script::default()).unwrap();
        assert_eq!(cache("shaders/0a/one"), None);
        t.file("bunt/version.txt", "2026.12.25.1");
        initialize_cache(&t, &Script::default()).unwrap();
        assert_eq!(cache("shaders/0a/one").unwrap(), "pack");
    }

    #[test]
    fn a_pack_that_could_not_be_merged_whole_is_tried_again() {
        let t = testing::ctx("cache-pack-half");
        t.file("bunt/cache-pack/shaders/0a/one", "pack");
        let block = t.file("local/jaxe/cache/shaders", "a file in the way");
        initialize_cache(&t, &Script::default()).unwrap();
        let stamps = || {
            fs::read_dir(t.dir().join("local/jaxe/cache"))
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("pack-merged-"))
                .count()
        };
        assert_eq!(stamps(), 0);
        fs::remove_file(block).unwrap();
        initialize_cache(&t, &Script::default()).unwrap();
        assert_eq!(stamps(), 1);
    }

    #[test]
    fn a_move_that_is_cancelled_or_blocked_loses_no_file() {
        let t = testing::ctx("cache-cancel");
        t.file("bunt/cache/shaders/0a/one", "old");
        t.file("bunt/cache/images/x", "old");
        t.file("local/jaxe/cache/images", "a file in the way");
        let ui = Script::default();
        ui.stop.store(true, Ordering::Relaxed);
        assert_eq!(initialize_cache(&t, &ui), Err(Stop::Cancelled));
        assert!(text(&t, "bunt/cache/shaders/0a/one").is_some());

        initialize_cache(&t, &Script::default()).unwrap();
        assert_eq!(text(&t, "local/jaxe/cache/shaders/0a/one").unwrap(), "old");
        assert_eq!(text(&t, "bunt/cache/images/x").unwrap(), "old");
        assert_eq!(
            text(&t, "local/jaxe/cache/images").unwrap(),
            "a file in the way"
        );
    }

    #[test]
    fn a_reset_keeps_one_backup_and_nothing_of_the_players_own_goes() {
        let t = testing::ctx("cache-reset");
        t.file("local/jaxe/cache/shaders/0a/one", "now");
        marked(&t, "local/jaxe/cache-old-20250101-120000");
        t.file("local/jaxe/cache-old-mine/x", "mine");
        t.file("local/jaxe/data/save", "mine");
        let old = set_aside(&t, &Script::default()).unwrap();
        assert_eq!(fs::read(old.join("shaders/0a/one")).unwrap(), b"now");
        let mut left: Vec<_> = fs::read_dir(t.dir().join("local/jaxe"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let name = old.file_name().unwrap().to_str().unwrap();
        assert_eq!(left, [name, "cache-old-mine", "data"]);
        assert_eq!(
            set_aside(&t, &Script::default()),
            Err(text!("shaders.noCache").into())
        );
    }

    #[test]
    fn a_cache_setting_that_names_more_than_a_cache_is_left_alone() {
        let t = testing::ctx("cache-odd");
        for odd in [
            Path::new("/"),
            t.dir(),
            &t.ctx.install.root,
            Path::new("cache"),
        ] {
            let odd = odd.to_str().unwrap();
            t.ctx.change(&[("CacheDir", odd)]).unwrap();
            let end = set_aside(&t, &Script::default());
            assert_eq!(end, Err(text!("shaders.notACache", odd).into()));
        }
        assert!(t.ctx.install.root.join("bunt.ini").is_file());
    }

    /// What `CacheDir` can name after a slip in an editor. Before, the second *Fix Shaders* deleted such a folder for good.
    #[test]
    fn a_folder_that_is_no_shader_cache_is_never_set_aside_moved_or_deleted() {
        let t = testing::ctx("cache-not-ours");
        for file in [
            "drive/Games/a/game.exe",
            "drive/GTA/GTA.exe",
            "drive/thesis.doc",
            // Names of ours, with other things in them.
            "drive/Project/shaders/water.hlsl",
            "drive/Photos/images/beach.jpg",
            "local/jaxe/data/7952987A/saves/x",
        ] {
            t.file(file, "mine");
        }
        // The game has been played with each of them as its cache.
        let folders = ["Games", "GTA", "Project", "Photos"].map(|name| format!("drive/{name}"));
        for folder in &folders {
            for file in [LIST, "shaders/0a/one", "dstorage/data.bin"] {
                t.file(&format!("{folder}/{file}"), "made");
            }
        }
        let link = t.dir().join("local/jaxe/cache");
        testing::link(&t.dir().join(&folders[0]), &link);
        let of_the_player = || {
            let mut files = all(&t.dir().join("drive"));
            files.extend(all(&t.dir().join("local/jaxe/data")));
            files
        };
        let before = of_the_player();
        let more = ["drive", "local/jaxe/data", "local/jaxe/cache"].map(str::to_owned);
        let odd = folders
            .iter()
            .chain(&more)
            .map(|folder| t.dir().join(folder));
        for folder in odd.chain([PathBuf::from("/")]) {
            let name = folder.to_str().unwrap();
            t.ctx.change(&[("CacheDir", name)]).unwrap();
            let refused = Err(text!("shaders.notACache", name).into());
            for _ in 0..2 {
                assert_eq!(reset(&t, &Script::default()), refused, "{name}");
                assert_eq!(folder::change(&t, &Script::default()), refused, "{name}");
            }
            assert_eq!(of_the_player(), before, "{name}");
        }
        assert!(files::is_link(&link));
    }

    /// A backup as *Fix Shaders* leaves it.
    fn marked(t: &Test, folder: &str) {
        t.file(&format!("{folder}/shaders/0a/one"), "before");
        let mark = mark(Path::new(folder));
        t.file(&format!("{folder}/{MARK}"), &mark);
    }

    #[test]
    fn only_a_backup_with_our_mark_goes() {
        let t = testing::ctx("cache-backups");
        let drive = t.dir().join("drive");
        marked(&t, "drive/cache-old-20250101-120000");
        // An earlier version set it aside, and it can be from any folder.
        t.file("drive/cache-old-20250102-120000/shaders/0a/one", "x");
        // Somebody copied or renamed one, and has something in it now.
        for name in ["cache-old-20250103-120000", "cache-old-mine"] {
            marked(&t, "drive/cache-old-20250109-120000");
            fs::rename(drive.join("cache-old-20250109-120000"), drive.join(name)).unwrap();
        }
        t.file("drive/bunt-cache/shaders/0a/one", "now");
        let cache = drive.join("bunt-cache");
        t.ctx
            .change(&[("CacheDir", cache.to_str().unwrap())])
            .unwrap();
        let old = set_aside(&t, &Script::default()).unwrap();
        assert!(is_marked(&old));
        let entries = fs::read_dir(&drive).unwrap();
        let mut left: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
        left.sort();
        let kept = [
            "cache-old-20250102-120000",
            "cache-old-20250103-120000",
            "cache-old-mine",
        ];
        let mut kept = kept.map(|name| drive.join(name)).to_vec();
        kept.insert(2, old);
        assert_eq!(left, kept);
    }

    /// Fix Shaders three times, with a game played in between. The engine writes `minmax-equal-programs.txt` for every
    /// card but a Radeon.
    #[test]
    fn at_the_launchers_own_places_it_always_works_and_only_there_a_backup_goes() {
        const REAL: [&str; 5] = [
            LIST,
            "shaders/0a/one",
            "dstorage/data.bin",
            "images/bunt-image-0123456789abcdef.dll",
            "minmax-equal-programs.txt",
        ];
        // The place, what else is in it each time, whether it can be set aside, and how many whole backups there are then.
        let cases = [
            ("local/jaxe/cache", "", true, 1),
            ("bunt/cache", "desktop.ini", true, 1),
            ("drive/bunt-cache", "pack-merged-1.txt.bunt-part", true, 1),
            // Nothing is refused there. But what is not ours is not deleted.
            ("local/jaxe/cache", "run.log", true, 3),
            ("drive/bunt-cache", "thesis.doc", true, 3),
            ("drive/bunt-cache", "pipelines/save.zip", true, 3),
            // A folder by hand, or behind a link.
            ("drive/My Shaders", "Thumbs.db", true, 3),
            ("link", "", true, 3),
            ("drive/Work", "pipelines/deploy.yml", false, 0),
            ("drive/Backup", "dstorage/photos.zip", false, 0),
            ("drive/Rows", "bc7-rows-v1/table.csv", false, 0),
            ("link", "game.exe", false, 0),
            // Its names are the engine's.
            ("drive/Art", "shaders/fa/mine.hlsl", true, 3),
        ];
        let tests = cases.map(|(place, more, ..)| {
            let name = format!("cache-thrice {place} {more}").replace('/', "-");
            // (Windows makes no folder whose name ends in a space.)
            let t = testing::ctx(name.trim_end());
            let at = if place == "link" {
                "drive/target"
            } else {
                place
            };
            let cache = t.dir().join(at);
            if place == "link" {
                fs::create_dir_all(&cache).unwrap();
                fs::create_dir_all(t.dir().join("local/jaxe")).unwrap();
                testing::link(&cache, &t.dir().join("local/jaxe/cache"));
            } else if place != "local/jaxe/cache" {
                t.ctx
                    .change(&[("CacheDir", cache.to_str().unwrap())])
                    .unwrap();
            }
            let files = REAL
                .into_iter()
                .chain([more])
                .filter(|file| !file.is_empty());
            let files: Vec<_> = files.map(|file| format!("{at}/{file}")).collect();
            (t, cache, files)
        });
        for round in 1..=3 {
            for ((place, more, works, _), (t, _, files)) in cases.iter().zip(&tests) {
                for file in files {
                    t.file(file, "x");
                }
                let end = set_aside(t, &Script::default());
                assert_eq!(end.is_ok(), *works, "{place} {more} {round}: {end:?}");
            }
            // Two of one second would have one name.
            std::thread::sleep(Duration::from_millis(1100));
        }
        for ((place, more, works, kept), (_, cache, files)) in cases.iter().zip(&tests) {
            let whole = |folder: &Path| all(folder).iter().filter(|(_, text)| text == "x").count();
            let backups = backups(cache.parent().unwrap());
            let whole: Vec<_> = backups.iter().map(|folder| whole(folder)).collect();
            assert_eq!(whole, vec![files.len(); *kept], "{place} {more}");
            let is_marked = backups.iter().filter(|folder| is_marked(folder)).count();
            assert_eq!(is_marked, usize::from(*kept == 1), "{place} {more}");
            assert_eq!(all(cache).is_empty(), *works, "{place} {more}");
        }
    }

    #[test]
    fn a_shader_cache_with_any_name_can_be_set_aside() {
        let t = testing::ctx("cache-any-name");
        let whole = [
            "shaders/0a/one",
            "images/bunt-image-0123456789abcdef.dll",
            "pack-merged-2026.12.31.4.txt",
            "lists-taken.txt",
            "minmax-equal-programs.txt",
            "Thumbs.db",
            "pipelines/drawn-pipelines.txt",
            "pipelines/blobs.pack",
            "pipelines/blobs-pix/0a/one",
            "pipelines/opening-compute-v1/one.keys",
            "dstorage/data.bin",
            "bc7-rows-v1/1.bc7",
        ];
        // An empty one has nothing to lose.
        for (n, files) in [&whole[..], &[LIST], &[]].into_iter().enumerate() {
            let cache = format!("drive{n}/my own folder");
            fs::create_dir_all(t.dir().join(&cache)).unwrap();
            for file in files {
                t.file(&format!("{cache}/{file}"), "x");
            }
            let cache = t.dir().join(cache);
            t.ctx
                .change(&[("CacheDir", cache.to_str().unwrap())])
                .unwrap();
            let old = set_aside(&t, &Script::default()).unwrap();
            assert_eq!((all(&old).len(), cache.exists()), (files.len(), false));
        }
    }

    /// Whatever the engine keeps right in the cache is known here, or a cache would be refused and its backups never go.
    #[test]
    fn every_part_that_the_engine_makes_is_known() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut folders = vec![root.join("crates"), root.join("apps")];
        // By the settings of the engine, or by the variable alone.
        let part = regex::Regex::new(r#"cache_subdir\("([^"]+)"\)"#).unwrap();
        let note = r#"(?:BUNT_CACHE_DIR"|cache_dir\b)[^;]*?\.join\("([^"]+)"\)"#;
        let note = regex::Regex::new(note).unwrap();
        let mut found = [&part, &note].map(|_| std::collections::BTreeSet::new());
        let mut users = std::collections::BTreeSet::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ending| ending == "rs") {
                    let text = fs::read_to_string(&path).unwrap_or_default();
                    for (names, pattern) in found.iter_mut().zip([&part, &note]) {
                        names.extend(pattern.captures_iter(&text).map(|name| name[1].to_owned()));
                    }
                    if text.contains("\"BUNT_CACHE_DIR\"") {
                        users.insert(path.file_name().unwrap().to_string_lossy().into_owned());
                    }
                }
            }
        }
        let [parts, notes] = found;
        assert_eq!(parts, PARTS.map(str::to_owned).into());
        let known = |name: &String| NOTES.contains(&&**name) || PARTS.contains(&&**name);
        assert!(
            notes.contains("minmax-equal-programs.txt") && notes.iter().all(known),
            "{notes:?}"
        );
        // Whoever else asks for the folder can put something into it that no pattern finds. Look, then add it here.
        let users: Vec<_> = users.iter().map(String::as_str).collect();
        let known = [
            "config.rs",
            "disk_rows.rs",
            "home.rs",
            "minmax_watch.rs",
            "subrender.rs",
        ];
        assert_eq!(users, known);
    }

    #[test]
    fn of_the_launchers_own_folders_only_the_caches_can_be_set_aside() {
        let t = testing::ctx("cache-own");
        t.file("local/jaxe/data/save", "mine");
        t.file("bunt/bin/bunt-engine.exe", "engine");
        testing::link(&t.dir().join("local/jaxe/data"), &t.dir().join("alias"));
        for odd in [
            "local/jaxe/data",
            "local/jaxe",
            "bunt/bin",
            "bunt/bin/cache",
            "alias",
        ] {
            let odd = t.dir().join(odd);
            t.ctx
                .change(&[("CacheDir", odd.to_str().unwrap())])
                .unwrap();
            let refused = Err(text!("shaders.notACache", &odd.display()).into());
            assert_eq!(set_aside(&t, &Script::default()), refused);
        }
        assert_eq!(text(&t, "local/jaxe/data/save").unwrap(), "mine");
        for own in [
            "local/jaxe/cache",
            "local/jaxe/bunt-cache",
            "bunt/cache",
            "drive/any",
        ] {
            t.file(&format!("{own}/{LIST}"), "x");
            let own = t.dir().join(own);
            t.ctx
                .change(&[("CacheDir", own.to_str().unwrap())])
                .unwrap();
            let old = set_aside(&t, &Script::default()).unwrap();
            assert!(!own.exists() && old.join(LIST).is_file());
            // The next one may get the same second as its name.
            fs::remove_dir_all(old).unwrap();
        }
    }

    #[test]
    fn a_reset_empties_the_folder_that_a_linked_cache_leads_to() {
        let t = linked("cache-reset-link", "drive/mine", "local/jaxe/cache");
        let old = set_aside(&t, &Script::default()).unwrap();
        assert_eq!(all(&old).len(), 2);
        assert_eq!(old.parent(), real(&t.dir().join("drive")).ok().as_deref());
        let cache = t.dir().join("local/jaxe/cache");
        assert!(files::is_link(&cache) && cache.is_dir() && all(&cache).is_empty());
    }
}
