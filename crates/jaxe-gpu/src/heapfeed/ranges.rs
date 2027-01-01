//! CPU-owned pieces of the graphics heap and synchronization for mapped writes.

use std::cell::Cell;
use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use super::{EVENTS, Event};
use crate::turns::{Feature, named};

mod units;
#[cfg(test)]
mod writers;

/// `[from, to)` without the ranges in `skip` (sorted and apart), in order.
/// The final empty exclusion emits any trailing piece. Direct writes can
/// consume each piece while still holding the ownership read lock.
pub(super) fn outside(
    from: usize,
    to: usize,
    skip: &[(usize, usize)],
) -> impl Iterator<Item = (usize, usize)> {
    let mut at = from;
    skip.iter()
        .copied()
        .chain(std::iter::once((to, to)))
        .filter_map(move |(a, b)| {
            let start = at;
            at = at.max(b);
            let end = a.min(to);
            (start < end).then_some((start, end))
        })
}

/// Striped locks over 64 KiB heap segments, acquired in ascending order so
/// concurrent overlapping announcements never interleave. ([`units`] does
/// that by the bytes.)
const STRIPE_COUNT: usize = 256;
const STRIPE_SHIFT: u32 = 16;
static STRIPES: [Mutex<()>; STRIPE_COUNT] = [const { Mutex::new(()) }; STRIPE_COUNT];

fn stripes(a: usize, b: usize) -> [u64; STRIPE_COUNT / 64] {
    let (first, last) = (a >> STRIPE_SHIFT, (b - 1) >> STRIPE_SHIFT);
    if last - first + 1 >= STRIPE_COUNT {
        return [!0; STRIPE_COUNT / 64];
    }
    let mut set = [0u64; STRIPE_COUNT / 64];
    for g in first..=last {
        let i = g % STRIPE_COUNT;
        set[i / 64] |= 1 << (i % 64);
    }
    set
}

fn stripe_order(set: [u64; STRIPE_COUNT / 64]) -> impl Iterator<Item = usize> {
    set.into_iter().enumerate().flat_map(|(w, mut bits)| {
        std::iter::from_fn(move || {
            (bits != 0).then(|| {
                let i = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                w * 64 + i
            })
        })
    })
}

/// Flushes write-combined CPU stores before releasing stripe locks so later
/// writers and subsequent GPU submissions see complete bytes in order.
#[inline]
pub(crate) fn store_fence() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: SSE2 is guaranteed on x86-64.
    unsafe {
        std::arch::x86_64::_mm_sfence();
    }
    #[cfg(not(target_arch = "x86_64"))]
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

/// `JAXE_FED_HEAP_BYTES`: whether the next write keeps others off its bytes alone ([`units`]).
pub(crate) fn by_bytes() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let usual = crate::perf_flags::trial(&ON, "JAXE_FED_HEAP_BYTES");
    crate::turns::on(Feature::FedHeapBytes, usual)
}

/// What a write holds from its first byte until its last is out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Keeps {
    /// The stripes it touches.
    Stripes,
    /// The 128 bytes it touches ([`units`]).
    Units,
    /// Both, the stripes first. Where the feature goes by turns this is the turn without it: a write
    /// of the turn before may still be under way, and only what both hold keeps them apart.
    Both,
}

impl Keeps {
    fn now() -> Keeps {
        match (by_bytes(), named(Feature::FedHeapBytes)) {
            (true, _) => Keeps::Units,
            (false, true) => Keeps::Both,
            (false, false) => Keeps::Stripes,
        }
    }
}

/// Whether the next write holds its bytes, for the test of the turns.
#[cfg(test)]
pub(crate) fn holds_bytes() -> bool {
    Keeps::now() != Keeps::Stripes
}

/// `JAXE_FED_HEAP_PIECES`: whether the next write, if it is a long one ([`LONG_FROM`]), holds one piece of its range
/// after the other ([`pieces`]). (Shorter ones stay whole: a copy of 64 KiB and more goes by wide stores, which its
/// halves would not.)
pub(crate) fn by_pieces() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let usual = crate::perf_flags::trial(&ON, "JAXE_FED_HEAP_PIECES");
    crate::turns::on(Feature::FedHeapPieces, usual)
}

