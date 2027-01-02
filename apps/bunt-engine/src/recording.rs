//! What a usual frame's recording is made of, and what a part of it is worth to the frame.
//!
//! The title records a frame as some fifty jobs, its render phases, on five threads of its own, and its render
//! thread goes on when the last is done (`frame_run_render_phases`). Where the card does not hold the game up that
//! is the longest stretch of a frame. How long it has to be is a sum by the threads, or one long job, or jobs that
//! wait for one another, and each asks for another remedy. The trace of long frames tells the way back from one
//! frame, not this.
//!
//! - `BUNT_RECORD_TIMES=1`: every ten seconds the log has the usual frame's stretches, its jobs, and how long the
//!   same jobs take on five to eight threads if none has to wait: in their order, with the longest first, and with
//!   the longest in two halves. (That a job takes no longer beside more threads is assumed.) And how much of them
//!   a sixth thread could take while the title keeps its compute queues ([`six`]). Then where the threads' time
//!   went that they did not record in, and of the longest phases when each was queued, taken and begun ([`queue`]).
//!   And what the title's copies of single views cost, and the waits for the locks they take ([`copied`]).
//! - `BUNT_RECORD_DELAY=<phase>:<us>`, `run:<us>` or `all:<percent>` slows that phase, the render thread ahead of
//!   the phases, or every phase by a part of its own time, for 64 frames of 128, and says how much of it shows in
//!   the frame: near all of it, and time taken off there is won. Near none, and it is not, however long the job is.
//!   `update:<us>`, `submit:<us>` and `present:<us>` do so at the frame's other links ([`bunt_gpu::links`]). Several,
//!   with commas between them, take turns. What does not show of a long delay is how far that link is from being the
//!   one the frame waits for. (After Mandy, `LEONIDA_PHASE_DELAY`, GPL-3.0-or-later. No code was taken.)
//!
//! Without them the title's code is not touched for this. With them a job costs one short lock.

pub(crate) mod contexts;
pub(crate) mod queue;

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use bunt_gpu::descriptor::copies::{self, Copies, Lock, Who};
use bunt_gpu::links::{self, LINKS, Link};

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
    Link(Link, u64),
}

/// One of `BUNT_RECORD_DELAY`: a phase's number, `run` or a link and microseconds, up to 20,000, or `all` and a
/// percentage, up to 100.
fn delay(value: Option<&str>) -> Option<What> {
    let (what, much) = value?.split_once(':')?;
    let much: u64 = much.trim().parse().ok().filter(|&n| n > 0)?;
    match what.trim() {
        "all" => (much <= 100).then_some(What::All(much)),
        _ if much > 20_000 => None,
        "run" => Some(What::Run(much)),
        "update" => Some(What::Link(Link::Update, much)),
        "submit" => Some(What::Link(Link::Submit, much)),
        "present" => Some(What::Link(Link::Present, much)),
        phase => Some(What::Phase(phase.parse().ok()?, much)),
    }
}

/// All of them, or none if one is not understood.
fn delays(value: Option<&str>) -> Vec<What> {
    value.and_then(|v| v.split(',').map(|one| delay(Some(one))).collect()).unwrap_or_default()
}

struct Asked {
    times: bool,
    delays: Vec<What>,
    since: Instant,
}

