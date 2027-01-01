//! When a job comes into the title's queue, when a thread takes it, and what the threads do until they have one.
//!
//! The render thread puts the jobs of its list into a ring under a lock, wakes a recording thread at each of the
//! first ones, and ends the batch with a null for each thread it woke. Then it waits for the jobs in their order and
//! hands their lists on. A phase it records itself lies between two batches. A recording thread takes the ring's
//! first entry. If the job's phase names a semaphore that nobody has released yet, it stands there until somebody
//! does, with the job taken, and only then calls what records it. So a job that begins late was queued late, was
//! taken late, or was taken and stood.
//!
//! Only with `JAXE_RECORD_TIMES=1`. The lock, the wake and what is recorded are the title's, in its order. The
//! places of the batch's end and of the wake are from Clancy (43b986fd), those of a job and of the wait for it from
//! Coroq, both GPL-3.0-or-later. That a thread stands ahead of the call was read by Tequila (`order.rs`).

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use jaxe_game::hooks::PhaseQueue;

use super::{frames, now, wanted};

const RING: usize = 128;

/// What the first entry of the title's queue is.
pub(crate) enum Found {
    Nothing,
    /// The batch is over for this thread.
    End,
    /// A job in this place of the ring, and whether what it waits for is still to come.
    Job(usize, bool),
}

/// How a recording thread came to its job, in microseconds since the start.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Taken {
    /// When it asked for the queue's lock and when it had it.
    pub asked: u64,
    pub at: u64,
    pub queued: u64,
    pub stands: bool,
    /// The frame's batch, from 1 on.
    pub batch: u32,
    /// When it came first since it slept, if this is its first job since.
    pub came: Option<u64>,
    /// How long the queue had been empty for it.
    pub empty: u64,
}

/// A recording thread took a null.
#[derive(Clone, Copy)]
pub(super) struct Left {
    pub batch: u32,
    pub at: u64,
    pub came: Option<u64>,
    pub empty: u64,
}

#[derive(Clone, Copy)]
pub(super) struct Batch {
    /// Its first wake, and when all of it was queued (0: not yet).
    pub first: u64,
    pub queued: u64,
    pub threads: u32,
}

/// When what is in each place of the ring came there. Changed under the title's lock.
struct Stamps {
    at: [AtomicU64; RING],
    /// The last place that has one.
    last: AtomicUsize,
}

impl Stamps {
    const fn new() -> Self {
        Self { at: [const { AtomicU64::new(0) }; RING], last: AtomicUsize::new(RING) }
    }

    /// All up to place `write` are there at `now`.
    fn upto(&self, write: usize, now: u64) {
        let mut i = self.last.swap(write, Ordering::Relaxed);
        if i == RING {
            i = (write + RING - 1) % RING;
        }
        while i != write {
            i = (i + 1) % RING;
            self.at[i].store(now, Ordering::Relaxed);
        }
    }

    /// The entry `from` places behind the first one is the first now ([`crate::phase_order`]).
    fn moved(&self, read: usize, from: usize) {
        let at = |i: usize| &self.at[(read + 1 + i) % RING];
        let first = at(from).load(Ordering::Relaxed);
        for i in (1..=from).rev() {
            at(i).store(at(i - 1).load(Ordering::Relaxed), Ordering::Relaxed);
        }
        at(0).store(first, Ordering::Relaxed);
    }
}

static STAMPS: Stamps = Stamps::new();
/// The batch there is.
static BATCH: AtomicU32 = AtomicU32::new(0);

/// What the render thread spent in this frame's phases, in microseconds.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Spent {
    /// Waiting for the queue's lock, and for the jobs in it.
    pub locked: u64,
    pub waited: u64,
    /// On our own part of handing a job's lists on.
    pub handed: u64,
}

static SPENT: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Adds what `call` takes to one of [`SPENT`].
fn spent<T>(on: usize, call: impl FnOnce() -> T) -> T {
    let begin = now();
    let result = call();
    SPENT[on].fetch_add(now() - begin, Ordering::Relaxed);
    result
}

/// The fewest and the most pages of command memory that were left for every job of this frame.
static PAGES_LEFT: [AtomicU32; 2] = [AtomicU32::new(u32::MAX), AtomicU32::new(0)];

