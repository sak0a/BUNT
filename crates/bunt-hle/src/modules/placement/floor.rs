//! Threads that the title lowered, while a frame waits late: `BUNT_TITLE_PRIO_FLOOR=1`.
//!
//! The title runs the thread that takes in the world it streams, and a few others, below normal. On
//! the console such a thread finds a processor of its own all the same. Here the title's job
//! workers and ours fill every processor as a street comes in, and Windows gives a thread below them
//! nothing until one of them sleeps. Where the frame then waits for what that thread holds or brings,
//! it waits for the lowest of all. On an RX 9070 XT with a Ryzen 7 9800X3D the title's threads at -1
//! stood 571 ms without a processor in 27 stretches of 51 long frames of a lap.
//!
//! The title lowers them for a reason: streaming and saving must not press the game. So they are
//! left where they are until the update or the render thread has waited longer at one object than it
//! does there as a rule. Then all of them, as one may wait for another, are level with the title's
//! job workers until that wait ends, and go back. That level is the limit of `BUNT_TITLE_PRIO_CLAMP`,
//! which holds the other end: lower would give them nothing where the workers stand above normal, and
//! it is never above the two that wait. A frame that is in time changes nothing.
//!
//! The thread that waits ends the raise, so it has to run as soon as what it waits for is there. The title turns
//! Windows' boost for threads that wake off, and at one level with the raised ones it would stand behind them for as
//! long as Windows lets a thread run: the raise would hold up its own end. So it stands one above them for that wait.
//! It sleeps there, and goes back to its own level once the others are down.
//!
//! `always` holds them at normal all the time, to compare. What the title asks for is kept, and it is
//! what the title is told if it asks back.
//!
//! That the streaming thread starves and what it costs to raise it for good is QFV's finding
//! (`stream_late.rs`, GPL-3.0-or-later), whose way is another: bursts by the thread's own rounds.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    GetCurrentThread, GetThreadId, GetThreadPriority, INFINITE, OpenThread, SetThreadPriority, THREAD_QUERY_INFORMATION,
    THREAD_SET_INFORMATION,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum When {
    Never,
    /// While the frame waits longer than it does as a rule.
    Late,
    Always,
}

fn asked(value: Option<&str>) -> When {
    match value.map(str::trim) {
        Some("1" | "on" | "true" | "yes") => When::Late,
        Some("always") => When::Always,
        _ => When::Never,
    }
}

fn when() -> When {
    static WHEN: OnceLock<When> = OnceLock::new();
    *WHEN.get_or_init(|| {
        let when = asked(std::env::var("BUNT_TITLE_PRIO_FLOOR").ok().as_deref());
        if when != When::Never {
            let to = level(when);
            tracing::info!(?when, to, "threads the title lowered are raised (BUNT_TITLE_PRIO_FLOOR)");
            let mut lowered = lowered();
            lowered.to = to;
            lowered.late = u32::from(when == When::Always);
        }
        when
    })
}

/// Where they go: level with the title's job workers for a late wait, and no higher than normal for
/// good.
fn level(when: When) -> i32 {
    if when == When::Late { super::title_priority_most() } else { NORMAL }
}

pub(crate) fn on() -> bool {
    when() != When::Never
}

const NORMAL: i32 = 0;
/// Nobody is late before this, in microseconds.
const LEAST_US: u32 = 4_000;
/// The most threads kept. The title has some hundred in all.
const MOST: usize = 256;

struct Lowered {
    /// A thread's number and what the title asked for it, below normal.
    threads: Vec<(u32, i32)>,
    /// How many threads of the frame wait late now. All are raised from the first to the last.
    late: u32,
    /// Where they are then.
    to: i32,
}

static LOWERED: Mutex<Lowered> = Mutex::new(Lowered { threads: Vec::new(), late: 0, to: NORMAL });

fn lowered() -> MutexGuard<'static, Lowered> {
    LOWERED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title asks for `priority` for `thread`; `set` does it.
pub(super) fn set(thread: *mut c_void, priority: i32, set: impl FnOnce(i32) -> i32) -> i32 {
    if !on() {
        return set(priority);
    }
    // SAFETY: the title's handle, or what stands for the calling thread.
    let id = unsafe { GetThreadId(thread) };
    let mut lowered = lowered();
    let at = lowered.threads.iter().position(|t| t.0 == id);
    let low = priority < NORMAL && id != 0;
    // (Under the lock: a raise or its end would pass it else.)
    let done = set(if low && lowered.late != 0 { lowered.to } else { priority });
    match at {
        _ if done == 0 => {}
        Some(at) if low => lowered.threads[at].1 = priority,
        Some(at) => drop(lowered.threads.swap_remove(at)),
        None if low => {
            if lowered.threads.len() == MOST {
                lowered.threads.remove(0);
            }
            lowered.threads.push((id, priority));
        }
        None => {}
    }
    done
}

