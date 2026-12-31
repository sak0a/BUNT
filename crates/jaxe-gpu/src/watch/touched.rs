//! Which parts of title memory the title writes, told by the processor.
//!
//! Some memory the card has a copy of is written by the title without a word
//! on where: its lasting data (`crate::heapfeed::lasting`), the buffers it
//! refills every frame (`crate::shadow`). All of it was copied each time,
//! though little of it changes. Comparing it with what went up last finds
//! that little, and costs the way through all of the memory twice.
//!
//! Here pages nothing writes are made read-only ("closed"). The first write
//! to a closed page faults, the handler ([`opens`]) opens it and has the
//! write run again. So a page that is still closed holds the bytes it held
//! when it was closed, and only the open ones have to be copied: nothing is
//! compared and nothing is guessed. A stretch of memory decides which of its
//! pages it closes and when ([`Stretch`]): the lasting data by pieces
//! ([`Pieces`]), a buffer behind the part in use ([`Refilled`]).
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
//! After hustler-amd-steady's `system/used.rs` (01e8d94) and
//! `system/touched.rs` (f3f8029, e76bfac), GPL-3.0-or-later, by kratos78230:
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
    let _call = (from < to).then(|| crate::memcalls::call(crate::memcalls::Call::Protect, to - from));
    // SAFETY: committed read-write memory of the title's; a write to a closed
    // page comes to `opens`.
    from >= to
        || crate::vmcalls::changing(
            crate::keepmem::Call::Protect,
            to - from,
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
    /// Pieces opened by a fault, closed, and opened by [`open`]; stretches
    /// whose copy did not go.
    counts: [AtomicU64; 4],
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
        let n = (pages.end - pages.start / PIECE * PIECE).div_ceil(PIECE);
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
            counts: [const { AtomicU64::new(0) }; 4],
        });
        add(pages.start, pages.end, pieces.clone());
        Some(pieces)
    }

    pub(crate) fn all(&self) -> Range<usize> {
        self.all.clone()
    }

    pub(crate) fn count(&self) -> usize {
        (self.pages.end - self.grid()).div_ceil(PIECE)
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

    /// Where the first piece would begin on [`PIECE`]. The pieces lie on that
    /// grid, the first and the last may be shorter: so none lies in two of the
    /// guards' blocks or in two views, which begin and end on 64 KiB.
    fn grid(&self) -> usize {
        self.pages.start / PIECE * PIECE
    }

    /// The addresses of pieces `[i, k)`.
    fn span(&self, i: usize, k: usize) -> Range<usize> {
        let at = |i: usize| (self.grid() + i * PIECE).clamp(self.pages.start, self.pages.end);
        at(i)..at(k)
    }

    /// The pieces `[from, to)` meets.
    fn met(&self, from: usize, to: usize) -> Range<usize> {
        let from = from.max(self.pages.start);
        let to = to.min(self.pages.end);
        if from >= to {
            return 0..0;
        }
        (from - self.grid()) / PIECE..(to - self.grid()).div_ceil(PIECE)
    }

    /// Hands `copy` every stretch of bytes that can differ from what it was
    /// at the last call, as (address, length), apart and in order; a write
    /// before this call is in one of them. What nothing wrote for a while is
    /// closed first.
    ///
    /// `copy` answers whether every byte is on its way to the card. The one
    /// copy of a piece after its closing is the last until something writes
    /// there: what of that did not go is opened, and is the next call's.
    pub(crate) fn changed(&self, mut copy: impl FnMut(usize, usize) -> bool) {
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
            if a < b && !copy(a, b - a) {
                told(a, b - a);
                self.counts[3].fetch_add(1, Relaxed);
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
    ///
    /// One that cannot be closed is not made writable here: the guards may
    /// hold its page. It stays closed for them and for the handler until they
    /// are told, with this stretch's lock let go ([`told`]).
    fn close(&self, open: &[u64]) {
        let not = self.close_due(open);
        for &p in &not {
            let span = self.span(p, p + 1);
            told(span.start, span.len());
        }
        if !not.is_empty() {
            // (Not tried again with every frame.)
            let mut t = locked(&self.state);
            let later = t.frame.wrapping_add(LONGEST);
            not.iter().for_each(|&p| t.at[p] = later);
        }
    }

    /// Those of them that could not be made read-only whole.
    fn close_due(&self, open: &[u64]) -> Vec<usize> {
        let mut not = Vec::new();
        let mut t = locked(&self.state);
        t.frame = t.frame.wrapping_add(1);
        let now = t.frame;
        if t.over {
            return not;
        }
        let is = |bits: &[u64], i: usize| bits[i / 64] >> (i % 64) & 1 != 0;
        let due = |t: &Times, i: usize| {
            is(open, i) && !is(&t.kept, i) && now.wrapping_sub(t.at[i]) < u32::MAX / 2
        };
        // Asked under this lock: a view the runtime maps later opens its bytes
        // here once it is known ([`viewed_again`], which waits for the lock).
        let shown_once = |i: usize| {
            let span = self.span(i, i + 1);
            !has_other_views(span.start, span.len())
        };
        let (mut i, mut left) = (0, CLOSED_A_FRAME);
        while i < self.count() && left > 0 {
            if !due(&t, i) {
                i += 1;
                continue;
            }
            if !shown_once(i) {
                t.at[i] = now.wrapping_add(LONGEST);
                i += 1;
                continue;
            }
            let mut k = i + 1;
            while k < self.count() && k - i < left && due(&t, k) && shown_once(k) {
                k += 1;
            }
            (i..k).for_each(|p| self.set_open(p, false));
            t.at[i..k].fill(now);
            let before = not.len();
            self.protect_run(i..k, &mut not);
            self.counts[1].fetch_add((k - i - (not.len() - before)) as u64, Relaxed);
            left -= k - i;
            i = k;
        }
        not
    }

    /// Makes `pieces` read-only; `not`: those that cannot be. Windows changes
    /// nothing where a range goes across the end of a view or holds a page
    /// with nothing behind it, so such a run is tried by halves.
    fn protect_run(&self, pieces: Range<usize>, not: &mut Vec<usize>) {
        let span = self.span(pieces.start, pieces.end);
        if protect(span.start, span.end, false) {
            return;
        }
        if pieces.len() == 1 {
            not.push(pieces.start);
            return;
        }
        let half = pieces.start + pieces.len() / 2;
        self.protect_run(pieces.start..half, not);
        self.protect_run(half..pieces.end, not);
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
    /// because their bytes were about to change with none; then stretches
    /// whose copy did not go.
    pub(crate) fn take_counts(&self) -> [u64; 4] {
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

/// What at the beginning of a buffer is never closed.
const FIRST: usize = 16 << 10;
/// Where a write goes past the open part, that much more is opened at least
/// (a quarter of what lies before it, if that is more): others follow.
const AHEAD: usize = 64 << 10;
/// Closes of a buffer before the next try to close more of it; and before
/// the end of the part in use is looked for anew once it is known.
const TRY: u32 = 16;
const REST: u32 = 512;
/// What was open at this many closes before is copied too: a copy made
/// beside the closes (`crate::host`, a list's use under an open lock) may
/// have read a page's bytes before their last write and land later.
const RECENT: usize = 4;

/// A buffer the title fills anew from its beginning, as far as it needs,
/// and closes without a word on how far. What lies behind the part in use is
/// closed.
pub(crate) struct Refilled {
    all: Range<usize>,
    /// The whole pages of `all` that can be closed.
    pages: Range<usize>,
    part: Mutex<Part>,
    /// Pages opened by a fault, and tries to close more.
    counts: [AtomicU64; 2],
}

/// The end of the part in use is looked for by halves: it lies behind `used`,
/// and before `open` as long as no write faults.
struct Part {
    /// Where the closed pages begin.
    open: usize,
    recent: [usize; RECENT],
    closes: u32,
    wait: u32,
    used: usize,
    /// `open` before the last try.
    before: usize,
    over: bool,
}

impl Refilled {
    /// The least bytes worth it.
    pub(crate) const LEAST: usize = 64 << 10;

    /// Watches `all`, committed read-write memory that no view shows, until
    /// what it returns is dropped. `None`: too small.
    pub(crate) fn new(all: Range<usize>) -> Option<Watched> {
        let pages = (all.start + FIRST).next_multiple_of(PAGE)..all.end / PAGE * PAGE;
        if all.len() < Refilled::LEAST || pages.is_empty() {
            return None;
        }
        let part = Part {
            open: pages.end,
            recent: [pages.end; RECENT],
            closes: 0,
            wait: TRY,
            used: all.start,
            before: pages.end,
            over: false,
        };
        let new = Arc::new(Refilled {
            all,
            pages: pages.clone(),
            part: Mutex::new(part),
            counts: [const { AtomicU64::new(0) }; 2],
        });
        add(pages.start, pages.end, new.clone());
        Some(Watched(new))
    }

    /// The title is through with writing for now: the bytes that can differ
    /// from what they were at the last call, as offsets, the second behind
    /// the first. (The last page is another buffer's too: never closed.)
    pub(crate) fn written(&self) -> [Range<usize>; 2] {
        let mut p = locked(&self.part);
        let open = p.open;
        let end = p.recent.iter().fold(open, |a, &b| a.max(b));
        p.recent.rotate_right(1);
        p.recent[0] = open;
        p.closes += 1;
        if p.closes >= p.wait && !p.over {
            p.closes = 0;
            let least = ((open - self.all.start) / 8).max(2 * PAGE);
            let less = (p.used + (open - p.used) / 2)
                .next_multiple_of(PAGE)
                .max(self.pages.start);
            if open - p.used <= least || less >= open {
                (p.used, p.wait) = (self.all.start, REST);
            } else if protect(less, open, false) {
                (p.before, p.open, p.wait) = (open, less, TRY);
                self.counts[1].fetch_add(1, Relaxed);
            } else {
                p.wait = REST;
            }
        }
        let at = |a: usize| a - self.all.start;
        if end >= self.pages.end {
            [0..self.all.len(), 0..0]
        } else {
            [0..at(end), at(self.pages.end)..self.all.len()]
        }
    }

    /// What was told to differ did not all reach the card: everything is open
    /// again and goes with the next copies, as at the beginning.
    pub(crate) fn start_over(&self) {
        let mut p = locked(&self.part);
        self.open_to(&mut p, self.pages.end);
        p.recent = [self.pages.end; RECENT];
        (p.used, p.before, p.wait) = (self.all.start, self.pages.end, TRY);
    }

    /// Since the last call: opened by a fault, and tries to close more.
    pub(crate) fn take_counts(&self) -> [u64; 2] {
        std::array::from_fn(|i| self.counts[i].swap(0, Relaxed))
    }

    fn open_to(&self, p: &mut Part, to: usize) {
        if to > p.open {
            protect(p.open, to, true);
            p.open = to;
            p.before = p.before.max(to);
        }
        p.closes = 0;
    }
}

impl Stretch for Refilled {
    fn fault(&self, at: usize) -> bool {
        let mut p = locked(&self.part);
        if at < p.open || at >= self.pages.end {
            return false;
        }
        let to = if at < p.before {
            p.before
        } else {
            (at + AHEAD.max((at - self.all.start) / 4))
                .next_multiple_of(PAGE)
                .min(self.pages.end)
        };
        self.open_to(&mut p, to);
        (p.used, p.before, p.wait) = (at, to, TRY);
        self.counts[0].fetch_add(1, Relaxed);
        true
    }

    fn open(&self, from: usize, to: usize, change: &mut dyn FnMut()) {
        let mut p = locked(&self.part);
        if from < self.pages.end && to > self.pages.start {
            let to = to.next_multiple_of(PAGE).min(self.pages.end);
            self.open_to(&mut p, to);
            // (The write may be under way for long.)
            p.wait = REST;
        }
        change();
    }

    fn end(&self) {
        let mut p = locked(&self.part);
        p.over = true;
        self.open_to(&mut p, self.pages.end);
    }

    fn view(&self) -> bool {
        false
    }
}

/// A [`Refilled`] in the list until this is dropped, or [`Watched::end`].
pub(crate) struct Watched(Arc<Refilled>);

impl std::ops::Deref for Watched {
    type Target = Refilled;
    fn deref(&self) -> &Refilled {
        &self.0
    }
}

impl Watched {
    /// The title gives the memory back: all of it is open.
    pub(crate) fn end(&self) {
        let from = self.0.pages.start;
        let ours: Arc<dyn Stretch> = self.0.clone();
        let listed = here()
            .get(&from)
            .is_some_and(|(_, s)| Arc::ptr_eq(s, &ours));
        if listed {
            remove(from);
        } else {
            self.0.end();
        }
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests;
