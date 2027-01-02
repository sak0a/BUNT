//! What the engine's calls for memory came to in each frame that is told, and on whose thread
//! (`BUNT_FRAME_TRACE=<ms>`, as [`crate::titlewaits`]; nothing otherwise).
//!
//! Windows keeps one map of a process's memory and one list of its pages in RAM, each with a lock.
//! Who commits, gives back or protects memory holds one of them, the longer the more pages it is
//! about, and a thread that touches a page for the first time needs the second. So a call on a
//! thread that nobody waits for can hold up one that does nothing of the kind. Here each such call
//! is counted for its thread, and the one a thread is in stands there for who looks
//! ([`under_way`], for `crate::freeze::stuck`).
//!
//! The calls of the program's allocator, of the driver and of Windows itself are not among them.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use crate::host::now_us;

/// What is called for. The names are in the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub(crate) enum Call {
    /// Pages of a reservation got memory, or gave it back.
    Commit,
    Decommit,
    /// The bytes of pages were given up, and the pages stay.
    Discard,
    /// A reservation of its own with its memory was made, or released.
    Allocate,
    Release,
    Protect,
    /// Windows was asked which pages were written, and forgot it.
    WriteWatch,
    Query,
    /// The runtime mapped a view of title memory, took one away, or cut a reservation for one.
    Map,
    Unmap,
    Split,
    /// A heap or a buffer of the card's was made or released.
    Heap,
}

pub(crate) const CALLS: usize = Call::Heap as usize + 1;
const NAMES: [&str; CALLS] = [
    "commit", "decommit", "discard", "allocate", "release", "protect", "write_watch", "query", "map", "unmap", "split",
    "heap",
];

impl Call {
    pub(crate) fn name(self) -> &'static str {
        NAMES[self as usize]
    }

    fn from(n: u32) -> Option<Call> {
        const ALL: [Call; CALLS] = [
            Call::Commit, Call::Decommit, Call::Discard, Call::Allocate, Call::Release, Call::Protect,
            Call::WriteWatch, Call::Query, Call::Map, Call::Unmap, Call::Split, Call::Heap,
        ];
        ALL.get(n as usize).copied()
    }
}

/// Threads that are counted; one more is not.
const CALLERS: usize = 160;

/// One thread's: written by it alone, but for `longest`.
#[repr(align(64))]
struct Caller {
    thread: AtomicU32,
    /// The call it is in: which, since when (0: none), and its bytes.
    call: AtomicU32,
    since: AtomicU64,
    bytes: AtomicU64,
    /// Those it is through with, by [`Call`]: how many, their nanoseconds, their bytes.
    done: [[AtomicU64; 3]; CALLS],
    /// The longest since the last frame, in nanoseconds.
    longest: [AtomicU64; CALLS],
}

static ALL: [Caller; CALLERS] = [const {
    Caller {
        thread: AtomicU32::new(0),
        call: AtomicU32::new(0),
        since: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        done: [const { [const { AtomicU64::new(0) }; 3] }; CALLS],
        longest: [const { AtomicU64::new(0) }; CALLS],
    }
}; CALLERS];
static TAKEN: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// This thread's place in [`ALL`] (`u32::MAX`: none yet).
    static MINE: Cell<u32> = const { Cell::new(u32::MAX) };
}

fn known() -> &'static [Caller] {
    &ALL[..(TAKEN.load(Relaxed) as usize).min(CALLERS)]
}

fn mine() -> Option<&'static Caller> {
    let at = MINE.try_with(|m| {
        if m.get() == u32::MAX {
            let at = TAKEN.fetch_add(1, Relaxed).min(CALLERS as u32);
            if let Some(caller) = ALL.get(at as usize) {
                // SAFETY: a plain query.
                caller.thread.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
            }
            m.set(at);
        }
        m.get()
    });
    ALL.get(at.ok()? as usize)
}

/// This thread is in `call` for `bytes` of memory until what this returns is dropped. One within
/// another is part of it.
#[inline]
pub(crate) fn call(call: Call, bytes: usize) -> Calling {
    if crate::titlewaits::on() { begin(call, bytes) } else { Calling(None) }
}

