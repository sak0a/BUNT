//! `JAXE_ARGUMENT_ORDER=count`, in every build: which indirect calls read counts that a compute
//! program wrote before them with no barrier between. Off unless asked for, and only a count:
//! nothing is ordered, left out or moved by it.
//!
//! The card's command reader fetches the counts of an indirect call from memory, on some Radeons
//! past the caches of its shaders. So the title has to say that it reads them: a barrier from
//! compute's unordered access to indirect arguments. Where it has none, because its console did
//! without, the call may run with what the memory held before. Distant windows are one such case
//! (`super::window_order`). This finds the others.
//!
//! Each compute program's buffers for unordered access are noted as they are bound, by list, and
//! each dispatch. A barrier that names both accesses ends the wait for all before it, and so does
//! the title's full wait. At an indirect call the programs that may have written where its counts
//! lie, and still wait, are its writers. Said once for each writer and reader, with the sums at the
//! end of the run.
//!
//! **What it does not see.** A writer in an earlier list. A buffer a program picks from the heap by
//! a number of its own: a call behind such a dispatch is only counted, as one with no known writer.
//! And "may have written" is the whole view, not the words the program stored to.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use crate::barriers::{
    ACCESS_COMMON, ACCESS_INDIRECT_ARGUMENT, ACCESS_UNORDERED_ACCESS, Global, SYNC_ALL, SYNC_ALL_SHADING,
    SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT,
};
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// Pairs told one by one.
const TOLD: usize = 64;
/// Ranges kept for a list.
const RANGES: usize = 4096;

fn asked(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "count")
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked(std::env::var("JAXE_ARGUMENT_ORDER").ok().as_deref());
        if on {
            tracing::info!("argument order: indirect calls with no barrier behind the writer of their counts are counted (JAXE_ARGUMENT_ORDER)");
        }
        on
    })
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What lies between a dispatch and what comes after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Between {
    Nothing,
    /// A barrier from compute to indirect calls that does not name the two accesses.
    Unnamed,
}

/// The title's addresses `[from, to)`.
type Range = (u64, u64);

/// What a list knows. One thread at a time records a list.
#[derive(Default)]
pub(crate) struct OnList(Mutex<Seen>);

#[derive(Default)]
struct Seen {
    /// Where programs may have written in this list.
    written: Vec<(u64, Range)>,
    /// The programs dispatched whose writes no barrier has shown.
    waiting: Vec<(u64, Between)>,
}

impl Seen {
    fn writes(&mut self, program: u64, range: Range) {
        if range.0 < range.1 && self.written.len() < RANGES && !self.written.contains(&(program, range)) {
            self.written.push((program, range));
        }
    }

    fn dispatched(&mut self, program: u64) {
        self.waiting.retain(|w| w.0 != program);
        self.waiting.push((program, Between::Nothing));
    }

    fn barriers(&mut self, globals: &[Global]) {
        for g in globals {
            match shows(g) {
                Some(true) => self.waiting.clear(),
                Some(false) => self.waiting.iter_mut().for_each(|w| w.1 = Between::Unnamed),
                None => {}
            }
        }
    }

    /// The writers of `range` that wait; or, if none is known, whether any dispatch does.
    fn writers(&self, range: Range) -> Result<Vec<(u64, Between)>, bool> {
        let meets = |of: &Range| of.0 < range.1 && range.0 < of.1;
        let writes = |program: u64| self.written.iter().any(|(p, of)| *p == program && meets(of));
        let found: Vec<_> = self.waiting.iter().copied().filter(|w| writes(w.0)).collect();
        if found.is_empty() { Err(self.waiting.iter().any(|w| w.1 == Between::Nothing)) } else { Ok(found) }
    }
}

