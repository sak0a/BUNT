//! Which parts of title memory the title writes, told by the processor.
//!
//! Some memory the card has a copy of is written by the title without a word
//! on where: its lasting data (`crate::heapfeed::lasting`). All of it was
//! copied each time, though little of it changes. Comparing it with what went
//! up last finds that little, and costs the way through all of the memory
//! twice.
//!
//! Here pages nothing writes are made read-only ("closed"). The first write
//! to a closed page faults, the handler ([`opens`]) opens it and has the
//! write run again. So a page that is still closed holds the bytes it held
//! when it was closed, and only the open ones have to be copied: nothing is
//! compared and nothing is guessed. A stretch of memory decides which of its
//! pages it closes and when ([`Stretch`]): the lasting data by pieces
//! ([`Pieces`]).
//!
//! **Order.** A page is closed first and copied after: the protection change
//! returns once no processor can still write through the old one, so every
//! write before it is in the copy. A write after it opens the page and is
//! the next copy's.
//!
//! **What does not fault.** The kernel's writes, and ours through it: they
//! open what they write to first ([`open`], from `watch::write_begins`,
//! `our_write` and `opening`). Writes through another view of the same
//! physical page: a piece with such a view is not closed, and one that gets
//! one is opened ([`Pieces`], `watch::views_mapped`). A change of protection
//! by the guards or of the mapping by the runtime: both go through here
//! ([`with_open`], [`open`]). And a page the guards hold read-only is never
//! opened here behind their back: whoever opens one that no write faulted on
//! tells them first ([`told`]).
//!
//! **Locks.** The guards' lock, then the list of stretches ([`HERE`], read),
//! then a stretch's own, then the runtime's views. No title memory is
//! written under the last three, so the handler can take them.
//!
//! After hustler-amd-steady's `system/touched.rs` (f3f8029, e76bfac),
//! GPL-3.0-or-later, by kratos78230:
//! closing what nothing writes, and the waits that keep faults rare. Written
//! here for memory the title made itself and this layer guards too.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{
    AtomicU64, AtomicUsize,
    Ordering::{AcqRel, Acquire, Relaxed},
};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

/// What the protection is set for.
const PAGE: usize = 4 << 10;

/// Pages some of which may be closed.
trait Stretch: Send + Sync {
    /// A write to `at` faulted: opens it if it was closed.
    fn fault(&self, at: usize) -> bool;
    /// Someone writes `[from, to)` without a fault to tell of it, or changes
    /// its protection in `change`, called with the stretch's lock held:
    /// opened, and not closed again right away.
    fn open(&self, from: usize, to: usize, change: &mut dyn FnMut());
    /// Everything opened, for good.
    fn end(&self);
    /// Whether the guards (`crate::watch`) can hold the same pages.
    fn view(&self) -> bool;
}

/// The stretches by their first address, with their end. They do not overlap.
static HERE: RwLock<BTreeMap<usize, (usize, Arc<dyn Stretch>)>> = RwLock::new(BTreeMap::new());
/// The lowest and the end of the highest address any stretch ever had.
static BOUNDS: [AtomicUsize; 2] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)];
/// The same for those of view memory.
static VIEWS: [AtomicUsize; 2] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(0)];

fn here() -> std::sync::RwLockReadGuard<'static, BTreeMap<usize, (usize, Arc<dyn Stretch>)>> {
    HERE.read().unwrap_or_else(|e| e.into_inner())
}

/// Whether `[from, to)` may meet a stretch (two loads).
#[inline]
fn near(from: usize, to: usize) -> bool {
    from < BOUNDS[1].load(Relaxed) && to > BOUNDS[0].load(Relaxed)
}

/// `stretch` answers for `[from, to)` from now on.
fn add(from: usize, to: usize, stretch: Arc<dyn Stretch>) {
    super::install_first();
    // One left over from memory given back meanwhile.
    loop {
        let old = {
            let here = here();
            let old = here
                .range(..to)
                .next_back()
                .filter(|(_, (end, _))| *end > from);
            old.map(|(&from, _)| from)
        };
        match old {
            Some(old) => remove(old),
            None => break,
        }
    }
    let all = [Some(&BOUNDS), stretch.view().then_some(&VIEWS)];
    for bounds in all.into_iter().flatten() {
        bounds[0].fetch_min(from, Relaxed);
        bounds[1].fetch_max(to, Relaxed);
    }
    HERE.write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(from, (to, stretch));
}

