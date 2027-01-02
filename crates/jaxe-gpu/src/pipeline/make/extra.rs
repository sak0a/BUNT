//! Pipelines made with nothing waiting for them: no draw, not the menu's hold
//! ([`holding_input`]) and not the title's loading screen
//! ([`wait_until_all_made`]). A worker takes one only when nothing else is
//! queued, and leaves two of the eight calls an AMD driver is given at once to the
//! title. In play only two workers do, and those of the shipped list wait for the
//! next start ([`known::in_play`]).
//!
//! They are the ones of the shipped list ([`known`]) and those an AMD driver has
//! lost ([`refill`]).
//!
//! One of these is in no count of the queue ([`WAITING`], [`ENQUEUED`]), and
//! stands as not queued until a worker takes it. So the title's creation of it
//! queues it as any other and a draw makes it as any other, and its entry here
//! is passed over then.

use super::*;
use crate::pipeline::{blobs, known};

/// Memory left for the driver's compiler under which none is begun: with less
/// the compile gate has fewer than six permits (`compile::budget`), and the
/// title needs those.
const MEMORY_FLOOR: u64 = 5 << 30;
/// How often a worker looks again that may not take one now.
pub(super) const PAUSE: Duration = Duration::from_millis(100);

/// What one is made for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Why {
    /// Its blob ([`known`]).
    Known,
    /// The driver's own cache ([`refill`]): one of those timed, one of all.
    Sample,
    Fill,
    /// To stay for its first draw, which it was not while Windows had too little memory
    /// to promise ([`promised`]).
    Kept,
}

#[derive(Default)]
pub(super) struct Lane {
    waiting: VecDeque<(Arc<Pending>, Why)>,
    /// Taken and not made yet.
    running: usize,
    /// Made or found on disk since the lane was last empty, and since when.
    done: u64,
    began: Option<Instant>,
}

/// Pipelines the driver compiled here in this run.
static COMPILED: AtomicU64 = AtomicU64::new(0);

/// For the line on what play needed (`super::super::late`).
pub(crate) fn compiled() -> u64 {
    COMPILED.load(Ordering::Relaxed)
}

/// How many workers may make one now, of `workers`.
fn room(workers: usize, in_world: bool, demand: bool, memory: Option<u64>) -> usize {
    if demand || memory.is_some_and(|bytes| bytes < MEMORY_FLOOR) {
        0
    } else if in_world {
        // The title fills the processor of a PC with fewer than four.
        if workers < 4 { 0 } else { 2 }
    } else {
        // Not more than the driver takes at once less two, however many workers were asked for.
        workers.saturating_sub(2).clamp(1, super::super::compile::AMD_CALLS - 2)
    }
}

/// `kept`: it is one of [`Why::Kept`]. Those are on disk, so the compiler needs no memory,
/// and [`promised`] sees to what they take.
fn may_take(worker: usize, kept: bool) -> bool {
    let workers = WORKERS.load(Ordering::Relaxed) as usize;
    let in_world = crate::capture::first_world_frame().is_some();
    let demand = DEMAND.load(Ordering::Relaxed) != 0 || crate::work::serving_late_read();
    // Windows is asked for its memory only for a worker that has room otherwise.
    if kept {
        return worker < room(workers.max(4), in_world, demand, None);
    }
    worker < room(workers, in_world, demand, None)
        && worker < room(workers, in_world, demand, available_for_compile())
}

/// What there is for a worker the queue has nothing for.
pub(super) enum Taken {
    Work(Arc<Pending>, Why),
    /// Some, and none for this worker now.
    Later,
    Nothing,
}

/// Whether nothing has asked for `p`, queued or made it. For the driver's cache
/// one that was let go is made again.
fn untouched(p: &Pending, why: Why) -> bool {
    p.queue_state.load(Ordering::Relaxed) == NOT_QUEUED
        && (why != Why::Known || !p.warmed.load(Ordering::Relaxed))
        && p.made.get().is_none()
}

impl Lane {
    /// Leaves the shipped list's to the next start. How many.
    fn put_off(&mut self) -> usize {
        let all = self.waiting.len();
        self.waiting.retain(|(_, why)| *why != Why::Known);
        if self.waiting.is_empty() && self.running == 0 {
            (self.done, self.began) = (0, None);
        }
        all - self.waiting.len()
    }
}

/// Whether the shipped list's may be made now.
fn known_now() -> bool {
    known::in_play() || crate::capture::first_world_frame().is_none()
}

