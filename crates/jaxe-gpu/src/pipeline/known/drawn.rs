//! The graphics pipelines the title is known to draw, made before the others
//! (`JAXE_KNOWN_DRAWN_FIRST=1`, off by default).
//!
//! At its first start in a new cache folder the title creates some 60,000 pipelines
//! before its menu and 23,500 more, the world's materials, once the start is pressed
//! (`super::super::created`). It draws with a few thousand of them and says which only
//! at the draw. Made in the order of their creation the world's stand behind all of
//! the menu's: neither the menu nor the loading screen waits longer than two minutes,
//! so the first drive waited for nearly each of its pipelines in the middle of a frame.
//!
//! [`KEYS`] names 4,700 of them, a key a line (`make::key_of`: a hash of the title's
//! shader hashes and of the state it asks for, the same on every PC and card). What a
//! PC has not created is passed over. The same pipelines are made as without the list
//! and in the same way, only in another order, and besides them the quad mask
//! variants the list names, which nothing else makes before a draw asks for one.
//! None is kept for it: each is let go once its blob is on disk, and its first draw
//! loads it from there.
//!
//! As soon as this PC has drawn something, its own lists lead, and what is known
//! comes behind them.
//!
//! With `2` the title is also kept at its menu and behind its loading screen only until
//! these and those this PC has used are made, and not for up to two minutes each for
//! whatever comes next in the title's order. It creates 2,734 compute pipelines and uses
//! some 1,530 of them. They are the slow ones, and all of them came first: of a preparation of
//! 855 s on an RX 9070 XT, 221 went to 1,380 of them before any other was begun. Those not
//! known to be used come last now. The others are made behind play as before, and a draw
//! or dispatch that needs one asks for it ahead.
//!
//! The list is that of clancy-larp (GPL-3.0-or-later), commit b25a8e99: the drawn
//! lists of seven installs merged. Of the 2,735 graphics pipelines and 505 quad mask
//! variants in the list of another project (macko-hustler-amd, commit e06b621,
//! GPL-3.0-or-later) it has 2,625 and 458.

use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

const KEYS: &str = include_str!("../known-drawn.txt");
/// What another four PCs drew and dispatched with besides: 1,247 graphics pipelines and
/// 1,490 compute ones, of which [`KEYS`] has none. Of Mandy (GPL-3.0-or-later),
/// `apps/leonida/drawn-pipelines.txt` at c0cb0a5c8. And 40 more compute ones for which we
/// have a program of our own, so they are used with some setting. Read with [`enough`] alone.
const MORE: &str = include_str!("../known-drawn-more.txt");

/// 0 off, 1 they go first, 2 the title waits for no others besides. Where a new PC is
/// prepared ahead (`super::super::ahead`) it is 2 unless said otherwise, also for a player
/// who starts the title without, or stopped the preparation.
fn asked() -> u8 {
    static ASKED: OnceLock<u8> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = std::env::var("JAXE_KNOWN_DRAWN_FIRST").unwrap_or_default();
        match asked.trim().to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => 1,
            "2" => 2,
            "" if crate::pipeline::ahead::asked() => 2,
            _ => 0,
        }
    })
}

pub(crate) fn on() -> bool {
    asked() != 0
}

/// Whether the menu and the loading screen wait for these alone (`make::kept_for`).
pub(crate) fn enough() -> bool {
    asked() == 2
}

#[cfg(test)]
pub(in crate::pipeline) static IN_PLACE: OnceLock<String> = OnceLock::new();

fn text() -> &'static str {
    #[cfg(test)]
    if let Some(keys) = IN_PLACE.get() {
        return keys;
    }
    KEYS
}

pub(crate) fn listed(key: &str) -> bool {
    static LISTED: OnceLock<HashSet<&'static str>> = OnceLock::new();
    LISTED
        .get_or_init(|| {
            let more = if enough() { MORE } else { "" };
            text().lines().chain(more.lines()).collect()
        })
        .contains(key)
}

/// Whether the pipeline with `key` goes ahead of the others that the title creates:
/// it is known to be drawn, and this PC has drawn none yet.
pub(crate) fn leads(key: &str) -> bool {
    static NEW_HERE: OnceLock<bool> = OnceLock::new();
    on() && *NEW_HERE.get_or_init(|| super::created::drawn().is_empty()) && listed(key)
}

/// A worker took one that leads. `last`: no other is there now. The title creates them
/// in two batches, so the line comes at least twice.
pub(crate) fn taken(last: bool) {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static TAKEN: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicU64 = AtomicU64::new(0);
    let began = BEGAN.get_or_init(Instant::now);
    let taken = TAKEN.fetch_add(1, Relaxed) + 1;
    // (Not for a few between two batches.)
    if last && taken >= SAID.load(Relaxed) + 100 {
        SAID.store(taken, Relaxed);
        tracing::info!(
            taken,
            s = format_args!("{:.1}", began.elapsed().as_secs_f64()),
            menu_held = crate::pipeline::make::holding_input(),
            others_queued = crate::pipeline::make::waiting(),
            in_world = crate::capture::first_world_frame().is_some(),
            "pipelines: those the title is known to draw are made or begun (JAXE_KNOWN_DRAWN_FIRST)"
        );
    }
}

#[cfg(test)]
mod tests;