/// The stretch from `from` on is over: opened first, so that a write that
/// faults meanwhile finds either it or open pages.
fn remove(from: usize) {
    let Some((to, old)) = here().get(&from).map(|(to, s)| (*to, s.clone())) else {
        return;
    };
    if old.view() {
        told(from, to - from);
    }
    old.end();
    let mut here = HERE.write().unwrap_or_else(|e| e.into_inner());
    if here.get(&from).is_some_and(|(_, s)| Arc::ptr_eq(s, &old)) {
        here.remove(&from);
    }
}

/// What a write's fault was to the stretches.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Fault {
    /// None of theirs.
    Other,
    /// Opened: the write runs again.
    Opened,
    /// Opened, and the guards may hold the page as well: they are asked too.
    AskGuards,
}

/// A write to `at` faulted.
pub(super) fn opens(at: usize) -> Fault {
    if !near(at, at + 1) {
        return Fault::Other;
    }
    let here = here();
    match here.range(..=at).next_back() {
        Some((_, (end, s))) if at < *end && s.fault(at) => {
            if s.view() {
                Fault::AskGuards
            } else {
                Fault::Opened
            }
        }
        _ => Fault::Other,
    }
}

/// `[at, at + len)` is about to be written by the kernel or under a lock the
/// handler takes, or shows other memory from now on.
pub(super) fn open(at: usize, len: usize) {
    with_open(at, len, || ());
}

/// [`open`] for one who does not hold the guards' lock and has not opened
/// the range with them: a page they hold is written for them too, and theirs
/// to make writable.
fn told(at: usize, len: usize) {
    if near(at, at.saturating_add(len)) {
        let mut guards = super::guards();
        super::open(&mut guards, at, at.saturating_add(len));
        open(at, len);
    }
}

/// [`open`], then `change`, which makes the range writable: no page of it is
/// closed in between.
pub(super) fn with_open<R>(at: usize, len: usize, mut change: impl FnMut() -> R) -> R {
    let end = at.saturating_add(len);
    if near(at, end) {
        let met: Vec<Arc<dyn Stretch>> = here()
            .range(..end)
            .rev()
            .take_while(|(_, (to, _))| *to > at)
            .map(|(_, (_, s))| s.clone())
            .collect();
        if let Some((last, others)) = met.split_last() {
            others.iter().for_each(|s| s.open(at, end, &mut || ()));
            let mut done = None;
            last.open(at, end, &mut || done = Some(change()));
            if let Some(done) = done {
                return done;
            }
        }
    }
    change()
}

/// Sets the protection of `[from, to)`, whole pages.
fn protect(from: usize, to: usize, writable: bool) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    let mut old = 0;
    let new = if writable {
        PAGE_READWRITE
    } else {
        PAGE_READONLY
    };
    // SAFETY: committed read-write memory of the title's; a write to a closed
    // page comes to `opens`.
    from >= to
        || crate::vmcalls::timed(
            || unsafe { VirtualProtect(from as *const _, to - from, new, &mut old) },
            |_| crate::vmcalls::Vm::Protect,
        ) != 0
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What is opened and closed as one of [`Pieces`]. A smaller one copies less
/// and faults more often: a fault costs as much as copying some 64 KiB.
pub(crate) const PIECE: usize = 16 << 10;
/// Frames a piece stays open. If a write comes [`SOON`] after it is closed it
/// stays open for twice as long the next time, up to [`LONGEST`].
const SHORTEST: u32 = 64;
const LONGEST: u32 = 4096;
const SOON: u32 = 8;
/// Pieces closed in one frame at most, so that the faults of those that are
/// in use do not all come at once.
const CLOSED_A_FRAME: usize = 64;
/// A piece opened by [`open`] stays open for this many frames at least: a
/// write announced there may still be under way, and one of the kernel's (a
/// file read) that finds the page closed again fails.
const ANNOUNCED: u32 = 1024;

/// Memory with writes here and there: any piece of it is open or closed.
pub(crate) struct Pieces {
    /// Every byte of it, and the whole pages among them. What lies before
    /// and behind those is copied each time.
    all: Range<usize>,
    pages: Range<usize>,
    /// Whether each piece is open, a bit each: changed under `state`.
    open: Box<[AtomicU64]>,
    state: Mutex<Times>,
    /// One copy at a time: a second one that finds a piece closed must find
    /// it copied too.
    turn: Mutex<()>,
    /// Pieces opened by a fault, closed, and opened by [`open`].
    counts: [AtomicU64; 3],
}

struct Times {
    frame: u32,
    /// Per piece the frame it is closed in, or was; and how long it stays
    /// open.
    at: Box<[u32]>,
    stays: Box<[u32]>,
    /// Never closed again ([`Pieces::keep_open`]): a bit each.
    kept: Box<[u64]>,
    over: bool,
}