/// What a write of `[a, b)` holds and writes at a time: all of it, or with `apart` what lies in one stripe.
///
/// Once a frame the title writes 11.5 MiB back in one call, its lasting data ([`super::lasting`]). Held as one that
/// is 184 of the 256 stripes, which any other write in the heap may need, until the last byte has gone over the bus.
///
/// Nobody needs the whole. The locks are there so that the newer bytes of a place are not followed by older ones, and
/// that is a matter of each byte alone: who announces a byte reads it, and every later copy reads it later, under the
/// same lock. So a range may go in any pieces, if each is read, written and out ([`store_fence`]) in one hold. What
/// was announced is on the card when the call returns, as before.
fn pieces(a: usize, b: usize, apart: bool) -> impl Iterator<Item = Range<usize>> {
    let mut at = a;
    std::iter::from_fn(move || {
        let end = if apart { b.min(((at >> STRIPE_SHIFT) + 1) << STRIPE_SHIFT) } else { b };
        (at < b).then(|| std::mem::replace(&mut at, end)..end)
    })
}

/// Writes `[a, b)` of the heap, which is mapped from `base` on. `write` has to take a piece's bytes from title memory,
/// not before it is called, and put them where the second says. `event`: for the counts.
pub(super) fn direct_write(base: usize, a: usize, b: usize, event: Event, write: impl FnMut(Range<usize>, *mut u8)) {
    let apart = b - a >= LONG_FROM && by_pieces();
    write_in(Keeps::now(), apart, base, a, b, event, write);
}

fn write_in(
    keeps: Keeps,
    apart: bool,
    base: usize,
    a: usize,
    b: usize,
    event: Event,
    mut write: impl FnMut(Range<usize>, *mut u8),
) {
    let long = Long::begin(b - a);
    let mut waits = Waits { own: u32::from(long.is_some()), ..Waits::default() };
    for piece in pieces(a, b, apart) {
        write_holding(keeps, base, piece.start, piece.end, &mut waits, |dst| write(piece, dst));
    }
    waits.tell(event);
}

fn write_holding(keeps: Keeps, base: usize, a: usize, b: usize, waits: &mut Waits, write: impl FnOnce(*mut u8)) {
    // Set by the first wait for another writer.
    let mut since = None;
    let mut wait = || {
        since.get_or_insert_with(|| (Instant::now(), LONG.load(Relaxed)));
    };
    let _stripes = (keeps != Keeps::Units).then(|| hold_stripes(a, b, &mut wait));
    let _units = (keeps != Keeps::Stripes).then(|| units::hold(a, b, &mut wait));
    if let Some((since, long)) = since {
        waits.add(since, long);
    }
    let timed = (b - a <= SMALL && turn_of_this_one()).then(Instant::now);
    write((base + a) as *mut u8);
    store_fence();
    if let Some(began) = timed {
        HOLDS[0].fetch_add(1, Relaxed);
        HOLDS[1].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    }
}

/// Bytes of a write that is small: a record. One in so many of a thread's is timed.
const SMALL: usize = 256;
const ONE_IN: u32 = 64;
/// Of those since the last line: how many, and how long their bytes took from title memory until they were out, which
/// is what others wait for. It is the same with whatever lock. Nanoseconds.
static HOLDS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn turn_of_this_one() -> bool {
    thread_local!(static SMALL_ONES: Cell<u32> = const { Cell::new(0) });
    let n = SMALL_ONES.get().wrapping_add(1);
    SMALL_ONES.set(n);
    n % ONE_IN == 0
}

