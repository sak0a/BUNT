//! Counts dispatches whose shaders reach title memory by address (`crate::memory`) and that stand behind a copy of the
//! title's into those bytes, in the same list or an earlier one of the submission. Nothing else: no shader reads and no
//! copy does anything else for it.
//!
//! The title's copies between ordinary buffers run on the CPU as the list is submitted, in order with the refreshes of
//! the host copies. The copies reached by address are refreshed once a list, at its first such dispatch. So with
//! dispatch, copy, dispatch the second dispatch finds the bytes from before the copy, and the next list is right again.
//! Whether the title has such lists is not known, and each way tried to mend them moves the fault elsewhere:
//! - asked for again, the first dispatch finds the later bytes too, for all refreshes are in before the list runs;
//! - behind a dispatch that can store there a refresh is left alone, and what gets round that can cost the title's bytes
//!   when the submission lands.
//!
//! So first this count. What is told apart is what a remedy would have to deal with ([`Kind`]). A dispatch can be in more
//! than one.
//!
//! Not looked for, so that nothing found does not say "never": a dispatch *ahead* of such a copy finds the later bytes
//! where the copy is refreshed behind it, by a view in the list or by a later list of the submission. (Where a later
//! list does that, a dispatch behind the copy finds the right bytes and is counted all the same.)

use super::*;

/// What is declared to write the bytes ahead of the title's copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// Nothing in this submission.
    NoStore,
    /// A shader ahead of it in the list, by address or through a view.
    InList,
    /// A shader of an earlier list of the submission.
    Earlier,
    /// As one of the last two, but the copy is in an earlier list than the dispatch: the refresh at that list's first
    /// dispatch by address is left alone where the shader ahead can store.
    ListBefore,
}

/// Of the lists of a submission, by [`Kind`]: the dispatches that stand behind such a copy, the bytes copied, and the
/// shader of the first dispatch.
#[derive(Default)]
pub(crate) struct Found {
    pub(crate) dispatches: u64,
    pub(crate) bytes: u64,
    pub(crate) shader: Option<std::sync::Arc<str>>,
}

/// One submission in so many is looked at, of those that have such a copy and a dispatch. The count is to say whether
/// there are any and of what kind, and a frame has dozens of submissions: that must not show in its time.
pub(crate) const ONE_IN: u64 = 16;

/// The most copies and steps of a submission that is looked at. Without a limit 14,000 copies took 1.4 ms of the
/// submitting thread, and the title made as many a frame in one run. With these it is less than 0.1 ms.
pub(crate) const COPIES: usize = 500;
pub(crate) const STEPS: usize = 5000;
/// And the most stores and looks over the copies, and compares of these with those.
const TOUCHED: usize = 1000;
const COMPARES: usize = 4000;

/// What a list notes of it: next to nothing, for any list can have thousands of copies and dispatches.
#[derive(Default)]
pub(super) struct OnList {
    /// Its dispatches by address so far.
    dispatches: u32,
    /// What copies of the title's wrote: address, end, and the list's steps up to the copy. One more than [`COPIES`] at
    /// the most: the submission is not looked at then.
    written: Vec<(usize, usize, usize)>,
    /// The first dispatch, and each that has copies between it and the one before.
    marks: Vec<Mark>,
    /// Their shaders, one behind the other.
    shaders: String,
}

struct Mark {
    dispatch: u32,
    /// How many copies stand ahead of it.
    copies: usize,
    /// Where its shader begins and ends.
    shader: (usize, usize),
}

impl OnList {
    pub(super) fn reuse(&mut self) {
        self.dispatches = 0;
        self.written.reuse();
        self.marks.reuse();
        self.shaders.clear();
    }

    pub(super) fn wrote(&mut self, to: usize, len: usize, steps: usize) {
        if len != 0 && self.written.len() <= COPIES {
            self.written.push((to, to.saturating_add(len), steps));
        }
    }

    fn dispatched(&mut self, shader: &str) {
        self.dispatches += 1;
        let copies = self.written.len();
        // Even over the limit, keep the first mark behind a copy. Without
        // it Any::list could miss a whole submission instead of reporting
        // it as too long when its first dispatch preceded all the copies.
        if self
            .marks
            .last()
            .is_some_and(|m| m.copies == copies || copies > COPIES && m.copies != 0)
        {
            return;
        }
        let at = self.shaders.len();
        self.shaders.push_str(shader);
        self.marks.push(Mark {
            dispatch: self.dispatches,
            copies,
            shader: (at, self.shaders.len()),
        });
    }