/// What the title asked for `thread`, if it may be another that the thread has now.
pub(super) fn told(thread: *mut c_void) -> Option<i32> {
    // SAFETY: as in [`set`].
    let id = unsafe { GetThreadId(thread) };
    let lowered = lowered();
    (lowered.late != 0 && id != 0).then(|| lowered.threads.iter().find(|t| t.0 == id).map(|t| t.1))?
}

impl Lowered {
    /// All of them go from what the title asked to where the workers are, or back. One that is not where it was
    /// left has ended, and its number is another thread's.
    fn go(&mut self, raise: bool) -> usize {
        let high = self.to;
        self.threads.retain(|&(id, low)| {
            let (from, to) = if raise { (low, high) } else { (high, low) };
            // SAFETY: a handle opened and closed here.
            unsafe {
                let thread = OpenThread(THREAD_SET_INFORMATION | THREAD_QUERY_INFORMATION, 0, id);
                if thread.is_null() {
                    return false;
                }
                let there = GetThreadPriority(thread) == from && SetThreadPriority(thread, to) != 0;
                CloseHandle(thread);
                there
            }
        });
        self.threads.len()
    }
}

/// Late waits, the threads raised in them, and the microseconds they went on for; since the last line.
static LATE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// They are raised while this lives.
struct Raised {
    since: Instant,
    /// What the calling thread had before it was put above them, and where it is.
    own: Option<(i32, i32)>,
}

impl Raised {
    fn new() -> Self {
        let own;
        {
            let mut lowered = lowered();
            own = above(lowered.to);
            lowered.late += 1;
            if lowered.late == 1 {
                let n = lowered.go(true);
                LATE[1].fetch_add(n as u64, Relaxed);
            }
        }
        LATE[0].fetch_add(1, Relaxed);
        #[cfg(test)]
        tests::LATE_WAITS.set(tests::LATE_WAITS.get() + 1);
        Self { since: Instant::now(), own }
    }
}

/// Puts the calling thread above `level`, if it is not: what it had, and where it is now. (Above 2 is only what
/// stops all others. One that the title lowered is raised with the others.)
fn above(level: i32) -> Option<(i32, i32)> {
    // SAFETY: what stands for the calling thread, and plain calls.
    unsafe {
        let me = GetCurrentThread();
        let own = GetThreadPriority(me);
        let to = (level + 1).min(2);
        ((NORMAL..to).contains(&own) && SetThreadPriority(me, to) != 0).then_some((own, to))
    }
}

impl Drop for Raised {
    fn drop(&mut self) {
        let took = self.since.elapsed();
        {
            let mut lowered = lowered();
            lowered.late -= 1;
            if lowered.late == 0 {
                lowered.go(false);
            }
        }
        if let Some((own, to)) = self.own {
            // SAFETY: as in [`above`]. (If the title asked for another meanwhile, that holds.)
            unsafe {
                let me = GetCurrentThread();
                if GetThreadPriority(me) == to {
                    SetThreadPriority(me, own);
                }
            }
        }
        LATE[2].fetch_add(took.as_micros() as u64, Relaxed);
        static SAID: Mutex<Option<Instant>> = Mutex::new(None);
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        if said.is_none_or(|at| at.elapsed().as_secs() >= 30) {
            *said = Some(Instant::now());
            let [late, raised, us] = LATE.each_ref().map(|n| n.swap(0, Relaxed));
            tracing::info!(late, raised, went_on_ms = us / 1000, "late waits of the frame with the title's lowered threads raised (BUNT_TITLE_PRIO_FLOOR)");
        }
    }
}

/// How long a wait for each object lasts as a rule, in microseconds: two threads wait for some ten.
static USUAL: [AtomicU32; 1024] = [const { AtomicU32::new(0) }; 1024];

/// A wait of `ms` for the object `key`, which `wait` does, by a thread that the frame goes through.
pub(crate) fn wait(key: usize, ms: u32, mut wait: impl FnMut(u32) -> u32) -> u32 {
    // (A handle's low two bits are nothing.)
    let usual = &USUAL[(key >> 2) % USUAL.len()];
    let was = usual.load(Relaxed);
    let patience = LEAST_US.max(was / 2 * 3 + 2_000).div_ceil(1000);
    let began = Instant::now();
    let mut result = wait(ms.min(patience));
    if result == WAIT_TIMEOUT && ms > patience {
        // (With every processor taken this thread itself comes back late, and then what it waited for can be there.)
        result = wait(0);
    }
    if result == WAIT_TIMEOUT && ms > patience {
        let _raised = Raised::new();
        result = wait(if ms == INFINITE { INFINITE } else { ms - patience });
    }
    let us = began.elapsed().as_micros().min(100_000) as i64;
    usual.store((i64::from(was) + (us - i64::from(was)) / 16) as u32, Relaxed);
    result
}

/// Whether the calling thread's waits are looked at.
pub(crate) fn watches() -> bool {
    when() == When::Late && bunt_gpu::freeze::leads_the_frame()
}

#[cfg(test)]
mod tests;
