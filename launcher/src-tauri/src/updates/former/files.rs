//! The files of an install that had a name from before: the settings, and what the launcher noted beside programs that it
//! put in place.
//!
//! An updater from before takes its update back when the new launcher does not show its window in time. The install has to
//! be as it was then. So at first nothing is renamed: `settings` makes the new file beside the old one, and [`at`] goes on
//! with a mark under its old name. `rename` comes once the update is done.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::files::{patiently, write_whole};
use crate::ini::decode_text;

const SETTINGS: [&str; 2] = ["jaxe.ini", "bunt.ini"];
/// The settings with our name in a choice, and what stood there.
const CHOICES: [&str; 2] = ["KeroseneChannel", "FsrFgPacing"];
const FORMER_CHOICE: &str = "Jaxe";
/// From, and to.
const RENAMED: [[&str; 2]; 4] = [
    ["bin/OptiScaler.jaxe", "bin/OptiScaler.bunt"],
    ["bin/OptiScaler/proxy.jaxe", "bin/OptiScaler/proxy.bunt"],
    [
        "bin/OptiScaler.ini.before-jaxe",
        "bin/OptiScaler.ini.before-bunt",
    ],
    // Downloads of several hundred megabytes.
    [".jaxe-packages", ".bunt-packages"],
];
/// Notes that are made anew when they are missing.
const NOTES: [&str; 1] = ["amdnr/.jaxe-sync-v1"];

/// A file of an install, or the one under its name from before as long as that is what there is.
pub fn at(file: PathBuf) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let former = file.with_file_name(bunt_names::was(&name).as_ref());
    match !file.exists() && former.exists() {
        true => former,
        false => file,
    }
}

/// Makes `bunt.ini` from the settings of an earlier version: at the first start of this one, and again when somebody went
/// back to an earlier version and changed something there. When that does not work the launcher goes on with the old file
/// (`Install::ini`), and nothing is lost.
pub fn settings(root: &Path) {
    let [from, to] = SETTINGS.map(|name| root.join(name));
    let changed = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).ok();
    let Some(before) = changed(&from) else { return };
    if changed(&to).is_some_and(|now| now >= before) {
        return;
    }
    let Ok(bytes) = patiently(|| fs::read(&from)) else {
        return;
    };
    let text = decode_text(&bytes);
    let text = bunt_names::switches::in_text(&text);
    // As the launcher writes it, with the mark by which every editor knows what it is.
    let _ = write_whole(
        &to,
        format!("\u{feff}{}", text.trim_start_matches('\u{feff}')).as_bytes(),
    );
}

/// The same the other way, when Switch Version goes back to a release that knows only the names from before. With today's
/// names it would start with the settings of a new install, and not hear the switches in a saved setup.
pub fn settings_for(root: &Path, release: &Path) {
    let [former, now] = SETTINGS.map(|name| root.join(name));
    if release.join("bin/bunt-engine.exe").is_file() {
        return;
    }
    setups_for(root);
    if let Ok(bytes) = patiently(|| fs::read(&now)) {
        let text = decode_text(&bytes);
        let lines =
            text.trim_start_matches('\u{feff}')
                .lines()
                .map(|line| match line.split_once('=') {
                    Some(("Extra", value)) => format!("Extra={}", bunt_names::was(value)),
                    Some((key, value)) if CHOICES.contains(&key) => {
                        format!("{key}={}", value.replace("BUNT", FORMER_CHOICE))
                    }
                    _ => line.to_owned(),
                });
        let text: String = lines.flat_map(|line| [line, "\r\n".to_owned()]).collect();
        let _ = write_whole(&former, format!("\u{feff}{text}").as_bytes());
    }
}

/// The saved setups, which have one file under both. This launcher reads them again with either name.
fn setups_for(root: &Path) {
    let file = root.join("profiles.json");
    let Ok(text) = patiently(|| fs::read_to_string(&file)) else {
        return;
    };
    let Ok(mut slots) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return;
    };
    for slot in slots.as_object_mut().into_iter().flatten() {
        if let Some(Value::String(extra)) = slot.1.get_mut("Extra") {
            *extra = bunt_names::was(extra).into_owned();
        }
        for key in CHOICES {
            if let Some(Value::String(choice)) = slot
                .1
                .get_mut("Settings")
                .and_then(|kept| kept.get_mut(key))
            {
                *choice = choice.replace("BUNT", FORMER_CHOICE);
            }
        }
    }
    let text = serde_json::to_string_pretty(&slots).expect("it was read from JSON");
    let text = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    let _ = write_whole(&file, text.as_bytes());
}