/// Whether `g` shows what compute wrote to indirect calls: `Some(false)` where it has them wait and
/// does not say for what.
fn shows(g: &Global) -> Option<bool> {
    let [before, after] = g.sync;
    if before & (SYNC_ALL | SYNC_ALL_SHADING | SYNC_COMPUTE_SHADING) == 0 || after & (SYNC_ALL | SYNC_EXECUTE_INDIRECT) == 0 {
        return None;
    }
    let named = g.access[0] & ACCESS_UNORDERED_ACCESS != 0 && g.access[1] & ACCESS_INDIRECT_ARGUMENT != 0;
    let full = g.sync == [SYNC_ALL; 2] && g.access == [ACCESS_COMMON; 2];
    Some(named || full)
}

thread_local! {
    /// The compute program whose buffers are being bound on this thread, and 0 for none.
    static BINDS: Cell<u64> = const { Cell::new(0) };
}

fn number(hash: &str) -> u64 {
    u64::from_str_radix(hash, 16).unwrap_or(u64::MAX)
}

/// The buffers of `p`'s program are bound next, those of a compute pipeline that stores to some.
pub(super) fn binds(p: &HostPipeline) {
    if on() {
        let program = p.stages.first().filter(|s| p.compute && s.translated().stores);
        BINDS.set(program.map_or(0, |s| number(&s.shader.hash)));
    }
}

/// The program being bound may write `len` bytes from the title's `address` on.
pub(super) fn may_write(list: &HostList, address: u64, len: u64) {
    if on() && BINDS.get() != 0 {
        lock(&list.argument_order.0).writes(BINDS.get(), (address, address.saturating_add(len)));
    }
}

/// A dispatch of `p` was recorded in `list`.
pub(super) fn after_dispatch(list: &HostList, p: &HostPipeline) {
    if on()
        && let Some(stage) = p.stages.first()
        && stage.translated().stores
    {
        lock(&list.argument_order.0).dispatched(number(&stage.shader.hash));
    }
}

/// Barriers were recorded in `list`, `globals` among them.
#[inline(always)]
pub(crate) fn barriers(list: &HostList, globals: &[Global]) {
    if on() {
        lock(&list.argument_order.0).barriers(globals);
    }
}

/// `list` was opened.
pub(crate) fn reset(list: &HostList) {
    if on() {
        *lock(&list.argument_order.0) = Seen::default();
    }
}

static PAIRS: Mutex<BTreeMap<(u64, Box<str>, Between), u64>> = Mutex::new(BTreeMap::new());
/// Indirect calls; those behind a dispatch and no barrier, with no writer known.
static CALLS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// An indirect call of `kind` with `p` comes next in `list`, which reads its counts at `reads`.
pub(super) fn before_indirect(list: &HostList, kind: u32, p: &HostPipeline, reads: [Option<Range>; 2]) {
    if !on() {
        return;
    }
    CALLS[0].fetch_add(1, Relaxed);
    let seen = lock(&list.argument_order.0);
    let mut unknown = false;
    for range in reads.into_iter().flatten() {
        match seen.writers(range) {
            Ok(writers) => writers.into_iter().for_each(|(writer, between)| note(kind, writer, &p.name, between)),
            Err(behind) => unknown |= behind,
        }
    }
    CALLS[1].fetch_add(u64::from(unknown), Relaxed);
}

fn note(kind: u32, writer: u64, reader: &str, between: Between) {
    let mut pairs = lock(&PAIRS);
    let known = pairs.len();
    let times = pairs.entry((writer, reader.into(), between)).or_insert(0);
    *times += 1;
    if *times == 1 && known < TOLD {
        tracing::info!("argument order: {}", line(kind, writer, reader, between));
    }
}

fn line(kind: u32, writer: u64, reader: &str, between: Between) -> String {
    let kind = match kind {
        0 => "draw",
        1 => "indexed draw",
        2 => "dispatch",
        _ => "mesh dispatch",
    };
    let between = match between {
        Between::Nothing => "no barrier",
        Between::Unnamed => "a barrier that names no such access",
    };
    format!("the indirect {kind} of {reader} reads counts that {writer:016x} may have written, with {between} between")
}

