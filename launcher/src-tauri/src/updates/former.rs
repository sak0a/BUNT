//! The names that BUNT had for its launcher and engine before, in one place: what a release must have in it so that the
//! updaters of earlier versions accept it, what a release may have in place of the names of today, and what is taken out
//! of an install after its update. Nothing else in this launcher knows an old name.
//!
//! A PowerShell launcher, `jaxe.ps1`, came with BUNT.exe until January 2027. Each updater until then, that of BUNT.exe
//! too, refuses a release without `jaxe.ps1`, `jaxe Launcher.cmd` and `bin\jaxe.exe`, and the PowerShell one starts the
//! new version through `jaxe Launcher.cmd`. So a release still has both, as stand-ins that only open BUNT.exe
//! (`release/former`). `tidy` takes them away again. Setup makes new installs and leaves them out.

use std::fs;
use std::path::{Path, PathBuf};

use super::swap::Lock;
use crate::transfer::shortcut;

/// What every release since the first one has, and what is looked for to tell its folder in the ZIP.
pub const PROGRAM: &str = "BUNT.exe";
/// The game's engine, by each name it had. A release has to have one of them.
const ENGINES: [&str; 1] = ["bin/jaxe.exe"];

/// An earlier file of the launcher that is no longer needed.
struct Former {
    /// In the install, and in a release made for earlier updaters.
    name: &'static str,
    /// What it has in it, whatever its line ends: one text for each version of it. Another file of that name is the
    /// player's and stays.
    texts: &'static [&'static str],
}

const FORMER: [Former; 4] = [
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
pub const SCRIPT: &str = "jaxe.ps1";
/// The picture of an earlier shortcut. BUNT.exe has the same in itself.
#[cfg(any(windows, test))]
pub const ICON: &str = "jaxe.ico";

/// What a release in this folder lacks, by the name of today.
pub fn lacks(release: &Path) -> Option<&'static str> {
    let has = |name: &&str| release.join(name).is_file();
    if !has(&PROGRAM) {
        return Some(PROGRAM);
    }
    (!ENGINES.iter().any(has)).then_some(ENGINES[0])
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
        .collect()
}

/// Takes them away, after the shortcuts to them open BUNT.exe. False when something is left for the next start: another
/// launcher is at the install, or a shortcut that still needs one cannot be written.
pub fn tidy(root: &Path) -> bool {
    tidy_with(root, &shortcut::renew)
}

fn tidy_with(root: &Path, shortcuts: &dyn Fn(&Path) -> bool) -> bool {
    if left(root).is_empty() {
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
    left(root).iter().all(|file| fs::remove_file(file).is_ok())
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
        t.file("jaxe/BUNT.exe", "MZ");
        t.file("jaxe/bin/jaxe.exe", "MZ");
        for former in &FORMER {
            let text = former.texts[0].replace("\r\n", "\n").replace('\n', "\r\n");
            t.file(&format!("jaxe/{}", former.name), text);
        }
        t
    }

    fn names(root: &Path) -> Vec<String> {
        let entries = fs::read_dir(root).unwrap();
        let mut names: Vec<_> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| FORMER.iter().any(|former| former.name == name))
            .collect();
        names.sort();
        names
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
        assert!(root.join("BUNT.exe").is_file() && root.join("bin/jaxe.exe").is_file());
        assert!(root.join("jaxe.ini").is_file());
        // At every start after that there is nothing to do.
        assert!(tidy_with(root, &shortcuts));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn a_file_of_the_players_and_an_earlier_version_stay() {
        let t = updated("former-own");
        let root = &t.install.root;
        // Switch Version went back to a release with the PowerShell launcher.
        t.file("jaxe/jaxe.ps1", EARLIER);
        t.file("jaxe/BUNT Classic.cmd", "@echo off\r\nrem my own\r\n");
        assert!(tidy_with(root, &|_| true));
        assert_eq!(names(root), ["BUNT Classic.cmd", "jaxe.ps1"]);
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
        t.file("jaxe/BUNT.exe", "MZ");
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
        t.file("jaxe/jaxe.ps1", EARLIER);
        assert!(!is_stand_in(root, "jaxe.ps1"));
        assert!(!is_stand_in(root, "BUNT.exe"));
        fs::remove_file(root.join("bin/jaxe.exe")).unwrap();
        assert_eq!(lacks(root), Some("bin/jaxe.exe"));
        fs::remove_file(root.join("BUNT.exe")).unwrap();
        assert_eq!(lacks(root), Some("BUNT.exe"));
    }

    /// What an updater before this version looks for: three files, one `jaxe.ps1` in the whole ZIP, and in it the name
    /// of the event that the new window answers. `tools/check_release_zip.py` has the same for a finished package.
    #[test]
    fn the_stand_ins_are_what_earlier_updaters_ask_for_and_open_the_program() {
        let [script, starter, ..] = &FORMER;
        assert_eq!((script.name, starter.name), (SCRIPT, STARTERS[0].0));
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
