//! The mesh program RTX 50 cards were lost with, [`HELD_CORNERS`](jaxe_shader::emit::HELD_CORNERS): whether this run's card
//! is an RTX 50, and what the log says of the program there.
//!
//! On an RTX 50 the translator holds its corners within what a card can clip (`jaxe-shader`, `emit/by_hash/held_corners.rs`).
//! That this keeps a card is not shown. So the log says once that the program is drawn at all, for a game without a loss
//! tells nothing where it never was. If the card is lost with it among the work sent, the failure says so, and the launcher
//! asks the player about leaving it out (`reports/crash.rs`, by the words of [`note`]). Nothing is left out unasked.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static CARD: AtomicBool = AtomicBool::new(false);
static DRAWN: AtomicBool = AtomicBool::new(false);
static AT_REMOVAL: AtomicBool = AtomicBool::new(false);

const NVIDIA: u32 = 0x10de;

/// Whether the card is of NVIDIA's RTX 50 generation: by the ranges the public list of PCI numbers has for its chips (GB202,
/// GB203, GB206 and GB207, then GB205), and by its name where the number is none of NVIDIA's so far.
fn is_rtx50(vendor: u32, device: u32, name: &str) -> bool {
    vendor == NVIDIA
        && match device {
            0x2b80..=0x2dff | 0x2f00..=0x2f7f => true,
            // (A Quadro RTX 5000 is older, and an RTX 5000 Ada.)
            0..0x2b80 => false,
            _ => name.to_ascii_uppercase().contains("GEFORCE RTX 50"),
        }
}

/// Called once the host's card is known, before anything is translated or looked up for it.
pub(crate) fn init(vendor: u32, device: u32, name: &str) {
    let card = is_rtx50(vendor, device, name);
    CARD.store(card, Relaxed);
    jaxe_shader::emit::hold_corners(card);
    if card {
        tracing::info!(
            device = format_args!("{device:#06x}"),
            held = jaxe_shader::emit::corners_held(),
            "rtx 50: mesh program {}, its corners held within what a card can clip (JAXE_RTX50_CORNERS=0 leaves them as they are)",
            program()
        );
    }
}

fn program() -> String {
    format!("{:016x}", jaxe_shader::emit::HELD_CORNERS)
}

fn names(text: &str) -> bool {
    text.contains(&program())
}

/// A list binds the pipeline `name`, for the first time in that list.
pub(crate) fn binds(name: &str) {
    if CARD.load(Relaxed) && !DRAWN.load(Relaxed) && names(name) && !DRAWN.swap(true, Relaxed) {
        tracing::info!("rtx 50: {name} is drawn with for the first time");
    }
}

/// A list that was sent to the card and is not known to be finished at its removal, by its pipelines.
pub(crate) fn lost_with<'a>(pipelines: impl IntoIterator<Item = &'a String>) {
    if CARD.load(Relaxed) && pipelines.into_iter().any(|name| names(name)) {
        AT_REMOVAL.store(true, Relaxed);
    }
}

/// What a failure with the text `text` says of the program, or nothing.
pub(crate) fn note(text: &str) -> Option<String> {
    (CARD.load(Relaxed) && (AT_REMOVAL.load(Relaxed) || names(text))).then(|| said(jaxe_shader::emit::corners_held()))
}

/// The launcher asks by its first words, up to "was".
fn said(held: bool) -> String {
    let (program, held) = (program(), if held { "held" } else { "not held" });
    format!(
        "rtx 50: mesh program {program} was among the work on the card (its corners {held}). It is not known to be the cause. \
         Leaving it out may help (JAXE_LEAVE_OUT={program}), and the frayed outer layer of some moving models, possibly more of them, is missing then"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_rtx_50_is_told_by_its_number_or_a_new_numbers_name() {
        // RTX 5090, 5080, 5070 Ti, 5060 Ti, 5050, 5070 and the 5070 Ti of a laptop.
        for device in [0x2b85, 0x2c02, 0x2c05, 0x2d04, 0x2d83, 0x2f04, 0x2f58] {
            assert!(is_rtx50(NVIDIA, device, ""), "{device:#x}");
        }
        assert!(is_rtx50(NVIDIA, 0x3100, "NVIDIA GeForce RTX 5060 Laptop GPU"));
        for (vendor, device, name) in [
            (NVIDIA, 0x2684, "NVIDIA GeForce RTX 4090"),
            (NVIDIA, 0x26b2, "NVIDIA RTX 5000 Ada Generation"),
            (NVIDIA, 0x1eb0, "Quadro RTX 5000"),
            (NVIDIA, 0x3100, "NVIDIA GeForce RTX 6090"),
            (NVIDIA, 0x3100, "NVIDIA RTX 5000"),
            (0x1002, 0x7550, "AMD Radeon RX 9070 XT"),
            (0x1002, 0x2b85, "NVIDIA GeForce RTX 5090"),
            (0, 0, ""),
        ] {
            assert!(!is_rtx50(vendor, device, name), "{name}");
        }
    }

    /// In a process of its own: the card is the whole program's.
    #[test]
    fn the_failure_names_the_program_only_on_an_rtx_50_it_was_lost_with() {
        const CHILD: &str = "rtx50::tests::the_failure_names_the_program_only_on_an_rtx_50_it_was_lost_with";
        if std::env::var_os("JAXE_TEST_RTX50").is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([CHILD, "--exact", "--test-threads=1"])
                .env("JAXE_TEST_RTX50", "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let with = vec!["[pixel a5650efaef2741c6, mesh 6ce785f9a3e65af2]".to_owned()];
        let without = vec!["[mesh 6004555f2283c316]".to_owned()];
        init(0x1002, 0x7550, "AMD Radeon RX 9070 XT");
        lost_with(&with);
        assert_eq!(note(&with[0]), None, "another card");
        init(NVIDIA, 0x2c02, "NVIDIA GeForce RTX 5080");
        lost_with(&without);
        assert_eq!(note("device removed"), None, "another program");
        // By the crash data's own words, then by the lists in flight.
        assert!(note(&format!("its pipelines {{{:?}}}", with[0])).is_some());
        lost_with(&with);
        let note = note("device removed").unwrap();
        assert!(note.starts_with("rtx 50: mesh program 6ce785f9a3e65af2 was among the work on the card"), "{note}");
        assert!(note.contains("(its corners held)") && note.contains("may help") && !note.contains('\n'), "{note}");
        assert!(said(false).contains("(its corners not held)"));
    }
}
