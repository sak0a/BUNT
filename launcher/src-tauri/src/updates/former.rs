//! The names that BUNT had for its launcher and engine before, in one place: what a release must have in it so that the
//! updaters of earlier versions accept it, what a release may have in place of the names of today, and what is taken out
//! of an install after its update. Nothing else in this launcher knows an old name.
//!
//! A PowerShell launcher, `jaxe.ps1`, came with BUNT.exe until January 2027. Each updater until then, that of BUNT.exe
//! too, refuses a release without `jaxe.ps1`, `jaxe Launcher.cmd` and `bin\jaxe.exe`, and the PowerShell one starts the
//! new version through `jaxe Launcher.cmd`. So a release still has the three, as stand-ins (`release/former`). `tidy` takes
//! them away again. Setup makes new installs and leaves them out.

use std::fs;
use std::path::{Path, PathBuf};

use super::swap::Lock;
use crate::transfer::shortcut;

/// What every release since the first one has, and what is looked for to tell its folder in the ZIP.
pub const PROGRAM: &str = "BUNT.exe";
/// The game's engine, by each name it had. A release has to have one of them.
const ENGINES: [&str; 2] = ["bin/bunt-engine.exe", "bin/jaxe.exe"];

/// An earlier file of the launcher that is no longer needed.
struct Former {
    /// In the install, and in a release made for earlier updaters.
    name: &'static str,
    /// What it has in it, whatever its line ends: one text for each version of it. Another file of that name is the
    /// player's and stays.
    texts: &'static [&'static str],
}

pub mod files;

const FORMER: [Former; 5] = [
    Former {
        name: "bin/jaxe.exe",
        texts: &[include_str!("../../../../release/former/engine.txt")],
    },
    Former {
        name: "jaxe.ps1",
        texts: &[include_str!("../../../../release/former/launcher.ps1")],
    },
    Former {
        name: "jaxe Launcher.cmd",
        texts: &[
            include_str!("../../../../release/former/launcher.cmd"),
            "@echo off\n\
             rem The launcher hides this window once it is running. If it stays open, it shows why the launcher could not start.\n\
             start \"BUNT\" powershell -NoProfile -NoExit -ExecutionPolicy Bypass -File \"%~dp0jaxe.ps1\"\n",
        ],
    },
    Former {
        name: "BUNT Classic.cmd",
        texts: &["@echo off\n\
             rem Opens the earlier launcher window, also when BUNT.exe is here.\n\
             start \"\" powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File \"%~dp0jaxe.ps1\" -Classic\n"],
    },
    Former {
        name: "Jaxe-Irradiance-Limit.cmd",
        texts: &["@echo off\n\
             setlocal\n\
             set \"launcher=%~dp0jaxe.ps1\"\n\
             if exist \"%~dp0jaxe-irradiance-limit.ps1\" set \"launcher=%~dp0jaxe-irradiance-limit.ps1\"\n\
             powershell.exe -NoProfile -ExecutionPolicy Bypass -File \"%launcher%\" -NoGui -IrradianceLimit\n\
             if errorlevel 1 pause\n"],
    },
];

/// What a shortcut of the player's can open in place of BUNT.exe, and what BUNT.exe needs to do the same.
#[cfg(any(windows, test))]
pub const STARTERS: [(&str, &str); 4] = [
    ("jaxe Launcher.cmd", ""),
    ("jaxe Launcher.exe", ""),
    ("BUNT Classic.cmd", ""),
    ("Jaxe-Irradiance-Limit.cmd", "-NoGui -IrradianceLimit"),
];
/// The same as a script of PowerShell, whose parameters are those of BUNT.exe but for `-Classic`.
#[cfg(any(windows, test))]
pub const SCRIPT: &str = "jaxe.ps1";
/// The picture of an earlier shortcut. BUNT.exe has the same in itself.
pub const ICON: &str = "jaxe.ico";

/// Files that every release had and today's does not, by what is in them: an update only adds. BUNT had a second, older
/// engine for RX 6000 cards until January 2027. The others have another name now.
const RELEASED: [(&str, &[&str]); 6] = [
    (
        "bin/jaxe-rx6000.exe",
        &["43ac9171a0be8568b61681a91ba010e3d3d77c05179c9ecd74eb3b9699718229"],
    ),
    (
        "bin/jaxe-rx6000.ver",
        &["4e07408562bedb8b60ce05c1decfe3ad16b72230967de01f640b7e4729b49fce"],
    ),
    (
        "bin/BUNT-RX6000.zip",
        &["2c0aabca62c44169e2b4016985f795810d4c69d9e993c1d6dcde1ae9c1f79c8a"],
    ),
    (
        ICON,
        &[
            "e208ee7fdcc2dbc3c553c98c17e7726bee7671c843ee9970fe038c8a87ca1a2c",
            "54950633d6662156ab2df14c55468dc035c6da17e21a6e238a247a3ad6913088",
            "93e272771b5fd1587ab7a29cd5fd29e5d6cab1dc02add726b619c6d7c5df913b",
        ],
    ),
    (
        "saves/jaxe-saves.zip",
        &["03a945d194ea0b07dfb889f18c272118fb878977674d9ef03f7f8aa16eef6e64"],
    ),
    (
        "licenses/FasterMP/fastermp-jaxe-source.patch",
        &["d0a298c21cc00fb50cf3d5389184813261b57926e3cb3879dae4a143cbe94138"],
    ),
];

