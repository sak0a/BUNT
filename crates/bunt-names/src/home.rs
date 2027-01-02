//! Where BUNT keeps what is the player's: saves, in-game settings, save profiles, backups, mods, themes. That is
//! `%LOCALAPPDATA%\BUNT`, and `%LOCALAPPDATA%\jaxe`, the folder of Jaxe, until the launcher has copied it over.
//!
//! The engine, the launcher and the tools have to agree on this, or the player sees no saves. So there is one rule that
//! anybody can check with one look: **the folder is BUNT's as soon as it has `data`, and where there is none of Jaxe.** The
//! launcher puts `data` there last, complete and in one step (`launcher/src-tauri/src/saves/home.rs`). Before that step
//! everybody uses the old folder, after it everybody the new one, and a copy that did not work changes nothing.
//!
//! The launcher also hands both folders to the engine (`BUNT_DATA_DIR`, `BUNT_CACHE_DIR`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// BUNT's folder below `%LOCALAPPDATA%`.
pub const OWN: &str = "BUNT";
/// Jaxe's, which BUNT shared before.
pub const SHARED: &str = "jaxe";

fn is_missing(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
}

/// Whether the folder of BUNT is the one that counts. `local` is `%LOCALAPPDATA%`.
pub fn is_own(local: &Path) -> bool {
    is_made(local) || is_missing(&local.join(SHARED))
}

/// Whether BUNT has its folder, with `data` in it.
pub fn is_made(local: &Path) -> bool {
    let own = local.join(OWN);
    // Something with the name is enough, also when nobody may look at it. And the player may have made `data` or the
    // whole folder a link to a drive that is not connected now: the old saves in place of theirs would be the worst
    // answer.
    !is_missing(&own.join("data"))
        || std::fs::symlink_metadata(&own).is_ok_and(|about| about.file_type().is_symlink())
            && std::fs::metadata(&own).is_err()
}

/// The folder with `data`, `save-identities`, `backups`, `mods` and the rest.
pub fn home(local: &Path) -> PathBuf {
    local.join(if is_own(local) { OWN } else { SHARED })
}

/// In BUNT's folder once the player has said where the cache should be, or when there was nothing to say. Without it a
/// cache that Jaxe makes later would be taken for BUNT's as soon as that one is deleted. It names the folder of the cache
/// in a line of its own, unless that is `cache` beside it.
pub const OWN_CACHE: &str = "own-cache.txt";
/// The folder the cache is just moving to, on the drive where it was. If something ends that work, it is there already or
/// still at its old place, and this file tells which.
pub const CACHE_MOVE: &str = "cache-move.txt";

/// The folder beside Jaxe's on another drive. A number comes behind it when something has the name.
pub const MOVED: &str = "BUNT-cache";

/// Whether the launcher gives a moved cache this name.
pub fn is_moved(folder: &Path) -> bool {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let Some(rest) = name.strip_prefix(MOVED) else {
        return false;
    };
    let number = rest.strip_prefix('-').unwrap_or_default();
    rest.is_empty() || !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
}

/// The folder that one of the two files names. They are text in the player's folder. Any other name than the launcher's
/// is a slip in an editor, and must not make a cache of the folder with the games.
fn named(file: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut lines = text.lines().map(|line| Path::new(line.trim()));
    let folder = lines.find(|line| line.is_absolute() && is_moved(line))?;
    Some(folder.to_owned())
}

/// Where the cache of BUNT itself is, if it has one, if only an empty one.
pub fn own_cache(local: &Path) -> Option<PathBuf> {
    if !is_own(local) {
        return None;
    }
    let own = local.join(OWN);
    let (cache, note) = (own.join("cache"), own.join(OWN_CACHE));
    if note.is_file() {
        return Some(named(&note).unwrap_or(cache));
    }
    if cache.is_dir() {
        return Some(cache);
    }
    named(&own.join(CACHE_MOVE)).filter(|moved| moved.is_dir())
}

