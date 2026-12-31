//! What a usual frame's recording is made of, and what a part of it is worth to the frame.
//!
//! The title records a frame as some fifty jobs, its render phases, on five threads of its own, and its render
//! thread goes on when the last is done (`frame_run_render_phases`). Where the card does not hold the game up that
//! is the longest stretch of a frame. How long it has to be is a sum by the threads, or one long job, or jobs that
//! wait for one another, and each asks for another remedy. The trace of long frames tells the way back from one
//! frame, not this.
//!
//! - `JAXE_RECORD_TIMES=1`: every ten seconds the log has the usual frame's stretches, its jobs, and how long the
//!   same jobs take on five to eight threads if none has to wait: in their order, with the longest first, and with
//!   the longest in two halves. (That a job takes no longer beside more threads is assumed.)
//! - `JAXE_RECORD_DELAY=<phase>:<us>`, `run:<us>` or `all:<percent>` slows that phase, the render thread ahead of
//!   the phases, or every phase by a part of its own time, for 64 frames of 128, and says how much of it shows in
//!   the frame: near all of it, and time taken off there is won. Near none, and it is not, however long the job is.
//!   (After Mandy, `LEONIDA_PHASE_DELAY`, GPL-3.0-or-later. No code was taken.)
//!
//! Without them the title's code is not touched for this. With them a job costs one short lock.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Frames of one turn of [`What`], and those left out at its begin: what was begun before is still under way.
const TURN: u64 = 64;
const SETTLE: u64 = 4;
/// Microseconds between two reports, and the phases each names.
const EACH: u64 = 10_000_000;
const NAMED: usize = 14;

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Phase(u32, u64),
    Run(u64),
    All(u64),
}

/// `JAXE_RECORD_DELAY`: a phase's number or `run` and microseconds, up to 20,000, or `all` and a percentage, up to 100.
fn delay(value: Option<&str>) -> Option<What> {
    let (what, much) = value?.split_once(':')?;
    let much: u64 = much.trim().parse().ok().filter(|&n| n > 0)?;
    match what.trim() {
        "all" => (much <= 100).then_some(What::All(much)),
        _ if much > 20_000 => None,
        "run" => Some(What::Run(much)),
        phase => Some(What::Phase(phase.parse().ok()?, much)),
    }
}

struct Asked {
    times: bool,
    delay: Option<What>,
    since: Instant,
}

fn asked() -> &'static Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    ASKED.get_or_init(|| {
        let asked = std::env::var("JAXE_RECORD_DELAY").ok();
        let delay = delay(asked.as_deref());
        if let (Some(asked), None) = (&asked, delay)
            && !matches!(asked.trim(), "" | "0")
        {
            tracing::warn!(
                "recording: JAXE_RECORD_DELAY={asked} is no <phase>:<us>, run:<us> or all:<percent>, nothing is slowed"
            );
        }
        let times = delay.is_some() || std::env::var("JAXE_RECORD_TIMES").is_ok_and(|v| v.trim() == "1");
        Asked { times, delay, since: Instant::now() }
    })
}

pub(crate) fn wanted() -> bool {
    asked().times
}

fn now() -> u64 {
    asked().since.elapsed().as_micros() as u64
}

fn spin(us: u64) {
    let until = now() + us;
    while now() < until {
        std::hint::spin_loop();
    }
}

/// One phase recorded, in microseconds since the start.
#[derive(Clone, Copy)]
struct Job {
    frame: u64,
    phase: Option<u32>,
    /// When a recording thread took it from the title's queue. None: the render thread's own.
    taken: Option<u64>,
    /// When its phase was called: until then it waited for another job.
    begin: u64,
    end: u64,
}

/// The stretches of one frame.
#[derive(Clone, Copy)]
struct Sum {
    /// From the title's call for all phases to its next one, and that call's own time.
    period: u64,
    run: u64,
    /// All queued jobs without their waits, those waits, and the phases the render thread recorded itself.
    busy: u64,
    waited: u64,
    own: u64,
    /// [`pool`] by [`THREADS`], for the jobs in their order, the longest first, and that one in halves.
    pools: [[u64; THREADS.len()]; 3],
}

