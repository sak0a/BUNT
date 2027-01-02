//! Where a host list ends at a value the title writes at the bottom of the pipe (`BUNT_CUT_USED_WRITES`).
//!
//! The title orders its queues by values in memory: a list of one queue waits for a value that a list of the other
//! writes. So a host list ends at a write into a place the other queue has ever waited at (`crate::list`'s
//! `end_at_write`): an `ExecuteCommandLists` call and a fence signal of its own, and the waiter goes behind that signal
//! instead of the whole submission.
//!
//! That is of use only to a waiter that would otherwise wait longer. Often it would not: it shares something with a
//! later list of the same submission and waits for all of it anyway, or it waits for a later value already. So with the
//! switch a list ends at such a write only if an end there was of use in the last [`KEPT`] frames. A write without an end
//! counts from the next end in its submission, later than its place and never earlier. What an end would be worth is
//! asked of it all the same: a waiter that would have gained brings the end back with the next write there.
//!
//! No circle: a submission goes behind values that are on a queue already, and a list of the title's that waits itself
//! begins another submission, so what a waiter is put behind never waits for it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::turns::Feature;

/// Frames an end stays after it was last of use. (The title makes some passes every few frames only.)
const KEPT: u64 = 16;

pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("BUNT_CUT_USED_WRITES")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
        if on {
            tracing::info!("queues: lists end at the title's value writes only where the other queue gains by it (BUNT_CUT_USED_WRITES)");
        }
        on
    })
}

pub(crate) fn on() -> bool {
    crate::turns::on(Feature::UsedCuts, wanted())
}

/// Whether it is looked at which ends are of use: for the switch, by turns in both states, and with the card's times,
/// which tell it without the switch too.
pub(crate) fn watched() -> bool {
    wanted() || crate::turns::named(Feature::UsedCuts) || crate::cardzones::times()
}

/// By 8-byte word of the title's memory: the frame an end at a write there was last of use, or the first write's.
static USED: Mutex<Option<HashMap<u64, u64>>> = Mutex::new(None);

/// A wait of a host queue that a write in the air meets.
struct Met {
    place: [u64; 2],
    /// The value of the writing queue's fence the write counts from, and the one behind its whole submission.
    from: u64,
    end: u64,
}

/// Of each host queue: the waits met ahead of the submission it is given next.
static MET: [Mutex<Vec<Met>>; 2] = [const { Mutex::new(Vec::new()) }; 2];
/// Of each host queue: what the submission now being made for it goes behind for another reason than the title's waits.
static ELSE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Writes at which a list ended, those where it did not; waits for such writes, those an end was of use to.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

fn words([address, bytes]: [u64; 2]) -> impl Iterator<Item = u64> {
    (address & !7..address + bytes).step_by(8)
}

/// Whether a list ends at a write into `bytes` at `address`, where the other queue has waited.
pub(crate) fn ends(address: u64, bytes: usize) -> bool {
    if !watched() {
        return true;
    }
    let now = crate::frame::current();
    let kept = {
        let mut used = lock(&USED);
        let used = used.get_or_insert_default();
        words([address, bytes as u64]).fold(false, |kept, w| kept | (*used.entry(w).or_insert(now) + KEPT >= now))
    };
    let ends = kept || !on();
    if !ends {
        crate::turns::acted("used-cuts");
    }
    COUNTS[usize::from(!ends)].fetch_add(1, Relaxed);
    ends
}

/// Host queue `queue` stood at `wait`, which is met: what it is given next goes behind `after`, per host queue.
pub(crate) fn met(wait: &crate::list::ValueWait, queue: usize, after: [u64; 2]) {
    let other = crate::queues::other(queue);
    let from = after[other];
    if from == 0 || !watched() {
        return;
    }
    let Some(end) = crate::host::submission_end(other, from) else {
        return;
    };
    let (address, bytes) = wait.place();
    lock(&MET[queue]).push(Met { place: [address as u64, bytes as u64], from, end });
}

/// A submission to host queue `queue` begins, which is behind `waited` of the other queue's fence already.
pub(crate) fn submission(queue: usize, waited: u64) {
    ELSE[queue].store(waited, Relaxed);
}

/// The submission being made for host queue `queue` goes behind `value`, and not for a wait of the title's.
pub(crate) fn behind(queue: usize, value: u64) {
    ELSE[queue].fetch_max(value, Relaxed);
}

/// All is known that the submission goes behind, the title's waits putting it behind `title`, and the other queue has
/// run up to `done`: which of those waits gained by an end at the write, or would have. `shares` tells whether the
/// submission would go behind the one of that value by what the two touch. (Where the title's wait puts it there
/// already nobody has asked.)
pub(crate) fn ordered(queue: usize, title: u64, done: u64, shares: impl Fn(u64) -> bool) {
    let met: Vec<Met> = {
        let mut met = lock(&MET[queue]);
        let (now, later) = std::mem::take(&mut *met).into_iter().partition(|m| m.from <= title);
        *met = later;
        now
    };
    if met.is_empty() {
        return;
    }
    let gone = ELSE[queue].load(Relaxed).max(done);
    let now = crate::frame::current();
    for m in met {
        COUNTS[2].fetch_add(1, Relaxed);
        if gone < m.end && !shares(m.end) {
            COUNTS[3].fetch_add(1, Relaxed);
            let mut used = lock(&USED);
            let used = used.get_or_insert_default();
            for word in words(m.place) {
                used.insert(word, now);
            }
        }
    }
}

/// Since the last line, for the log.
pub(crate) fn taken() -> [u64; 4] {
    COUNTS.each_ref().map(|c| c.swap(0, Relaxed))
}
