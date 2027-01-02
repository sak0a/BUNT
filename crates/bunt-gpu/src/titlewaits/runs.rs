//! What a thread did since its last long wait, for the way back from a long frame ([`super::path`]).
//!
//! A thread that held a frame up for long had more to do, or as much and got on slower, or was
//! ready with no processor for it. From the two ends of the time all three look the same. So a few
//! counts are read when a long wait of a thread's ends, and again when that thread ends one of
//! another's that has stood for long. What lies between goes with the wait it ended:
//!
//! - the cycles Windows counts for the thread, as time on a processor. They go by the processor's
//!   fixed clock and not by what gets done: a thread that shares its core has as many;
//! - its time in shorter waits, and how much of that it polled (`BUNT_WAIT_SPIN_US`), which is on
//!   its processor too. What is left it was ready and had no processor;
//! - what the title recorded on it: the phases, and the draws and dispatches. Fewer of those in a
//!   millisecond on a processor than usual is slower work, as many is more of it;
//! - what else went on: processors of the PC with nothing to do, storage threads in a read, other
//!   threads that record or that poll, and at the end the title's workers awake and the jobs that
//!   wait for one.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows_sys::Win32::System::Threading::{GetCurrentProcessorNumber, GetCurrentThread, GetThreadPriority};

use super::{held, on};
use crate::host::now_us;

/// How many threads are at something, summed up over time.
struct Level(Mutex<[u64; 3]>);

impl Level {
    const fn new() -> Self {
        Level(Mutex::new([0; 3]))
    }

    /// The microseconds of all of them so far. From now on `more` of them are.
    fn so_far(&self, more: i64) -> u64 {
        let mut level = held(&self.0);
        let now = now_us();
        let [sum, since, count] = *level;
        let sum = sum + count * now.saturating_sub(since);
        *level = [sum, now, count.wrapping_add_signed(more)];
        sum
    }
}

/// Storage threads in a read, and threads that record a phase of the title's.
static READS: Level = Level::new();
static RECORDING: Level = Level::new();

/// This thread counts there until this is dropped.
#[must_use]
pub(crate) struct Counts(Option<&'static Level>);

impl Counts {
    fn at(level: &'static Level) -> Self {
        Counts(on().then(|| {
            level.so_far(1);
            level
        }))
    }
}

impl Drop for Counts {
    fn drop(&mut self) {
        if let Some(level) = self.0 {
            level.so_far(-1);
        }
    }
}

/// A storage thread is in a read.
pub(crate) fn reads() -> Counts {
    Counts::at(&READS)
}

/// The nanoseconds all threads have polled ahead of their waits.
static POLLS: AtomicU64 = AtomicU64::new(0);

/// This thread has polled since `began`, within a wait of the title's.
#[inline]
pub fn polled(began: Instant) {
    if on() {
        let ns = began.elapsed().as_nanos() as u64;
        POLLED.set(POLLED.get() + ns);
        POLLS.fetch_add(ns, Relaxed);
    }
}

/// How long this thread has so far. For the tests of what tells it.
#[doc(hidden)]
pub fn polls_ns() -> u64 {
    POLLED.get()
}

static WORKERS: OnceLock<fn() -> Option<[u32; 2]>> = OnceLock::new();

/// Who can tell the title's job workers that are awake and the jobs that wait for one.
pub fn workers_by(look: fn() -> Option<[u32; 2]>) {
    let _ = WORKERS.set(look);
}

/// Counts that go up, read by a thread of itself.
#[derive(Clone, Copy, Default)]
struct Reading {
    at: u64,
    /// The processor's fixed clock, in which cycles are counted.
    ticks: u64,
    /// This thread's cycles, and those of all processors with nothing to do. None: not told (Wine).
    cycles: Option<u64>,
    idle: Option<u64>,
    processor: u32,
    reads: u64,
    recording: u64,
    commands: u32,
    /// In nanoseconds: this thread's, and that of all.
    polled: u64,
    polls: u64,
}

impl Reading {
    fn now() -> Self {
        use windows_sys::Win32::System::WindowsProgramming::{QueryIdleProcessorCycleTime, QueryThreadCycleTime};
        let (mut cycles, mut idle) = (0, [0; 64]);
        let mut size = size_of_val(&idle) as u32;
        // SAFETY: plain queries, the second into so many bytes of ours. (Wine has none like it, and
        // a call ends the program.)
        let (told, idles, processor) = unsafe {
            let told = QueryThreadCycleTime(GetCurrentThread(), &mut cycles) != 0;
            let idles = !crate::host::on_wine() && QueryIdleProcessorCycleTime(&mut size, idle.as_mut_ptr()) != 0;
            (told, idles, GetCurrentProcessorNumber())
        };
        Reading {
            at: now_us(),
            ticks: crate::frame_trace::tail::ticks(),
            cycles: told.then_some(cycles),
            idle: idles.then(|| idle.iter().take(size as usize / 8).sum()),
            processor,
            reads: READS.so_far(0),
            recording: RECORDING.so_far(0),
            commands: COMMANDS.get(),
            polled: POLLED.get(),
            polls: POLLS.load(Relaxed),
        }
    }
}

/// The time since a thread's last long wait ended.
#[derive(Clone, Copy, Default)]
struct Run {
    begin: Reading,
    waited: u64,
    /// Until when it was in a wait last, of any length.
    straight_from: u64,
    phases: u32,
    /// Its phases together, and the longest of them.
    recorded: u64,
    longest: Phase,
}

/// One the title records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Phase {
    number: u32,
    us: u64,
    commands: u32,
}

