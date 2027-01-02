//! Whether the graphics driver can still have what it made of the known shaders, told without asking it
//! (`Get-DriverStore`, `Test-DriverStoreGone`): by its version, and with AMD's by when the oldest of its files for
//! the engine was made. AMD's driver keeps the compiled shaders in files of its own, and what the engine's cache has
//! of them only refers to those. Only their names and times are read.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::hardware::Hardware;

/// What the launcher remembers of the driver, `<version>|<when its oldest file was made>|<card>`. Empty: nothing is known.
pub(super) fn store(hardware: &Hardware, local: &Path, engine: &Path) -> String {
    if hardware.driver.is_empty() {
        return String::new();
    }
    let made = hardware.is_amd.then(|| oldest(local, engine)).flatten();
    let made = made.map(|made| {
        let made = chrono::DateTime::<chrono::Utc>::from(made);
        made.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    });
    let made = made.unwrap_or_default();
    format!("{}|{made}|{}", hardware.driver, hardware.gpu)
}

/// Its three parts.
fn parts(store: &str) -> Option<[&str; 3]> {
    let (driver, rest) = store.split_once('|')?;
    let (made, card) = rest.split_once('|').unwrap_or((rest, ""));
    Some([driver, made, card])
}

/// Whether the driver of `now` lacks what that of `before` had. Files that were not there before are no loss, and another
/// card's driver is none: with two of them the GPU check can name another one than Windows does first.
pub(super) fn is_gone(before: &str, now: &str) -> bool {
    let (Some([driver, made, card]), Some([now, now_made, now_card])) = (parts(before), parts(now))
    else {
        return false;
    };
    card == now_card && (driver != now || (!made.is_empty() && made != now_made))
}

/// What is remembered of `now`. Files that are there when a driver is new can be the old one's still: when they were made
/// says nothing of this one.
pub(super) fn noted(before: &str, now: &str) -> String {
    match (parts(before), parts(now)) {
        (Some([was, ..]), Some([driver, _, card])) if was != driver => format!("{driver}||{card}"),
        _ => now.to_owned(),
    }
}

/// When the oldest of AMD's files for `engine` was made.
fn oldest(local: &Path, engine: &Path) -> Option<SystemTime> {
    let start = prefix(engine.file_name()?.to_str()?);
    let files = fs::read_dir(local.join("AMD").join("DxcCache")).ok()?;
    files
        .flatten()
        .filter(|file| file.file_name().to_string_lossy().starts_with(&start))
        .filter_map(|file| file.metadata().ok()?.created().ok())
        .min()
}

/// How the names of AMD's files for a program begin: FNV-1a of its file name in UTF-16.
fn prefix(program: &str) -> String {
    let bytes = program.encode_utf16().flat_map(u16::to_le_bytes);
    let hash = bytes.fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    });
    format!("{hash:x}.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn a_new_driver_or_new_files_of_its_are_a_loss_and_first_files_are_none() {
        let gone = [
            ("1.0|2026-01-01T00:00:00Z", "1.1|2026-01-01T00:00:00Z"),
            ("1.0|2026-01-01T00:00:00Z", "1.0|2026-02-01T00:00:00Z"),
            ("1.0|2026-01-01T00:00:00Z", "1.0|"),
            ("1.0|", "1.1|"),
        ];
        let there = [
            ("", "1.0|2026-01-01T00:00:00Z"),
            ("1.0|2026-01-01T00:00:00Z", ""),
            ("1.0|2026-01-01T00:00:00Z", "1.0|2026-01-01T00:00:00Z"),
            ("1.0|", "1.0|2026-01-01T00:00:00Z"),
            ("1", "2"),
        ];
        for (before, now) in gone {
            assert!(is_gone(before, now), "{before} to {now}");
        }
        for (before, now) in there {
            assert!(!is_gone(before, now), "{before} to {now}");
        }
    }

    /// Files that are there at the first Play behind an update can be the old driver's still. That the new one puts its
    /// own in their place is no second loss.
    #[test]
    fn one_update_is_one_loss_whenever_the_new_driver_makes_its_files() {
        let plays = [
            "1|2026-01-01T00:00:00Z|card",
            "2|2026-01-01T00:00:00Z|card",
            "2|2026-02-01T00:00:00Z|card",
            "2|2026-02-01T00:00:00Z|card",
            // The control: that driver's own files are cleared.
            "2|2026-03-01T00:00:00Z|card",
        ];
        let mut seen = String::new();
        let lost = plays.map(|now| {
            let gone = is_gone(&seen, now);
            seen = noted(&seen, now);
            gone
        });
        assert_eq!(lost, [false, true, false, false, true]);
    }

    #[test]
    fn only_amds_files_of_the_engine_count() {
        // (As its files were called on a PC with an RX 9070 XT when the engine had its former name.)
        assert_eq!(prefix(bunt_names::old_text!(b"bunt.exe")), "76b30d65.");
        assert_eq!(prefix("bunt-engine.exe"), "8eb8938d.");
        let t = testing::ctx("driver-store");
        let engine = t.ctx.install.engine();
        let mut card = Hardware {
            driver: "32.0.1".into(),
            is_amd: true,
            ..Hardware::default()
        };
        let store_of = |card: &Hardware| store(card, t.ctx.install.local(), &engine);
        t.file("local/AMD/DxcCache/1234abcd.0.parc", "another program's");
        assert_eq!(store_of(&card), "32.0.1||");
        let first = t.file("local/AMD/DxcCache/8eb8938d.1.0.parc", "x");
        let made = fs::metadata(&first).unwrap().created().unwrap();
        let made = chrono::DateTime::<chrono::Utc>::from(made).format("%Y-%m-%dT%H:%M:%SZ");
        assert_eq!(store_of(&card), format!("32.0.1|{made}|"));
        card.is_amd = false;
        assert_eq!(store_of(&card), "32.0.1||");
        card.driver.clear();
        assert_eq!(store_of(&card), "");
    }
}