const THREADS: [usize; 4] = [5, 6, 7, 8];

/// The jobs of one phase over the frames of a report.
struct Phase {
    phase: Option<u32>,
    jobs: u64,
    us: u64,
    /// After the frame's begin, and how often it was the last to end.
    after: u64,
    last: u64,
}

#[derive(Default)]
struct Frames {
    number: u64,
    /// When this frame began, and how long the title's call for its phases took.
    begin: u64,
    run: u64,
    jobs: Vec<Job>,
    /// Jobs that ended when their frame was over.
    late: u64,
    sums: Vec<Sum>,
    phases: Vec<Phase>,
    /// Frames' periods in the turn there is, and the medians of all turns, without the delay and with it.
    turn: Vec<u64>,
    turns: [Vec<u64>; 2],
    said: u64,
}

/// How long `threads` need for `jobs`, each taken in its turn by the first that is free.
fn pool(jobs: &[u64], threads: usize) -> u64 {
    let mut free = [0; 8];
    let free = &mut free[..threads];
    for job in jobs {
        *free.iter_mut().min().expect("a thread") += job;
    }
    free.iter().copied().max().unwrap_or(0)
}

fn median(of: impl IntoIterator<Item = u64>) -> u64 {
    let mut of: Vec<u64> = of.into_iter().collect();
    let middle = of.len() / 2;
    if of.is_empty() { 0 } else { *of.select_nth_unstable(middle).1 }
}

/// Whether frame `number` is slowed.
fn slowed(number: u64) -> bool {
    number / TURN % 2 == 1
}

impl Frames {
    /// The title calls for all phases of the next frame.
    fn begins(&mut self, at: u64) -> u64 {
        if !self.jobs.is_empty() {
            self.close(at);
        }
        self.jobs.clear();
        self.number += 1;
        (self.begin, self.run) = (at, 0);
        self.number
    }

    fn recorded(&mut self, job: Job) {
        if job.frame == self.number {
            self.jobs.push(job);
        } else {
            self.late += 1;
        }
    }

    fn close(&mut self, next: u64) {
        let begin = self.begin;
        self.jobs.sort_unstable_by_key(|j| j.taken.unwrap_or(j.begin));
        let last = self.jobs.iter().enumerate().max_by_key(|(_, j)| j.end).map(|(i, _)| i);
        for (i, job) in self.jobs.iter().enumerate() {
            let at = self.phases.iter().position(|p| p.phase == job.phase).unwrap_or_else(|| {
                self.phases.push(Phase { phase: job.phase, jobs: 0, us: 0, after: 0, last: 0 });
                self.phases.len() - 1
            });
            let p = &mut self.phases[at];
            p.jobs += 1;
            p.us += job.end - job.begin;
            p.after += job.begin.saturating_sub(begin);
            p.last += u64::from(Some(i) == last);
        }
        let queued = || self.jobs.iter().filter_map(|j| Some((j, j.taken?)));
        let mut lengths: Vec<u64> = queued().map(|(j, _)| j.end - j.begin).collect();
        let (busy, waited) = (lengths.iter().sum(), queued().map(|(j, taken)| j.begin - taken).sum());
        let own = self.jobs.iter().filter(|j| j.taken.is_none()).map(|j| j.end - j.begin).sum();
        let mut pools = [THREADS.map(|n| pool(&lengths, n)); 3];
        lengths.sort_unstable_by(|a, b| b.cmp(a));
        pools[1] = THREADS.map(|n| pool(&lengths, n));
        if let Some(longest) = lengths.first().copied() {
            lengths[0] = longest.div_ceil(2);
            lengths.push(longest / 2);
            lengths.sort_unstable_by(|a, b| b.cmp(a));
            pools[2] = THREADS.map(|n| pool(&lengths, n));
        }
        let period = next - begin;
        self.sums.push(Sum { period, run: self.run, busy, waited, own, pools });
        if self.number % TURN >= SETTLE {
            self.turn.push(period);
        }
        if (self.number + 1).is_multiple_of(TURN) {
            let turn = std::mem::take(&mut self.turn);
            self.turns[usize::from(slowed(self.number))].push(median(turn));
        }
    }