    fn shader(&self, mark: usize) -> std::sync::Arc<str> {
        let (from, to) = self.marks[mark].shader;
        self.shaders[from..to].into()
    }
}

impl HostList {
    /// A dispatch of `shader`, which reaches title memory by address, is recorded.
    pub(crate) fn dispatched_by_address(&self, shader: &str) {
        self.deferred().title_copies.dispatched(shader);
    }
}

/// Whether a submission has anything to look at: told list by list, in order.
#[derive(Default)]
pub(super) struct Any {
    copies: usize,
    steps: usize,
    any: bool,
}

/// What came of a submission that has.
pub(crate) enum Look {
    /// It was not its turn.
    Passed,
    /// It has more than [`COPIES`] or [`STEPS`].
    TooLong,
    /// By [`Kind`], and whether all of it was looked at ([`TOUCHED`], [`COMPARES`]).
    Found([Found; 4], bool),
}

impl Any {
    pub(super) fn list(&mut self, on: &OnList, steps: usize) {
        self.any |= on.marks.last().is_some_and(|m| self.copies + m.copies != 0);
        self.copies += on.written.len();
        self.steps += steps;
    }

    /// Looks at the submission's `runs` if it is its turn, once it is planned what the card does in their order. `None`:
    /// there is nothing to look at.
    pub(super) fn look(&self, runs: &[&HostList]) -> Option<Look> {
        if !self.any {
            return None;
        }
        static SO_FAR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        if !turn(SO_FAR.fetch_add(1, Ordering::Relaxed)) {
            return Some(Look::Passed);
        }
        if self.copies > COPIES || self.steps > STEPS {
            return Some(Look::TooLong);
        }
        let (all, whole) = found(runs);
        Some(Look::Found(all, whole))
    }
}

/// Tests that look at every submission.
#[cfg(test)]
pub(crate) static EVERY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the `n`th is looked at: one of each [`ONE_IN`], and not always the same one, for the title's frames are made
/// alike.
fn turn(n: u64) -> bool {
    #[cfg(test)]
    if EVERY.load(Ordering::Relaxed) {
        return true;
    }
    (n / ONE_IN).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 32 & (ONE_IN - 1) == n % ONE_IN
}

/// Copies this near to each other count as one: the title copies many small pieces side by side.
const NEAR: usize = 4096;

/// `[from, to)` that copies of one list wrote between two dispatches by address.
struct Copied {
    list: usize,
    /// The first dispatch behind them, by its place in [`OnList::marks`], if there is one.
    mark: Option<usize>,
    from: usize,
    to: usize,
    /// Those that were copied: there may be gaps.
    bytes: usize,
    /// The list's steps up to the last of the copies.
    steps: usize,
}

/// A store or refresh of `[from, to)` of the host copy `copy`, the step `at` of `list`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Touched {
    copy: usize,
    list: usize,
    at: usize,
    from: usize,
    to: usize,
}

impl Touched {
    fn of(
        copy: &std::sync::Arc<crate::shadow::Shadow>,
        list: usize,
        at: usize,
        from: usize,
        len: usize,
    ) -> Self {
        Self {
            copy: std::sync::Arc::as_ptr(copy) as usize,
            list,
            at,
            from,
            to: from.saturating_add(len),
        }
    }

    fn over(&self, from: usize, to: usize) -> bool {
        self.from < to && self.to > from
    }
}

/// Those of `sorted` on `copy`.
fn on_copy(sorted: &[Touched], copy: usize) -> &[Touched] {
    let from = sorted.partition_point(|t| t.copy < copy);
    let of = &sorted[from..];
    &of[..of.partition_point(|t| t.copy == copy)]
}

/// The title's copies of `runs`, in order, those near to each other as one.
fn copied(runs: &[&HostList]) -> Vec<Copied> {
    let on_the_card = PLANNED.with(|p| !p.borrow().is_empty());
    let mut all: Vec<Copied> = Vec::with_capacity(COPIES);
    for (list, run) in runs.iter().enumerate() {
        let deferred = run.deferred();
        let on = &deferred.title_copies;
        let marks = on
            .marks
            .iter()
            .enumerate()
            .map(|(n, m)| (Some(n), m.copies));
        let mut seen = 0;
        for (mark, copies) in marks.chain([(None, on.written.len())]) {
            let first = all.len();
            for &(from, to, steps) in &on.written[seen..copies] {
                // Made on the card, ahead of the list, where flights store the source ([`copy_late`]).
                if on_the_card && deferred.copies.get(steps - 1).is_some_and(planned) {
                    continue;
                }
                let bytes = to - from;
                all.push(Copied {
                    list,
                    mark,
                    from,
                    to,
                    bytes,
                    steps,
                });
            }
            all[first..].sort_unstable_by_key(|c| c.from);
            seen = copies;
        }
    }
    // dedup_by passes the later one first.
    all.dedup_by(|next, last| {
        let one = (next.list, next.mark) == (last.list, last.mark)
            && next.from <= last.to.saturating_add(NEAR);
        if one {
            last.bytes += next.to.saturating_sub(next.from.max(last.to));
            last.to = last.to.max(next.to);
            last.steps = last.steps.max(next.steps);
        }
        one
    });
    all
}

