//! Whose entries are in `blobs`, on Windows, where a folder has no name of the card in it.
//!
//! A blob is good for one card. Another card is refused it, compiles the pipeline and writes its own over it.
//! On a PC with two cards each start on the other one so undid what the last had kept. Now `blobs` is the
//! card's that is played on, and another card's entries are put aside beside it and brought back with it.
//! The file `blobs.card` says whose they are. Entries from before there was one are taken for this card's.
//!
//! What fails leaves everything as it lies, and this card then has a folder of its own.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// The folder of this run's card, once that is known.
pub(super) fn folder() -> Option<PathBuf> {
    FOLDER.get().cloned()
}

/// The host device is one of this card (PCI vendor and device).
pub(crate) fn is(vendor: u32, device: u32) {
    let Some(dir) = super::dir() else { return };
    // (These have folders of their own, `super::entries`.)
    if (vendor, device) == (0, 0)
        || jaxe_shader::emit::on_vkd3d()
        || crate::pix::capturing()
        || jaxe_shader::emit::legacy_gpu()
        || jaxe_shader::emit::rdna1()
        || crate::barriers::legacy::enabled()
    {
        return;
    }
    take(dir, vendor, device);
}

fn take(dir: &Path, vendor: u32, device: u32) {
    let _ = FOLDER.set(folder_of(dir, vendor, device));
}

/// The card of the last run that said so (PCI vendor and device).
pub(crate) fn played() -> Option<[u32; 2]> {
    let card = u64::from_str_radix(&owner(super::dir()?)?, 16).ok()?;
    Some([(card >> 32) as u32, card as u32])
}

fn mark(dir: &Path) -> PathBuf {
    dir.join("blobs.card")
}

/// Whose entries `blobs` has, if that is known.
fn owner(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(mark(dir)).ok()?;
    let card = text.trim();
    (card.len() == 16 && card.bytes().all(|c| c.is_ascii_hexdigit())).then(|| card.to_owned())
}

/// The folder in `dir` for the entries of this card.
pub(super) fn folder_of(dir: &Path, vendor: u32, device: u32) -> PathBuf {
    let card = format!("{vendor:08x}{device:08x}");
    let blobs = dir.join("blobs");
    let own = aside(dir, &card);
    match ready(dir, &blobs, &card, &own) {
        Ok(()) => blobs,
        Err(error) => {
            tracing::warn!(%error, folder = %own.display(), "pipeline blobs: another card's could not be put aside, this one's are kept apart");
            own
        }
    }
}

fn aside(dir: &Path, card: &str) -> PathBuf {
    dir.join(format!("blobs-{card}"))
}

/// Makes `blobs` the folder of `card`. Each step leaves a state that the next start goes on from.
fn ready(dir: &Path, blobs: &Path, card: &str, own: &Path) -> std::io::Result<()> {
    let owner = owner(dir);
    if owner.as_deref() != Some(card) {
        if let Some(other) = owner {
            tracing::info!(other, card, "pipeline blobs: another graphics card than last time, its pipelines are put aside");
            move_all(blobs, &aside(dir, &other))?;
        }
        std::fs::create_dir_all(dir)?;
        std::fs::write(mark(dir), card)?;
    }
    if !blobs.exists() {
        move_all(own, blobs)?;
    }
    Ok(())
}

