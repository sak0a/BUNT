//! The title's copies of single view descriptors, and what they cost.
//!
//! The passes of a frame share tables of views, and the title fills each of them anew every frame: record by
//! record, with a device call of its own for every one (`CopyDescriptorsSimple` with a count of one, from
//! title+0x4fd29e0). That are 62 tables and some 4,500 records by the count of tequila's 2e7bb2b6
//! (GPL-3.0-or-later), whose idea it is to spare it. No code was taken. Here such a call writes the record, takes
//! the one lock over the slots of its heap ([`super::host::HostHeap`]), as a rule finds the slot made of that very
//! record, and gives the lock back. The threads that record the other passes take the same lock.
//!
//! **The count** (with `JAXE_RECORD_TIMES=1`, [`count`]). Each thread keeps its own numbers, which the caller reads
//! before and after a phase ([`so_far`]). A call takes some tens of nanoseconds, and to time it or to note it in a
//! thread's numbers takes as long again. So one call in [`EACH`] is timed, and another one in as many is looked at
//! before it is made: whether the record was there already, and the slot made of it. Which ones goes by the slot and
//! the frame ([`part`]), so all others pay for a multiplication and the number of calls is told by those. Waits for a
//! lock are counted and timed one and all: an extra question is asked only of a lock that is taken, and the clock is
//! read only by a thread that waits anyway.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::Instant;

use super::host::By;
use super::{VIEW_TAG, entry_lives, read_record_once, shader_slot};

/// One call in so many is timed.
pub const EACH: u64 = 16;

const TIMED: usize = 0;
const TICKS: usize = 1;
const LOOKED: usize = 2;
const SHOWN: usize = 3;
const LEFT: usize = 4;
/// Waits and their ticks, by [`Lock`] and [`Who`].
const WAITS: usize = 5;
const FIELDS: usize = WAITS + 2 * 2 * 3;

/// A lock many threads want.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lock {
    /// Over the slots of a host heap.
    Slots,
    /// Over the table of views.
    Views,
}

/// Who waits for it: a copy of the title's, a bind, or anybody else (views made, events of textures, the
/// submission).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Who {
    Copies,
    Draws,
    Others,
}

impl From<By> for Who {
    #[inline]
    fn from(by: By) -> Who {
        match by {
            By::Copied => Who::Copies,
            By::Draw | By::HeapPass => Who::Draws,
            By::Write | By::Drain => Who::Others,
        }
    }
}

const fn wait(lock: Lock, who: Who) -> usize {
    WAITS + 2 * (3 * lock as usize + who as usize)
}

/// What was counted, of a thread or of all.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Copies([u64; FIELDS]);

impl std::ops::Sub for Copies {
    type Output = Copies;
    fn sub(self, before: Copies) -> Copies {
        Copies(std::array::from_fn(|i| self.0[i].wrapping_sub(before.0[i])))
    }
}

impl std::ops::AddAssign for Copies {
    fn add_assign(&mut self, more: Copies) {
        for (sum, more) in self.0.iter_mut().zip(more.0) {
            *sum = sum.wrapping_add(more);
        }
    }
}

impl Copies {
    /// By those timed and those looked at.
    pub fn calls(&self) -> u64 {
        (self.0[TIMED] + self.0[LOOKED]) * EACH / 2
    }

    /// The microseconds of all calls, by those timed. The clock's own time is taken off.
    pub fn us(&self) -> f64 {
        let ticks = self.0[TICKS].saturating_sub(self.0[TIMED] * clock().own) as f64;
        ticks / per_us() * self.calls() as f64 / (self.0[TIMED] as f64).max(1.0)
    }

    /// Of a hundred calls looked at, those that found the record and a slot made of it, and those that found the
    /// record and a slot that waits for a bind (a buffer's) or for its texture.
    pub fn there(&self) -> [f64; 2] {
        [SHOWN, LEFT].map(|i| self.0[i] as f64 * 100.0 / (self.0[LOOKED] as f64).max(1.0))
    }