/// Of a submission's `runs`: what [`Found`] says, by [`Kind`], and whether that is of all their copies.
fn found(runs: &[&HostList]) -> ([Found; 4], bool) {
    let copied = copied(runs);
    let mut over = Vec::new();
    join_ranges(&mut over, copied.iter().map(|c| (c.from, c.to)));
    // Over them: the stores, and what lists look over at their first dispatch by address. (Or a view of the whole host
    // copy came first: then that look asks for nothing more.)
    let (mut stores, mut looks) = (Vec::new(), Vec::new());
    for (n, list) in runs.iter().enumerate() {
        let deferred = list.deferred();
        let reads = deferred.title_copies.dispatches != 0;
        for (at, step) in deferred.copies.iter().enumerate() {
            let (to, copy, from, len) = match step {
                Step::GpuWrite(copy, from, len) => (&mut stores, copy, *from, *len),
                Step::Refresh(copy, from, len, ask)
                    if reads
                        && (ask.who() == crate::askwhy::Who::RtWhole
                            || copy.span() == (*from as u64, *len as u64)) =>
                {
                    (&mut looks, copy, *from, *len)
                }
                _ => continue,
            };
            if touches(&over, from, from.saturating_add(len)) {
                to.push(Touched::of(copy, n, at, from, len));
            }
        }
        if stores.len() + looks.len() > TOUCHED {
            return Default::default();
        }
    }
    stores.sort_unstable();
    // By address, and one of each range in a list.
    looks.sort_unstable_by_key(|l| (l.from, l.to, l.copy, l.list, l.at));
    looks.dedup_by_key(|l| (l.from, l.to, l.copy, l.list));
    // The furthest end of each and those ahead of it: where to stop looking back.
    let mut end = 0;
    let ends: Vec<usize> = looks
        .iter()
        .map(|l| {
            end = end.max(l.to);
            end
        })
        .collect();

    let mut all: [Found; 4] = Default::default();
    // By list the first mark of each kind, and whether it finds what an earlier list copied.
    let mut marks: Vec<([Option<usize>; 3], bool)> = vec![Default::default(); runs.len()];
    let mut open: Vec<Open> = Vec::new();
    let (mut compares, mut whole) = (COMPARES, true);
    'copies: for c in &copied {
        let mut before = 0;
        let ahead = looks.partition_point(|l| l.from < c.to);
        let back = looks[..ahead].iter().zip(&ends[..ahead]).rev();
        for (l, _) in back.take_while(|(_, end)| **end > c.from) {
            let (from, to) = (l.from.max(c.from), l.to.min(c.to));
            // (Nobody reads behind it in its own list.)
            if from >= to || l.list < c.list || l.list == c.list && c.mark.is_none() {
                continue;
            }
            let stores = on_copy(&stores, l.copy);
            let Some(left) = compares.checked_sub(1 + stores.len()) else {
                whole = false;
                break 'copies;
            };
            compares = left;
            // The first store behind them in their list, from which on a refresh leaves the bytes alone.
            let (mut earlier, mut in_list, mut until) = (false, false, usize::MAX);
            for s in stores
                .iter()
                .filter(|s| s.list <= c.list && s.over(from, to))
            {
                if s.list < c.list {
                    earlier = true;
                } else if s.at < c.steps {
                    in_list = true;
                } else {
                    until = until.min(s.at);
                }
            }
            if l.list > c.list {
                if in_list || earlier {
                    marks[l.list].1 = true;
                    before = before.max(c.bytes.min(to - from));
                }
                continue;
            }
            let Some(mark) = c.mark else { continue };
            let kind = match (in_list, earlier) {
                (true, _) => Kind::InList,
                (_, true) => Kind::Earlier,
                // The look brings the bytes, if it is behind them.
                _ if (c.steps..until).contains(&l.at) => continue,
                _ => {
                    let on = Touched { from, to, ..*l };
                    open.push(Open {
                        copied: c,
                        mark,
                        on,
                        until,
                    });
                    continue;
                }
            };
            all[kind as usize].bytes += c.bytes.min(to - from) as u64;
            first(&mut marks[c.list].0[kind as usize], mark);
        }
        all[Kind::ListBefore as usize].bytes += before as u64;
    }
    whole &= no_store(runs, &open, compares, |o| {
        all[Kind::NoStore as usize].bytes += o.copied.bytes.min(o.on.to - o.on.from) as u64;
        first(&mut marks[o.on.list].0[Kind::NoStore as usize], o.mark);
    });

    for (list, (first, before)) in runs.iter().zip(marks) {
        let deferred = list.deferred();
        let on = &deferred.title_copies;
        // The first and every one behind it.
        let first = first.into_iter().chain([before.then_some(0)]);
        for (found, mark) in all.iter_mut().zip(first) {
            if let Some(mark) = mark {
                found.dispatches += u64::from(on.dispatches - on.marks[mark].dispatch + 1);
                found.shader.get_or_insert_with(|| on.shader(mark));
            }
        }
    }
    (all, whole)
}