/// Whether there is something for `rename`.
pub(super) fn is_left(root: &Path) -> bool {
    let names = RENAMED
        .iter()
        .map(|[from, _]| *from)
        .chain(NOTES)
        .chain([SETTINGS[0]]);
    names
        .into_iter()
        .any(|name| fs::symlink_metadata(root.join(name)).is_ok())
}

/// Once the update is done: everything gets its name of today. The settings from before go to `backups`. Whether nothing
/// is left for the next start.
pub(super) fn rename(root: &Path) -> bool {
    let mut is_done = true;
    for [from, to] in RENAMED {
        let (from, to) = (root.join(from), root.join(to));
        if fs::symlink_metadata(&from).is_err() {
            continue;
        }
        // Where both are there the one of today is the newer one.
        is_done &= match fs::symlink_metadata(&to).is_err() {
            true => fs::rename(&from, &to).is_ok(),
            false => remove(&from),
        };
    }
    for note in NOTES {
        let note = root.join(note);
        is_done &= fs::symlink_metadata(&note).is_err() || remove(&note);
    }
    let [from, to] = SETTINGS.map(|name| root.join(name));
    if from.is_file() && to.is_file() {
        let backups = root.join("backups");
        let kept = backups.join("settings-before-bunt.ini");
        is_done &= fs::create_dir_all(&backups).is_ok() && fs::rename(&from, &kept).is_ok();
    }
    is_done
}