thread_local! {
    static RUN: Cell<Option<Run>> = const { Cell::new(None) };
    /// The phase it records: its number, since when, and the commands before it.
    static PHASE: Cell<Option<(u32, u64, u32)>> = const { Cell::new(None) };
    /// Draws and dispatches it has recorded.
    static COMMANDS: Cell<u32> = const { Cell::new(0) };
    /// Dispatches it has noted on lists for a compute queue.
    static BESIDE: Cell<u32> = const { Cell::new(0) };
    /// The nanoseconds it has polled ahead of its waits.
    static POLLED: Cell<u64> = const { Cell::new(0) };
}

/// A wait of this thread's has ended after `us`: one that was `long` begins anew.
pub(super) fn waited(us: u64, long: bool) {
    let run = if long {
        let begin = Reading::now();
        super::workers::ended(true, || begin.at);
        Run { begin, straight_from: begin.at, ..Run::default() }
    } else {
        super::workers::ended(false, || 0);
        let Some(run) = RUN.get() else { return };
        Run { waited: run.waited + us, straight_from: now_us(), ..run }
    };
    RUN.set(Some(run));
}

/// This thread records a draw or a dispatch.
#[inline]
pub(crate) fn command() {
    if on() {
        COMMANDS.set(COMMANDS.get().wrapping_add(1));
    }
}

static COUNTS_BESIDE: AtomicBool = AtomicBool::new(false);

/// From now on [`beside_so_far`] counts, where lists are noted (`BUNT_NOTED_LISTS`).
pub fn count_beside() {
    COUNTS_BESIDE.store(true, Relaxed);
}

/// How many dispatches this thread has noted on lists for a compute queue.
pub fn beside_so_far() -> u32 {
    BESIDE.get()
}

/// This thread notes a dispatch on a list that `is_compute` is asked about.
#[inline]
pub(crate) fn dispatched(is_compute: impl FnOnce() -> bool) {
    if COUNTS_BESIDE.load(Relaxed) && is_compute() {
        BESIDE.set(BESIDE.get().wrapping_add(1));
    }
}

/// This thread records phase `number` of the title's until what this returns is dropped.
#[must_use]
pub struct Records(Counts);

pub fn records(number: u32) -> Records {
    // (One within another is part of it.)
    if !on() || PHASE.get().is_some() {
        return Records(Counts(None));
    }
    PHASE.set(Some((number, now_us(), COMMANDS.get())));
    Records(Counts::at(&RECORDING))
}

impl Drop for Records {
    fn drop(&mut self) {
        if self.0.0.is_some() {
            let phase = PHASE.take();
            RUN.set(RUN.get().map(|run| run.recorded_too(phase, now_us(), COMMANDS.get())));
        }
    }
}

impl Run {
    /// With `phase`, which ends or is told at `now`, as far as it lies within.
    fn recorded_too(mut self, phase: Option<(u32, u64, u32)>, now: u64, commands: u32) -> Self {
        let Some((number, since, before)) = phase else { return self };
        let (since, before) = if since < self.begin.at { (self.begin.at, self.begin.commands) } else { (since, before) };
        let phase = Phase { number, us: now.saturating_sub(since), commands: commands.wrapping_sub(before) };
        self.phases += 1;
        self.recorded += phase.us;
        if phase.us >= self.longest.us {
            self.longest = phase;
        }
        self
    }

