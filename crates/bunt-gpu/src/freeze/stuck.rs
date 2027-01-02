//! Where a job worker of the title's stands that gets nowhere, or one of the threads its frame goes
//! through (`BUNT_FRAME_STUCK=<ms>`, from 2 to 100, with `BUNT_FRAME_TRACE=<ms>`; nothing otherwise).
//!
//! A long frame can wait for a task that a worker holds, and the worker is for most of that time
//! neither on a processor nor in a wait that is noted (`crate::titlewaits`). What it stands at then
//! is not known to anything of ours: a page it touches, a lock of Windows', one of the engine's
//! that nobody notes, a call of the driver's.
//!
//! So a thread looks once a millisecond at the workers that are awake for so long already and in no
//! noted wait. Of each it asks the system what the thread does and, where that is not the same as at
//! the look before, reads where it stands ([`super::stacks`]: the thread is stopped for some
//! microseconds, with no lock taken and nothing allocated meanwhile). With it goes what could hold
//! it: the engine's call for memory that lasts longest (`crate::memcalls`) and who has the engine's
//! locks. One that runs is read once and then now and then, for the name of its job.
//!
//! It is written with the frames it lies in, a line for each place.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::judge::{STATE_NAMES, State};
use super::{held, stacks, standing, system};
use crate::host::now_us;
use crate::memcalls::{self, Under};
use crate::stall::Doing;
use crate::titlewaits::workers::{Awake, MOST, awake, known};
use crate::titlewaits::{LOCKS, locks_held};

/// Between two looks, and what one stands for at the most: later ones were held up themselves.
const LOOK_US: u64 = 1_000;
const APART_US: u64 = 3_000;
/// No thread is stopped any more in a look that has taken so long.
const READS_US: u64 = 500;
/// Looks at one that runs from one reading of its place to the next.
const RUNS: u32 = 8;
/// Places of a thread that are read, and those of them that are told: the innermost, and those in
/// the title from both ends.
const DEEP: usize = 64;
const INNER: usize = 8;
const TITLE: [usize; 2] = [6, 6];

/// Where a worker stood, from the first look to the last that found it so.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stuck {
    pub(crate) thread: u32,
    number: u32,
    /// Since when it was awake.
    awake: u64,
    from: u64,
    to: u64,
    /// The time the looks stand for.
    us: u64,
    looks: u32,
    state: State,
    reason: u32,
    switches: u32,
    noted: Option<&'static str>,
    /// From the innermost.
    frames: Vec<u64>,
    /// What reading them took: a long time is one in which the kernel would not be interrupted there.
    read_us: u64,
    /// The longest call for memory another thread was in, and the looks that found one.
    memory: Option<Under>,
    memory_looks: u32,
    /// Who had which of the engine's locks, by its place in [`LOCKS`], and the looks that found it so.
    lock: Option<(usize, u32)>,
    lock_looks: u32,
    /// Page faults of the process, and pages the PC read from the disk, meanwhile.
    faults: [u32; 2],
}

/// A run's stretches as they were found, the last ones.
const KEPT: usize = 2048;
static STRETCHES: Mutex<VecDeque<(u64, Stuck)>> = Mutex::new(VecDeque::new());
static NUMBERS: AtomicU64 = AtomicU64::new(1);

/// What `BUNT_FRAME_STUCK` asks for, in microseconds.
fn asked(value: Option<&str>) -> Option<u64> {
    let ms = value?.trim().parse::<u64>().ok()?;
    (2..=100).contains(&ms).then_some(ms * 1000)
}