/// The small files and the pack of them, where they are there.
fn move_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.exists() {
        std::fs::rename(from, to)?;
    }
    // (A pack of another card is thrown away when it is read, and made anew.)
    let _ = std::fs::rename(super::pack::path_of(from), super::pack::path_of(to));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{Found, entries, path_of, queue, read_file, use_pipeline_cache};
    use super::*;
    use std::fs;

    const CARD: [u32; 2] = [0x1002, 0x7550];
    const SMALL: [u32; 2] = [0x1002, 0x13c0];

    struct Dir(PathBuf);

    impl Dir {
        fn new(what: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("jaxe-blobs-of-cards-{what}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            Dir(dir)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn put(folder: &Path, text: &str) {
        fs::create_dir_all(folder.join("ab")).unwrap();
        fs::write(folder.join("ab/cd"), text).unwrap();
        fs::write(super::super::pack::path_of(folder), text).unwrap();
    }

    fn has(folder: &Path) -> Option<String> {
        let file = fs::read_to_string(folder.join("ab/cd")).ok();
        assert_eq!(fs::read_to_string(super::super::pack::path_of(folder)).ok(), file, "the pack goes with them");
        file
    }

    /// Three starts on one cache, each in a process of its own: the card, the small one, the card again.
    #[test]
    fn a_start_on_another_card_writes_over_nothing_of_the_first() {
        const DIR: &str = "JAXE_TEST_BLOBS_DIR";
        const START: &str = "JAXE_TEST_BLOBS_START";
        let name = "ab".repeat(16);
        let Ok(start) = std::env::var(START) else {
            let dir = Dir::new("starts");
            for start in ["card", "small", "again"] {
                assert!(crate::host::test_card::apart_with(&[(DIR, dir.0.to_str().unwrap()), (START, start)]));
            }
            return;
        };
        crate::host::test_card::none();
        use_pipeline_cache(std::env::var_os(DIR).unwrap().into());
        let [vendor, device] = if start == "small" { SMALL } else { CARD };
        let before = [None, Some(CARD), Some(SMALL)][["card", "small", "again"].iter().position(|s| **s == start).unwrap()];
        assert_eq!(played(), before, "{start}");
        // (Not `is`, which leaves it to the host's own folders under Wine.)
        take(super::super::dir().unwrap(), vendor, device);
        assert_eq!(played(), Some([vendor, device]));
        let found = read_file(&name);
        match (start.as_str(), &found) {
            ("card" | "small", Found::Absent) => {}
            ("again", Found::Blob(blob)) if **blob == *b"card" => return,
            (start, Found::Blob(blob)) => panic!("{start} found {:?}", String::from_utf8_lossy(blob)),
            (start, _) => panic!("{start} found none"),
        }
        // As `super::pipeline` does when the host refused what it was given.
        queue(&name, std::sync::Arc::from(start.as_bytes()), true);
        super::super::end();
        assert!(path_of(&entries().unwrap(), &name).is_file());
    }

    #[test]
    fn what_was_there_before_is_this_cards_and_comes_back_with_it() {
        let dir = Dir::new("moves");
        let dir = &dir.0;
        let blobs = dir.join("blobs");
        put(&blobs, "card");
        for _ in 0..2 {
            assert_eq!(folder_of(dir, CARD[0], CARD[1]), blobs);
            assert_eq!(has(&blobs).as_deref(), Some("card"));
        }
        assert_eq!(folder_of(dir, SMALL[0], SMALL[1]), blobs);
        assert_eq!(has(&blobs), None);
        put(&blobs, "small");
        assert_eq!(folder_of(dir, CARD[0], CARD[1]), blobs);
        assert_eq!(has(&blobs).as_deref(), Some("card"));
        assert_eq!(has(&dir.join("blobs-00001002000013c0")).as_deref(), Some("small"));
        assert!(super::super::repair::repair_pipelines(dir, false).is_ok());
        // The start ended between the mark and the way back.
        fs::write(dir.join("blobs.card"), "00001002000013c0\r\n").unwrap();
        fs::rename(&blobs, dir.join("blobs-0000100200007550")).unwrap();
        fs::remove_file(super::super::pack::path_of(&blobs)).unwrap();
        assert_eq!(folder_of(dir, SMALL[0], SMALL[1]), blobs);
        assert_eq!(has(&blobs).as_deref(), Some("small"));
    }

    #[test]
    fn what_cannot_be_put_aside_is_left_alone() {
        let dir = Dir::new("fails");
        let dir = &dir.0;
        let blobs = dir.join("blobs");
        put(&blobs, "card");
        assert_eq!(folder_of(dir, CARD[0], CARD[1]), blobs);
        // Something lies where they are to go.
        put(&dir.join("blobs-0000100200007550"), "in the way");
        for _ in 0..2 {
            assert_eq!(folder_of(dir, SMALL[0], SMALL[1]), dir.join("blobs-00001002000013c0"));
        }
        assert_eq!(has(&blobs).as_deref(), Some("card"));
        assert_eq!(folder_of(dir, CARD[0], CARD[1]), blobs);
        // A file that says nothing: this card's, as where there is none.
        fs::write(dir.join("blobs.card"), "what").unwrap();
        assert_eq!(folder_of(dir, CARD[0], CARD[1]), blobs);
        assert_eq!(fs::read_to_string(dir.join("blobs.card")).unwrap(), "0000100200007550");
    }
}