/// A frame's pages: the fewest and the most left for all, the most a job had at its end, and the most of those that
/// came from the shared ones.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) struct Pages {
    pub fewest: u64,
    pub most: u64,
    pub had: u64,
    pub shared: u64,
}

/// Looks how many are left for all. (Whoever takes one in the middle of a job is seen by the others' looks.)
///
/// # Safety
/// `q` is of the image mapped at `base`.
pub(crate) unsafe fn looks_at_pages(q: &PhaseQueue, base: usize) {
    // SAFETY: the caller's: a word of the title's, which it changes with locked instructions.
    let left = unsafe { AtomicU32::from_ptr((base + q.pages_left) as *mut u32) }.load(Ordering::Relaxed);
    PAGES_LEFT[0].fetch_min(left, Ordering::Relaxed);
    PAGES_LEFT[1].fetch_max(left, Ordering::Relaxed);
}

/// The pages the job `task` had, and how many of them were shared ones.
///
/// # Safety
/// A job this thread has recorded and that has not been told done, or 0.
pub(crate) unsafe fn pages_of(q: &PhaseQueue, task: usize) -> [u8; 2] {
    if task == 0 || !wanted() {
        return [0; 2];
    }
    // SAFETY: the caller's.
    let books = unsafe { AtomicU32::from_ptr((task + q.task_pages) as *mut u32) }.load(Ordering::Relaxed);
    [(books >> 8) as u8, (books >> 16) as u8]
}

/// Where this thread is between two jobs.
#[derive(Clone, Copy, Default)]
struct Came {
    awake: bool,
    first: Option<u64>,
    empty: Option<u64>,
}

thread_local! {
    /// This is the render thread, in its phases.
    static RUNS: Cell<bool> = const { Cell::new(false) };
    static CAME: Cell<Came> = const { Cell::new(Came { awake: false, first: None, empty: None }) };
    static TAKEN: Cell<Option<Taken>> = const { Cell::new(None) };
}

/// A frame begins: what the render thread spent in the last one, and the pages left in it.
pub(super) fn begins() -> (Spent, Pages) {
    BATCH.store(0, Ordering::Relaxed);
    let (fewest, most) = (PAGES_LEFT[0].swap(u32::MAX, Ordering::Relaxed), PAGES_LEFT[1].swap(0, Ordering::Relaxed));
    let [locked, waited, handed] = SPENT.each_ref().map(|s| s.swap(0, Ordering::Relaxed));
    let pages = Pages { fewest: fewest.min(most).into(), most: most.into(), ..Default::default() };
    (Spent { locked, waited, handed }, pages)
}

/// The title's call for all phases, on the render thread.
pub(super) fn runs(call: impl FnOnce() -> u64) -> u64 {
    RUNS.set(true);
    let result = call();
    RUNS.set(false);
    result
}

/// What we do ourselves (`call`) where the title hands lists on.
pub(crate) fn hands_on<T>(call: impl FnOnce() -> T) -> T {
    if RUNS.get() { spent(2, call) } else { call() }
}

/// What this thread took last, once.
pub(super) fn taken() -> Option<Taken> {
    TAKEN.take()
}

/// A recording thread asks for the queue's lock.
pub(crate) fn asks() -> Option<u64> {
    wanted().then(now)
}

/// The entry `from` places behind the first has gone ahead. The caller has the queue's lock.
pub(crate) fn moved(read: usize, from: usize) {
    if from != 0 && wanted() {
        STAMPS.moved(read, from);
    }
}

/// The recording thread that asked for it at `asked` has the queue's lock, and what it takes is `found`. The last
/// entry is in place `write`.
pub(crate) fn finds(asked: Option<u64>, write: usize, found: Found) {
    let Some(asked) = asked else { return };
    let at = now();
    // (Only what [`puts`] has not seen.)
    if write < RING {
        STAMPS.upto(write, at);
    }
    let mut came = CAME.get();
    if !came.awake {
        came = Came { awake: true, first: Some(asked), empty: None };
    }
    let batch = BATCH.load(Ordering::Relaxed);
    let empty = |came: &mut Came| came.empty.take().map_or(0, |since| asked.saturating_sub(since));
    match found {
        Found::Nothing => _ = came.empty.get_or_insert(at),
        Found::End => {
            let left = Left { batch, at, empty: empty(&mut came), came: came.first };
            came.awake = false;
            frames(|f| f.left.push(left));
        }
        Found::Job(place, stands) => {
            let queued = STAMPS.at[place].load(Ordering::Relaxed);
            TAKEN.set(Some(Taken {
                asked,
                at,
                queued,
                stands,
                batch,
                came: came.first.take(),
                empty: empty(&mut came),
            }));
        }
    }
    CAME.set(came);
}