/// Begins to look, if asked. The title's threads are known by their waits, so those are noted.
pub(crate) fn start() {
    static ONCE: OnceLock<()> = OnceLock::new();
    let value = std::env::var("BUNT_FRAME_STUCK").ok();
    let Some(least) = asked(value.as_deref()).filter(|_| crate::titlewaits::on()) else {
        if value.is_some_and(|v| !matches!(v.trim(), "" | "0")) {
            tracing::warn!("workers that get nowhere (BUNT_FRAME_STUCK): a number of milliseconds from 2 to 100 is needed, and BUNT_FRAME_TRACE=<ms> beside it; nobody looks");
        }
        return;
    };
    ONCE.get_or_init(|| {
        tracing::info!(
            from_ms = least / 1000,
            "workers that get nowhere are looked at once a millisecond, and stopped for a moment to read where (BUNT_FRAME_STUCK)"
        );
        let looks = move || {
            // SAFETY: this thread's own priority: with every processor taken it would see nothing.
            unsafe {
                use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            }
            let mut watcher = Watcher::new(least);
            let mut looks = 0u32;
            loop {
                watcher.look();
                looks = looks.saturating_add(1);
                #[cfg(test)]
                tests::LOOKED.store(looks, Relaxed);
                // (Some two minutes, in which the title has long begun to play.)
                if looks == 100_000 {
                    match known() {
                        0 => tracing::warn!("workers that get nowhere: none of the title's is known, so none is looked at (BUNT_FRAME_STUCK)"),
                        workers => tracing::info!(workers, "workers that get nowhere: so many are known (BUNT_FRAME_STUCK)"),
                    }
                }
                std::thread::sleep(Duration::from_micros(LOOK_US));
            }
        };
        if let Err(e) = std::thread::Builder::new().name("bunt-stuck".into()).spawn(looks) {
            tracing::warn!(error = %e, "workers that get nowhere: no thread to look");
        }
    });
}

/// What the system said of a worker at one look.
type Told = Option<system::Thread>;

struct Watcher {
    least: u64,
    stacks: stacks::Stacks,
    /// By the worker's place: the thread, open, and the stretch it is in.
    kept: [Option<system::Kept>; MOST],
    open: [u64; MOST],
    /// [`system::faults`] at the look before.
    faults: Option<[u32; 2]>,
}

/// Whether the worker stands as at the look before, so that its place need not be read again.
fn goes_on(last: &Stuck, seen: Told, awake: &Awake) -> bool {
    let same = |t: system::Thread| {
        t.state == last.state && if t.state == State::Running { !last.looks.is_multiple_of(RUNS) } else { t.switches == last.switches }
    };
    last.awake == awake.since && seen.is_some_and(same)
}

impl Stuck {
    /// Another look, at `now`, found it here.
    fn again(&mut self, now: u64, more: &Beside) {
        self.us += now.saturating_sub(self.to).min(APART_US);
        self.to = now;
        self.looks += 1;
        self.beside(more);
    }

    fn beside(&mut self, more: &Beside) {
        if let Some(under) = more.memory.filter(|u| u.thread != self.thread) {
            self.memory_looks += 1;
            if self.memory.is_none_or(|m| m.us < under.us) {
                self.memory = Some(under);
            }
        }
        // (One that it has itself holds nothing up.)
        let taken = (more.locks.iter().enumerate()).find(|&(_, &by)| by != 0 && by as u32 != self.thread);
        if let Some((lock, &by)) = taken {
            self.lock_looks += 1;
            self.lock = Some((lock, by as u32));
        }
        for (sum, faults) in self.faults.iter_mut().zip(more.faults) {
            *sum = sum.wrapping_add(faults);
        }
    }
}

/// What else went on at a look. The faults: since the look before.
#[derive(Clone, Copy, Default)]
struct Beside {
    memory: Option<Under>,
    locks: [u64; LOCKS.len()],
    faults: [u32; 2],
}

impl Watcher {
    fn new(least: u64) -> Self {
        Self { least, stacks: stacks::Stacks::deep(DEEP), kept: [const { None }; MOST], open: [0; MOST], faults: None }
    }

    fn look(&mut self) {
        let now = now_us();
        let mut all = awake();
        all.retain(|a| now.saturating_sub(a.since) >= self.least);
        for (at, open) in self.open.iter_mut().enumerate() {
            if !all.iter().any(|a| a.at == at) {
                *open = 0;
            }
        }
        if all.is_empty() {
            self.faults = None;
            return;
        }
        let faults = system::faults();
        let before = std::mem::replace(&mut self.faults, faults);
        let beside = Beside {
            memory: memcalls::under_way(now),
            locks: locks_held(),
            faults: faults.zip(before).map_or([0; 2], |(f, b)| std::array::from_fn(|i| f[i].wrapping_sub(b[i]))),
        };
        // First what the system says of all, which stops none of them.
        let seen: Vec<(Awake, Told)> = all.into_iter().map(|a| (a, self.ask(&a))).collect();
        for (a, told) in seen {
            let went_on = self.open[a.at] != 0
                && stretch(self.open[a.at], |last| {
                    let same = goes_on(last, told, &a);
                    if same {
                        last.again(now, &beside);
                    }
                    same
                });
            if went_on || now_us().saturating_sub(now) >= READS_US {
                continue;
            }
            self.read(a, told, now, &beside);
        }
    }