    /// How often `who` waited for `lock`, and the microseconds.
    pub fn waited(&self, lock: Lock, who: Who) -> (u64, f64) {
        let i = wait(lock, who);
        (self.0[i], self.0[i + 1] as f64 / per_us())
    }

    /// The numbers of a test: so many calls, each of so many microseconds, and waits of copies for the slots.
    pub fn of(calls: u64, each_us: f64, waits: u64, waited_us: f64) -> Copies {
        let mut of = Copies::default();
        let part = calls / EACH;
        (of.0[TIMED], of.0[LOOKED], of.0[SHOWN]) = (part, part, part);
        of.0[TICKS] = ((each_us * per_us()) as u64 + clock().own) * part;
        let at = wait(Lock::Slots, Who::Copies);
        (of.0[at], of.0[at + 1]) = (waits, (waited_us * per_us()) as u64);
        of
    }
}

/// A thread's own numbers.
struct Here {
    so_far: [Cell<u64>; FIELDS],
    /// What of the calls is in [`ALL`] yet.
    told: [Cell<u64>; WAITS],
}

impl Here {
    #[inline]
    fn add(&self, i: usize, more: u64) -> u64 {
        let n = self.so_far[i].get().wrapping_add(more);
        self.so_far[i].set(n);
        n
    }
}

thread_local! {
    static HERE: Here = const {
        Here { so_far: [const { Cell::new(0) }; FIELDS], told: [const { Cell::new(0) }; WAITS] }
    };
}

static COUNTS: AtomicBool = AtomicBool::new(false);
/// Of all threads, each up to [`TELLS`] calls behind of those timed or looked at.
static ALL: [AtomicU64; FIELDS] = [const { AtomicU64::new(0) }; FIELDS];
const TELLS: u64 = 8;

/// The time stamp counter: a few nanoseconds to read, where Windows' clock takes some twenty.
#[inline]
fn ticks() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a plain instruction.
    return unsafe { std::arch::x86_64::_rdtsc() };
    #[cfg(not(target_arch = "x86_64"))]
    0
}

struct Clock {
    since: Instant,
    ticks: u64,
    /// What a reading of nothing shows.
    own: u64,
}

fn clock() -> &'static Clock {
    static CLOCK: OnceLock<Clock> = OnceLock::new();
    CLOCK.get_or_init(|| {
        let own = (0..1000).map(|_| {
            let before = ticks();
            ticks().wrapping_sub(before)
        });
        let own = own.min().unwrap_or(0);
        Clock { since: Instant::now(), ticks: ticks(), own }
    })
}

/// Ticks to a microsecond, over the time since [`count`].
fn per_us() -> f64 {
    let clock = clock();
    // (A test asks at once.)
    while clock.since.elapsed().as_micros() < 200 {
        std::hint::spin_loop();
    }
    let (ticks, us) = (ticks().wrapping_sub(clock.ticks), clock.since.elapsed().as_nanos() as f64 / 1e3);
    (ticks as f64 / us).max(1.0)
}

/// From now on the title's copies and the waits for the locks are counted.
pub fn count() {
    clock();
    COUNTS.store(true, Relaxed);
}

#[inline]
pub(super) fn counts() -> bool {
    COUNTS.load(Relaxed)
}

/// What this thread has counted.
pub fn so_far() -> Copies {
    if !counts() {
        return Copies::default();
    }
    HERE.with(|h| Copies(std::array::from_fn(|i| h.so_far[i].get())))
}

/// What all threads have counted.
pub fn all() -> Copies {
    Copies(std::array::from_fn(|i| ALL[i].load(Relaxed)))
}