impl Queue {
    fn pop_extra(&mut self, worker: usize, may_take: impl FnOnce() -> bool) -> Taken {
        let lane = &mut self.extra;
        while lane
            .waiting
            .front()
            .is_some_and(|(p, why)| !untouched(p, *why))
        {
            lane.waiting.pop_front();
        }
        if lane.waiting.is_empty() {
            return Taken::Nothing;
        }
        if !may_take() {
            return Taken::Later;
        }
        let Some((p, why)) = lane.waiting.pop_front() else {
            return Taken::Nothing;
        };
        lane.running += 1;
        p.queue_state.store(MAKING, Ordering::Relaxed);
        self.starts(worker, &p);
        Taken::Work(p, why)
    }

    /// One taken here is made. How many were since the lane was last empty, and
    /// in what time, if it is again.
    fn extra_done(&mut self) -> Option<(u64, Duration)> {
        let lane = &mut self.extra;
        lane.running -= 1;
        lane.done += 1;
        if lane.running != 0 || !lane.waiting.is_empty() {
            return None;
        }
        let took = lane.began.take().map_or(Duration::ZERO, |at| at.elapsed());
        Some((std::mem::take(&mut lane.done), took))
    }
}

pub(super) fn take(queue: &mut Queue, worker: usize) -> Taken {
    if !known_now() {
        let left = queue.extra.put_off();
        if left != 0 {
            tracing::info!(left, "pipelines: the world is there, the rest of the known ones is made at the next start");
        }
    }
    let kept = matches!(queue.extra.waiting.front(), Some((_, Why::Kept)));
    queue.pop_extra(worker, || may_take(worker, kept))
}

/// Puts `found` behind everything else. How many this run has not met.
pub(super) fn add(found: Vec<known::Found>) -> usize {
    if !known_now() {
        return 0;
    }
    let new: Vec<_> = found
        .into_iter()
        .map(|(shaders, record)| shared(Pending::from_listed(shaders, record.prepare())))
        .filter(|p| {
            untouched(p, Why::Known)
                && !p.shaders.is_empty()
                && crate::pipeline::skipped_shader(&p.shaders).is_none()
        })
        .collect();
    let count = new.len();
    put(new, Why::Known);
    count
}

/// Whether there is nothing here, waiting or being made.
pub(super) fn idle() -> bool {
    let queue = the_queue().lock().unwrap_or_else(|e| e.into_inner());
    queue.extra.waiting.is_empty() && queue.extra.running == 0
}

fn put(new: Vec<Arc<Pending>>, why: Why) {
    if new.is_empty() || !workers() {
        return;
    }
    let mut queue = the_queue().lock().unwrap_or_else(|e| e.into_inner());
    queue.extra.began.get_or_insert_with(Instant::now);
    queue
        .extra
        .waiting
        .extend(new.into_iter().map(|p| (p, why)));
    AVAILABLE.notify_all();
}

/// Has `those` made, which stay.
pub(super) fn keep(those: Vec<Arc<Pending>>) {
    put(those, Why::Kept);
}

/// Has the driver create `those` once more, from their blobs.
pub(super) fn again(those: Vec<Arc<Pending>>, why: Why) {
    for p in &those {
        p.refill.store(true, Ordering::Relaxed);
    }
    put(those, why);
}

/// Makes `p` on this worker. In no count of the queue, so not [`finished`].
pub(super) fn make(p: &Arc<Pending>, why: Why) {
    blobs::take_driver();
    let active = crate::pipeline::inherit::enter(p, true);
    BUSY.fetch_add(1, Ordering::Relaxed);
    p.make(Some(p));
    drop(active);
    BUSY.fetch_sub(1, Ordering::Relaxed);
    let (built, driver) = (p.built(), blobs::take_driver());
    if matches!(built, blobs::Built::Compiled | blobs::Built::Replaced) {
        COMPILED.fetch_add(1, Ordering::Relaxed);
    }
    match why {
        Why::Known | Why::Kept => {}
        // (Not one that could not be created.)
        Why::Sample | Why::Fill if built == blobs::Built::Unknown => {}
        Why::Sample => refill::timed(driver),
        Why::Fill => refill::gave_one(),
    }
    let done = the_queue()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .extra_done();
    if let Some((done, took)) = done {
        tracing::info!(
            done,
            s = format_args!("{:.1}", took.as_secs_f64()),
            compiled_in_this_run = compiled(),
            in_world = crate::capture::first_world_frame().is_some(),
            "pipelines: those made in the background are all ready, the rest of them was on disk"
        );
    }
}

#[cfg(test)]
mod tests;