fn remove(path: &Path) -> bool {
    match path.is_dir() && !crate::files::is_link(path) {
        true => fs::remove_dir_all(path).is_ok(),
        false => fs::remove_file(path).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use std::time::{Duration, SystemTime};

    const BEFORE: &str = "\u{feff}Theme=Gold\r\nGameDir=D:\\Games\\jaxe\\Title\r\nKeroseneChannel=Jaxe managed\r\n\
        FsrFgPacing=Jaxe\r\nExtra=JAXE_VSYNC=0;jaxe_cache_dir=D:\\jaxe-cache\r\nMine=own\r\n";

    fn dated(file: &Path, ago: u64) {
        let time = SystemTime::now() - Duration::from_secs(ago);
        fs::File::options()
            .write(true)
            .open(file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn text(file: &Path) -> String {
        fs::read_to_string(file)
            .unwrap()
            .trim_start_matches('\u{feff}')
            .to_owned()
    }

    #[test]
    fn the_settings_of_an_earlier_version_are_taken_over_whole_and_the_old_file_stays() {
        let t = testing::ctx("former-settings");
        let root = t.install.root.clone();
        let [old, new] = SETTINGS.map(|name| root.join(name));
        fs::remove_file(&new).unwrap();
        fs::write(&old, BEFORE).unwrap();
        // Until then the old one is the one that counts.
        assert_eq!(t.install.ini(), old);
        settings(&root);
        assert_eq!(t.install.ini(), new);
        let now = text(&new);
        // Folders and what nobody knows stay, letter by letter.
        assert!(
            now.contains("GameDir=D:\\Games\\jaxe\\Title\r\n") && now.contains("Mine=own\r\n"),
            "{now}"
        );
        assert!(
            now.contains("Extra=BUNT_VSYNC=0;BUNT_CACHE_DIR=D:\\jaxe-cache\r\n"),
            "{now}"
        );
        assert_eq!(fs::read_to_string(&old).unwrap(), BEFORE);
        let read = crate::settings::Settings::read(&crate::ini::Document::decode(now.as_bytes()));
        for (key, value) in [
            ("Theme", "Gold"),
            ("KeroseneChannel", "BUNT managed"),
            ("FsrFgPacing", "BUNT"),
        ] {
            assert_eq!(read.get(key), value);
        }
    }

    #[test]
    fn only_settings_that_are_newer_are_taken_over_again() {
        let t = testing::ctx("former-settings-again");
        let root = &t.install.root;
        let [old, new] = SETTINGS.map(|name| root.join(name));
        for (name, old_ago, now) in [
            ("went back and forth", 60, "Gold"),
            ("an older one is left", 7200, "Red"),
        ] {
            fs::write(&old, "Theme=Gold\r\n").unwrap();
            fs::write(&new, "Theme=Red\r\n").unwrap();
            dated(&old, old_ago);
            dated(&new, 3600);
            settings(root);
            assert_eq!(text(&new), format!("Theme={now}\r\n"), "{name}");
        }
        fs::remove_file(&old).unwrap();
        settings(root);
        assert_eq!(text(&new), "Theme=Red\r\n");
    }

    #[test]
    fn a_release_from_before_finds_its_settings_again() {
        let t = testing::ctx("former-settings-back");
        let root = &t.install.root;
        let [old, new] = SETTINGS.map(|name| root.join(name));
        fs::write(&old, BEFORE).unwrap();
        dated(&new, 7200);
        settings(root);
        fs::remove_file(&old).unwrap();
        // A change under today's names.
        let now = text(&new).replace("Theme=Gold", "Theme=Red");
        fs::write(&new, now).unwrap();
        let release = t.dir().join("release");
        t.file("release/bin/bunt-engine.exe", "MZ");
        settings_for(root, &release);
        assert!(!old.exists(), "today's release does not need it");
        fs::remove_file(release.join("bin/bunt-engine.exe")).unwrap();
        settings_for(root, &release);
        let wanted = BEFORE
            .replace("Theme=Gold", "Theme=Red")
            .replace("jaxe_cache_dir", "JAXE_CACHE_DIR");
        assert_eq!(text(&old), wanted.trim_start_matches('\u{feff}'));
    }

    #[test]
    fn the_switches_of_a_saved_setup_work_in_a_release_from_before_and_again_in_this_one() {
        let t = testing::ctx("former-setups-back");
        let setups = "\u{feff}{\r\n  \"Slot1\": {\r\n    \"Name\": \"My BUNT\",\r\n    \"Extra\": \"BUNT_VSYNC=0\",\r\n    \
            \"Settings\": {\r\n      \"FsrFgPacing\": \"BUNT\",\r\n      \"Console\": \"PS5 Pro\"\r\n    }\r\n  },\r\n  \
            \"Mine\": [\r\n    1\r\n  ]\r\n}";
        let file = t.file("bunt/profiles.json", setups);
        let release = t.dir().join("release");
        t.file("release/bin/bunt-engine.exe", "MZ");
        settings_for(&t.install.root, &release);
        assert_eq!(fs::read_to_string(&file).unwrap(), setups);
        fs::remove_file(release.join("bin/bunt-engine.exe")).unwrap();
        settings_for(&t.install.root, &release);
        // The name is the player's.
        let before = setups
            .replace("BUNT_", "JAXE_")
            .replace("\"BUNT\"", "\"Jaxe\"");
        assert_eq!(fs::read_to_string(&file).unwrap(), before);
        assert_eq!(crate::schema::user_switches("JAXE_VSYNC=0"), "BUNT_VSYNC=0");
        assert_eq!(
            crate::settings::retired("FsrFgPacing", "Jaxe"),
            Some("BUNT")
        );
        // One that nobody can read is left alone.
        fs::write(&file, "{ broken").unwrap();
        settings_for(&t.install.root, &release);
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ broken");
    }

    #[test]
    fn marks_count_under_the_old_name_until_they_are_renamed() {
        let t = testing::ctx("former-marks");
        let root = &t.install.root;
        for [from, _] in RENAMED {
            match from.ends_with("packages") {
                true => t.file(&format!("bunt/{from}/a.pkg"), from),
                false => t.file(&format!("bunt/{from}"), from),
            };
        }
        t.file("bunt/amdnr/.jaxe-sync-v1", "note");
        fs::write(root.join(SETTINGS[0]), BEFORE).unwrap();
        let mark = root.join("bin/OptiScaler.bunt");
        assert_eq!(at(mark.clone()), root.join("bin/OptiScaler.jaxe"));
        assert!(rename(root));
        assert_eq!(at(mark.clone()), mark);
        for [from, to] in RENAMED {
            assert!(!root.join(from).exists() && root.join(to).exists(), "{to}");
        }
        assert!(
            root.join(".bunt-packages/a.pkg").is_file()
                && !root.join("amdnr/.jaxe-sync-v1").exists()
        );
        assert_eq!(
            fs::read_to_string(root.join("backups/settings-before-bunt.ini")).unwrap(),
            BEFORE
        );
        assert!(!root.join(SETTINGS[0]).exists() && root.join(SETTINGS[1]).is_file());
        // At every start after that there is nothing to do, and today's own stay.
        assert!(rename(root) && mark.is_file());
        // A mark of today is the newer one.
        t.file("bunt/bin/OptiScaler.jaxe", "left");
        assert!(rename(root));
        assert_eq!(fs::read_to_string(&mark).unwrap(), "bin/OptiScaler.jaxe");
    }
}