    fn ask(&mut self, a: &Awake) -> Told {
        let kept = &mut self.kept[a.at];
        if kept.is_none() {
            *kept = system::Kept::open(a.thread);
        }
        kept.as_ref().and_then(system::Kept::now)
    }

    /// Reads where `a` stands, and begins a stretch there unless it is the one it was in.
    fn read(&mut self, a: Awake, told: Told, now: u64, beside: &Beside) {
        let noted = crate::stall::noted_of(a.thread);
        let began = now_us();
        let frames = self.stacks.of(a.thread);
        let read_us = now_us().saturating_sub(began);
        // (It may have gone on meanwhile, into a wait that is noted.)
        if frames.is_empty() || !a.still() {
            return;
        }
        // While it could not be interrupted it stood there.
        let stood = if read_us >= LOOK_US { read_us } else { 0 };
        let told = told.unwrap_or_default();
        let went_on = self.open[a.at] != 0
            && stretch(self.open[a.at], |last| {
                let same = last.awake == a.since && last.state == told.state && last.frames == frames;
                if same {
                    last.again(now, beside);
                    (last.us, last.switches) = (last.us + stood, told.switches);
                }
                same
            });
        if went_on {
            return;
        }
        let mut new = Stuck {
            thread: a.thread,
            number: a.number,
            awake: a.since,
            from: now,
            to: now,
            us: LOOK_US + stood,
            looks: 1,
            state: told.state,
            reason: told.reason,
            switches: told.switches,
            noted: if noted.0 == Doing::Handler { Some("fault_handler") } else { standing::noted(noted.0, noted.1) },
            frames,
            read_us,
            ..Stuck::default()
        };
        new.beside(beside);
        let number = NUMBERS.fetch_add(1, Relaxed);
        self.open[a.at] = number;
        let mut kept = held(&STRETCHES);
        if kept.len() == KEPT {
            kept.pop_front();
        }
        kept.push_back((number, new));
    }
}

/// `with` the stretch of this number, false where it is gone.
fn stretch(number: u64, with: impl FnOnce(&mut Stuck) -> bool) -> bool {
    let mut kept = held(&STRETCHES);
    kept.iter_mut().rev().find(|(n, _)| *n == number).is_some_and(|(_, s)| with(s))
}

/// Those that lie in `[begin, end)`.
pub(crate) fn taken(begin: u64, end: u64) -> Vec<Stuck> {
    let kept = held(&STRETCHES);
    kept.iter().filter(|(_, s)| s.to + LOOK_US >= begin && s.from < end).map(|(_, s)| s.clone()).collect()
}

/// `KWAIT_REASON`, those that a thread of the title's can have.
fn reason(n: u32) -> &'static str {
    match n {
        0 | 7 => "executive",
        1 | 8 => "free_page",
        2 | 9 => "page_in",
        3 | 10 => "pool",
        4 | 11 => "sleep",
        5 | 12 => "suspended",
        6 | 13 => "user",
        15 => "queue",
        16 => "alpc_receive",
        17 => "alpc_reply",
        18 => "virtual_memory",
        19 => "page_out",
        22 => "terminated",
        23 => "swapped_out",
        26 => "kernel",
        27 => "resource",
        28 => "push_lock",
        29 => "mutex",
        30 => "quantum_end",
        31 => "dispatch",
        32 => "preempted",
        33 => "yield",
        34 => "fast_mutex",
        35 => "guarded_mutex",
        36 => "rundown",
        37 => "address",
        38 => "deferred_preempt",
        39 => "physical_fault",
        _ => "other",
    }
}

/// What it stands in: the call into the kernel its innermost place is, or a fault where the kernel
/// has it and it is in no call: a page it touched.
fn inside(s: &Stuck) -> Option<&'static str> {
    let call = s.frames.first().and_then(|&at| stacks::call(at));
    let in_the_kernel = matches!(s.state, State::KernelLock | State::PageIn | State::System);
    call.or_else(|| in_the_kernel.then_some("page_fault"))
}