/// The cache, unless the player chose another folder. It can have many gigabytes that take long to make again. So BUNT
/// goes on with the one of Jaxe, where there is one, until the player has said whether it should move to a folder of BUNT
/// (`launcher/src-tauri/src/shaders/own.rs`). That is one rename, so there is a whole cache at one place all the time.
pub fn cache(local: &Path) -> PathBuf {
    let shared = local.join(SHARED).join("cache");
    own_cache(local).unwrap_or_else(|| match is_own(local) && !shared.is_dir() {
        true => local.join(OWN).join("cache"),
        false => shared,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A made-up `%LOCALAPPDATA%` with these folders.
    fn local(name: &str, folders: &[&str]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("bunt-home-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for folder in folders {
            match folder.ends_with(".txt") {
                true => fs::write(root.join(folder), "").unwrap(),
                false => fs::create_dir_all(root.join(folder)).unwrap(),
            }
        }
        root
    }

    #[test]
    fn the_folder_is_ours_once_it_has_data_and_the_cache_stays_where_one_is() {
        for (n, (folders, home_is, cache_is)) in [
            // A computer that never had Jaxe.
            (&[][..], "BUNT", "BUNT/cache"),
            (&["BUNT/play-layouts"], "BUNT", "BUNT/cache"),
            (&["BUNT/cache"], "BUNT", "BUNT/cache"),
            (&["jaxe/data", "jaxe/cache"], "jaxe", "jaxe/cache"),
            // The layouts of the Play page were there before, and an interrupted copy leaves parts.
            (
                &[
                    "jaxe/data",
                    "BUNT/play-layouts",
                    "BUNT/backups",
                    "BUNT/cache",
                ],
                "jaxe",
                "jaxe/cache",
            ),
            (
                &["jaxe/data", "jaxe/cache", "BUNT/data"],
                "BUNT",
                "jaxe/cache",
            ),
            (
                &["jaxe/data", "jaxe/cache", "BUNT/data", "BUNT/cache"],
                "BUNT",
                "BUNT/cache",
            ),
            // Without Jaxe, or once its folder is gone.
            (&["BUNT/data"], "BUNT", "BUNT/cache"),
            // The cache of BUNT was deleted, and Jaxe has one again.
            (
                &["jaxe/cache", "BUNT/data", "BUNT/own-cache.txt"],
                "BUNT",
                "BUNT/cache",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let local = local(&n.to_string(), folders);
            assert_eq!(home(&local), local.join(home_is), "{folders:?}");
            assert_eq!(cache(&local), local.join(cache_is), "{folders:?}");
            fs::remove_dir_all(local).unwrap();
        }
    }

    /// On another drive the cache moves beside Jaxe's folder, and BUNT's says where that is.
    #[test]
    fn a_cache_on_another_drive_is_found_at_every_moment_of_its_move() {
        let local = local("drive", &["jaxe/cache", "BUNT/data", "drive"]);
        let [shared, moved] = ["jaxe/cache", "drive/BUNT-cache"].map(|name| local.join(name));
        let own = local.join("BUNT");
        let names = |file: &str| {
            let text = format!("Some words\r\n{}\r\n", moved.display());
            fs::write(own.join(file), text).unwrap();
        };
        names(CACHE_MOVE);
        assert_eq!((own_cache(&local), cache(&local)), (None, shared.clone()));
        fs::rename(&shared, &moved).unwrap();
        assert_eq!(cache(&local), moved);
        names(OWN_CACHE);
        fs::remove_file(own.join(CACHE_MOVE)).unwrap();
        // Jaxe has one again, and the drive is away: it stays BUNT's.
        fs::create_dir(&shared).unwrap();
        fs::remove_dir(&moved).unwrap();
        assert_eq!(
            (own_cache(&local), cache(&local)),
            (Some(moved.clone()), moved)
        );
        // Without a line for a folder, or with one that the launcher does not give, it is the one beside the file.
        for name in [
            "",
            "Games",
            "BUNT",
            "BUNT-cache-",
            "BUNT-cache-x",
            "BUNT-cached",
            "x/BUNT-cache/y",
        ] {
            let folder = local.join("drive").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(own.join(OWN_CACHE), folder.display().to_string()).unwrap();
            assert_eq!(cache(&local), own.join("cache"), "{name}");
        }
        fs::write(own.join(OWN_CACHE), "BUNT-cache").unwrap();
        assert_eq!(cache(&local), own.join("cache"), "not a whole path");
        let second = local.join("drive/BUNT-cache-23");
        fs::write(own.join(OWN_CACHE), second.display().to_string()).unwrap();
        assert_eq!(cache(&local), second);
        fs::remove_dir_all(local).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_drive_that_is_away_does_not_bring_the_old_saves_back() {
        use std::os::unix::fs::symlink;
        let local = local("link", &["jaxe/data", "BUNT", "drive"]);
        symlink("/not/connected", local.join("BUNT/data")).unwrap();
        assert_eq!(home(&local), local.join("BUNT"));
        // The whole folder can be the link.
        fs::remove_dir_all(local.join("BUNT")).unwrap();
        symlink("/not/connected", local.join("BUNT")).unwrap();
        assert_eq!(home(&local), local.join("BUNT"));
        // One that leads somewhere is a folder like any other, which has no `data` yet.
        fs::remove_file(local.join("BUNT")).unwrap();
        symlink(local.join("drive"), local.join("BUNT")).unwrap();
        assert_eq!(home(&local), local.join("jaxe"));
        fs::create_dir(local.join("drive/data")).unwrap();
        assert_eq!(home(&local), local.join("BUNT"));
        fs::remove_dir_all(local).unwrap();
    }
}
