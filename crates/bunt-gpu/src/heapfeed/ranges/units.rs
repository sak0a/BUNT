//! `BUNT_FED_HEAP_BYTES=1`: a write into the mapped graphics heap keeps others off the 128 bytes it
//! touches, one or more times, and not off the 64 KiB around them.
//!
//! Whoever announces a range reads it from title memory as it copies. Two threads that announce the
//! same bytes have to do that one after the other, or the older bytes of the first could land behind
//! the newer ones of the second. That is all the locks are for: threads with other bytes need not
//! wait. But the title's threads fill draw records of 92 bytes that lie 768 apart, 85 of them in
//! one stripe of 64 KiB ([`super`]), and a stripe is held until the copy has reached the card's memory.
//!
//! So a bit for each 128 bytes, two lines of memory. A write takes the bits of all it touches,
//! from the lowest up, and holds them until its bytes are out ([`super::store_fence`]). Then:
//!
//! - **Order.** Two ranges that share a byte share a unit, and no two writers hold that at once: the
//!   later one reads title memory after the earlier one has written.
//! - **An end anywhere.** A unit belongs to a range that touches any byte of it, so what lies on
//!   both sides of a unit's, a word's or a page's border is held whole before the first byte is
//!   written.
//! - **No knot.** A writer waits for a unit only while it holds lower ones. So whoever holds the
//!   highest unit waits for none, and it goes on.
//!
//! The bits repeat every 32 MiB. Two writers that far apart may wait for each other for nothing.
//!
//! After Coroq (GPL-3.0-or-later) eb4ff01b, `engine/crates/coroq-gpu/src/memory/fed_heap/direct/units.rs`,
//! which has the bits, their order and what a change by turns needs ([`super::Keeps`]). The code is
//! our own.

use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed, Ordering::SeqCst};
use std::sync::{Condvar, Mutex};

pub(super) const UNIT: usize = 128;
const BITS: usize = u64::BITS as usize;
const WORDS: usize = 4096;
/// Units until they repeat.
pub(super) const ALL: usize = WORDS * BITS;

static TAKEN: [AtomicU64; WORDS] = [const { AtomicU64::new(0) }; WORDS];

/// Where a word lies: those of one page, and of places a power of two apart, on lines of their own, so
/// that threads beside each other write to different ones. (An odd factor gives each word a place.)
fn word(n: usize) -> &'static AtomicU64 {
    &TAKEN[n * 2531 % WORDS]
}

/// The units of `[a, b)`, lowest first, each once: in one piece, or in two where they repeat.
fn units(a: usize, b: usize) -> [Range<usize>; 2] {
    let (first, count) = (a / UNIT % ALL, (b - 1) / UNIT - a / UNIT + 1);
    if count >= ALL {
        [0..ALL, 0..0]
    } else if first + count <= ALL {
        [first..first + count, 0..0]
    } else {
        [0..first + count - ALL, first..ALL]
    }
}

/// `units` as words and the bits in them.
fn bits(units: Range<usize>) -> impl Iterator<Item = (usize, u64)> {
    (units.start / BITS..units.end.div_ceil(BITS)).map(move |n| {
        let from = units.start.max(n * BITS) - n * BITS;
        let to = units.end.min((n + 1) * BITS) - n * BITS;
        (n, u64::MAX >> (BITS - (to - from)) << from)
    })
}

/// The units of a range, until it is dropped.
pub(super) struct Held([Range<usize>; 2]);

/// Takes the units of `[a, b)`. `waited` is run ahead of each wait for another writer.
pub(super) fn hold(a: usize, b: usize, mut waited: impl FnMut()) -> Held {
    let held = units(a, b);
    for (n, bits) in held.iter().cloned().flat_map(bits) {
        take(word(n), bits, &mut waited);
    }
    Held(held)
}