impl Stuck {
    /// The same place, for the log: state, reason, and the innermost places.
    fn like(&self, other: &Stuck) -> bool {
        const SAME: usize = 3;
        let first = |s: &Stuck| s.frames.iter().take(SAME).copied().collect::<Vec<_>>();
        self.thread == other.thread
            && self.awake == other.awake
            && self.state == other.state
            && (self.state == State::Running || self.reason == other.reason)
            && (self.state == State::Running || first(self) == first(other))
    }

    fn and(&mut self, other: &Stuck) {
        self.to = self.to.max(other.to);
        self.us += other.us;
        self.looks += other.looks;
        self.memory_looks += other.memory_looks;
        self.lock_looks += other.lock_looks;
        self.read_us = self.read_us.max(other.read_us);
        if self.memory.map_or(0, |m| m.us) < other.memory.map_or(0, |m| m.us) {
            self.memory = other.memory;
        }
        self.lock = self.lock.or(other.lock);
        self.faults = std::array::from_fn(|i| self.faults[i].wrapping_add(other.faults[i]));
    }
}

/// The stretches of each place together, the longest first, and those that ran behind the others.
fn places(all: &[Stuck]) -> Vec<Stuck> {
    let mut places: Vec<Stuck> = Vec::new();
    for s in all {
        match places.iter_mut().find(|p| p.like(s)) {
            Some(place) => place.and(s),
            None => places.push(s.clone()),
        }
    }
    places.sort_by_key(|p| (p.state == State::Running, std::cmp::Reverse(p.us)));
    places
}

/// The lines of frame `frame`, which began at `begin`: a place each. (`name`: how the lines name a
/// thread.)
pub(crate) fn log(all: &[Stuck], frame: u64, begin: u64, name: impl Fn(u32) -> String) {
    const LINES: usize = 24;
    let ms = |us: u64| format!("{:.1}", us as f64 / 1e3);
    for s in places(all).iter().take(LINES) {
        let title: Vec<String> = s.frames.iter().filter_map(|&f| crate::titlewaits::in_title(f as usize)).map(|p| format!("{p:#x}")).collect();
        let title = if title.len() > TITLE[0] + TITLE[1] {
            format!("{} .. {}", title[..TITLE[0]].join(" "), title[title.len() - TITLE[1]..].join(" "))
        } else {
            title.join(" ")
        };
        let place = |f: u64| match crate::titlewaits::in_title(f as usize) {
            Some(at) => format!("title+{at:#x}"),
            None => stacks::place(f),
        };
        let stack: Vec<String> = s.frames.iter().take(INNER).map(|&f| place(f)).collect();
        let at = s.from as i64 - begin as i64;
        tracing::info!(
            frame,
            thread = name(s.thread).as_str(),
            worker = %format!("{}.{}", s.number / 100, s.number % 100),
            at_ms = %format!("{:.1}", at as f64 / 1e3),
            ms = %ms(s.us),
            looks = s.looks,
            awake_ms = %ms(s.from.saturating_sub(s.awake)),
            state = %STATE_NAMES[s.state as usize],
            reason = (!matches!(s.state, State::Running | State::Unknown)).then(|| reason(s.reason)).map(tracing::field::display),
            inside = inside(s).map(tracing::field::display),
            noted = s.noted.map(tracing::field::display),
            read_ms = (s.read_us >= LOOK_US).then(|| ms(s.read_us)).map(tracing::field::display),
            memory = s.memory.map(|m| format!("{} {} {:.1} {}", m.call.name(), ms(m.us), m.bytes as f64 / f64::from(1 << 20), name(m.thread))).as_deref(),
            memory_looks = (s.memory_looks > 0).then_some(s.memory_looks),
            lock = s.lock.map(|(lock, by)| format!("{} {}", LOCKS[lock].name(), name(by))).as_deref(),
            lock_looks = (s.lock_looks > 0).then_some(s.lock_looks),
            faults = s.faults[0],
            disk_pages = s.faults[1],
            title = title.as_str(),
            stack = stack.join(" < ").as_str(),
            "frame stuck"
        );
    }
}

#[cfg(test)]
mod tests;