/// What a copy into the slot at `dst` is for in `frame`: 0 to be timed, 8 to be looked at. The title fills the same
/// tables in the same order every frame, so these go round all slots, evenly within a frame and from one to the next.
#[inline]
fn part(dst: u64, frame: u64) -> u64 {
    let slot = (dst >> 5).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    slot.wrapping_add(frame.wrapping_mul(0xD1B5_4A32_D192_ED03)) >> (u64::BITS - EACH.trailing_zeros())
}

/// The title's copy of the record at `src` into the slot at `dst`, which `copy` makes, counted.
#[inline]
pub(super) fn counted(dst: u64, src: u64, copy: impl FnOnce()) {
    match part(dst, crate::frame::current()) {
        0 => timed(copy),
        8 => looked_at(dst, src, copy),
        _ => copy(),
    }
}

#[cold]
fn timed(copy: impl FnOnce()) {
    let before = ticks();
    copy();
    let took = ticks().wrapping_sub(before);
    note([(TIMED, 1), (TICKS, took), (LEFT, 0)]);
}

#[cold]
fn looked_at(dst: u64, src: u64, copy: impl FnOnce()) {
    let look = look(dst, src);
    copy();
    note([(LOOKED, 1), (SHOWN, u64::from(look == Look::Shown)), (LEFT, u64::from(look == Look::Left))]);
}

/// Adds `more` to this thread's numbers, and from time to time those to everybody's.
fn note(more: [(usize, u64); 3]) {
    // (A thread that ends has no numbers of its own any more.)
    let _ = HERE.try_with(|h| {
        more.into_iter().for_each(|(i, more)| _ = h.add(i, more));
        if (h.so_far[TIMED].get() + h.so_far[LOOKED].get()).is_multiple_of(TELLS) {
            for (i, told) in h.told.iter().enumerate() {
                let now = h.so_far[i].get();
                ALL[i].fetch_add(now.wrapping_sub(told.replace(now)), Relaxed);
            }
        }
    });
}

/// `lock`, with a wait of `who` for it counted.
#[inline]
pub(super) fn lock<'a, T>(lock: &'a Mutex<T>, which: Lock, who: Who) -> MutexGuard<'a, T> {
    if counts() {
        return match lock.try_lock() {
            Ok(held) => held,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => lock_taken(lock, which, who),
        };
    }
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`lock`] where it is known to be taken.
#[cold]
pub(super) fn lock_taken<'a, T>(lock: &'a Mutex<T>, which: Lock, who: Who) -> MutexGuard<'a, T> {
    let before = counts().then(ticks);
    let held = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(before) = before {
        let took = ticks().wrapping_sub(before);
        let _ = HERE.try_with(|h| {
            let at = wait(which, who);
            for (i, more) in [(at, 1), (at + 1, took)] {
                h.add(i, more);
                ALL[i].fetch_add(more, Relaxed);
            }
        });
    }
    held
}

/// What a copy of a record into a slot finds there.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Look {
    /// The record, all 32 bytes of it, and a slot made of it.
    Shown,
    /// The record, and a slot not made of it yet: a buffer's, which the next bind makes, or a texture's that waits.
    Left,
    /// Another record, one of a view that has ended, or a slot nobody mirrors.
    New,
}

/// What a copy of the record at `src` into the slot at `dst` would find. Takes no lock and waits for nobody: a
/// record that is being written is another one.
pub(super) fn look(dst: u64, src: u64) -> Look {
    let found = || {
        let (heap, index) = shader_slot(dst)?;
        let host = heap.host.get()?.as_ref()?;
        let (new, old) = (read_record_once::<8>(src)?, read_record_once::<8>(dst)?);
        let [tag, i, generation, ..] = new;
        if new != old || tag != VIEW_TAG || !entry_lives(i, generation) {
            return None;
        }
        let shown = host.made_of(index)? == (u64::from(generation) << 32 | u64::from(i));
        Some(if shown { Look::Shown } else { Look::Left })
    };
    found().unwrap_or(Look::New)
}

#[cfg(test)]
#[path = "copies/tests.rs"]
mod tests;