fn take(word: &AtomicU64, mut left: u64, waited: &mut impl FnMut()) {
    let mut now = word.load(Relaxed);
    while left != 0 {
        let busy = now & left;
        // Of those still to be had the ones below the first that is taken.
        let free = left & busy.wrapping_sub(1) & !busy;
        if free == 0 {
            waited();
            now = once_free(word, busy & busy.wrapping_neg());
            continue;
        }
        match word.compare_exchange_weak(now, now | free, SeqCst, Relaxed) {
            Ok(_) => (left, now) = (left & !free, now | free),
            Err(seen) => now = seen,
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for (n, bits) in self.0.iter().cloned().flat_map(bits) {
            word(n).fetch_and(!bits, SeqCst);
        }
        // A sleeper is counted ahead of its last look at the word: seen here, or it sees the bits gone.
        if ASLEEP.load(SeqCst) != 0 {
            drop(BED.lock().unwrap_or_else(|e| e.into_inner()));
            WAKE.notify_all();
        }
    }
}

static ASLEEP: AtomicU32 = AtomicU32::new(0);
static BED: Mutex<()> = Mutex::new(());
static WAKE: Condvar = Condvar::new();

/// Waits until `unit` of `word` is free, and gives the word as it was then. A copy is over in less than
/// a microsecond, unless its thread lost the processor.
#[cold]
fn once_free(word: &AtomicU64, unit: u64) -> u64 {
    for tries in 0..528 {
        let now = word.load(Relaxed);
        if now & unit == 0 {
            return now;
        }
        if tries < 512 {
            std::hint::spin_loop();
        } else {
            std::thread::yield_now();
        }
    }
    ASLEEP.fetch_add(1, SeqCst);
    let mut bed = BED.lock().unwrap_or_else(|e| e.into_inner());
    let now = loop {
        let now = word.load(SeqCst);
        if now & unit == 0 {
            break now;
        }
        bed = WAKE.wait(bed).unwrap_or_else(|e| e.into_inner());
    };
    drop(bed);
    ASLEEP.fetch_sub(1, SeqCst);
    now
}

/// Units taken now, by anybody.
#[cfg(test)]
pub(super) fn taken() -> u32 {
    TAKEN.iter().map(|word| word.load(SeqCst).count_ones()).sum::<u32>() + ASLEEP.load(SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_has_every_unit_it_touches_once_from_the_lowest_up() {
        const REPEATS: usize = ALL * UNIT;
        for (a, b) in [
            (0, 1),
            (UNIT - 1, UNIT),
            // An entry across two units, two words, two pages of 64 KiB, and the place where they repeat.
            (UNIT - 1, UNIT + 1),
            (64 * UNIT - 92, 64 * UNIT + 1),
            (0x1_0000 - 46, 0x1_0000 + 46),
            (REPEATS - 46, REPEATS + 46),
            (5 * REPEATS - 3 * UNIT, 5 * REPEATS + 70 * UNIT + 1),
            (0, 64 * UNIT),
            (64 * UNIT, 129 * UNIT),
            // Almost all of them, from the middle of a word round into the same word; all; more.
            (3 * UNIT, 3 * UNIT + REPEATS - UNIT),
            (3 * UNIT, 3 * UNIT + REPEATS),
            (3 * UNIT + 1, 3 * UNIT + REPEATS + 1),
            (9, 9 + 3 * REPEATS),
        ] {
            let taken: Vec<usize> = units(a, b)
                .into_iter()
                .flat_map(bits)
                .flat_map(|(n, bits)| (0..BITS).filter(move |i| bits >> i & 1 != 0).map(move |i| n * BITS + i))
                .collect();
            let touched: std::collections::BTreeSet<_> = (a / UNIT..=(b - 1) / UNIT).map(|u| u % ALL).collect();
            assert!(taken.iter().eq(&touched), "{a:#x}..{b:#x}: {} for {}", taken.len(), touched.len());
        }
    }

    #[test]
    fn neighbours_count_on_lines_of_their_own() {
        let place = |n: usize| std::ptr::from_ref(word(n % WORDS)) as usize;
        let places: std::collections::BTreeSet<_> = (0..WORDS).map(place).collect();
        assert_eq!(places.len(), WORDS);
        for apart in (1..64).chain((6..12).map(|n| 1 << n)) {
            assert!((0..WORDS).all(|n| place(n).abs_diff(place(n + apart)) >= 64), "{apart}");
        }
    }
}