/// At the end of a run, which the loss of the card is too.
pub(crate) fn say_at_the_end() {
    if !on() {
        return;
    }
    let pairs = lock(&PAIRS);
    let of = |between| pairs.iter().filter(|(k, _)| k.2 == between).fold((0, 0), |(n, sum), (_, times)| (n + 1, sum + times));
    let ((bare, bare_calls), (unnamed, unnamed_calls)) = (of(Between::Nothing), of(Between::Unnamed));
    tracing::info!(
        "argument order, by the end of the run: {} indirect calls; {bare_calls} by {bare} pairs with no barrier behind \
         the writer of their counts, {unnamed_calls} by {unnamed} pairs with one that names no such access; {} behind \
         a dispatch and no barrier, whose writer is not known",
        CALLS[0].load(Relaxed),
        CALLS[1].load(Relaxed),
    );
    let mut most: Vec<_> = pairs.iter().collect();
    most.sort_by_key(|(key, times)| (key.2, std::cmp::Reverse(**times)));
    for ((writer, reader, between), times) in most.into_iter().take(TOLD) {
        tracing::info!("argument order: {times} times {writer:016x} then {reader}, {between:?} between");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barriers::{ACCESS_SHADER_RESOURCE, SYNC_COPY, window_order};

    const FULL: Global = Global { sync: [SYNC_ALL; 2], access: [ACCESS_COMMON; 2] };

    #[test]
    fn a_call_is_told_of_the_programs_that_wrote_its_counts_and_no_others() {
        let mut list = Seen::default();
        list.writes(1, (100, 200));
        list.writes(2, (200, 300));
        assert_eq!(list.writers((190, 210)), Err(false), "nothing is dispatched");
        list.dispatched(1);
        assert_eq!(list.writers((190, 210)), Ok(vec![(1, Between::Nothing)]));
        assert_eq!(list.writers((200, 210)), Err(true), "only what ran can have written");
        list.dispatched(2);
        assert_eq!(list.writers((190, 210)).unwrap().len(), 2);
        assert_eq!(list.writers((300, 316)), Err(true));
    }

    #[test]
    fn a_barrier_that_names_the_counts_ends_the_wait_and_others_do_not() {
        let after = |g: Global| {
            let mut list = Seen::default();
            list.writes(1, (0, 64));
            list.dispatched(1);
            list.barriers(&[g]);
            list.writers((0, 16))
        };
        assert_eq!(after(window_order()), Err(false));
        assert_eq!(after(FULL), Err(false));
        let unnamed = Ok(vec![(1, Between::Unnamed)]);
        assert_eq!(after(Global { sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT], ..FULL }), unnamed);
        assert_eq!(after(Global { access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE], ..FULL }), unnamed);
        let bare = Ok(vec![(1, Between::Nothing)]);
        assert_eq!(after(Global { sync: [SYNC_COPY, SYNC_ALL], ..FULL }), bare);
        assert_eq!(after(Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] }), bare);
        // Dispatched again, it waits again.
        let mut list = Seen::default();
        list.writes(1, (0, 64));
        list.dispatched(1);
        list.barriers(&[window_order()]);
        list.dispatched(1);
        assert_eq!(list.writers((0, 16)), bare);
    }

    #[test]
    fn nothing_is_noted_unless_asked_for() {
        assert!(asked(Some(" count ")));
        for value in [None, Some(""), Some("0"), Some("1")] {
            assert!(!asked(value), "{value:?}");
        }
        assert!(!on(), "off in a run that does not ask");
        assert_eq!(
            line(0, 0xa1f6_cdf8_8749_60a9, "window", Between::Nothing),
            "the indirect draw of window reads counts that a1f6cdf8874960a9 may have written, with no barrier between"
        );
    }
}