impl Pieces {
    /// Watches `all`, committed read-write memory that stays. `None` if it
    /// holds no whole piece.
    pub(crate) fn new(all: Range<usize>) -> Option<Arc<Pieces>> {
        let pages = all.start.next_multiple_of(PAGE)..all.end / PAGE * PAGE;
        if pages.start + PIECE > pages.end {
            return None;
        }
        let n = pages.len().div_ceil(PIECE);
        let words = n.div_ceil(64);
        let pieces = Arc::new(Pieces {
            all,
            pages: pages.clone(),
            open: (0..words).map(|_| AtomicU64::new(u64::MAX)).collect(),
            state: Mutex::new(Times {
                frame: 0,
                at: vec![SHORTEST; n].into(),
                stays: vec![SHORTEST; n].into(),
                kept: vec![0; words].into(),
                over: false,
            }),
            turn: Mutex::new(()),
            counts: [const { AtomicU64::new(0) }; 3],
        });
        add(pages.start, pages.end, pieces.clone());
        Some(pieces)
    }

    pub(crate) fn all(&self) -> Range<usize> {
        self.all.clone()
    }

    fn count(&self) -> usize {
        self.pages.len().div_ceil(PIECE)
    }

    fn is_open(&self, i: usize) -> bool {
        self.open[i / 64].load(Acquire) >> (i % 64) & 1 != 0
    }

    fn set_open(&self, i: usize, open: bool) {
        let bit = 1 << (i % 64);
        if open {
            self.open[i / 64].fetch_or(bit, AcqRel);
        } else {
            self.open[i / 64].fetch_and(!bit, AcqRel);
        }
    }

    /// The addresses of pieces `[i, k)`.
    fn span(&self, i: usize, k: usize) -> Range<usize> {
        let at = |i: usize| (self.pages.start + i * PIECE).min(self.pages.end);
        at(i)..at(k)
    }

    /// The pieces `[from, to)` meets.
    fn met(&self, from: usize, to: usize) -> Range<usize> {
        let from = from.max(self.pages.start);
        let to = to.min(self.pages.end);
        if from >= to {
            return 0..0;
        }
        (from - self.pages.start) / PIECE..(to - self.pages.start).div_ceil(PIECE)
    }

    /// Hands `copy` every stretch of bytes that can differ from what it was
    /// at the last call, as (address, length), apart and in order; a write
    /// before this call is in one of them. What nothing wrote for a while is
    /// closed first.
    pub(crate) fn changed(&self, mut copy: impl FnMut(usize, usize)) {
        let _turn = locked(&self.turn);
        // Open now or closed just now: what is closed by the end of `close`
        // and was not open at its start is on the card already.
        let mut open: Vec<u64> = self.open.iter().map(|w| w.load(Acquire)).collect();
        self.close(&open);
        // The bytes before and behind the pages go with their neighbours.
        let n = self.count();
        if !n.is_multiple_of(64) {
            open[n / 64] &= (1 << (n % 64)) - 1;
        }
        let mut send = |a: usize, b: usize| {
            if a < b {
                copy(a, b - a);
            }
        };
        let mut run = self.all.start..self.pages.start;
        for i in 0..n {
            if open[i / 64] >> (i % 64) & 1 != 0 {
                let piece = self.span(i, i + 1);
                if run.end != piece.start {
                    send(run.start, run.end);
                    run = piece;
                } else {
                    run.end = piece.end;
                }
            }
        }
        if run.end != self.pages.end {
            send(run.start, run.end);
            run.start = self.pages.end;
        }
        send(run.start, self.all.end);
    }

    /// Closes pieces of `open` whose time has come.
    fn close(&self, open: &[u64]) {
        let mut t = locked(&self.state);
        t.frame = t.frame.wrapping_add(1);
        let now = t.frame;
        if t.over {
            return;
        }
        let is = |bits: &[u64], i: usize| bits[i / 64] >> (i % 64) & 1 != 0;
        let due = |t: &Times, i: usize| {
            is(open, i) && !is(&t.kept, i) && now.wrapping_sub(t.at[i]) < u32::MAX / 2
        };
        let (mut i, mut left) = (0, CLOSED_A_FRAME);
        while i < self.count() && left > 0 {
            if !due(&t, i) {
                i += 1;
                continue;
            }
            let mut k = i + 1;
            while k < self.count() && k - i < left && due(&t, k) {
                k += 1;
            }
            let span = self.span(i, k);
            (i..k).for_each(|p| self.set_open(p, false));
            // Looked at once they are closed: a view mapped later opens them
            // ([`open`], which waits for this lock).
            let closed = protect(span.start, span.end, false);
            if closed && !has_other_views(span.start, span.len()) {
                t.at[i..k].fill(now);
                self.counts[1].fetch_add((k - i) as u64, Relaxed);
            } else {
                (i..k).for_each(|p| self.set_open(p, true));
                protect(span.start, span.end, true);
                t.at[i..k].fill(now.wrapping_add(LONGEST));
            }
            left -= k - i;
            i = k;
        }
    }

