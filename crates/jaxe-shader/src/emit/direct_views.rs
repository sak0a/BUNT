//! `JAXE_DIRECT_VIEWS`: a program is handed where its views are, and need not look each one up.
//!
//! A view of a table is found in two steps today: the stage's list (`shader.rs` `SLOT_TABLES`) says at which slot of the card's
//! heap it is, and a raw buffer asks two lists more, whether its bytes lie in the heap view and how far its view begins ahead.
//! For a view at a place the code fixes, the host knows all of that when it binds. It writes the answers into a small constant
//! buffer of the stage ([`super::shader::SLOT_VIEW_WORDS`]), in the order the program asks for them: one reading of a few rows
//! in place of a dependent one for each view, and no choice left in the program.
//!
//! The same slots, the same bytes: no view is made anew, none can be out of date, and the list stays for what the code picks
//! by a number of its own. Off unless asked for. A program it is on for has another key, all others keep theirs.

use super::by_hash;

/// The dearest programs of a frame on an RX 9070 XT at 2560x1440 whose own translation runs there (the count of 1 January 2027,
/// the first 32 bits of each hash, from 0.1 ms).
const DEAREST: &[u32] = &[
    0x776d_835d, 0x1cd9_bc63, 0x87df_9971, 0x8906_9e13, 0x43e2_4028, 0x271a_87c5, 0xb375_6505, 0x6318_f669, 0x19ac_d330,
    0x8bbc_bda6, 0x60aa_3af5, 0x9938_c251, 0x6f22_5b64, 0x7bde_fdfd, 0xc89f_7bd3, 0x5a51_983c, 0x5772_4872,
];

#[cfg(test)]
thread_local! {
    /// For tests on this thread: for every program, or for none.
    pub(in crate::emit) static ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// What `JAXE_DIRECT_VIEWS` asks for: nothing, the dearest programs, all, or those whose hashes begin so.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Off,
    Dearest,
    All,
    These(Vec<(u64, u32)>),
}

fn asked(text: &str) -> Asked {
    match text.trim() {
        "" | "0" | "off" => Asked::Off,
        "1" | "on" => Asked::Dearest,
        "all" => Asked::All,
        list => {
            let one = |h: &str| {
                let h = h.trim();
                let bits = 4 * u32::try_from(h.len()).ok()?;
                (8..=16).contains(&h.len()).then(|| u64::from_str_radix(h, 16).ok().map(|n| (n, 64 - bits))).flatten()
            };
            match list.split([',', ';', ' ']).filter(|h| !h.trim().is_empty()).map(one).collect() {
                Some(these) => Asked::These(these),
                None => Asked::Off,
            }
        }
    }
}

impl Asked {
    fn has(&self, hash: u64) -> bool {
        match self {
            Asked::Off => false,
            Asked::Dearest => DEAREST.contains(&((hash >> 32) as u32)),
            Asked::All => true,
            Asked::These(these) => these.iter().any(|&(h, drop)| hash >> drop == h),
        }
    }
}

/// Whether the program with this hash is handed its views.
pub(super) fn on_for(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = ON.get() {
        return on;
    }
    static ASKED: std::sync::OnceLock<Asked> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| asked(&std::env::var("JAXE_DIRECT_VIEWS").unwrap_or_default())).has(hash)
}

/// Whether the program at hand is.
pub(super) fn here() -> bool {
    on_for(by_hash::current_hash())
}

#[cfg(test)]
#[path = "direct_views_tests.rs"]
pub(super) mod tests;
