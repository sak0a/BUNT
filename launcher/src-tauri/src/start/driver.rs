//! Whether the graphics driver can still have what it made of the known shaders, told without asking it
//! (`Get-DriverStore`, `Test-DriverStoreGone`): by its version, and with AMD's by when the oldest of its files for
//! the engine was made. AMD's driver keeps the compiled shaders in files of its own, and what the engine's cache has
//! of them only refers to those. Only their names and times are read.

use std::fs;
use std::path::Path;
use std::time::SystemTime;

use crate::hardware::Hardware;

/// What the launcher remembers of the driver, `<version>|<when its oldest file was made>`. Empty: nothing is known.
pub(super) fn store(hardware: &Hardware, local: &Path, engine: &Path) -> String {
    if hardware.driver.is_empty() {
        return String::new();
    }
    let made = hardware.is_amd.then(|| oldest(local, engine)).flatten();
    let made = made.map(|made| {
        let made = chrono::DateTime::<chrono::Utc>::from(made);
        made.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    });
    format!("{}|{}", hardware.driver, made.unwrap_or_default())
}

/// Whether the driver of `now` lacks what that of `before` had. Files that were not there before are no loss.
pub(super) fn is_gone(before: &str, now: &str) -> bool {
    let (Some((driver, made)), Some((now, now_made))) =
        (before.split_once('|'), now.split_once('|'))
    else {
        return false;
    };
    driver != now || (!made.is_empty() && made != now_made)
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

    /// The same pairs as in `tools/test_launcher_compile.ps1`.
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

    #[test]
    fn only_amds_files_of_the_engine_count() {
        // (As its files for BUNT are called on a PC with an RX 9070 XT.)
        assert_eq!(prefix("jaxe.exe"), "76b30d65.");
        let t = testing::ctx("driver-store");
        let engine = t.ctx.install.engine();
        let mut card = Hardware {
            driver: "32.0.1".into(),
            is_amd: true,
            ..Hardware::default()
        };
        let store_of = |card: &Hardware| store(card, t.ctx.install.local(), &engine);
        t.file("local/AMD/DxcCache/1234abcd.0.parc", "another program's");
        assert_eq!(store_of(&card), "32.0.1|");
        let first = t.file("local/AMD/DxcCache/76b30d65.1.0.parc", "x");
        let made = fs::metadata(&first).unwrap().created().unwrap();
        let made = chrono::DateTime::<chrono::Utc>::from(made).format("%Y-%m-%dT%H:%M:%SZ");
        assert_eq!(store_of(&card), format!("32.0.1|{made}"));
        card.is_amd = false;
        assert_eq!(store_of(&card), "32.0.1|");
        card.driver.clear();
        assert_eq!(store_of(&card), "");
    }
}
