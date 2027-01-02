//! The corners of one mesh program, held within what a card can clip, on an RTX 50.
//!
//! 6ce785f9a3e65af2 (MSNC_VS_TransformSkinD of a material with shells) draws the thin layers with holes that lie over
//! a model moved by bones. In 21 of 22 reports of a lost NVIDIA card that name the command list, all of them from an RTX 50,
//! it is in that list (Mandy, 32e00e451). What the card stops at is not known.
//!
//! Direct3D takes a corner wherever it is. Its specification (11.3, 15.16.1) promises that clipping, the division by w and
//! the viewport stay with finite numbers only while x, y, z and w are within 3.402823466e34 of 0. Bones that are old memory
//! give corners beyond that. Mandy measured on Windows' software card that such finite corners lose the device each time
//! and that held ones do not. No RTX 50 has shown it.
//!
//! Here a corner with one part beyond that, endless or no number goes as a whole to one place far behind the plane z = 0.
//! Its triangle is cut there and nothing of it is drawn. Every other corner keeps its bits.
//!
//! How many corners and triangles the program may give out is another thing: every mesh program is held to its own counts
//! already (`Lower::mesh_output_guard`, `Lower::emit_indices`).
//!
//! The cause, the bound and the place are Mandy's (70078a3b4, GPL-3.0-or-later). This file is a part of the program's cache
//! key while it is on. What calls it is not in the key (`key_sources::DORMANT`), so no other program's key changes.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::emit::bitcode::{Bin, Module, V, pred};

/// The program, by its hash.
pub const PROGRAM: u64 = 0x6ce7_85f9_a3e6_5af2;

/// The bits of the largest part a corner may have, its sign aside: the last float within 3.402823466e34.
const MOST: u32 = 0x78d1_b716;

/// Where a corner beyond it goes: 0, 0, -1e18, 1. (A w of 0 would be divided by. The square of -1e18 is a number still.)
const AWAY: [u32; 4] = [0, 0, 0xdd5e_0b6b, 0x3f80_0000];

static RTX50: AtomicBool = AtomicBool::new(false);

/// Tells the translation whether the host's card is an RTX 50, before anything is translated or looked up for it.
pub fn set_on(rtx50: bool) {
    RTX50.store(rtx50, Relaxed);
}

/// Whether the program's corners are held: by themselves on an RTX 50. `JAXE_RTX50_CORNERS=0` leaves them alone there, `1`
/// holds them on any card, to compare the picture.
pub fn on() -> bool {
    static SET: OnceLock<Option<bool>> = OnceLock::new();
    let set = SET.get_or_init(|| said(std::env::var("JAXE_RTX50_CORNERS").ok().as_deref()));
    set.unwrap_or_else(|| RTX50.load(Relaxed))
}

pub(super) fn said(value: Option<&str>) -> Option<bool> {
    match value.map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    /// The card, for the tests of this thread.
    pub(super) static CARD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn held(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(rtx50) = CARD.get() {
        return rtx50 && hash == PROGRAM;
    }
    hash == PROGRAM && on()
}

/// Whether the corners of the program being lowered are held.
pub(in crate::emit) fn here() -> bool {
    held(super::current_hash())
}

/// Keys the program by the rule as it is written here, where it is on.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let held = held(hash);
    if held {
        f.0.update(b"held-corners-v1");
        f.0.update(include_bytes!("held_corners.rs"));
    }
    held
}

/// The bits of a corner's x, y, z and w: as they are, or [`AWAY`] where one is beyond [`MOST`].
///
/// Without its sign a float's bits grow with its size, the endless one comes after every finite one and what is no number
/// after that, so one compare of whole numbers finds all three. (A compiler may take it for granted that a float is finite.)
pub(in crate::emit) fn within(m: &mut Module, block: usize, corner: [V; 4]) -> [V; 4] {
    let (size, most) = (m.i32(0x7fff_ffff), m.i32(MOST));
    let mut away = None;
    for part in corner {
        let part = m.bin(block, Bin::And, part, size);
        let beyond = m.cmp(block, pred::IUGT, part, most);
        away = Some(match away {
            Some(before) => m.bin(block, Bin::Or, before, beyond),
            None => beyond,
        });
    }
    let mut corner = corner;
    if let Some(away) = away {
        for (part, place) in corner.iter_mut().zip(AWAY) {
            let place = m.i32(place);
            *part = m.select(block, away, place, *part);
        }
    }
    corner
}