    /// What there is to say at `at`, if it is time, and begins anew.
    fn report(&mut self, at: u64, what: Option<What>, name: impl Fn(u32) -> String) -> Vec<String> {
        if at < self.said + EACH || self.sums.is_empty() {
            return Vec::new();
        }
        self.said = at;
        let (sums, mut phases) = (std::mem::take(&mut self.sums), std::mem::take(&mut self.phases));
        let ms = |of: &dyn Fn(&Sum) -> u64| median(sums.iter().map(of)) as f64 / 1e3;
        let frames = sums.len() as f64;
        let pools = |i: usize| {
            (0..THREADS.len()).map(|n| format!("{:.1}", ms(&|s| s.pools[i][n]))).collect::<Vec<_>>().join(" / ")
        };
        let mut out = vec![format!(
            "the usual of {} frames: {:.2} ms from one to the next, {:.2} of it for all phases and {:.2} outside them. The queued jobs \
             took {:.2} ms together and waited {:.2} for others, the render thread's own phases took {:.2}. {} jobs ended late",
            sums.len(),
            ms(&|s| s.period),
            ms(&|s| s.run),
            ms(&|s| s.period - s.run),
            ms(&|s| s.busy),
            ms(&|s| s.waited),
            ms(&|s| s.own),
            std::mem::take(&mut self.late),
        )];
        out.push(format!(
            "the same queued jobs with nothing to wait for, ms on 5 / 6 / 7 / 8 threads: {} in their order, {} the longest first, {} \
             with the longest in two halves", pools(0), pools(1), pools(2),
        ));
        phases.sort_by_key(|p| std::cmp::Reverse(p.us));
        out.push(format!(
            "phases by time, ms a frame (jobs a frame, begun after ms, last to end): {}",
            phases
                .iter()
                .take(NAMED)
                .map(|p| format!(
                    "{} {:.2} ({:.1}, {:.1}, {:.0} %)",
                    p.phase.map_or("no phase".into(), &name),
                    p.us as f64 / 1e3 / frames,
                    p.jobs as f64 / frames,
                    p.after as f64 / 1e3 / p.jobs as f64,
                    p.last as f64 * 100.0 / frames,
                ))
                .collect::<Vec<_>>()
                .join("; "),
        ));
        if let (Some(what), [without, with]) = (what, &self.turns)
            && !with.is_empty()
        {
            // Neighbours are compared, so a street that is busier counts on both sides.
            let more: Vec<f64> = with.iter().zip(without).map(|(w, o)| *w as f64 - *o as f64).collect();
            let (n, mean) = (more.len() as f64, more.iter().sum::<f64>() / more.len() as f64);
            let spread = more.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
            out.push(format!(
                "{what:?}: a frame takes {:.2} ms more with it, give or take {:.2}, over {n} pairs of {TURN} frames",
                mean / 1e3,
                2.0 * (spread / n).sqrt() / 1e3,
            ));
        }
        out
    }
}

static FRAMES: Mutex<Option<Frames>> = Mutex::new(None);
/// The number of the frame there is.
static FRAME: AtomicU64 = AtomicU64::new(0);