fn asked() -> &'static Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    ASKED.get_or_init(|| {
        let asked = std::env::var("BUNT_RECORD_DELAY").ok();
        let delays = delays(asked.as_deref());
        if let Some(asked) = &asked
            && delays.is_empty()
            && !matches!(asked.trim(), "" | "0")
        {
            tracing::warn!(
                "recording: BUNT_RECORD_DELAY={asked} is no <phase>:<us>, run:<us>, update:<us>, submit:<us>, \
                 present:<us> or all:<percent>, nor several of them with commas between, nothing is slowed"
            );
        }
        let times = !delays.is_empty() || std::env::var("BUNT_RECORD_TIMES").is_ok_and(|v| v.trim() == "1");
        Asked { times, delays, since: Instant::now() }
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
    /// When a recording thread ran what it took from the title's queue. None: the render thread's own.
    taken: Option<u64>,
    /// How it came to it. The title has a thread wait between that and `taken`, if what the phase needs is not there.
    from: Option<queue::Taken>,
    /// When its phase was called and gave back.
    begin: u64,
    done: u64,
    end: u64,
    /// Whether it needs the thread's second context, for the title's compute queues ([`needs`]), and whether it
    /// noted dispatches for one of them. As a count until it ends. `apart`: whether it needs it while only the kinds
    /// [`ALONE`] go there.
    beside: Option<bool>,
    apart: Option<bool>,
    sent: u32,
    /// The title's pages it had at its end, and those of them that are kept for no job.
    pages: [u8; 2],
    /// The title's copies of views in it. As counted so far until it ends.
    copies: Copies,
}

impl Job {
    /// When a thread had it.
    fn had(&self) -> Option<u64> {
        self.from.map(|f| f.at).or(self.taken)
    }

    /// How long that thread stood because what the phase waits for was not there.
    fn stood(&self) -> u64 {
        self.from.zip(self.taken).filter(|(f, _)| f.stands).map_or(0, |(f, taken)| taken.saturating_sub(f.at))
    }
}

/// What the recording threads do in the time of all phases: they record, stand at a job that has to wait, find the
/// queue empty, are on their way from a wake, wait for the queue's lock, are done while others of their batch still
/// record, or have no batch.
const DOES: usize = 7;

/// What [`queue`] saw of a frame.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Threads {
    threads: u64,
    does: [u64; DOES],
    batches: u64,
    /// After the frame's begin: the first wake, and when all was queued. Then the time from each batch's first wake
    /// to its end in the queue, what the render thread spent, and what of its time is none of that or a phase.
    first: u64,
    last: u64,
    queueing: u64,
    spent: queue::Spent,
    rest: u64,
    pages: queue::Pages,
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
    /// The queued jobs that need no second context, and [`six`] for all in their order and the longest first. Then
    /// [`six_in_turn`]. And those with only the kinds [`ALONE`].
    apart: u64,
    six: [u64; 2],
    in_turn: u64,
    alone: [u64; 2],
    /// All that noted dispatches for a compute queue.
    sent: u64,
    threads: Threads,
}

const THREADS: [usize; 4] = [5, 6, 7, 8];

/// The kinds of work for the compute queues that no phase asks for or waits for without a second context of its own
/// (Coroq c75a4677, GPL-3.0-or-later, read in the title's code).
const ALONE: u32 = 0x840C;

/// The jobs of one phase over the frames of a report.
struct Phase {
    phase: Option<u32>,
    jobs: u64,
    us: u64,
    /// After the frame's begin, and how often it was the last to end.
    after: u64,
    last: u64,
    /// Its function is not in the table, or it is and does what it never should.
    unknown: bool,
    wrong: bool,
    came: Came,
    copies: Copies,
}

/// How the jobs of one phase came to their threads, over those of which that is known.
#[derive(Default)]
struct Came {
    jobs: u64,
    batch: u64,
    /// After the frame's begin.
    queued: u64,
    had: u64,
    begun: u64,
    /// Jobs that stood, how long, and how often each phase was over right then.
    stood: u64,
    stood_us: u64,
    behind: Vec<(Option<u32>, u64)>,
}

/// A job that waits for a phase goes on within so many microseconds of that one's end, by when Windows runs it again.
const BEHIND: u64 = 300;