static QUEUE: OnceLock<(PhaseQueue, usize)> = OnceLock::new();

/// The title's function at `rva`, of one argument.
fn title(base: usize, rva: usize, argument: usize) -> usize {
    // SAFETY: only for functions of the known build that the title's calls named, with what they gave them.
    let function: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + rva) };
    function(argument)
}

/// The render thread takes the queue's lock to put something in the next place.
fn puts_next(lock: usize) -> usize {
    let &(q, base) = QUEUE.get().expect("set before the title's calls come here");
    let result = spent(0, || title(base, q.lock, lock));
    let at = now();
    // SAFETY: two words of the title's image, whose lock this thread has.
    let [write, count] =
        [q.write_at, q.count_at].map(|word| unsafe { ((base + word) as *const u32).read_volatile() as usize });
    // SAFETY: as above.
    unsafe { looks_at_pages(&q, base) };
    // (Into a full one it puts nothing.)
    if write < RING && count < RING {
        STAMPS.upto((write + 1) % RING, at);
    }
    result
}

extern "system" fn puts(lock: usize) -> usize {
    puts_next(lock)
}

/// The first null of a batch, or another one.
extern "system" fn ends(lock: usize) -> usize {
    let at = now();
    frames(|f| {
        if let Some(batch) = f.batches.last_mut().filter(|b| b.queued == 0) {
            batch.queued = at;
        }
    });
    puts_next(lock)
}

/// The render thread wakes a recording thread for a batch.
extern "system" fn wakes(event: usize) -> usize {
    let &(q, base) = QUEUE.get().expect("set before the title's calls come here");
    let at = now();
    let batch = frames(|f| {
        f.wakes.push(at);
        match f.batches.last_mut().filter(|b| b.queued == 0) {
            Some(batch) => batch.threads += 1,
            None => f.batches.push(Batch { first: at, queued: 0, threads: 1 }),
        }
        f.batches.len() as u32
    });
    BATCH.store(batch, Ordering::Relaxed);
    title(base, q.set_event, event)
}

/// The render thread waits for a job.
extern "system" fn waits(event: usize) -> usize {
    let &(q, base) = QUEUE.get().expect("set before the title's calls come here");
    spent(1, || title(base, q.wait, event))
}

/// Has the render thread's four calls at the queue come here, if they are the known ones.
///
/// # Safety
/// `q` is of the image mapped at `base`, and no title code runs yet.
pub(crate) unsafe fn install(q: PhaseQueue, base: usize) {
    if !wanted() {
        return;
    }
    let sites = [
        (q.push_lock, puts as *const () as usize),
        (q.end_lock, ends as *const () as usize),
        (q.wake, wakes as *const () as usize),
        (q.done_wait, waits as *const () as usize),
    ];
    // SAFETY: the caller's, and places of the title's code.
    let fits = |site: &jaxe_game::hooks::CallSite| unsafe {
        ((base + site.rva) as *const [u8; 5]).read_unaligned() == site.bytes
    };
    if !sites.iter().all(|(site, _)| fits(site)) || QUEUE.set((q, base)).is_err() {
        tracing::warn!(
            "recording: the title's queue is filled by other code than known: no batches, and a job counts as queued when a thread first sees it"
        );
        return;
    }
    for (site, function) in sites {
        // SAFETY: the caller's. Each has the title's own call's arguments and gives back what that does.
        if let Err(e) = unsafe { jaxe_loader::call_site(base + site.rva, &site.bytes, function) } {
            tracing::warn!("recording: title+{:#x} not placed: {e}", site.rva);
            return;
        }
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
