//! How large the heaps of upload memory are, and how long an empty one stays.
//!
//! A new heap of upload memory is memory that Windows commits and clears inside `CreateHeap`, and
//! what holds the thread that makes it can hold everybody. On the owner's PC one of 128 MiB took
//! 59 to 69 ms on a thread nobody waits for, and beside each stood a frame of 64 to 83 ms. We had
//! given such a heap back seconds before, for it had been empty for a minute
//! (`docs/frame-lab.md`, "Heaps of upload memory", has the laps). So:
//!
//! - They are of 32 MiB, each made in 17 to 25 ms there. The largest buffer cut from one
//!   ([`MOST`]) fits exactly, so no buffer lies anywhere else than it did, and no copy is split.
//!   As many MiB as before stay empty beside each other ([`spares`]): the textures' uploads take
//!   and give 32 MiB at a time, and with one small spare each of those would make a heap.
//!   `JAXE_UPLOAD_HEAP_MB=128` (or 64) is the size before.
//! - An empty one stays for the run, for up to 128 MiB of the PC's memory. A PC on which the
//!   memory saver is on ([`crate::memory_saver`]: by itself up to 24 GiB) gives it back as before.
//!   `JAXE_UPLOAD_SPARE_S=60` gives it back after so many seconds on any.
//!
//! They give way where the PC's memory is short, as before: the times for less than 4 GiB free or
//! little commit left hold ([`super::ram_spare_ms`]), and what is empty goes when a creation was
//! refused. A card with memory of its own that runs short does not take them
//! ([`stay_beside_a_card`]): they are none of its memory. One of 8 GB can stay at its target for
//! long, and took every empty one each 2 s.
//!
//! Coroq (GPL-3.0-or-later, `engine/crates/coroq-gpu/src/memory`, 49ac3bca, 325da95e and b1b49fa2)
//! named the making of such a heap in its longest frames first, and makes smaller ones in play.

use super::{HEAP, MOST};
use std::sync::OnceLock;

/// The size of a new heap.
pub(super) fn heap() -> u64 {
    static SIZE: OnceLock<u64> = OnceLock::new();
    *SIZE.get_or_init(|| {
        let size = heap_of(std::env::var("JAXE_UPLOAD_HEAP_MB").ok().as_deref());
        tracing::info!(
            mib = size >> 20,
            kept_empty = spares_of(size),
            stay_s = stay_ms().map(|ms| ms / 1000),
            "heaps: those for uploads (JAXE_UPLOAD_HEAP_MB, 32, 64 or 128; JAXE_UPLOAD_SPARE_S, 0 for the run; no \
             stay_s: the memory saver's time)"
        );
        size
    })
}

fn heap_of(value: Option<&str>) -> u64 {
    match value.map(str::trim) {
        Some("128") => HEAP,
        Some("64") => 2 * MOST,
        _ => MOST,
    }
}

/// How many empty ones stay beside each other: as many bytes as one of the largest size.
pub(super) fn spares() -> usize {
    spares_of(heap())
}

fn spares_of(size: u64) -> usize {
    (HEAP / size) as usize
}

/// How long an empty one stays with enough memory, in ms, 0 for the run; none: as the other heaps
/// of the PC's memory.
fn stay_ms() -> Option<u64> {
    static ASKED: OnceLock<Option<u64>> = OnceLock::new();
    let asked = ASKED.get_or_init(|| asked_of(std::env::var("JAXE_UPLOAD_SPARE_S").ok().as_deref()));
    stay_of(*asked, crate::memory_saver::enabled())
}

fn asked_of(value: Option<&str>) -> Option<u64> {
    let seconds: u64 = value?.trim().parse().ok()?;
    seconds.checked_mul(1000)
}

fn stay_of(asked: Option<u64>, saver: bool) -> Option<u64> {
    asked.or((!saver).then_some(0))
}

/// How long an empty one stays now, `None` for as long as there is memory. `ram_ms`: what the
/// others have now, `normal_ms`: what they have with enough memory.
pub(super) fn idle_ms(ram_ms: u64, normal_ms: u64) -> Option<u64> {
    idle_for(stay_ms(), ram_ms, normal_ms)
}

fn idle_for(stay: Option<u64>, ram_ms: u64, normal_ms: u64) -> Option<u64> {
    match stay {
        Some(stay) if ram_ms >= normal_ms => (stay != 0).then_some(stay),
        _ => Some(ram_ms),
    }
}

/// Whether they stay where a card with memory of its own runs short. Not where the switches ask
/// for the heaps as they were, of 128 MiB and given back after a time: its sweep took those too.
pub(super) fn stay_beside_a_card() -> bool {
    stay_beside_a_card_of(heap(), stay_ms())
}

fn stay_beside_a_card_of(size: u64, stay: Option<u64>) -> bool {
    size != HEAP || stay == Some(0)
}

#[cfg(test)]
mod tests;