    /// The card writes `[from, to)` of its copy itself. Those pieces stay
    /// open: the title's bytes go over the card's at each copy, as when all
    /// of the memory is copied.
    pub(crate) fn keep_open(&self, from: usize, to: usize) {
        let met = self.met(from, to);
        let mut new = false;
        {
            let mut t = locked(&self.state);
            for i in met {
                let bit = 1 << (i % 64);
                new |= t.kept[i / 64] & bit == 0;
                t.kept[i / 64] |= bit;
            }
        }
        if new {
            told(from, to - from);
        }
    }

    /// Pieces that are closed, and that stay open for the card's writes.
    pub(crate) fn closed_and_kept(&self) -> [usize; 2] {
        let t = locked(&self.state);
        let kept = t.kept.iter().map(|w| w.count_ones() as usize).sum();
        [
            (0..self.count()).filter(|&i| !self.is_open(i)).count(),
            kept,
        ]
    }

    /// Since the last call: pieces opened by a fault, closed, and opened
    /// because their bytes were about to change with none.
    pub(crate) fn take_counts(&self) -> [u64; 3] {
        std::array::from_fn(|i| self.counts[i].swap(0, Relaxed))
    }

    /// For checks: the closed pieces from the address `from` on, in order,
    /// until `look` answers false. It is given each one's address and length
    /// and what tells whether it is closed still.
    pub(crate) fn each_closed(
        &self,
        from: usize,
        look: &mut dyn FnMut(usize, usize, &dyn Fn() -> bool) -> bool,
    ) {
        for i in 0..self.count() {
            let span = self.span(i, i + 1);
            let closed = || !self.is_open(i);
            if span.start >= from && closed() && !look(span.start, span.len(), &closed) {
                return;
            }
        }
    }

    fn open_locked(&self, t: &mut Times, pieces: Range<usize>) {
        let stay = t.frame.wrapping_add(ANNOUNCED);
        for i in pieces {
            if !self.is_open(i) {
                self.set_open(i, true);
                let span = self.span(i, i + 1);
                protect(span.start, span.end, true);
                t.at[i] = t.frame.wrapping_add(t.stays[i]);
                self.counts[2].fetch_add(1, Relaxed);
            }
            if stay.wrapping_sub(t.at[i]) < u32::MAX / 2 {
                t.at[i] = stay;
            }
        }
    }
}

impl Stretch for Pieces {
    fn fault(&self, at: usize) -> bool {
        let met = self.met(at, at + 1);
        let i = met.start;
        let mut t = locked(&self.state);
        if met.is_empty() || self.is_open(i) {
            // Opened since by another thread's write, or the guards' page.
            return false;
        }
        self.set_open(i, true);
        let span = self.span(i, i + 1);
        protect(span.start, span.end, true);
        t.stays[i] = if t.frame.wrapping_sub(t.at[i]) <= SOON {
            (t.stays[i] * 2).min(LONGEST)
        } else {
            SHORTEST
        };
        t.at[i] = t.frame.wrapping_add(t.stays[i]);
        self.counts[0].fetch_add(1, Relaxed);
        true
    }

    fn open(&self, from: usize, to: usize, change: &mut dyn FnMut()) {
        let mut t = locked(&self.state);
        self.open_locked(&mut t, self.met(from, to));
        change();
    }

    fn end(&self) {
        let mut t = locked(&self.state);
        t.over = true;
        self.open_locked(&mut t, 0..self.count());
    }

    fn view(&self) -> bool {
        true
    }
}

/// Whether other addresses show the bytes of `[at, at + len)`.
fn has_other_views(at: usize, len: usize) -> bool {
    let mut any = false;
    crate::titleviews::aliases_of_range(at, len, usize::MAX, |_| any = true);
    any
}

/// The runtime mapped a view at `[at, at + len)`: a stretch that shows the
/// same bytes can be written through it from now on.
pub(super) fn viewed_again(at: usize, len: usize) {
    let within = VIEWS[0].load(Relaxed)..VIEWS[1].load(Relaxed);
    if within.is_empty() {
        return;
    }
    for block in crate::titleviews::shown_too_in(at, len, within) {
        told(block, super::PAGE);
    }
}

#[cfg(test)]
mod tests;
