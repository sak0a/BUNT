//! `JAXE_WORKER_EACH_JOB=1|all` (off): each job that waits gets a worker of the title's, as far as some sleep.
//!
//! **What the title does.** It cuts the update of a frame into thousands of small jobs for two pools of eight and five
//! workers. Each job says how much of a worker it is worth, in sixteenths: most say five, some one. Who hands out jobs
//! adds that to the pool's sum and calls `+0x4DA4200(pool, sum)`, which has a worker awake for each sixteen of it. So
//! three jobs that could run side by side get one worker, which does one after the other while the others sleep. A
//! worker that ends a job and lets three others begin wakes nobody: they are worth less than one worker, and it is
//! awake itself. On the console that saves wakes that a small job is not worth. Here processors stand idle, and the
//! thread that waits for the last of those jobs waits longer.
//!
//! **What this does.** At each such call the jobs that wait in the pool's queues are counted. If the title's sum has
//! fewer workers awake than there are jobs, running and waiting, the function gets the sum for one worker each. It is
//! the title's function that wakes them, by its own rules: never more than there are, the pool's own first, then those
//! of the pool that helps it. No job, order or wait changes, and the pool's sum stays the title's. So each call can be
//! answered by itself, and `JAXE_TURNS=worker-each-job` lets both ways take turns within a lap.
//!
//! **More threads beside the frame's.** The title's five recording threads, its update, render and submitting thread
//! and ours that sends want processors too, and the workers stand level with them or above. So `1` wakes no worker
//! beyond a number of them that leaves these eight a logical processor each ([`most`]): eight workers of thirteen on
//! 16, four on 12, none on 8. The title's own sum may still ask for more. `all` leaves that out.
//!
//! The idea is Clancy's (`engine/job_share.rs`, a835f04), which gives every job the worth of a whole worker in the five
//! places that read it. The layout of a pool and what the function is given are from Bedrock too
//! (`peng_cpu/job_wakes.rs`, 420813b). Both are GPL-3.0-or-later. The code is Jaxe's own.

use std::sync::atomic::{
    AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed},
};

use jaxe_hle::joinwake::{KNOWN_BLAKE3, QUEUE_EMPTY, QUEUE_EMPTY_BYTES, WAKE_BYTES, WAKE_WORKERS};

const SWITCH: &str = "JAXE_WORKER_EACH_JOB";

/// `wake_for(pool, sum)`, whole: a worker for each 16 of the sum with `Job_PoolWakeWorkers`, and what is more than the
/// pool has of the pool at 28h.
const WAKE_FOR: usize = 0x04DA_4200;
const WAKE_FOR_BYTES: [u8; 60] = [
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD6, 0x48, 0x89, 0xCF, 0x83, 0xC6, 0x0F, 0xC1, 0xEE, 0x04, 0x89, 0xF2,
    0xE8, 0x28, 0x00, 0x00, 0x00, 0x2B, 0x77, 0x14, 0x85, 0xF6, 0x7E, 0x09, 0x48, 0x8B, 0x4F, 0x28, 0x48, 0x85, 0xC9,
    0x75, 0x07, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3, 0x89, 0xF2, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xE9, 0x04,
    0x00, 0x00, 0x00,
];
/// push rsi; push rdi; sub rsp, 28h.
const ENTRY: usize = 6;

/// What a job is worth at the most, a whole worker.
const WORKER: u32 = 16;

static OWN: AtomicUsize = AtomicUsize::new(0);
/// The most workers awake that this wakes one more for.
static MOST: AtomicU32 = AtomicU32::new(0);

/// A pool of the title's, of 40h bytes. The two with more than one worker lie side by side, numbers 0 and 1.
#[repr(C)]
struct Pool {
    workers: *const Worker,
    queues: *const Queue,
    number: u32,
    count: u32,
    /// The number of its last queue.
    last: i32,
    _sum: u32,
    _20: [u32; 2],
    helped_by: *const Pool,
    _30: [usize; 2],
}
const _: () = assert!(size_of::<Pool>() == 0x40);

#[repr(C)]
struct Worker {
    _0: [usize; 2],
    /// 1 awake, 0 asleep or about to be.
    awake: AtomicU32,
    _14: [u32; 11],
}
const _: () = assert!(size_of::<Worker>() == 0x40);

/// A ring of 2,048 places, with how many jobs were put there and how many taken.
#[repr(C)]
struct Queue {
    put: AtomicU32,
    taken: AtomicU32,
    _8: [u32; 0x1800],
}
const _: () = assert!(size_of::<Queue>() == 0x6008);
const PLACES: u32 = 2048;

impl Pool {
    /// (None where it is not made yet or does not look as the title makes it.)
    fn workers(&self) -> Option<&[Worker]> {
        let made = !self.workers.is_null() && !self.queues.is_null() && (0..16).contains(&self.last);
        // SAFETY: the title makes them with the pool, and they stay.
        (made && (2..=64).contains(&self.count))
            .then(|| unsafe { std::slice::from_raw_parts(self.workers, self.count as usize) })
    }

    fn awake(&self) -> u32 {
        self.workers().unwrap_or_default().iter().map(|w| w.awake.load(Relaxed).min(1)).sum()
    }

    /// The jobs that wait in its queues.
    fn waiting(&self) -> u32 {
        // SAFETY: as in `workers`, whose caller found them made.
        let queues = unsafe { std::slice::from_raw_parts(self.queues, self.last as usize + 1) };
        let each = |q: &Queue| {
            // (In this order: a job that is put and taken meanwhile counts, and none makes it less than nothing.)
            let taken = q.taken.load(Acquire);
            q.put.load(Relaxed).wrapping_sub(taken)
        };
        queues.iter().map(each).filter(|&n| n <= PLACES).sum()
    }

