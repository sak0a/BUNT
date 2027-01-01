//! The title's job workers and the threads its frame goes through, for who looks where one stands
//! that gets nowhere (`crate::freeze::stuck`): since when each is awake, and whether it is in a wait
//! that is noted.
//!
//! A worker is known by the event it sleeps at. Who has read the title's pools tells whose that is
//! ([`job_workers_by`]). A thread of the frame is known by its part (`crate::freeze::Role`) and
//! counted as of a pool of its own ([`FRAME`]).

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};

use super::Kind;

/// More than the title has.
pub(crate) const MOST: usize = 40;
/// The number of the first of the frame's threads, by its part: 9.0 is the update, 9.1 the render
/// thread.
pub(crate) const FRAME: u32 = 900;

/// Written by its thread alone.
#[repr(align(64))]
struct Worker {
    /// 0: free.
    thread: AtomicU32,
    number: AtomicU32,
    /// Since its last long wait ended; 0 before that.
    awake: AtomicU64,
    /// The wait it is in: its [`Kind`] and one more. 0: none.
    waits: AtomicU32,
}

static ALL: [Worker; MOST] = [const {
    Worker { thread: AtomicU32::new(0), number: AtomicU32::new(0), awake: AtomicU64::new(0), waits: AtomicU32::new(0) }
}; MOST];
static TAKEN: AtomicU32 = AtomicU32::new(0);

/// By the handle of an event the number of the worker that sleeps there: a hundred for each pool,
/// and its place in that.
static BY: OnceLock<fn(usize) -> Option<u32>> = OnceLock::new();

/// Who can tell the title's job workers by the events they sleep at. Asked for the first few waits
/// of each thread.
pub fn job_workers_by(look: fn(usize) -> Option<u32>) {
    if BY.set(look).is_ok() {
        crate::freeze::stuck::start();
    }
}

/// Waits for an object after which a thread that was none of them is not asked about again.
const ASKED: u8 = 64;

thread_local! {
    static MINE: Cell<Option<&'static Worker>> = const { Cell::new(None) };
    static LOOKS: Cell<u8> = const { Cell::new(0) };
}

/// This thread begins a wait that is noted.
#[inline]
pub(super) fn begins(kind: Kind, key: usize) {
    if let Some(worker) = MINE.get().or_else(|| found(kind, key)) {
        worker.waits.store(kind as u32 + 1, Relaxed);
    }
}

fn found(kind: Kind, key: usize) -> Option<&'static Worker> {
    let by = BY.get()?;
    // (A thread has its part in the frame long after its first waits, so that is asked each time.)
    let number = if let Some(role) = crate::freeze::role_of(super::me()) {
        FRAME + role as u32
    } else if kind != Kind::Object || LOOKS.get() >= ASKED {
        return None;
    } else {
        LOOKS.set(LOOKS.get() + 1);
        by(key)?
    };
    let worker = ALL.get(TAKEN.fetch_add(1, Relaxed) as usize)?;
    worker.number.store(number, Relaxed);
    worker.thread.store(super::me(), Relaxed);
    MINE.set(Some(worker));
    Some(worker)
}

/// It is over, since `now` where it was `long`.
#[inline]
pub(super) fn ended(long: bool, now: impl FnOnce() -> u64) {
    if let Some(worker) = MINE.get() {
        if long {
            worker.awake.store(now(), Relaxed);
        }
        worker.waits.store(0, Relaxed);
    }
}

/// A worker that is awake and in no wait that is noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Awake {
    /// Its place among them.
    pub(crate) at: usize,
    pub(crate) thread: u32,
    pub(crate) number: u32,
    pub(crate) since: u64,
}

/// How many are known.
pub(crate) fn known() -> usize {
    (TAKEN.load(Relaxed) as usize).min(MOST)
}

pub(crate) fn awake() -> Vec<Awake> {
    let known = &ALL[..known()];
    let of = |(at, w): (usize, &Worker)| {
        let (thread, number, since) = (w.thread.load(Relaxed), w.number.load(Relaxed), w.awake.load(Relaxed));
        (thread != 0 && since != 0 && w.waits.load(Relaxed) == 0).then_some(Awake { at, thread, number, since })
    };
    known.iter().enumerate().filter_map(of).collect()
}

impl Awake {
    /// It has not been in a wait since that is over, or is in one now, as far as a look tells.
    pub(crate) fn still(&self) -> bool {
        let w = &ALL[self.at];
        w.awake.load(Relaxed) == self.since && w.waits.load(Relaxed) == 0
    }
}
