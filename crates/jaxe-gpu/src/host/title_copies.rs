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

/// Stretches kept of one list. (A list with more is one to look at anyway; the others are counted as not looked at.)
const MOST: usize = 256;

/// What a list notes of it.
#[derive(Default)]
pub(super) struct OnList {
    /// Its dispatches by address so far.
    dispatches: u32,
    /// The first one's shader. (Its memory stays for the next recording.)
    first: String,
    /// What copies of the title's wrote: address, end, and the list's steps up to the copy.
    written: Vec<(usize, usize, usize)>,
    /// How many of them stand ahead of the last dispatch by address.
    seen: usize,
    behind: Vec<Behind>,
    left_out: u32,
}

/// Bytes `[from, to)` of a host copy that the title's copies wrote ahead of a dispatch by address.
struct Behind {
    /// The host copy (its pointer; the list holds it).
    copy: usize,
    from: usize,
    to: usize,
    /// Those that were copied: there may be gaps.
    bytes: usize,
    /// The list's steps up to the last of the copies.
    steps: usize,
    /// The first dispatch behind them, by its number in the list, and its shader.
    dispatch: u32,
    shader: std::sync::Arc<str>,
}

impl OnList {
    pub(super) fn reuse(&mut self) {
        self.dispatches = 0;
        self.left_out = 0;
        self.seen = 0;
        self.written.reuse();
        self.behind.reuse();
    }

    pub(super) fn wrote(&mut self, to: usize, len: usize, steps: usize) {
        if len != 0 {
            self.written.push((to, to.saturating_add(len), steps));
        }
    }
}

/// Whether a submission has anything for [`found`] to look at: asked list by list, in order.
#[derive(Default)]
pub(super) struct Any {
    copied: bool,
    pub(super) any: bool,
}

impl Any {
    pub(super) fn list(&mut self, on: &OnList) {
        self.any |= !on.behind.is_empty() || self.copied && on.dispatches != 0;
        self.copied |= !on.written.is_empty();
    }
}

/// Copies this near to each other count as one stretch: the title copies many small pieces side by side.
const NEAR: usize = 4096;

/// `[from, to)` that copies wrote, how many bytes of it, and the steps up to the last of them.
pub(crate) struct Stretch {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) bytes: usize,
    pub(crate) steps: usize,
}

fn stretches(mut written: Vec<(usize, usize, usize)>) -> Vec<Stretch> {
    written.sort_unstable();
    let mut out: Vec<Stretch> = Vec::new();
    for (from, to, steps) in written {
        match out.last_mut() {
            Some(last) if from <= last.to.saturating_add(NEAR) => {
                last.bytes += to.saturating_sub(from.max(last.to));
                last.to = last.to.max(to);
                last.steps = last.steps.max(steps);
            }
            _ => out.push(Stretch {
                from,
                to,
                bytes: to - from,
                steps,
            }),
        }
    }
    out
}

impl HostList {
    /// A dispatch by address, of `shader`, is recorded: what copies of the title's in this list wrote since the last one.
    pub(crate) fn dispatched_by_address(&self, shader: &str) -> Vec<Stretch> {
        let mut deferred = self.deferred();
        let on = &mut deferred.title_copies;
        on.dispatches += 1;
        if on.dispatches == 1 {
            on.first.clear();
            on.first.push_str(shader);
        }
        if on.seen == on.written.len() {
            return Vec::new();
        }
        let since = on.written[on.seen..].to_vec();
        on.seen = on.written.len();
        stretches(since)
    }

    /// That dispatch, of `shader`, reaches `[from, to)` of `copy`, part of the stretch `of`.
    pub(crate) fn behind_title_copy(
        &self,
        copy: &std::sync::Arc<crate::shadow::Shadow>,
        [from, to]: [usize; 2],
        of: &Stretch,
        shader: &std::sync::Arc<str>,
    ) {
        let mut deferred = self.deferred();
        let on = &mut deferred.title_copies;
        if on.behind.len() >= MOST {
            on.left_out += 1;
            return;
        }
        on.behind.push(Behind {
            copy: std::sync::Arc::as_ptr(copy) as usize,
            from,
            to,
            bytes: of.bytes.min(to - from),
            steps: of.steps,
            dispatch: on.dispatches,
            shader: shader.clone(),
        });
    }
}

/// What a step does to a host copy.
#[derive(Clone, Copy, PartialEq)]
enum Does {
    Store,
    Refresh,
}

