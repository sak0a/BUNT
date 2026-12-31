//! Where BUNT keeps what is the player's: saves, in-game settings, save profiles, backups, mods, themes. That is
//! `%LOCALAPPDATA%\BUNT`, and `%LOCALAPPDATA%\jaxe`, the folder of Jaxe, until a launcher has copied it over.
//!
//! The engine, both launchers and the tools have to agree on this, or the player sees no saves. So there is one rule
//! that anybody can check with one look: **the folder is BUNT's as soon as it has `data`.** The launcher puts `data`
//! there last, complete and in one step (`launcher/src-tauri/src/saves/home.rs`). Before that step everybody uses the
//! old folder, after it everybody the new one, and a copy that did not work changes nothing.
//!
//! `launcher/src-tauri/src/lib.rs` takes this file too, and `Get-DataHome` and `Get-DefaultCache` in `release/jaxe.ps1`
//! are the same rule. The launchers also hand both folders to the engine (`JAXE_DATA_DIR`, `JAXE_CACHE_DIR`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// BUNT's folder below `%LOCALAPPDATA%`.
pub const OWN: &str = "BUNT";
/// Jaxe's, which BUNT shared before.
pub const SHARED: &str = "jaxe";

/// Whether BUNT has its folder. `local` is `%LOCALAPPDATA%`.
pub fn is_own(local: &Path) -> bool {
    let own = local.join(OWN);
    // Something with the name is enough, also when nobody may look at it. And the player may have made `data` or the
    // whole folder a link to a drive that is not connected now: the old saves in place of theirs would be the worst
    // answer.
    !std::fs::symlink_metadata(own.join("data"))
        .is_err_and(|e| matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
        || std::fs::symlink_metadata(&own).is_ok_and(|about| about.file_type().is_symlink())
            && std::fs::metadata(&own).is_err()
}

/// The folder with `data`, `save-identities`, `backups`, `mods` and the rest.
pub fn home(local: &Path) -> PathBuf {
    local.join(if is_own(local) { OWN } else { SHARED })
}

/// The cache, unless the player chose another folder. It can have many gigabytes that take long to make again, and what
/// is in it belongs to no program. So BUNT goes on with the one of Jaxe where there is one and none of its own.
pub fn cache(local: &Path) -> PathBuf {
    let [own, shared] = [OWN, SHARED].map(|name| local.join(name).join("cache"));
    if !is_own(local) || !own.is_dir() && shared.is_dir() {
        shared
    } else {
        own
    }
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
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        root
    }

    /// The launcher compares these with `release/jaxe.ps1`: `launcher/src-tauri/src/saves/home/tests.rs`.
    #[test]
    fn the_folder_is_ours_once_it_has_data_and_the_cache_stays_where_one_is() {
        for (n, (folders, home_is, cache_is)) in [
            (&[][..], "jaxe", "jaxe/cache"),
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