    /// The other of the two pools with more than one worker.
    fn other(&self) -> Option<&Pool> {
        let at = std::ptr::from_ref(self);
        // SAFETY: they lie side by side in the title's data.
        match self.number {
            0 => Some(unsafe { &*at.add(1) }),
            1 => Some(unsafe { &*at.sub(1) }),
            _ => None,
        }
    }

    /// The sum to wake by in place of `sum`: for a worker each for the jobs that run and those that wait, as far as that
    /// wakes one more and leaves no more than `most` awake.
    fn for_each_job(&self, sum: u32, most: u32) -> Option<u32> {
        let count = self.workers()?.len() as u32;
        let asked = sum.wrapping_add(WORKER - 1) / WORKER;
        // SAFETY: a pool of the title's, or none.
        let helper = unsafe { self.helped_by.as_ref() };
        let all = count + helper.map_or(0, |h| h.count);
        if asked >= all {
            return None;
        }
        let awake = self.awake();
        // (Nobody left to wake.)
        if awake >= count && helper.is_none_or(|h| h.awake() >= h.count) {
            return None;
        }
        let room = most.saturating_sub(awake + self.other().map_or(0, Pool::awake));
        let wanted = (awake + self.waiting().min(room)).min(all);
        // How many come by this: the pool's own, and of its helper's those beyond the ones awake there.
        let come = |wanted: u32| {
            wanted.min(count).saturating_sub(awake)
                + helper.map_or(0, |h| wanted.saturating_sub(count).min(h.count).saturating_sub(h.awake()))
        };
        (come(wanted) > come(asked)).then_some(wanted * WORKER)
    }
}

/// In place of the title's function. (Its callers are the threads that hand out jobs, right behind that.)
extern "system" fn wake_for(pool: &Pool, sum: u32) {
    let each = if jaxe_gpu::worker_each_job(true) { pool.for_each_job(sum, MOST.load(Relaxed)) } else { None };
    if each.is_some() {
        jaxe_gpu::worker_each_job_woke();
        told(MORE.fetch_add(1, Relaxed) + 1);
    }
    // SAFETY: the address the detour stored, of the function's moved start, with its arguments.
    let own: extern "system" fn(&Pool, u32) = unsafe { std::mem::transmute(OWN.load(Relaxed)) };
    own(pool, each.unwrap_or(sum));
}

/// The calls that woke more workers than the title's sum would have.
static MORE: AtomicU64 = AtomicU64::new(0);

#[cold]
fn say(calls: u64) {
    tracing::info!("the title's workers: {calls} calls woke more of them than its sum asks for, one for each job ({SWITCH})");
}

fn told(calls: u64) {
    if calls.is_power_of_two() && calls.trailing_zeros().is_multiple_of(4) {
        say(calls);
    }
}

/// The most workers awake on a PC with so many logical processors: all but eight, for the frame's other threads.
fn most(processors: usize) -> u32 {
    const OTHERS: usize = 8;
    processors.saturating_sub(OTHERS) as u32
}

/// `asked`: the switch. None: the title's own rule.
fn limit(asked: Option<&str>, processors: usize) -> Option<u32> {
    match asked.map(str::trim) {
        Some("1" | "on") => Some(most(processors)),
        Some("all") => Some(u32::MAX),
        _ => None,
    }
}

/// Hooks the title in the image at `base` where the switch or the turns ask for it.
///
/// # Safety
/// The image of the title with this hash is mapped at `base`, stays so, and no thread runs its code yet.
pub unsafe fn install(blake3_hex: &str, base: usize) -> bool {
    let processors = jaxe_gpu::work::visible_processors().unwrap_or(8);
    let asked = std::env::var(SWITCH).ok();
    // (By turns without the switch the ordinary form is tried.)
    let by_turns = jaxe_gpu::worker_each_job_by_turns().then_some("1");
    let Some(most) = limit(asked.as_deref(), processors).or_else(|| limit(by_turns, processors)) else {
        return false;
    };
    let not_done = |why: &str| {
        tracing::warn!("{SWITCH} is not done: {why}; the title wakes its workers by its own sum");
        false
    };
    if !blake3_hex.eq_ignore_ascii_case(KNOWN_BLAKE3) {
        return not_done("none for this build");
    }
    if most == 0 {
        return not_done("the processors are all needed for the frame's other threads (all: without that limit)");
    }
    // SAFETY: as this function's.
    match unsafe { place(base, most) } {
        Ok(()) => {
            tracing::info!(most, processors, "the title's workers: one for each job that waits ({SWITCH})");
            true
        }
        Err(why) => not_done(&why),
    }
}

/// # Safety
/// As [`install`].
unsafe fn place(base: usize, most: u32) -> Result<(), String> {
    // The function, the one it calls, which says how a worker is marked awake, and the one that asks whether a queue is
    // empty, which says how its jobs are counted.
    for (at, code) in [(WAKE_FOR, &WAKE_FOR_BYTES[..]), (WAKE_WORKERS, &WAKE_BYTES), (QUEUE_EMPTY, &QUEUE_EMPTY_BYTES)] {
        // SAFETY: mapped code, by contract.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, code.len()) } != code {
            return Err(format!("the function at title+{at:#x} is another"));
        }
    }
    MOST.store(most, Relaxed);
    // SAFETY: compared above, whole instructions at its start, which nothing jumps into; nothing runs it yet.
    unsafe {
        jaxe_loader::detour(base + WAKE_FOR, &WAKE_FOR_BYTES[..ENTRY], &[], wake_for as *const () as usize, &OWN)
    }
    .map_err(|e| format!("the function at title+{WAKE_FOR:#x} is not held: {e}"))
}

#[cfg(test)]
mod tests;