#[must_use]
pub(crate) struct Calling(Option<(&'static Caller, Call, Instant)>);

fn begin(call: Call, bytes: usize) -> Calling {
    let Some(caller) = mine().filter(|c| c.since.load(Relaxed) == 0) else {
        return Calling(None);
    };
    caller.call.store(call as u32, Relaxed);
    caller.bytes.store(bytes as u64, Relaxed);
    caller.since.store(now_us().max(1), Relaxed);
    Calling(Some((caller, call, Instant::now())))
}

impl Drop for Calling {
    fn drop(&mut self) {
        let Some((caller, call, began)) = self.0.take() else { return };
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        // Who called may ask for the error of the call this stood around.
        // SAFETY: a plain query of this thread's own state.
        let error = unsafe { GetLastError() };
        let ns = began.elapsed().as_nanos() as u64;
        caller.since.store(0, Relaxed);
        let done = &caller.done[call as usize];
        for (sum, more) in done.iter().zip([1, ns, caller.bytes.load(Relaxed)]) {
            // (Nobody else adds to it.)
            sum.store(sum.load(Relaxed) + more, Relaxed);
        }
        caller.longest[call as usize].fetch_max(ns, Relaxed);
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }
}

/// A call a thread is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Under {
    pub(crate) thread: u32,
    pub(crate) call: Call,
    pub(crate) us: u64,
    pub(crate) bytes: u64,
}

/// The one that has lasted longest at `now`, of all threads.
pub(crate) fn under_way(now: u64) -> Option<Under> {
    let in_one = known().iter().filter_map(|c| {
        let since = c.since.load(Relaxed);
        let under = Under {
            thread: c.thread.load(Relaxed),
            call: Call::from(c.call.load(Relaxed))?,
            us: now.saturating_sub(since),
            bytes: c.bytes.load(Relaxed),
        };
        (since != 0).then_some(under)
    });
    in_one.max_by_key(|u| u.us)
}

/// What a thread's calls of one kind came to in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Came {
    pub(crate) thread: u32,
    pub(crate) call: Call,
    pub(crate) n: u64,
    pub(crate) ns: u64,
    pub(crate) bytes: u64,
    pub(crate) longest_ns: u64,
}

/// Those that ended since the last time this was asked: once a frame, by the presenting thread.
pub(crate) fn since_last() -> Vec<Came> {
    static BEFORE: Mutex<Vec<[[u64; 3]; CALLS]>> = Mutex::new(Vec::new());
    let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut came = Vec::new();
    for (i, caller) in known().iter().enumerate() {
        if before.len() == i {
            before.push([[0; 3]; CALLS]);
        }
        for (kind, was) in before[i].iter_mut().enumerate() {
            let now = caller.done[kind].each_ref().map(|n| n.load(Relaxed));
            let [n, ns, bytes] = std::array::from_fn(|k| now[k].saturating_sub(was[k]));
            if n == 0 {
                continue;
            }
            *was = now;
            let longest_ns = caller.longest[kind].swap(0, Relaxed);
            let (thread, call) = (caller.thread.load(Relaxed), Call::from(kind as u32).expect("one of them"));
            came.push(Came { thread, call, n, ns, bytes, longest_ns });
        }
    }
    came
}

/// The lines of frame `frame`: a thread each, the one with the most time first. (`name`: how the
/// lines name a thread.)
pub(crate) fn log(came: &[Came], frame: u64, name: impl Fn(u32) -> String) {
    /// Threads told by themselves, and the least time of one that is.
    const MOST: usize = 10;
    const LEAST_NS: u64 = 20_000;
    let mut threads: Vec<(u32, u64)> = Vec::new();
    for c in came {
        match threads.iter_mut().find(|(thread, _)| *thread == c.thread) {
            Some((_, ns)) => *ns += c.ns,
            None => threads.push((c.thread, c.ns)),
        }
    }
    threads.sort_by_key(|&(_, ns)| std::cmp::Reverse(ns));
    let told = threads.iter().take(MOST).filter(|t| t.1 >= LEAST_NS).count();
    let ms = |ns: u64| ns as f64 / 1e6;
    let line = |thread: &str, of: &[&Came]| {
        let calls: Vec<String> = of
            .iter()
            .map(|c| {
                let mib = c.bytes as f64 / f64::from(1 << 20);
                format!("{} {} {:.2} {mib:.1} {:.2}", c.call.name(), c.n, ms(c.ns), ms(c.longest_ns))
            })
            .collect();
        let sum = |of_one: fn(&Came) -> u64| of.iter().map(|c| of_one(c)).sum::<u64>();
        tracing::info!(
            frame,
            thread,
            n = sum(|c| c.n),
            ms = %format!("{:.2}", ms(sum(|c| c.ns))),
            calls = calls.join(", ").as_str(),
            "frame memory"
        );
    };
    for &(thread, _) in &threads[..told] {
        let mut of: Vec<&Came> = came.iter().filter(|c| c.thread == thread).collect();
        of.sort_by_key(|c| std::cmp::Reverse(c.ns));
        line(&name(thread), &of);
    }
    // All the others in one.
    let mut rest: Vec<Came> = Vec::new();
    for c in came.iter().filter(|c| threads[told..].iter().any(|t| t.0 == c.thread)) {
        match rest.iter_mut().find(|r| r.call == c.call) {
            Some(r) => {
                (r.n, r.ns, r.bytes) = (r.n + c.n, r.ns + c.ns, r.bytes + c.bytes);
                r.longest_ns = r.longest_ns.max(c.longest_ns);
            }
            None => rest.push(*c),
        }
    }
    if !rest.is_empty() {
        line("others", &rest.iter().collect::<Vec<_>>());
    }
}

#[cfg(test)]
mod tests;
