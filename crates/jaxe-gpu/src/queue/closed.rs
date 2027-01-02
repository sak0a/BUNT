//! Waits for a value in memory that a queue passes although it has closed that gate itself: the last write into the
//! place that the same host queue has in the air leaves the wait unmet, and what met it is an older value, in memory or
//! of a write ahead. The title's words are taken to rise only, and then there are none. With
//! `JAXE_LIGHTING_MONITOR=1`, which the lighting test sets and nobody's play, they are counted and the first ones told.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use crate::list::ValueWait;

/// Since the last line: waits passed, those for no less than a value, and those the queue had closed.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Host queue `own` goes past `wait`, which was met.
pub(crate) fn passed(own: usize, wait: &ValueWait) {
    if crate::barriers::follows::on() {
        note(own, wait);
    }
}

fn note(own: usize, wait: &ValueWait) {
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add(u64::from(wait.for_no_less()), Relaxed);
    let Some(last) = crate::host::last_write(own, wait).filter(|last| last.is_none_or(|v| !wait.holds_for(v))) else {
        return;
    };
    COUNTS[2].fetch_add(1, Relaxed);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 16 {
        tracing::info!(own, ?wait, now = ?wait.now(), ?last, "queues: a queue goes past a wait that its own last write leaves unmet");
    }
}

/// Once a second.
pub(crate) fn second() {
    let [passed, no_less, closed] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if passed != 0 {
        tracing::info!(passed, no_less, closed, "queues: waits for a value in memory passed, for no less than it, and closed by the queue itself, since the last line");
    }
}

#[cfg(test)]
pub(super) fn closed() -> u64 {
    COUNTS[2].load(Relaxed)
}