fn frames<T>(with: impl FnOnce(&mut Frames) -> T) -> T {
    with(FRAMES.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

/// The title's call for all phases of a frame, on its render thread.
pub(crate) fn run(original: impl FnOnce() -> u64) -> u64 {
    if !wanted() {
        return original();
    }
    let begin = now();
    let (number, lines) = frames(|f| (f.begins(begin), f.report(begin, asked().delay, crate::hooks::phase_name)));
    FRAME.store(number, Ordering::Relaxed);
    for line in lines {
        tracing::info!("recording: {line}");
    }
    if let Some(What::Run(us)) = asked().delay.filter(|_| slowed(number)) {
        spin(us);
    }
    let result = original();
    frames(|f| f.run = now() - begin);
    result
}

thread_local! {
    /// The job this thread is at.
    static JOB: Cell<Option<Job>> = const { Cell::new(None) };
}

/// This thread is at a job, or at a phase within one, as long as this lives.
pub(crate) struct At {
    /// The job ends with it.
    job: bool,
    /// The phase it is.
    phase: Option<(u32, u64)>,
}

/// The job this thread is at and its phase, for the tests of what tells it.
#[cfg(test)]
pub(crate) fn told() -> Option<Option<u32>> {
    JOB.get().map(|j| j.phase)
}

fn job(taken: Option<u64>) {
    JOB.set(Some(Job { frame: FRAME.load(Ordering::Relaxed), phase: None, taken, begin: 0, end: 0 }));
}

/// A recording thread runs what it took from the title's queue.
pub(crate) fn task() -> At {
    if wanted() {
        job(Some(now()));
    }
    At { job: wanted(), phase: None }
}

/// A phase is recorded, in a task or by the render thread itself.
pub(crate) fn phase(phase: u32) -> At {
    // (One within another is part of it.)
    if !wanted() || JOB.get().is_some_and(|j| j.phase.is_some()) {
        return At { job: false, phase: None };
    }
    let own = JOB.get().is_none();
    if own {
        job(None);
    }
    let begin = now();
    JOB.set(JOB.get().map(|j| Job { phase: Some(phase), begin, ..j }));
    At { job: own, phase: Some((phase, begin)) }
}

/// What phase `phase` gets longer by when it took `us` microseconds.
fn longer(what: Option<What>, phase: u32, us: u64) -> u64 {
    match what {
        Some(What::Phase(one, more)) if one == phase => more,
        Some(What::All(percent)) => us * percent / 100,
        _ => 0,
    }
}

impl Drop for At {
    fn drop(&mut self) {
        if let Some((phase, begin)) = self.phase
            && JOB.get().is_some_and(|j| slowed(j.frame))
        {
            spin(longer(asked().delay, phase, now() - begin));
        }
        if self.job
            && let Some(job) = JOB.take()
        {
            let end = now();
            let begin = if job.phase.is_some() { job.begin } else { job.taken.unwrap_or(end) };
            frames(|f| f.recorded(Job { begin, end, ..job }));
        }
    }
}

/// `frame_run_render_phases` as it was.
static RUN: AtomicUsize = AtomicUsize::new(0);

extern "system" fn run_phases(list: usize, b: usize, c: usize, d: usize) -> u64 {
    // SAFETY: the address the detour stored, of the function's moved start.
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(RUN.load(Ordering::Acquire)) };
    run(|| original(list, b, c, d))
}

/// Call after [`crate::subrender::recording_threads`], whose own hook of the function tells [`run`] where it is
/// placed, and before the title runs.
pub fn install(hash: &str, base: usize) {
    if !wanted() {
        return;
    }
    tracing::info!(delay = ?asked().delay, "recording: the title's render phases are timed (JAXE_RECORD_TIMES, JAXE_RECORD_DELAY)");
    let Some(s) = jaxe_game::hooks::hooks(hash).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (frame_run_render_phases): no recording times");
        return;
    };
    if crate::subrender::runs_phases() {
        return;
    }
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title code runs yet.
    let placed = unsafe {
        match jaxe_loader::function_ends(base, &[s.run_phases as u32])[0] {
            Some(end) => jaxe_loader::detour_found(
                base + s.run_phases,
                base + end as usize,
                run_phases as *const () as usize,
                &RUN,
            )
            .map_err(|e| e.to_string()),
            None => Err("no function of the image".into()),
        }
    };
    if let Err(e) = placed {
        tracing::warn!(
            "hook: frame_run_render_phases at title+{:#x} not placed: {e}: no recording times",
            s.run_phases
        );
    }
}

#[cfg(test)]
#[path = "recording/tests.rs"]
mod tests;
