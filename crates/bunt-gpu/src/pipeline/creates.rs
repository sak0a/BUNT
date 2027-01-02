//! What the title's own creations of pipelines take of the layer (`BUNT_LOAD_WAITS`, off).
//!
//! Some 23,500 of them come once the player has pressed to start, in one routine of the title's
//! (`frame_render_phases_create`). It makes each in a job, has room for 32 jobs at a time, and its
//! main thread waits for room. So the time spent here can be time of the load. It is if a creation
//! is under way ([`Creates::busy`]) for most of that routine. If not, the title holds itself up.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);

/// The creations since the last [`take`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Creates {
    pub created: u64,
    /// The time of each added up, and the longest.
    pub sum: Duration,
    pub longest: Duration,
    /// The time in which at least one was under way.
    pub busy: Duration,
    /// From the first one's begin to the last one's end.
    pub over: Duration,
    /// The most at the same time.
    pub at_once: u32,
}

struct State {
    told: Creates,
    under_way: u32,
    /// Since when one is under way, and the first one's begin.
    busy_since: Option<Instant>,
    first: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    told: Creates {
        created: 0,
        sum: Duration::ZERO,
        longest: Duration::ZERO,
        busy: Duration::ZERO,
        over: Duration::ZERO,
        at_once: 0,
    },
    under_way: 0,
    busy_since: None,
    first: None,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From now on they are counted.
pub fn count() {
    ON.store(true, Relaxed);
}

/// Those since the last call, which then begin anew. One under way counts for the next.
pub fn take() -> Creates {
    let now = Instant::now();
    let mut s = state();
    let mut told = std::mem::take(&mut s.told);
    if let Some(since) = s.busy_since {
        told.busy += now - since;
        s.busy_since = Some(now);
    }
    s.first = s.busy_since;
    s.told.at_once = s.under_way;
    told
}

/// One creation, counted when this is dropped.
pub(super) struct Creation(Option<Instant>);

#[inline]
pub(super) fn begins() -> Creation {
    Creation(ON.load(Relaxed).then(begin))
}

fn begin() -> Instant {
    let mut s = state();
    let now = Instant::now();
    s.under_way += 1;
    s.told.at_once = s.told.at_once.max(s.under_way);
    s.busy_since.get_or_insert(now);
    s.first.get_or_insert(now);
    now
}

impl Drop for Creation {
    fn drop(&mut self) {
        let Some(began) = self.0 else { return };
        let mut s = state();
        let now = Instant::now();
        let took = now - began;
        s.told.created += 1;
        s.told.sum += took;
        s.told.longest = s.told.longest.max(took);
        s.told.over = s.first.map_or(Duration::ZERO, |first| now - first);
        s.under_way -= 1;
        if s.under_way == 0
            && let Some(since) = s.busy_since.take()
        {
            s.told.busy += now - since;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    /// Two at once are busy for the time of one. One under way at a look belongs to both sides.
    #[test]
    fn creations_at_the_same_time_are_busy_once() {
        drop(begins());
        assert_eq!(take(), Creates::default(), "off");
        count();
        const EACH: Duration = Duration::from_millis(60);
        let both = Barrier::new(2);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    let _one = begins();
                    both.wait();
                    std::thread::sleep(EACH);
                });
            }
        });
        let pair = take();
        assert_eq!((pair.created, pair.at_once), (2, 2));
        assert!(pair.longest >= EACH && pair.busy >= pair.longest, "{pair:?}");
        assert!(pair.busy + EACH <= pair.sum, "what they share is there once: {pair:?}");
        assert!(pair.busy <= pair.over, "{pair:?}");

        let one = begins();
        std::thread::sleep(EACH);
        let so_far = take();
        assert_eq!((so_far.created, so_far.at_once), (0, 1));
        assert!(so_far.busy >= EACH, "{so_far:?}");
        std::thread::sleep(EACH);
        drop(one);
        let rest = take();
        assert_eq!((rest.created, rest.at_once), (1, 1));
        assert!(rest.sum >= 2 * EACH, "{rest:?}");
        assert!(rest.busy >= EACH && rest.busy + EACH <= rest.sum, "{rest:?}");
        assert_eq!(take(), Creates::default());
    }
}
