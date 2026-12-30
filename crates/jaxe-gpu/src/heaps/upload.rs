//! How large the heaps of upload memory are, and how long an empty one stays.
//!
//! A new heap of upload memory is memory that Windows commits and clears inside `CreateHeap`. On
//! the owner's PC one of 128 MiB took 59 to 69 ms on a thread of the layer's own, and nobody
//! waited for it, yet in the same moment another heap of a few KiB took 58 ms, everything in
//! flight landed and a frame took 73. Coroq (GPL-3.0-or-later, `engine/crates/coroq-gpu/src/memory`,
//! 49ac3bca, 325da95e and b1b49fa2) names the making of such a heap in its longest frames, of 66 to
//! 152 ms, and makes smaller ones in play. It has not measured that, and here it is a guess too.
//! So there are two switches to find out, both as before unless set:
//!
//! - `JAXE_UPLOAD_HEAP_MB=32` or `64` (128): the size of a new one. The largest buffer cut from one
//!   ([`MOST`]) fits the smallest exactly. As many MiB as before stay empty beside each other
//!   ([`spares`]): the textures' uploads take and give 32 MiB at a time, and with one small spare
//!   each of those would make a heap.
//! - `JAXE_UPLOAD_SPARE_S` (60): the seconds after which an empty one goes back, 0 for never. Then
//!   the next street needs no new one, for up to 128 MiB of the PC's memory.
//!
//! Both give way where memory is short, as before: the times for a PC with less than 4 GiB free
//! hold, and what is empty goes when the card is past its budget or a creation was refused.

use super::{HEAP, MOST};
use std::sync::OnceLock;

/// The size of a new heap.
pub(super) fn heap() -> u64 {
    static SIZE: OnceLock<u64> = OnceLock::new();
    *SIZE.get_or_init(|| {
        let raw = std::env::var("JAXE_UPLOAD_HEAP_MB").ok();
        let size = heap_of(raw.as_deref());
        if raw.is_some() {
            tracing::info!(
                mib = size >> 20,
                kept_empty = spares_of(size),
                "heaps: the size of those for uploads (JAXE_UPLOAD_HEAP_MB, 32, 64 or 128)"
            );
        }
        size
    })
}

fn heap_of(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        Some("32") => MOST,
        Some("64") => 2 * MOST,
        _ => HEAP,
    }
}

/// How many empty ones stay beside each other: as many bytes as one of the usual size.
pub(super) fn spares() -> usize {
    spares_of(heap())
}

fn spares_of(size: u64) -> usize {
    (HEAP / size) as usize
}

/// `JAXE_UPLOAD_SPARE_S`, in ms; none: as the other heaps of the PC's memory.
fn asked_ms() -> Option<u64> {
    static ASKED: OnceLock<Option<u64>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = asked_of(std::env::var("JAXE_UPLOAD_SPARE_S").ok().as_deref());
        if let Some(ms) = asked {
            tracing::info!(
                seconds = ms / 1000,
                "heaps: how long an empty one for uploads stays (JAXE_UPLOAD_SPARE_S, 0: for the run)"
            );
        }
        asked
    })
}

fn asked_of(value: Option<&str>) -> Option<u64> {
    let seconds: u64 = value?.trim().parse().ok()?;
    seconds.checked_mul(1000)
}

/// How long an empty one stays, `None` for as long as there is memory. `ram_ms`: what the others
/// have now, `normal_ms`: what they have with enough memory.
pub(super) fn idle_ms(ram_ms: u64, normal_ms: u64) -> Option<u64> {
    idle_for(asked_ms(), ram_ms, normal_ms)
}

fn idle_for(asked: Option<u64>, ram_ms: u64, normal_ms: u64) -> Option<u64> {
    match asked {
        Some(asked) if ram_ms >= normal_ms => (asked != 0).then_some(asked),
        _ => Some(ram_ms),
    }
}

/// Whether the sweep of a card that runs short, which lets go what has been empty for `idle_ms`,
/// takes them too. They are no memory of the card's: with a time asked for they go only where
/// nothing is to be spared.
pub(super) fn gives_way(idle_ms: u64) -> bool {
    gives_way_for(asked_ms(), idle_ms)
}

fn gives_way_for(asked: Option<u64>, idle_ms: u64) -> bool {
    asked.is_none() || idle_ms == 0
}

#[cfg(test)]
mod tests;