/// The stores and refreshes of `list` on the host copies `keys`: the step's number, the copy, address and end.
fn steps_on(list: &HostList, keys: &FastSet<usize>) -> Vec<(usize, usize, Does, usize, usize)> {
    let deferred = list.deferred();
    let of = |(n, step): (usize, &Step)| {
        let (copy, at, len, does) = match step {
            Step::GpuWrite(copy, at, len) => (copy, *at, *len, Does::Store),
            Step::Refresh(copy, at, len, _) | Step::Exact(copy, at, len, _) => {
                (copy, *at, *len, Does::Refresh)
            }
            _ => return None,
        };
        let key = std::sync::Arc::as_ptr(copy) as usize;
        keys.contains(&key)
            .then_some((n, key, does, at, at.saturating_add(len)))
    };
    deferred.copies.iter().enumerate().filter_map(of).collect()
}

/// Of a submission's `runs`, once it is planned what the card does in their order: what [`Found`] says, by [`Kind`], and
/// how many stretches were not looked at.
pub(super) fn found(runs: &[&HostList]) -> ([Found; 4], u64) {
    let (mut all, left_out) = found_in_lists(runs);
    let (before, more) = found_across(runs);
    all[Kind::ListBefore as usize] = before;
    (all, left_out + more)
}

/// The step a stretch of copies ends with is made on the card, ahead of the list, where flights store the source
/// ([`copy_late`]).
fn on_the_card(deferred: &Deferred, steps: usize) -> bool {
    steps
        .checked_sub(1)
        .and_then(|n| deferred.copies.get(n))
        .is_some_and(planned)
}

/// [`Kind::ListBefore`], and the stretches not looked at. From the few stretches the copies make to the steps over them,
/// for a submission can have thousands of steps.
fn found_across(runs: &[&HostList]) -> (Found, u64) {
    let mut found = Found::default();
    let dispatches = |list: &&HostList| list.deferred().title_copies.dispatches;
    let Some(last) = runs.iter().rposition(|list| dispatches(list) != 0) else {
        return (found, 0);
    };
    let mut copied: Vec<(usize, Stretch)> = Vec::new();
    for (n, list) in runs[..last].iter().enumerate() {
        let deferred = list.deferred();
        for of in stretches(deferred.title_copies.written.clone()) {
            if !on_the_card(&deferred, of.steps) {
                copied.push((n, of));
            }
        }
    }
    let mut over = Vec::new();
    join_ranges(&mut over, copied.iter().map(|(_, of)| (of.from, of.to)));
    // The host copy, address and end; then the list, and the step of a store.
    let mut stores: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
    let mut reached: Vec<(usize, usize, usize, usize)> = Vec::new();
    for (n, list) in runs[..=last].iter().enumerate() {
        let deferred = list.deferred();
        let reads = n != 0 && deferred.title_copies.dispatches != 0;
        for (at, step) in deferred.copies.iter().enumerate() {
            match step {
                Step::GpuWrite(copy, from, len) if n != last => {
                    let to = from.saturating_add(*len);
                    if touches(&over, *from, to) {
                        stores.push((std::sync::Arc::as_ptr(copy) as usize, *from, to, n, at));
                    }
                }
                // The look at the list's first dispatch by address, or a view of the whole copy that came first: then the
                // look asks nothing more.
                Step::Refresh(copy, from, len, ask)
                    if reads
                        && (ask.who() == crate::askwhy::Who::RtWhole
                            || copy.span() == (*from as u64, *len as u64)) =>
                {
                    let to = from.saturating_add(*len);
                    if touches(&over, *from, to) {
                        reached.push((std::sync::Arc::as_ptr(copy) as usize, *from, to, n));
                    }
                }
                _ => {}
            }
        }
    }
    // Of the stores of one range the first is enough: lists declare the same ones again and again.
    stores.sort_unstable();
    stores.dedup_by_key(|s| (s.0, s.1, s.2));
    reached.sort_unstable();
    reached.dedup();
    if stores.is_empty() || reached.is_empty() {
        return (found, 0);
    }
    let mut stored = Vec::new();
    join_ranges(&mut stored, stores.iter().map(|s| (s.1, s.2)));
    copied.retain(|(_, of)| touches(&stored, of.from, of.to));
    let left_out = copied.len().saturating_sub(MOST) as u64;
    let mut finds = vec![false; runs.len()];
    for (n, of) in copied.iter().take(MOST) {
        let mut bytes = 0;
        for &(key, from, to, list, step) in &stores {
            let (from, to) = (from.max(of.from), to.min(of.to));
            if from >= to || (list, step) >= (*n, of.steps) {
                continue;
            }
            let of_copy = reached.partition_point(|r| r.0 < key);
            for r in reached[of_copy..].iter().take_while(|r| r.0 == key) {
                if r.3 > *n && r.1 < to && r.2 > from {
                    finds[r.3] = true;
                    bytes = bytes.max(of.bytes.min(r.2.min(of.to) - r.1.max(of.from)));
                }
            }
        }
        found.bytes += bytes as u64;
    }
    for (list, _) in runs.iter().zip(finds).filter(|(_, finds)| *finds) {
        let deferred = list.deferred();
        let on = &deferred.title_copies;
        found.dispatches += u64::from(on.dispatches);
        found.shader.get_or_insert_with(|| on.first.as_str().into());
    }
    (found, left_out)
}

