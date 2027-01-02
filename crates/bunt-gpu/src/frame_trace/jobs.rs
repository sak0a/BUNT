//! What the title's texture jobs took of a frame, with `BUNT_FRAME_TRACE` a number of milliseconds
//! ([`super::tail`]): a line `frame jobs` beside each row, and one of the whole drive at the end.
//!
//! The title gathers the streamed textures that change their levels into jobs. Before a frame is
//! drawn one function goes through those that wait, the oldest first, and each runs through the
//! layer's residency update. Mostly that is one job or none. After a turn or on a fast drive there
//! are several, and one frame pays for all of them. Other ports give them a millisecond a frame and
//! leave the rest to the next. Whether that can win anything is a question of two numbers, and only
//! builds with `diagnostics` timed a job at all:
//!
//! - how much of the jobs' time lay on the way back from the present ([`crate::titlewaits::path`]):
//!   what does not lie there made nobody late, however long it took;
//! - how much of that began after the frame's jobs had had their millisecond: no more than this can
//!   such a limit take off the frame.
//!
//! Two looks at the clock and at the thread's cycles a job, under the title's lock. The sums are
//! made by the thread that writes the log.

use std::sync::Mutex;

use super::tail::{on, ticks};
use crate::freeze::KEYS;
use crate::titlewaits::{Step, Taken, path};

/// A job that ran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Job {
    thread: u32,
    /// Its part in the frame ([`crate::freeze::Role`]), if it has one.
    role: Option<usize>,
    begin: u64,
    end: u64,
    /// Of that it stood: for a lock, or for a processor. None where the system does not say (Wine).
    stood: Option<u64>,
    /// Jobs in line as it began, itself too. Some of them the title itself holds for a later frame.
    line: u32,
}

/// Those since the last present, and the whole drive's.
struct Seen {
    jobs: Vec<Job>,
    drive: Drive,
}

static SEEN: Mutex<Seen> = Mutex::new(Seen { jobs: Vec::new(), drive: Drive::NONE });
/// So many of a frame are kept. (The title has 64 jobs.)
const MOST: usize = 256;
/// What the other ports let a frame spend.
const LIMIT_US: u64 = 1_000;

fn seen() -> std::sync::MutexGuard<'static, Seen> {
    SEEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A job under way, noted when this is dropped.
#[must_use]
pub struct Running(Option<(u64, u64, Option<u64>, u32)>);

/// The calling thread runs one from now on. `line`: how many wait, this one too; asked only if
/// anybody wants to know.
#[inline]
pub fn begins(line: impl FnOnce() -> u32) -> Running {
    Running(on().then(|| (crate::host::now_us(), ticks(), cycles(), line())))
}

fn me() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

fn cycles() -> Option<u64> {
    let mut cycles = 0;
    // SAFETY: the calling thread and a number of ours.
    let told = unsafe {
        let me = windows_sys::Win32::System::Threading::GetCurrentThread();
        windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime(me, &mut cycles)
    };
    (told != 0 && cycles != 0).then_some(cycles)
}

impl Drop for Running {
    fn drop(&mut self) {
        let Some((begin, tick, cycle, line)) = self.0.take() else { return };
        let (end, thread) = (crate::host::now_us(), me());
        let (all, ran) = (ticks().saturating_sub(tick), cycles().zip(cycle).map(|(now, then)| now.saturating_sub(then)));
        let stood = ran.map(|ran| (end - begin) * all.saturating_sub(ran) / all.max(1));
        let job = Job { thread, role: crate::freeze::role_of(thread), begin, end, stood, line };
        let mut seen = seen();
        if seen.jobs.len() < MOST {
            seen.jobs.push(job);
        }
    }
}

/// Those that ended since the last present, for the frame that ends now.
pub(super) fn taken(now: u64) -> Vec<Job> {
    let mut seen = seen();
    let jobs = std::mem::take(&mut seen.jobs);
    // (The title's tick in the game: its loading screens have none.)
    let plays = crate::freeze::tick_ago_us(now).is_some_and(|ago| ago < 250_000);
    seen.drive.add(&jobs, plays);
    jobs
}

/// Which of a frame's jobs began after those before them had had [`LIMIT_US`]. (No port ends one
/// half way.)
fn behind_the_limit(jobs: &[Job]) -> Vec<bool> {
    let mut spent = 0;
    jobs.iter()
        .map(|job| {
            let behind = spent >= LIMIT_US;
            spent += job.end - job.begin;
            behind
        })
        .collect()
}