    fn until(&self, now: &Reading, workers: Option<[u32; 2]>) -> Ran {
        let begin = &self.begin;
        let us = now.at.saturating_sub(begin.at);
        let ticks = now.ticks.saturating_sub(begin.ticks);
        // Of `sum` that goes up by `whole` a thread or processor: how many it were on average, in tenths.
        let many = |sum: u64, whole: u64| (sum * 10 + whole / 2).checked_div(whole).unwrap_or(0) as u32;
        let polled = now.polled.saturating_sub(begin.polled);
        let between = |a: Option<u64>, b: Option<u64>| Some(a?.saturating_sub(b?));
        Ran {
            us,
            on_us: between(now.cycles, begin.cycles)
                .and_then(|c| (u128::from(c) * u128::from(us)).checked_div(ticks.into()))
                .map(|on| on as u64),
            waited_us: self.waited,
            polled_us: polled / 1000,
            straight_us: now.at.saturating_sub(self.straight_from),
            processors: [begin.processor, now.processor],
            priority: 0,
            idle: between(now.idle, begin.idle).map(|c| many(c, ticks)),
            reads: many(now.reads.saturating_sub(begin.reads), us),
            recording: many(now.recording.saturating_sub(begin.recording).saturating_sub(self.recorded), us),
            polling: many(now.polls.saturating_sub(begin.polls).saturating_sub(polled), us * 1000),
            commands: now.commands.wrapping_sub(begin.commands),
            phases: self.phases,
            longest: self.longest,
            workers,
        }
    }
}

/// What a thread did from the end of its last long wait on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    us: u64,
    on_us: Option<u64>,
    waited_us: u64,
    /// The part of those it polled.
    polled_us: u64,
    /// Since its last wait of any length.
    straight_us: u64,
    /// The one it began on and the one it ended on, and its own priority then.
    processors: [u32; 2],
    priority: i32,
    /// On average, in tenths: processors with nothing to do, storage threads in a read, other
    /// threads that record, and other ones that poll ahead of a wait.
    idle: Option<u32>,
    reads: u32,
    recording: u32,
    polling: u32,
    commands: u32,
    phases: u32,
    longest: Phase,
    workers: Option<[u32; 2]>,
}

/// This thread's, until now.
pub(super) fn so_far() -> Option<Ran> {
    let (run, now) = (RUN.get()?, Reading::now());
    let run = run.recorded_too(PHASE.get(), now.at, now.commands);
    // SAFETY: a plain query of this thread's own state.
    let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
    Some(Ran { priority, ..run.until(&now, WORKERS.get().and_then(|look| look())) })
}

/// The phase this thread records. For the tests of what tells them.
#[doc(hidden)]
pub fn phase() -> Option<u32> {
    PHASE.get().map(|p| p.0)
}

impl Ran {
    pub(super) fn log(&self, frame: u64, thread: &str) {
        let ms = |us: u64| super::ms(us);
        let many = |tenths: u32| format!("{:.1}", f64::from(tenths) / 10.0);
        let recorded = self.phases > 0;
        tracing::info!(
            frame,
            thread,
            ms = %ms(self.us),
            on_ms = self.on_us.map(ms).as_deref().map(tracing::field::display),
            waited_ms = %ms(self.waited_us),
            polled_ms = %format!("{:.2}", self.polled_us as f64 / 1e3),
            straight_ms = %ms(self.straight_us),
            from = self.processors[0],
            to = self.processors[1],
            priority = self.priority,
            idle = self.idle.map(many).as_deref().map(tracing::field::display),
            reads = %many(self.reads),
            recording = %many(self.recording),
            polling = %many(self.polling),
            commands = self.commands,
            phases = self.phases,
            phase = recorded.then_some(self.longest.number),
            phase_ms = recorded.then(|| ms(self.longest.us)).as_deref().map(tracing::field::display),
            phase_commands = recorded.then_some(self.longest.commands),
            awake = self.workers.map(|w| w[0]),
            queued = self.workers.map(|w| w[1]),
            "frame ran"
        );
    }
}

#[cfg(test)]
mod tests;
