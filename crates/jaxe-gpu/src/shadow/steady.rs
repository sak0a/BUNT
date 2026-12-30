//! `JAXE_KEPT_ANSWERS=1`: a thread remembers the last 16 buffers it found in the table of title
//! buffers, whatever buffers they are. Otherwise it remembers 4, and of the title's graphics heap
//! alone ([`super::Kept`]).
//!
//! An answer is right for the same reason as those four: every change of the table is told ahead
//! of it, under its write lock ([`super::OPENED`]), and ends all answers of all threads. Two
//! things differ, since the copy of the graphics heap is there for the run and a buffer's is not:
//!
//! - **An answer here holds nothing.** It names the copy by address and takes no count of it. So a
//!   buffer the title releases goes as soon as it did before, also while a thread that remembers
//!   it asks no more, and the copies nobody uses are still found by their count
//!   ([`super::reclaim_pressure`] passes over a copy somebody else holds). The address is used only under
//!   the table's read lock and only if the table was not opened since the answer was read from
//!   it: then the entry that gave the answer is still there, and it holds the copy.
//! - **A buffer object can leave its class** with the table untouched ([`Object::leave`]), and then
//!   has another copy. That is asked at each use, and leads to the table.
//!
//! What it saves is the way through the table's tree, twice for each ask. The lock's place, which is
//! the thread's own, and the count on the copy are taken as before.
//!
//! After VIvidia (GPL-3.0-or-later) 5a19f48, `crates/victory-gpu/src/shadow.rs`, whose answers
//! hold their copies.

use super::*;
use crate::bufobj::Object;
use crate::turns::Feature;

/// Whether the calling thread remembers more now.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let usual = crate::perf_flags::trial(&ON, "JAXE_KEPT_ANSWERS");
    crate::turns::on(Feature::KeptAnswers, usual)
}

/// Answers a thread keeps: of the graphics heap, and as many of all others.
pub(super) const MOST: usize = 16;

/// As [`Kept`], with the copy and its buffer object by address.
#[derive(Clone, Copy)]
struct Steady {
    opened: u64,
    from: u64,
    until: u64,
    end: u64,
    copy: *const Shadow,
    /// Null: none, or one that has left its class for good.
    object: *const Object,
}

impl Steady {
    fn answers(&self, opened: u64, address: u64, end: u64) -> bool {
        self.opened == opened && self.from <= address && address < self.until && end <= self.end
    }
}

thread_local! {
    /// The thread's answers and the place of the next one.
    static ANSWERS: std::cell::RefCell<(Vec<Steady>, usize)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

/// Asks for a buffer whose copy is made and not the graphics heap's, answered here and by the table.
#[cfg(feature = "diagnostics")]
pub(super) static ASKS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

#[cfg_attr(not(any(test, feature = "diagnostics")), allow(unused_variables))]
#[inline(always)]
fn count(by_the_table: bool) {
    #[cfg(feature = "diagnostics")]
    ASKS[usize::from(by_the_table)].fetch_add(1, Ordering::Relaxed);
    #[cfg(test)]
    tests::ASKED.with(|asked| {
        let mut n = asked.get();
        n[usize::from(by_the_table)] += 1;
        asked.set(n);
    });
}

/// The thread remembers `copy`, the one of `entry`, for the span of its asks. Both are borrowed from the table,
/// whose read lock the caller holds.
pub(super) fn keep(entry: &Entry, copy: &Arc<Shadow>, from: u64, until: u64) {
    count(true);
    if !on() {
        return;
    }
    let object = entry.object.as_ref().filter(|o| o.in_class());
    let answer = Steady {
        // (Under the read lock: of the table as it is.)
        opened: OPENED.load(Ordering::Acquire),
        from,
        until,
        end: entry.end,
        copy: Arc::as_ptr(copy),
        object: object.map_or(std::ptr::null(), Arc::as_ptr),
    };
    ANSWERS.with_borrow_mut(|(kept, next)| {
        if kept.len() < MOST {
            kept.push(answer);
        } else {
            kept[*next] = answer;
            *next = (*next + 1) % MOST;
        }
    });
}

/// The copy the thread remembers for `[address, end)`, as [`lookup`] would give it now.
pub(super) fn found(address: u64, end: u64) -> Option<Arc<Shadow>> {
    let k = remembered(address, end)?;
    let _table = buffers();
    // Changes are told under the write lock, so from here on none can come.
    if OPENED.load(Ordering::Acquire) != k.opened {
        return None;
    }
    // SAFETY: the table is as it was when the answer was read from it, so its entry is there and
    // holds the object and the copy; the read lock keeps it so.
    unsafe {
        if let Some(object) = k.object.as_ref() {
            if !object.in_class() {
                return None;
            }
        } else {
            note_small(&*k.copy);
        }
        Arc::increment_strong_count(k.copy);
        count(false);
        Some(Arc::from_raw(k.copy))
    }
}

/// Whether the thread remembers a buffer that holds `[address, end)`.
pub(super) fn holds(address: u64, end: u64) -> bool {
    remembered(address, end).is_some()
}

fn remembered(address: u64, end: u64) -> Option<Steady> {
    if !on() {
        return None;
    }
    let opened = OPENED.load(Ordering::Acquire);
    ANSWERS.with_borrow(|(kept, _)| kept.iter().find(|k| k.answers(opened, address, end)).copied())
}

#[cfg(test)]
mod tests;