/// How long the frame's end was behind this job. The way back is at one thread at any moment: from
/// where it last was at the job's own, all of the job before that held the frame, also what it
/// waited for in between.
fn held(job: &Job, t: &Taken, way: &[Step]) -> u64 {
    let mut at = t.end();
    for step in way {
        let from = at - step.us;
        if step.thread == job.thread && from < job.end && at > job.begin {
            return at.min(job.end) - job.begin.max(t.begin()).min(at);
        }
        at = from;
    }
    0
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Sum {
    jobs: usize,
    /// By the frame's update and render thread, and by any other.
    by: [u64; 3],
    most: u64,
    stood: Option<u64>,
    line: u32,
    /// On the way back from the present: all of them, and those behind the limit. None without a
    /// record of waits.
    held: Option<[u64; 2]>,
}

fn sum(jobs: &[Job], waits: Option<&Taken>) -> Sum {
    const _: () = assert!(KEYS > 1);
    let us = |job: &Job| job.end - job.begin;
    let of = |roles: &dyn Fn(Option<usize>) -> bool| jobs.iter().filter(|j| roles(j.role)).map(us).sum::<u64>();
    Sum {
        jobs: jobs.len(),
        by: [of(&|r| r == Some(0)), of(&|r| r == Some(1)), of(&|r| !matches!(r, Some(0 | 1)))],
        most: jobs.iter().map(us).max().unwrap_or(0),
        stood: jobs.iter().map(|j| j.stood).sum(),
        line: jobs.iter().map(|j| j.line).max().unwrap_or(0),
        held: waits.map(|t| {
            let way = path(t);
            let each: Vec<_> = jobs.iter().map(|job| held(job, t, &way)).collect();
            let behind = each.iter().zip(behind_the_limit(jobs)).filter(|(_, behind)| *behind);
            [each.iter().sum(), behind.map(|(us, _)| us).sum()]
        }),
    }
}

/// The line of a row: also of a frame with none, for the row beside a long one has to say so.
pub(super) fn log(jobs: &[Job], waits: Option<&Taken>, frame: u64) {
    let s = sum(jobs, waits);
    tracing::info!(
        frame,
        tex_jobs = s.jobs,
        tex_update_us = s.by[0],
        tex_render_us = s.by[1],
        tex_other_us = s.by[2],
        tex_most_us = s.most,
        tex_stood_us = s.stood,
        tex_line = s.line,
        tex_held_us = s.held.map(|h| h[0]),
        tex_over_us = s.held.map(|h| h[1]),
        "frame jobs"
    );
}

/// All frames in the game so far.
#[derive(Debug, PartialEq, Eq)]
struct Drive {
    frames: u64,
    /// With a job in them, and with more than the limit.
    with: u64,
    over: u64,
    jobs: u64,
    us: u64,
    /// Of jobs behind the limit.
    over_us: u64,
    /// The most in one frame: jobs, and microseconds of all.
    most_jobs: u64,
    most_us: u64,
    /// The longest of all.
    longest_us: u64,
    /// Jobs outside the game.
    loading: u64,
}

impl Drive {
    const NONE: Drive =
        Drive { frames: 0, with: 0, over: 0, jobs: 0, us: 0, over_us: 0, most_jobs: 0, most_us: 0, longest_us: 0, loading: 0 };

    fn add(&mut self, jobs: &[Job], plays: bool) {
        if !plays {
            self.loading += jobs.len() as u64;
            return;
        }
        self.frames += 1;
        if jobs.is_empty() {
            return;
        }
        let s = sum(jobs, None);
        let us = s.by.iter().sum();
        let behind: u64 = jobs.iter().zip(behind_the_limit(jobs)).filter(|(_, b)| *b).map(|(j, _)| j.end - j.begin).sum();
        self.with += 1;
        self.over += u64::from(us > LIMIT_US);
        self.jobs += jobs.len() as u64;
        self.us += us;
        self.over_us += behind;
        self.most_jobs = self.most_jobs.max(jobs.len() as u64);
        self.most_us = self.most_us.max(us);
        self.longest_us = self.longest_us.max(s.most);
    }

    fn line(&self) -> Option<String> {
        let ms = |us: u64| us as f64 / 1e3;
        (self.jobs != 0).then(|| {
            format!(
                "the title's texture jobs in {} frames of the game: {} in {} of them, {:.1} ms in all, the longest {:.2} ms; \
                 the most in one frame {} and {:.2} ms; {} frames spent more than {} ms, and {:.1} ms began behind that; \
                 {} more while loading",
                self.frames, self.jobs, self.with, ms(self.us), ms(self.longest_us), self.most_jobs, ms(self.most_us), self.over,
                LIMIT_US / 1000, ms(self.over_us), self.loading
            )
        })
    }
}

/// The session ends.
pub(crate) fn finish() {
    let line = on().then(|| seen().drive.line()).flatten();
    if let Some(line) = line {
        tracing::info!("{line}");
    }
}

#[cfg(test)]
mod tests;