#[derive(Default)]
struct Frames {
    number: u64,
    /// When this frame began, and how long the title's call for its phases took.
    begin: u64,
    run: u64,
    jobs: Vec<Job>,
    /// The render thread's batches and wakes, the threads that took a null, and what it spent.
    batches: Vec<queue::Batch>,
    wakes: Vec<u64>,
    left: Vec<queue::Left>,
    spent: queue::Spent,
    pages: queue::Pages,
    /// Jobs that ended when their frame was over.
    late: u64,
    sums: Vec<Sum>,
    phases: Vec<Phase>,
    /// The turn there is and its frames' periods, and the medians of all whole turns. One without a delay and the
    /// next with it are a pair.
    turn: (u64, Vec<u64>),
    turns: std::collections::BTreeMap<u64, u64>,
    said: u64,
    /// What all threads had copied by the last report.
    copied: Copies,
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

/// How long five threads need that take any job in its turn and a sixth that only takes the first of `jobs` (each
/// with whether it needs a second context) that needs none. The title has twelve places for contexts: the render
/// thread's, one for each of six recording threads and the five second ones there are.
fn six(jobs: &[(u64, bool)]) -> u64 {
    let mut left = std::collections::VecDeque::from_iter(jobs.iter().copied());
    let (mut free, mut end) = ([Some(0u64); 6], 0);
    while !left.is_empty() {
        let (at, thread) = free.iter().enumerate().filter_map(|(i, at)| Some(((*at)?, i))).min().expect("five threads");
        let next = if thread == 5 { left.iter().position(|j| !j.1) } else { Some(0) };
        free[thread] = next.and_then(|i| left.remove(i)).map(|(us, _)| at + us);
        end = end.max(free[thread].unwrap_or(0));
    }
    end
}

/// As [`six`], but the sixth only takes the next job, if that needs no second context, and waits while it does. So no
/// job goes ahead of another, and the title keeps command pages for each that runs.
fn six_in_turn(jobs: &[(u64, bool)]) -> u64 {
    let (mut five, mut sixth, mut taken, mut end) = ([0u64; 5], 0, 0, 0);
    for &(us, beside) in jobs {
        let first = five.iter_mut().min().expect("five threads");
        let thread = if !beside && sixth < *first { &mut sixth } else { first };
        taken = taken.max(*thread);
        *thread = taken + us;
        end = end.max(*thread);
    }
    end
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

/// What slows it, as several take turns by pairs.
fn slowed_by(what: &[What], number: u64) -> Option<What> {
    let pair = (number / TURN / 2) as usize;
    what.get(pair.checked_rem(what.len())?).copied().filter(|_| slowed(number))
}

impl Frames {
    /// The title calls for all phases of the next frame.
    fn begins(&mut self, at: u64) -> u64 {
        (self.spent, self.pages) = queue::begins();
        if !self.jobs.is_empty() {
            self.close(at);
        }
        self.jobs.clear();
        (self.batches, self.wakes, self.left) = Default::default();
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

    /// What the threads did in this frame's phases.
    fn threads(&self) -> Threads {
        let threads = self.batches.iter().map(|b| u64::from(b.threads)).max().unwrap_or(0);
        let taken = || self.jobs.iter().filter_map(|j| Some((j, j.from?, j.taken?)));
        let sum = |of: &dyn Fn(&(&Job, queue::Taken, u64)) -> u64| taken().map(|t| of(&t)).sum::<u64>();
        // (Whoever was woken first need not come first, but together they were on their way as long.)
        let mut came: Vec<u64> =
            taken().filter_map(|t| t.1.came).chain(self.left.iter().filter_map(|l| l.came)).collect();
        came.sort_unstable();
        let tail = |left: &queue::Left| {
            let end = taken().filter(|t| t.1.batch == left.batch).map(|t| t.0.end).max();
            end.unwrap_or(0).saturating_sub(left.at)
        };
        let mut does = [
            sum(&|t| t.0.end - t.2),
            sum(&|t| t.2.saturating_sub(t.1.at)),
            sum(&|t| t.1.empty) + self.left.iter().map(|l| l.empty).sum::<u64>(),
            came.iter().zip(&self.wakes).map(|(came, woken)| came.saturating_sub(*woken)).sum(),
            sum(&|t| t.1.at - t.1.asked),
            self.left.iter().map(tail).sum(),
            0,
        ];
        does[DOES - 1] = (threads * self.run).saturating_sub(does.iter().sum());
        let after = |at: Option<u64>| at.unwrap_or(0).saturating_sub(self.begin);
        let queueing = self.batches.iter().map(|b| b.queued.saturating_sub(b.first)).sum();
        let own: u64 = self.jobs.iter().filter(|j| j.taken.is_none()).map(|j| j.end - j.begin).sum();
        Threads {
            threads,
            does,
            batches: self.batches.len() as u64,
            first: after(self.batches.first().map(|b| b.first)),
            last: after(self.batches.last().map(|b| b.queued)),
            queueing,
            spent: self.spent,
            rest: self.run.saturating_sub(queueing + self.spent.waited + own),
            pages: queue::Pages {
                had: self.jobs.iter().map(|j| j.pages[0].into()).max().unwrap_or(0),
                shared: self.jobs.iter().map(|j| j.pages[1].into()).max().unwrap_or(0),
                ..self.pages
            },
        }
    }

    fn close(&mut self, next: u64) {
        let begin = self.begin;
        let threads = self.threads();
        self.jobs.sort_unstable_by_key(|j| j.had().unwrap_or(j.begin));
        let last = self.jobs.iter().enumerate().max_by_key(|(_, j)| j.end).map(|(i, _)| i);
        for (i, job) in self.jobs.iter().enumerate() {
            let at = self.phases.iter().position(|p| p.phase == job.phase).unwrap_or_else(|| {
                self.phases.push(Phase {
                    phase: job.phase,
                    jobs: 0,
                    us: 0,
                    after: 0,
                    last: 0,
                    unknown: false,
                    wrong: false,
                    came: Came::default(),
                    copies: Copies::default(),
                });
                self.phases.len() - 1
            });
            let p = &mut self.phases[at];
            p.jobs += 1;
            p.us += job.end - job.begin;
            p.copies += job.copies;
            p.after += job.begin.saturating_sub(begin);
            p.last += u64::from(Some(i) == last);
            p.unknown |= job.beside.is_none();
            p.wrong |= job.beside == Some(false) && job.sent > 0;
            if let Some((from, taken)) = job.from.zip(job.taken) {
                p.came.jobs += 1;
                p.came.batch += u64::from(from.batch);
                for (sum, at) in
                    [(&mut p.came.queued, from.queued), (&mut p.came.had, from.at), (&mut p.came.begun, job.begin)]
                {
                    *sum += at.saturating_sub(begin);
                }
                if from.stands {
                    p.came.stood += 1;
                    p.came.stood_us += job.stood();
                    let over = |j: &&Job| j.done <= taken && taken <= j.end + BEHIND;
                    let mut over: Vec<_> = self.jobs.iter().filter(over).map(|j| j.phase).collect();
                    over.sort_unstable();
                    over.dedup();
                    for phase in over {
                        match p.came.behind.iter_mut().find(|b| b.0 == phase) {
                            Some(behind) => behind.1 += 1,
                            None => p.came.behind.push((phase, 1)),
                        }
                    }
                }
            }
        }
        let queued = || self.jobs.iter().filter_map(|j| Some((j, j.had().filter(|_| j.taken.is_some())?)));
        let mut lengths: Vec<u64> = queued().map(|(j, _)| j.end - j.begin).collect();
        let (busy, waited) = (lengths.iter().sum(), queued().map(|(j, taken)| j.begin - taken).sum());
        let own = self.jobs.iter().filter(|j| j.taken.is_none()).map(|j| j.end - j.begin).sum();
        // (One that is not known is taken to need it.)
        let mut beside: Vec<(u64, bool)> = queued().map(|(j, _)| (j.end - j.begin, j.beside != Some(false))).collect();
        let apart = beside.iter().filter(|j| !j.1).map(|j| j.0).sum();
        let (in_order, in_turn) = (six(&beside), six_in_turn(&beside));
        let apart_of = |j: &Job| j.apart != Some(false);
        let alone: Vec<(u64, bool)> = queued().map(|(j, _)| (j.end - j.begin, apart_of(j))).collect();
        let alone = [alone.iter().filter(|j| !j.1).map(|j| j.0).sum(), six_in_turn(&alone)];
        beside.sort_unstable_by_key(|j| std::cmp::Reverse(j.0));
        let (six, sent) = ([in_order, six(&beside)], self.jobs.iter().filter(|j| j.sent > 0).count() as u64);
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
        self.sums.push(Sum {
            period,
            run: self.run,
            busy,
            waited,
            own,
            pools,
            apart,
            six,
            in_turn,
            alone,
            sent,
            threads,
        });
        let number = self.number / TURN;
        if self.turn.0 != number {
            self.turn = (number, Vec::new());
        }
        if self.number % TURN >= SETTLE {
            self.turn.1.push(period);
        }
        if (self.number + 1).is_multiple_of(TURN) {
            self.turns.insert(number, median(std::mem::take(&mut self.turn.1)));
        }
    }

    /// What there is to say at `at`, if it is time, and begins anew.
    fn report(&mut self, at: u64, what: &[What], name: impl Fn(u32) -> String) -> Vec<String> {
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
        // (Without the table of this build nothing is known of any.)
        if phases.iter().any(|p| !p.unknown) {
            let named = |of: &dyn Fn(&Phase) -> bool| {
                let names: Vec<_> =
                    phases.iter().filter(|p| of(p)).map(|p| p.phase.map_or("no phase".into(), &name)).collect();
                if names.is_empty() { "none".into() } else { names.join(", ") }
            };
            let (apart, busy) = (ms(&|s| s.apart), ms(&|s| s.busy));
            out.push(format!(
                "compute queues: {:.2} ms of the queued jobs, {:.0} %, need no second context. A sixth thread for those alone, and \
                 the same jobs take {:.1} ms in their order, {:.1} the longest first. If it goes past no other job, as it has to: {:.1}. \
                 With only the kinds {ALONE:#x} there {:.2} ms need none, and it is {:.1}. {} jobs noted dispatches for a compute queue. \
                 Not in the table: {}. In it as never, and yet they did: {}",
                apart, apart * 100.0 / busy.max(0.001), ms(&|s| s.six[0]), ms(&|s| s.six[1]), ms(&|s| s.in_turn), ms(&|s| s.alone[0]), ms(&|s| s.alone[1]), median(sums.iter().map(|s| s.sent)),
                named(&|p| p.unknown), named(&|p| p.wrong),
            ));
        }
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
        out.extend(came(&sums, &phases, &name));
        out.extend(contexts::says());
        let all = copies::all();
        out.extend(copied(&phases, all - std::mem::replace(&mut self.copied, all), frames, &name));
        for one in what {
            // Neighbours are compared, so a street that is busier counts on both sides.
            let more: Vec<f64> = self
                .turns
                .iter()
                .filter(|(turn, _)| slowed_by(what, **turn * TURN) == Some(*one))
                .filter_map(|(turn, with)| Some(*with as f64 - *self.turns.get(&(turn - 1))? as f64))
                .collect();
            if more.is_empty() {
                continue;
            }
            let (n, mean) = (more.len() as f64, more.iter().sum::<f64>() / more.len() as f64);
            let spread = more.iter().map(|m| (m - mean).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
            // (A place nobody comes to slows nothing.)
            let held = match one {
                What::Link(link, _) => format!(", held up {} times", links::held(*link)),
                _ => String::new(),
            };
            out.push(format!(
                "{one:?}: a frame takes {:.2} ms more with it, give or take {:.2}, over {n} pairs of {TURN} frames{held}",
                mean / 1e3,
                2.0 * (spread / n).sqrt() / 1e3,
            ));
        }
        out
    }
}

/// Why jobs begin late, if [`queue`] saw them come: what the threads did, how the render thread queued, and the
/// longest `phases`' own times.
fn came(sums: &[Sum], phases: &[Phase], name: impl Fn(u32) -> String) -> Vec<String> {
    if phases.iter().all(|p| p.came.jobs == 0) {
        return Vec::new();
    }
    let named = |phase: Option<u32>| phase.map_or("no phase".into(), &name);
    let ms = |of: &dyn Fn(&Threads) -> u64| median(sums.iter().map(|s| of(&s.threads))) as f64 / 1e3;
    let does = |i: usize| ms(&|t| t.does[i]);
    let mut out = Vec::new();
    if sums.iter().any(|s| s.threads.batches > 0) {
        out.push(format!(
            "what {} recording threads did in the time of all phases, ms together: {:.2} at their jobs, {:.2} at a job that had \
             to wait for something of the frame, {:.2} at an empty queue, {:.2} on the way from a wake, {:.2} at the queue's \
             lock, {:.2} done while others of the batch recorded, {:.2} with no batch there",
            median(sums.iter().map(|s| s.threads.threads)),
            does(0), does(1), does(2), does(3), does(4), does(5), does(6),
        ));
        out.push(format!(
            "the render thread queued the jobs in {} batches a frame: the first wake {:.2} ms after the frame's begin, all \
             queued after {:.2}. It spent {:.2} ms queueing them, {:.2} waiting for jobs, {:.2} on phases of its own and {:.2} \
             on the rest, such as handing lists on. {:.2} of that is our own part of it, and {:.2} of the first the queue's lock",
            median(sums.iter().map(|s| s.threads.batches)),
            ms(&|t| t.first),
            ms(&|t| t.last),
            ms(&|t| t.queueing),
            ms(&|t| t.spent.waited),
            median(sums.iter().map(|s| s.own)) as f64 / 1e3,
            ms(&|t| t.rest),
            ms(&|t| t.spent.handed),
            ms(&|t| t.spent.locked),
        ));
    }
    let pages = |of: &dyn Fn(&queue::Pages) -> u64| {
        let mut of: Vec<u64> = sums.iter().map(|s| of(&s.threads.pages)).collect();
        of.sort_unstable();
        [of[0], of[of.len() / 2], of[of.len() - 1]]
    };
    let [_, _, begins] = pages(&|p| p.most);
    if begins > 0 {
        let ([lowest, usual, _], [_, had, most]) = (pages(&|p| p.fewest), pages(&|p| p.had));
        let [_, shared, all] = pages(&|p| p.shared);
        out.push(format!(
            "pages of command memory that no job has for itself: {begins} at most, the fewest left in a frame {usual}, in the \
             lowest {lowest}. One job had {had} pages at its end, {shared} of them of those, in the highest {most} and {all}",
        ));
    }
    let came = phases.iter().filter(|p| p.came.jobs > 0).take(NAMED).map(|p| {
        let c = &p.came;
        let after = |sum: u64| sum as f64 / 1e3 / c.jobs as f64;
        let mut line = format!(
            "{} {:.1}, {:.2}, {:.2}, {:.2}",
            named(p.phase),
            c.batch as f64 / c.jobs as f64,
            after(c.queued),
            after(c.had),
            after(c.begun),
        );
        if c.stood > 0 {
            line += &format!(
                ", stood {:.2} in {:.0} %",
                c.stood_us as f64 / 1e3 / c.stood as f64,
                c.stood as f64 * 100.0 / c.jobs as f64,
            );
            // (Others are over just then by chance.)
            match c.behind.iter().max_by_key(|b| b.1).filter(|b| b.1 * 2 > c.stood) {
                Some(behind) => {
                    line += &format!(
                        " until {} was over ({:.0} %)",
                        named(behind.0),
                        behind.1 as f64 * 100.0 / c.stood as f64
                    )
                }
                None => line += " for no phase",
            }
        }
        line
    });
    out.push(format!(
        "how the longest came (batch, then queued, taken and begun after ms): {}",
        came.collect::<Vec<_>>().join("; ")
    ));
    out
}

/// What the title's copies of single views cost in `frames` frames: in `phases`, and by `all` threads.
fn copied(phases: &[Phase], all: Copies, frames: f64, name: impl Fn(u32) -> String) -> Vec<String> {
    let mut within = Copies::default();
    phases.iter().for_each(|p| within += p.copies);
    if within.calls() == 0 && all.calls() == 0 {
        return Vec::new();
    }
    let (calls, ms) = (|c: &Copies| c.calls() as f64 / frames, |c: &Copies| c.us() / 1e3 / frames);
    let waits = |c: &Copies, lock: Lock, who: &[Who]| {
        let sum = who.iter().map(|who| c.waited(lock, *who)).fold((0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
        format!("{:.3} ({:.1})", sum.1 / 1e3 / frames, sum.0 as f64 / frames)
    };
    let [shown, left] = all.there();
    let mut out = vec![
        format!(
            "the title's copies of single views, a frame: {:.0} in the phases, {:.2} ms of their threads, and {:.0} on all threads, \
             {:.2} ms, by one call in {} timed. {:.0} % went the short way. Of as many looked at {:.0} % found the \
             record there and shown, {:.0} % there and left for a bind or its texture",
            calls(&within), ms(&within), calls(&all), ms(&all), copies::EACH, all.short(), shown, left,
        ),
        format!(
            "waits for the one lock over a view heap's slots, ms a frame on all threads (waits): {} by those copies, {} by binds, {} by \
             others. For the lock over the table of views: {} by those copies, {} by all others",
            waits(&all, Lock::Slots, &[Who::Copies]),
            waits(&all, Lock::Slots, &[Who::Draws]),
            waits(&all, Lock::Slots, &[Who::Others]),
            waits(&all, Lock::Views, &[Who::Copies]),
            waits(&all, Lock::Views, &[Who::Draws, Who::Others]),
        ),
    ];
    // (By what both take of the phase: a phase that only waits is as much in question.)
    let of = |p: &Phase| {
        let every = [Who::Copies, Who::Draws, Who::Others];
        let waited = |lock| every.iter().map(|w| p.copies.waited(lock, *w).1).sum::<f64>();
        p.copies.us() + waited(Lock::Slots) + waited(Lock::Views)
    };
    let mut most: Vec<&Phase> = phases.iter().filter(|p| of(p) > 0.0).collect();
    most.sort_by(|a, b| of(b).total_cmp(&of(a)));
    let most = most.into_iter().take(NAMED).map(|p| {
        format!(
            "{} {:.3} ({:.0}), {}, {}",
            p.phase.map_or("no phase".into(), &name),
            ms(&p.copies),
            calls(&p.copies),
            waits(&p.copies, Lock::Slots, &[Who::Copies]),
            waits(&p.copies, Lock::Slots, &[Who::Draws, Who::Others]),
        )
    });
    out.push(format!(
        "those copies by phase, ms a frame (calls), then the waits for the slots' lock in them and in the phase's other work, ms \
         (waits): {}",
        most.collect::<Vec<_>>().join("; ")
    ));
    out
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
    let (number, lines) = frames(|f| (f.begins(begin), f.report(begin, &asked().delays, crate::hooks::phase_name)));
    FRAME.store(number, Ordering::Relaxed);
    contexts::looks();
    for line in lines {
        tracing::info!("recording: {line}");
    }
    let what = slowed_by(&asked().delays, number);
    let us_of = |link| match what {
        Some(What::Link(of, us)) if of == link => us as u32,
        _ => 0,
    };
    if !asked().delays.is_empty() {
        LINKS.iter().for_each(|&link| links::hold(link, us_of(link)));
    }
    if let Some(What::Run(us)) = what {
        spin(us);
    }
    let result = queue::runs(original);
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
    let sent = bunt_gpu::titlewaits::beside_so_far();
    JOB.set(Some(Job {
        frame: FRAME.load(Ordering::Relaxed),
        phase: None,
        taken,
        from: queue::taken().filter(|_| taken.is_some()),
        begin: 0,
        done: 0,
        end: 0,
        beside: None,
        apart: None,
        sent,
        pages: [0; 2],
        copies: copies::so_far(),
    }));
}

/// A recording thread runs what it took from the title's queue.
pub(crate) fn task() -> At {
    if wanted() {
        job(Some(now()));
    }
    At { job: wanted(), phase: None }
}

/// The job this thread is at had these pages ([`queue::pages_of`]).
pub(crate) fn had(pages: [u8; 2]) {
    JOB.set(JOB.get().map(|j| Job { pages, ..j }));
}

/// Where the title is, and which of its phases need a second context.
static TITLE: OnceLock<(usize, bunt_game::hooks::Beside)> = OnceLock::new();

/// Whether the phase with the title's record at `record` needs one, as it is and with only the kinds [`ALONE`].
/// `None`: nobody knows.
///
/// # Safety
/// The title's record of a phase that is about to be recorded.
unsafe fn needs(record: usize) -> [Option<bool>; 2] {
    let Some((base, table)) = TITLE.get() else { return [None; 2] };
    // SAFETY: the caller's, and two words of the title's image, which is mapped for good.
    let (function, kinds) = unsafe {
        let kinds = (base + table.kinds) as *const [u32; 2];
        (((record + table.record) as *const usize).read_unaligned(), kinds.read_volatile())
    };
    let kinds = kinds[0] | kinds[1];
    [kinds, kinds & ALONE].map(|kinds| table.needs(function.checked_sub(*base)?, kinds))
}

/// A phase is recorded, in a task or by the render thread itself.
///
/// # Safety
/// `record` is the title's record of it, or 0 in a test.
pub(crate) unsafe fn phase(phase: u32, record: usize) -> At {
    // (One within another is part of it.)
    if !wanted() || JOB.get().is_some_and(|j| j.phase.is_some()) {
        return At { job: false, phase: None };
    }
    let own = JOB.get().is_none();
    if own {
        job(None);
    }
    // SAFETY: the caller's.
    let [beside, apart] = if record == 0 { [None; 2] } else { unsafe { needs(record) } };
    let begin = now();
    JOB.set(JOB.get().map(|j| Job { phase: Some(phase), begin, beside, apart, ..j }));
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
            && let Some(what) = JOB.get().and_then(|j| slowed_by(&asked().delays, j.frame))
        {
            spin(longer(Some(what), phase, now() - begin));
        }
        if self.phase.is_some() {
            JOB.set(JOB.get().map(|j| Job { done: now(), ..j }));
        }
        if self.job
            && let Some(job) = JOB.take()
        {
            let end = now();
            let (begin, done) =
                if job.phase.is_some() { (job.begin, job.done) } else { (job.taken.unwrap_or(end), end) };
            let sent = bunt_gpu::titlewaits::beside_so_far().wrapping_sub(job.sent);
            let copies = copies::so_far() - job.copies;
            frames(|f| f.recorded(Job { begin, done, end, sent, copies, ..job }));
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
    copies::count();
    tracing::info!(delay = ?asked().delays, "recording: the title's render phases are timed (BUNT_RECORD_TIMES, BUNT_RECORD_DELAY)");
    if let Some(phases) = bunt_game::hooks::hooks(hash).and_then(|h| h.render_phases) {
        let _ = TITLE.set((base, phases.beside));
        contexts::install(phases.contexts, base);
        bunt_gpu::titlewaits::count_beside();
    }
    let Some(s) = bunt_game::hooks::hooks(hash).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (frame_run_render_phases): no recording times");
        return;
    };
    if crate::subrender::runs_phases() {
        return;
    }
    // SAFETY: the table is for this exact image (its hash), mapped at `base`, and no title code runs yet.
    let placed = unsafe {
        match bunt_loader::function_ends(base, &[s.run_phases as u32])[0] {
            Some(end) => bunt_loader::detour_found(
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