/// What a release in this folder lacks, by the name of today.
pub fn lacks(release: &Path) -> Option<&'static str> {
    if !release.join(PROGRAM).is_file() {
        return Some(PROGRAM);
    }
    (!has_engine(release)).then_some(ENGINES[0])
}

/// Whether the engine is in this folder, under whichever name.
pub fn has_engine(root: &Path) -> bool {
    ENGINES
        .iter()
        .any(|name| root.join(name).is_file() && !is_stand_in(root, name))
}

fn is_ours(former: &Former, file: &Path) -> bool {
    let longest = former.texts.iter().map(|text| text.len()).max();
    let size = fs::metadata(file).map(|data| data.len());
    // With CRLF it has one more byte for each line.
    if !size.is_ok_and(|size| size < 2 * longest.unwrap_or_default() as u64) {
        return false;
    }
    let plain = |text: &str| text.replace("\r\n", "\n").trim_end().to_owned();
    fs::read_to_string(file)
        .is_ok_and(|found| former.texts.iter().any(|text| plain(text) == plain(&found)))
}

/// Whether this file of a release only helps an earlier updater. An earlier release has the real ones.
pub fn is_stand_in(release: &Path, path: &str) -> bool {
    FORMER.iter().any(|former| {
        former.name.eq_ignore_ascii_case(path) && is_ours(former, &release.join(path))
    })
}

/// The files of ours that are no longer needed here.
fn left(root: &Path) -> Vec<PathBuf> {
    FORMER
        .iter()
        .map(|former| (former, root.join(former.name)))
        .filter(|(former, file)| is_ours(former, file))
        .map(|(_, file)| file)
        .chain(
            RELEASED
                .iter()
                .map(|(name, hashes)| (hashes, root.join(name)))
                .filter(|(hashes, file)| is_released(hashes, file))
                .map(|(_, file)| file),
        )
        .collect()
}

/// Whether it is the file that came with an earlier version, and no other one under its name.
fn is_released(hashes: &[&str], file: &Path) -> bool {
    let own = || crate::files::sha256(file);
    file.is_file()
        && own().is_ok_and(|own| hashes.iter().any(|hash| hash.eq_ignore_ascii_case(&own)))
}

/// Takes them away, after the shortcuts to them open BUNT.exe. False when something is left for the next start: another
/// launcher is at the install, or a shortcut that still needs one cannot be written.
pub fn tidy(root: &Path) -> bool {
    tidy_with(root, &shortcut::renew)
}