fn first(of: &mut Option<usize>, mark: usize) {
    *of = Some(of.map_or(mark, |m| m.min(mark)));
}

/// Copies no store is ahead of, whose bytes their list's look has not brought: the look was ahead of them.
struct Open<'a> {
    copied: &'a Copied,
    mark: usize,
    /// What of them is in the host copy, and the look.
    on: Touched,
    /// The first store behind them.
    until: usize,
}

/// Tells those of `open` to `note` that no refresh behind them brings, as that of a root view does. Whether all could be
/// looked at with `compares`.
fn no_store(
    runs: &[&HostList],
    open: &[Open],
    mut compares: usize,
    mut note: impl FnMut(&Open),
) -> bool {
    let mut on: Vec<(usize, usize)> = open.iter().map(|o| (o.on.list, o.on.copy)).collect();
    on.sort_unstable();
    on.dedup();
    let mut refreshes = Vec::new();
    for of in on.chunk_by(|a, b| a.0 == b.0) {
        let list = of[0].0;
        for (at, step) in runs[list].deferred().copies.iter().enumerate() {
            if let Step::Refresh(copy, from, len, _) | Step::Exact(copy, from, len, _) = step
                && of
                    .binary_search(&(list, std::sync::Arc::as_ptr(copy) as usize))
                    .is_ok()
            {
                refreshes.push(Touched::of(copy, list, at, *from, *len));
            }
        }
    }
    refreshes.sort_unstable();
    for o in open {
        let of = on_copy(&refreshes, o.on.copy);
        let Some(left) = compares.checked_sub(of.len()) else {
            return false;
        };
        compares = left;
        let behind = o.copied.steps..o.until;
        let mut brought = Vec::new();
        join_ranges(
            &mut brought,
            of.iter()
                .filter(|r| {
                    r.list == o.on.list && behind.contains(&r.at) && r.over(o.on.from, o.on.to)
                })
                .map(|r| (r.from, r.to)),
        );
        if !brought.iter().any(|r| r.0 <= o.on.from && o.on.to <= r.1) {
            note(o);
        }
    }
    true
}

/// A recording that takes over what another one used has noted nothing.
#[test]
fn a_list_used_again_has_noted_nothing() {
    let mut on = OnList::default();
    on.dispatched("x");
    on.wrote(0x1000, 0x40, 1);
    on.dispatched("y");
    assert_eq!((on.marks.len(), &*on.shader(1)), (2, "y"));
    on.reuse();
    assert_eq!(
        (
            on.dispatches,
            on.written.len(),
            on.marks.len(),
            on.shaders.len()
        ),
        (0, 0, 0, 0)
    );
}

/// However much a list records, what it notes has an end.
#[test]
fn a_list_notes_no_more_than_is_looked_at() {
    let mut on = OnList::default();
    for n in 1..=3 * COPIES {
        on.wrote(0x1000 * n, 0x40, n);
        on.dispatched("0123456789abcdef");
    }
    assert_eq!(
        (on.dispatches as usize, on.written.len(), on.marks.len()),
        (3 * COPIES, COPIES + 1, COPIES)
    );
}

/// One of each sixteen, and each place among them comes up.
#[test]
fn one_submission_in_sixteen_is_looked_at() {
    let looked: Vec<u64> = (0..ONE_IN * 1000).filter(|n| turn(*n)).collect();
    assert!(
        looked
            .iter()
            .enumerate()
            .all(|(n, at)| at / ONE_IN == n as u64)
            && looked.len() == 1000
    );
    for place in 0..ONE_IN {
        let often = looked.iter().filter(|at| *at % ONE_IN == place).count();
        assert!((30..100).contains(&often), "{place}: {often}");
    }
}
