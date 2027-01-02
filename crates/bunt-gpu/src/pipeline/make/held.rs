//! More workers while nobody plays (`BUNT_PRELOAD_THREADS_HELD`, off by default).
//!
//! The count for play is small where the title needs its processors: the launcher
//! asks for 5 on a Ryzen of 16 threads and for 2 on one of 8. The same workers do the
//! offline preparation, where no title runs, and what is made while the title is held
//! at its menu ([`holding_input`]) or stands behind its loading screen
//! ([`wait_until_all_made`]), where it has little to do itself.
//!
//! How many compile at once is still up to the driver's gate (`compile::driver`):
//! eight on an AMD card, and by the free memory. The workers above that translate
//! shaders and see to it that no turn at the driver is left out.

use super::*;

/// Of `logical` processors and `ram` bytes of memory, with `play` workers in play.
/// `asked`: `auto` leaves two processors to everything else, or a number. Unset or
/// anything else there are no more than in play, and there are never fewer.
fn count(logical: usize, ram: u64, play: usize, asked: Option<&str>) -> usize {
    let asked = asked.map(str::trim).unwrap_or_default();
    if asked.eq_ignore_ascii_case("auto") {
        // Some drivers' compilers take 1 GB each, and the gate looks only at what is
        // free when one begins. (Windows says a little less than what is built in.)
        let most = match ram.div_ceil(1 << 30) {
            0..=12 => 4,
            13..=16 => 8,
            17..=24 => 12,
            _ => 16,
        };
        logical.saturating_sub(2).min(most).max(play)
    } else {
        asked.parse::<usize>().map_or(play, |n| n.clamp(play, 32))
    }
}

/// How many stay when somebody plays: the first ones.
static IN_PLAY: AtomicUsize = AtomicUsize::new(usize::MAX);
/// Where the others wait. Told under the queue's lock.
static BEGINS: Condvar = Condvar::new();

/// How many to start.
pub(super) fn workers(logical: usize, in_play: usize) -> usize {
    IN_PLAY.store(in_play, Ordering::Relaxed);
    let asked = std::env::var("BUNT_PRELOAD_THREADS_HELD").ok();
    count(logical, system_total_ram(), in_play, asked.as_deref())
}

/// Whether the title has no input yet, stands behind its loading screen, or does not
/// run at all.
fn nobody_plays() -> bool {
    HOLD.load(Ordering::Relaxed)
        || AT_PHASES.load(Ordering::Relaxed)
        || PREWARMING.load(Ordering::Relaxed)
}

/// Sets `mark`, one of those of [`nobody_plays`].
pub(super) fn begin(mark: &AtomicBool) {
    let _queue = the_queue().lock().unwrap_or_else(|e| e.into_inner());
    mark.store(true, Ordering::Release);
    BEGINS.notify_all();
}

/// Whether this worker takes something now.
pub(super) fn works_now(worker: usize) -> bool {
    worker < IN_PLAY.load(Ordering::Relaxed) || nobody_plays()
}

/// How many workers do.
pub(super) fn working() -> usize {
    let all = WORKERS.load(Ordering::Relaxed) as usize;
    if nobody_plays() {
        all
    } else {
        all.min(IN_PLAY.load(Ordering::Relaxed))
    }
}

/// One that does not waits until nobody plays again.
pub(super) fn rest(mut queue: MutexGuard<'_, Queue>, worker: usize) -> MutexGuard<'_, Queue> {
    queue.done(worker);
    // The wake for something new can have come to this one. Another takes it.
    AVAILABLE.notify_one();
    BEGINS.wait(queue).unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
pub(super) mod tests;