/// The kinds of a copy and a dispatch in one list.
fn found_in_lists(runs: &[&HostList]) -> ([Found; 4], u64) {
    let mut keys = FastSet::default();
    for list in runs {
        keys.extend(list.deferred().title_copies.behind.iter().map(|b| b.copy));
    }
    let mut all: [Found; 4] = Default::default();
    let mut left_out = 0;
    if keys.is_empty() {
        return (all, 0);
    }
    // What the lists so far store.
    let mut earlier: FastMap<usize, Vec<(usize, usize)>> = FastMap::default();
    for list in runs {
        let steps = steps_on(list, &keys);
        {
            let deferred = list.deferred();
            let on = &deferred.title_copies;
            left_out += u64::from(on.left_out);
            let mut first: [Option<&Behind>; 4] = [None; 4];
            for b in &on.behind {
                if on_the_card(&deferred, b.steps) {
                    continue;
                }
                let Some(kind) =
                    kind_of(b, &steps, earlier.get(&b.copy).map_or(&[], Vec::as_slice))
                else {
                    continue;
                };
                all[kind as usize].bytes += b.bytes as u64;
                let first = &mut first[kind as usize];
                if first.is_none_or(|f| b.dispatch < f.dispatch) {
                    *first = Some(b);
                }
            }
            for (found, first) in all.iter_mut().zip(first) {
                if let Some(b) = first {
                    // It and every one behind it.
                    found.dispatches += u64::from(on.dispatches - b.dispatch + 1);
                    found.shader.get_or_insert_with(|| b.shader.clone());
                }
            }
        }
        for (_, key, does, from, to) in steps {
            if does == Does::Store {
                earlier.entry(key).or_default().push((from, to));
            }
        }
        for ranges in earlier.values_mut() {
            join_ranges(ranges, []);
        }
    }
    (all, left_out)
}

/// `None`: a refresh behind the copies has brought the bytes, as those of a root view or of a list's first dispatch by
/// address do. None helps where something is declared to store there: it leaves the bytes alone.
fn kind_of(
    b: &Behind,
    steps: &[(usize, usize, Does, usize, usize)],
    earlier: &[(usize, usize)],
) -> Option<Kind> {
    let mine = || {
        steps
            .iter()
            .filter(|s| s.1 == b.copy && s.3 < b.to && s.4 > b.from)
    };
    if mine().any(|s| s.2 == Does::Store && s.0 < b.steps) {
        return Some(Kind::InList);
    }
    if touches(earlier, b.from, b.to) {
        return Some(Kind::Earlier);
    }
    let behind = mine()
        .filter(|s| s.0 >= b.steps)
        .take_while(|s| s.2 == Does::Refresh);
    let mut brought = Vec::new();
    join_ranges(&mut brought, behind.map(|s| (s.3, s.4)));
    (!brought.iter().any(|r| r.0 <= b.from && b.to <= r.1)).then_some(Kind::NoStore)
}

/// A recording that takes over what another one used has noted nothing.
#[test]
fn a_list_used_again_has_noted_nothing() {
    let mut on = OnList {
        dispatches: 3,
        first: "x".into(),
        left_out: 1,
        seen: 2,
        ..Default::default()
    };
    on.wrote(0x1000, 0x40, 1);
    on.wrote(0x2000, 0x40, 2);
    on.reuse();
    let counts = [on.dispatches as usize, on.left_out as usize, on.seen];
    assert_eq!((counts, on.written.len(), on.behind.len()), ([0; 3], 0, 0));
}