fn tidy_with(root: &Path, shortcuts: &dyn Fn(&Path) -> bool) -> bool {
    if left(root).is_empty() && !files::is_left(root) {
        return true;
    }
    // Without BUNT.exe they may be all there is to start.
    if !root.join(PROGRAM).is_file() {
        return false;
    }
    let Ok(_lock) = Lock::take(root) else {
        return false;
    };
    if !shortcuts(root) {
        return false;
    }
    // Once more: the other launcher may have changed them before it let go.
    let is_gone = left(root).iter().all(|file| fs::remove_file(file).is_ok());
    files::rename(root) && is_gone
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use std::cell::Cell;

    const EARLIER: &str = "#requires -version 5\nparam([switch]$NoGui)\n# jaxe launcher\n";

    /// An install after an earlier updater put this version in place.
    fn updated(name: &str) -> testing::Test {
        let t = testing::ctx(name);
        t.file("bunt/BUNT.exe", "MZ");
        t.file("bunt/bin/bunt-engine.exe", "MZ");
        for former in &FORMER {
            let text = former.texts[0].replace("\r\n", "\n").replace('\n', "\r\n");
            t.file(&format!("bunt/{}", former.name), text);
        }
        t
    }

    fn names(root: &Path) -> Vec<&'static str> {
        let names = FORMER.iter().map(|former| former.name);
        names.filter(|name| root.join(name).exists()).collect()
    }

    #[test]
    fn after_an_update_the_shortcuts_change_first_and_then_the_earlier_files_go() {
        let t = updated("former-tidy");
        let root = &t.install.root;
        let asked = Cell::new(0);
        let shortcuts = |_: &Path| {
            asked.set(asked.get() + 1);
            assert_eq!(names(root).len(), FORMER.len(), "they still work");
            true
        };
        assert!(tidy_with(root, &shortcuts));
        assert!(names(root).is_empty());
        assert!(root.join("BUNT.exe").is_file() && root.join("bin/bunt-engine.exe").is_file());
        assert!(root.join("bunt.ini").is_file());
        // At every start after that there is nothing to do.
        assert!(tidy_with(root, &shortcuts));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_file_of_the_players_and_an_earlier_version_stay() {
        let t = updated("former-own");
        let root = &t.install.root;
        // Switch Version went back to a release with the PowerShell launcher.
        t.file("bunt/jaxe.ps1", EARLIER);
        t.file("bunt/bin/jaxe.exe", "MZ of that release");
        t.file("bunt/BUNT Classic.cmd", "@echo off\r\nrem my own\r\n");
        assert!(tidy_with(root, &|_| true));
        assert_eq!(
            names(root),
            ["bin/jaxe.exe", "jaxe.ps1", "BUNT Classic.cmd"]
        );
    }

    #[test]
    fn nothing_goes_while_a_shortcut_needs_it_or_another_launcher_works_here() {
        let t = updated("former-wait");
        let root = &t.install.root;
        assert!(!tidy_with(root, &|_| false));
        let lock = Lock::take(root).unwrap();
        assert!(!tidy_with(root, &|_| panic!("not before it has the lock")));
        drop(lock);
        fs::remove_file(root.join("BUNT.exe")).unwrap();
        assert!(!tidy_with(root, &|_| panic!("there is nothing to open")));
        assert_eq!(names(root).len(), FORMER.len());
        t.file("bunt/BUNT.exe", "MZ");
        assert!(tidy_with(root, &|_| true));
    }

    #[test]
    fn a_release_is_known_by_its_program_and_engine_and_its_stand_ins_are_told_from_the_real_ones()
    {
        let t = updated("former-release");
        let root = &t.install.root;
        assert_eq!(lacks(root), None);
        for former in &FORMER {
            assert!(is_stand_in(root, former.name), "{}", former.name);
        }
        assert!(is_stand_in(root, "JAXE.PS1") == cfg!(windows));
        t.file("bunt/jaxe.ps1", EARLIER);
        assert!(!is_stand_in(root, "jaxe.ps1"));
        assert!(!is_stand_in(root, "BUNT.exe") && !is_stand_in(root, "bin/bunt-engine.exe"));
        // A release from before has the program under the old name, and what stands in for it is none.
        fs::remove_file(root.join("bin/bunt-engine.exe")).unwrap();
        assert_eq!(lacks(root), Some("bin/bunt-engine.exe"));
        t.file("bunt/bin/jaxe.exe", "MZ of that release");
        assert!(lacks(root).is_none() && !is_stand_in(root, "bin/jaxe.exe"));
        fs::remove_file(root.join("BUNT.exe")).unwrap();
        assert_eq!(lacks(root), Some("BUNT.exe"));
    }

    #[test]
    fn what_a_release_no_longer_has_goes_and_another_file_of_that_name_stays() {
        let t = updated("former-released");
        let root = &t.install.root;
        t.file("bunt/bin/jaxe-rx6000.ver", "3");
        t.file("bunt/bin/jaxe-rx6000.exe", "a program of the player's own");
        assert!(tidy_with(root, &|_| true));
        assert!(!root.join("bin/jaxe-rx6000.ver").exists());
        assert!(root.join("bin/jaxe-rx6000.exe").is_file());
        t.file("bunt/bin/jaxe-rx6000.ver", "3 of the player's own");
        assert!(tidy_with(root, &|_| panic!("there is nothing to do")));
        assert!(root.join("bin/jaxe-rx6000.ver").is_file());
        // The picture of an earlier shortcut.
        let icon = include_bytes!("../../icons/icon.ico");
        fs::write(root.join(ICON), icon).unwrap();
        assert!(tidy_with(root, &|_| true) && !root.join(ICON).exists());
    }

    /// What an updater before this version looks for: three files, one `jaxe.ps1` in the whole ZIP, and in it the name
    /// of the event that the new window answers. `tools/check_release_zip.py` has the same for a finished package.
    #[test]
    fn the_stand_ins_are_what_earlier_updaters_ask_for_and_open_the_program() {
        let [engine, script, starter, ..] = &FORMER;
        assert_eq!((script.name, starter.name), (SCRIPT, STARTERS[0].0));
        // The same place for it as in `ENGINES`. They only ask whether the file is there.
        assert!(engine.name == ENGINES[1] && engine.texts[0].len() < 300);
        assert!(script.texts[0].contains("JAXE_LAUNCHER_READY"));
        for text in [script.texts[0], starter.texts[0]] {
            assert!(
                text.contains("BUNT.exe") && text.lines().count() < 6,
                "{text}"
            );
            assert!(text.lines().count() == text.matches("\r\n").count());
        }
    }
}