/// (Held, no more.)
#[allow(dead_code)]
enum Stripes {
    One(MutexGuard<'static, ()>),
    More(Vec<MutexGuard<'static, ()>>),
}

fn hold_stripes(a: usize, b: usize, wait: &mut impl FnMut()) -> Stripes {
    let mut lock = |i: usize| {
        STRIPES[i].try_lock().unwrap_or_else(|e| match e {
            std::sync::TryLockError::Poisoned(e) => e.into_inner(),
            std::sync::TryLockError::WouldBlock => {
                wait();
                STRIPES[i].lock().unwrap_or_else(|e| e.into_inner())
            }
        })
    };
    // Small draw records usually fit one stripe. Compare segment numbers
    // before wrapping them, since a large range can wrap back to its start.
    let first = a >> STRIPE_SHIFT;
    if first == (b - 1) >> STRIPE_SHIFT {
        return Stripes::One(lock(first % STRIPE_COUNT));
    }

    let set = stripes(a, b);
    let mut guards = Vec::with_capacity(set.iter().map(|w| w.count_ones() as usize).sum());
    guards.extend(stripe_order(set).map(lock));
    Stripes::More(guards)
}

/// Writes that waited for another writer since the last line: how many, their time, the longest single wait, and the
/// time of those that began while a [`Long`] write was under way. Nanoseconds.
static WAITED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// How many of them and their time by who waited, which are the title's update thread, its render thread and all
/// others, and by what was announced ([`Event`]). Only what the first two wait for can lengthen a frame by itself.
static BY_THREAD: [[AtomicU64; 2]; 3] = [const { [const { AtomicU64::new(0) }; 2] }; 3];
static BY_EVENT: [[AtomicU64; 2]; EVENTS] = [const { [const { AtomicU64::new(0) }; 2] }; EVENTS];

/// What one write waited.
#[derive(Default)]
struct Waits {
    /// It is a [`Long`] one itself: 1.
    own: u32,
    any: bool,
    ns: u64,
    longest: u64,
    beside: u64,
}

impl Waits {
    /// A wait that began at `since`, with `long` of the [`Long`] writes under way, is over.
    #[cold]
    fn add(&mut self, since: Instant, long: u32) {
        let ns = since.elapsed().as_nanos() as u64;
        self.any = true;
        self.ns += ns;
        self.longest = self.longest.max(ns);
        self.beside += if long > self.own { ns } else { 0 };
    }

    fn tell(self, event: Event) {
        if self.any {
            // SAFETY: a plain query.
            let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
            // (The first two roles are the update and the render thread.)
            let who = crate::freeze::role_of(me).unwrap_or(2).min(2);
            for [n, ns] in [&BY_THREAD[who], &BY_EVENT[event as usize]] {
                n.fetch_add(1, Relaxed);
                ns.fetch_add(self.ns, Relaxed);
            }
            WAITED[0].fetch_add(1, Relaxed);
            WAITED[1].fetch_add(self.ns, Relaxed);
            WAITED[2].fetch_max(self.longest, Relaxed);
            WAITED[3].fetch_add(self.beside, Relaxed);
        }
    }
}

/// Bytes of a write that is long: no record, no page of constants, but a region written back.
const LONG_FROM: usize = 4 << STRIPE_SHIFT;
/// Such writes under way.
static LONG: AtomicU32 = AtomicU32::new(0);
/// And since the last line: how many, their bytes, their time and the longest. Nanoseconds.
static LONGS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A long write, from its first look for a lock until all of it is out.
struct Long(Instant, usize);

impl Long {
    fn begin(len: usize) -> Option<Long> {
        (len >= LONG_FROM).then(|| {
            LONG.fetch_add(1, Relaxed);
            Long(Instant::now(), len)
        })
    }
}

impl Drop for Long {
    fn drop(&mut self) {
        LONG.fetch_sub(1, Relaxed);
        let ns = self.0.elapsed().as_nanos() as u64;
        LONGS[0].fetch_add(1, Relaxed);
        LONGS[1].fetch_add(self.1 as u64, Relaxed);
        LONGS[2].fetch_add(ns, Relaxed);
        LONGS[3].fetch_max(ns, Relaxed);
    }
}

/// What the flips waited for writes under way since the last line, and the longest of them. Nanoseconds.
static FLIPS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A flip has told which ranges the card alone writes ([`super::cards_own`]), which took so long.
pub(super) fn flip_waited(time: std::time::Duration) {
    let ns = time.as_nanos() as u64;
    FLIPS[0].fetch_add(ns, Relaxed);
    FLIPS[1].fetch_max(ns, Relaxed);
}

/// Called once a second: says every five what the writers' waits for each other cost per frame, all
/// threads together, and how long the long ones last. In every build and with the switches off: it is what they can win.
pub(super) fn line(frames: f64) {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    let frames = frames as u64 + FRAMES.fetch_add(frames as u64, Relaxed);
    if !crate::work::fifth(&CALLS) {
        return;
    }
    FRAMES.store(0, Relaxed);
    let frames = frames.max(1) as f64;
    let [writes, ns, longest, beside] = WAITED.each_ref().map(|n| n.swap(0, Relaxed) as f64);
    let [long, bytes, took, slowest] = LONGS.each_ref().map(|n| n.swap(0, Relaxed) as f64);
    let [flips, flip] = FLIPS.each_ref().map(|n| n.swap(0, Relaxed) as f64);
    if writes > 0.0 || long > 0.0 {
        tracing::info!(
            "writes into the title's graphics heap that waited for another writer (JAXE_FED_HEAP_BYTES, JAXE_FED_HEAP_PIECES), \
             per frame: {:.1}, {:.3} ms over all threads, {:.3} of it beside a write of {} KiB or more; the longest {:.3} ms. \
             Writes of that size: {:.1}, {:.0} KiB in {:.3} ms; the longest {:.3} ms. Flips that waited for writes \
             (JAXE_FED_SAME_CARDS): {:.3} ms; the longest {:.3} ms",
            writes / frames,
            ns / 1e6 / frames,
            beside / 1e6 / frames,
            LONG_FROM >> 10,
            longest / 1e6,
            long / frames,
            bytes / 1024.0 / frames,
            took / 1e6 / frames,
            slowest / 1e6,
            flips / 1e6 / frames,
            flip / 1e6
        );
    }
    who_line(frames);
}

/// The same waits by who and for what, and how long a small write lasts.
fn who_line(frames: f64) {
    let each = |c: &[AtomicU64; 2]| {
        let [n, ns] = c.each_ref().map(|n| n.swap(0, Relaxed) as f64);
        format!("{:.1} ({:.3} ms)", n / frames, ns / 1e6 / frames)
    };
    let [update, render, others] = BY_THREAD.each_ref().map(each);
    let events = BY_EVENT.each_ref().map(each);
    let of = |event: Event| events[event as usize].as_str();
    let [timed, ns] = HOLDS.each_ref().map(|n| n.swap(0, Relaxed) as f64);
    if timed > 0.0 {
        tracing::info!(
            "who waited there, per frame: the title's update thread {update}, its render thread {render}, all others {others}. \
             With a draw record or a write-back {}, a record of the pool {}, pages of constants {}, {} and {}, materials {}, \
             instance lists {}, the flip {}, ours {}. Some {:.0} writes of {SMALL} bytes or less, {:.0} ns each from title \
             memory until it is out (one in {ONE_IN} timed)",
            of(Event::WriteBack),
            of(Event::RecordPool),
            of(Event::TransientKick),
            of(Event::TransientRetired),
            of(Event::TransientRelease),
            of(Event::Material),
            of(Event::InstanceLists),
            of(Event::Flip),
            of(Event::Layer),
            timed * f64::from(ONE_IN) / frames,
            ns / timed
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Over all its frames and not the last second's, and no more often than the other totals.
    #[test]
    fn waits_are_said_every_five_seconds() {
        if crate::host::test_card::apart() {
            return;
        }
        let said = crate::shortcuts::tests::said(|| {
            for _ in 0..11 {
                let mut waits = Waits::default();
                waits.add(Instant::now() - std::time::Duration::from_millis(2), 1);
                waits.tell(Event::WriteBack);
                line(4.0);
            }
        });
        let per_frame = |lines: &str| said.iter().filter(|s| s.contains(lines)).count();
        assert_eq!(said.len(), 3, "{said:?}");
        // One wait in the first four frames, then five in twenty: the same per frame.
        assert_eq!(per_frame("per frame: 0.2, "), 3, "{said:?}");
    }

    #[test]
    fn only_cpu_owned_bytes_are_written_once_in_address_order() {
        // Include adjacent exclusions, empty ranges and both clipped ends.
        for mask in 0..256 {
            let skip: Vec<_> = (0..8)
                .filter(|&i| mask & (1 << i) != 0)
                .map(|i| (i, i + 1))
                .collect();
            for from in 0..=8 {
                for to in from..=8 {
                    let mut expected = (from..to).filter(|&i| mask & (1 << i) == 0);
                    for (a, b) in outside(from, to, &skip) {
                        assert!(a < b);
                        for i in a..b {
                            assert_eq!(expected.next(), Some(i));
                        }
                    }
                    assert_eq!(expected.next(), None);
                }
            }
        }
        let near_end = usize::MAX - 16;
        assert_eq!(
            outside(near_end, usize::MAX, &[(near_end + 1, usize::MAX - 1)]).collect::<Vec<_>>(),
            [(near_end, near_end + 1), (usize::MAX - 1, usize::MAX)]
        );
    }

    #[test]
    fn mapped_writes_hold_every_touched_stripe_through_the_callback() {
        const PAGE: usize = 1 << STRIPE_SHIFT;
        const WRAP: usize = PAGE * STRIPE_COUNT;
        for (start, end) in [
            (0, 48),
            (PAGE - 92, PAGE),
            (PAGE - 91, PAGE + 1),
            (WRAP - 1, WRAP + 1),
            (WRAP + 3 * PAGE, WRAP + 3 * PAGE + 1),
            (PAGE, PAGE + WRAP + 1),
        ] {
            let mut calls = 0;
            direct_write(17, start, end, Event::WriteBack, |_, dst| {
                assert_eq!(dst as usize, 17 + start);
                calls += 1;
                // Check from another thread to avoid relying on recursive mutex behavior.
                std::thread::scope(|scope| {
                    scope.spawn(|| {
                        for i in start / PAGE..=(end - 1) / PAGE {
                            assert!(matches!(
                                STRIPES[i % STRIPE_COUNT].try_lock(),
                                Err(std::sync::TryLockError::WouldBlock)
                            ));
                        }
                    });
                });
            });
            assert_eq!(calls, 1);
        }
    }
}
