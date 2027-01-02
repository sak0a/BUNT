//! No indirect call reads its record ahead of what compute wrote there (`JAXE_QUEUE_WRITEBACK`).
//!
//! An RX 9000's command reader fetches the record of an indirect call past the card's second cache:
//! "on gfx12 [...] CP is connected to mall directly (not through GL2)" (AMD, PAL, gfx12Barrier.cpp,
//! MIT; Mesa's `cp_sdma_ge_use_system_memory_scope`, MIT, is the same). What a compute program
//! wrote stands in that cache. It is in memory only once a barrier to indirect arguments, or the end
//! of a submission, has written the cache back. Where the title has no such barrier the call runs
//! by what the memory held before: last frame's number in play, anything after a load. An RX 5000,
//! 6000 or 7000 reads through the cache, as the title's console does, and there only the order is
//! left to chance. (An RX 400 or 500 does not either, by Mesa. It is not on for those.)
//!
//! So each list knows whether compute that stores to buffers ran in it since the last barrier that has an indirect call
//! wait for compute's writes. If it did, the next indirect call gets one ahead of it, and so does the
//! first one of a list, as an earlier list may have ended so. Calls behind it have none of ours
//! until compute runs again. The title's own barriers count, so where it says all there is to say
//! only the first call of a list is given one.
//!
//! What it does not do: order a writer on the other queue (its submission ends with the cache
//! written back, and the title's fence has the reader wait), nor the writes of copies and pixel
//! programs, nor index buffers, which an RX 9000 fetches past the cache too.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use crate::barriers::{
    ACCESS_COMMON, ACCESS_UNORDERED_ACCESS, Global, SYNC_ALL, SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING,
};
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// The lines that name a call and the program before it.
const NAMED: usize = 32;

/// Whether it is for this card: for an RX 9000 unless told otherwise, for any with 1.
fn asked(value: Option<&str>, rdna4: impl FnOnce() -> bool) -> bool {
    match value.map(str::trim) {
        Some("0" | "off") => false,
        Some("1" | "on") => true,
        _ => rdna4(),
    }
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("JAXE_QUEUE_WRITEBACK").ok();
        let on = asked(value.as_deref(), || crate::host::host().is_some_and(crate::host::Host::is_rdna4));
        tracing::info!(on, "indirect calls: a barrier where the title has none behind compute (JAXE_QUEUE_WRITEBACK)");
        on
    })
}

/// What lies between compute and the next indirect call of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// The list has begun: an earlier one may have written.
    NotKnown = 0,
    /// Compute ran and no barrier followed.
    No,
    Yes,
}

/// One thread at a time records a list.
#[derive(Default)]
pub(crate) struct OnList {
    shown: AtomicU8,
    /// The program of the last dispatch.
    last: AtomicU64,
}

impl OnList {
    pub(crate) fn reset(&self) {
        self.shown.store(Shown::NotKnown as u8, Relaxed);
    }

    fn ran(&self, program: u64) {
        self.shown.store(Shown::No as u8, Relaxed);
        self.last.store(program, Relaxed);
    }

    /// Barriers went into the list, `globals` among them.
    #[inline(always)]
    pub(crate) fn barriers(&self, globals: &[Global]) {
        if self.shown.load(Relaxed) != Shown::Yes as u8 && globals.iter().any(shows) {
            self.shown.store(Shown::Yes as u8, Relaxed);
        }
    }

    /// What an indirect call that comes next finds, whose barrier comes now where it needs one.
    #[inline(always)]
    fn take(&self) -> Shown {
        match self.shown.load(Relaxed) {
            n if n == Shown::Yes as u8 => Shown::Yes,
            n => {
                self.shown.store(Shown::Yes as u8, Relaxed);
                if n == Shown::No as u8 { Shown::No } else { Shown::NotKnown }
            }
        }
    }
}

/// Whether `g` has indirect calls wait for what compute wrote, and shows it to them: it names both
/// accesses, or any for the one it does not.
fn shows(g: &Global) -> bool {
    g.sync[0] & (SYNC_ALL | SYNC_ALL_SHADING | SYNC_COMPUTE_SHADING) != 0
        && (g.access[0] == ACCESS_COMMON || g.access[0] & ACCESS_UNORDERED_ACCESS != 0)
        && g.orders_indirect()
}

fn number(p: &HostPipeline) -> u64 {
    p.stages.first().and_then(|s| u64::from_str_radix(&s.shader.hash, 16).ok()).unwrap_or(u64::MAX)
}

/// A dispatch of `p` was recorded in `list`. One that stores to no buffer writes no record: the
/// light's gathers, dozens of indirect dispatches in a row that write textures, go on side by side.
#[inline(always)]
pub(super) fn after_dispatch(list: &HostList, p: &HostPipeline) {
    if on()
        && let Some(stage) = p.stages.first()
        && let t = stage.translated()
        && (t.stores || t.stores_by_address)
    {
        list.argument_wait.ran(number(p));
    }
}

/// Indirect calls by what they found ([`Shown`]).
static CALLS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// An indirect call of `kind` with `p` comes next in `list`, and nothing of it is recorded.
#[inline(always)]
pub(super) fn before_indirect(list: &HostList, kind: u32, p: &HostPipeline) {
    if !on() {
        return;
    }
    let found = list.argument_wait.take();
    CALLS[found as usize].fetch_add(1, Relaxed);
    if found != Shown::Yes {
        crate::barriers::argument_wait(list);
    }
    if found == Shown::No {
        name(list.argument_wait.last.load(Relaxed), kind, number(p));
    }
}

#[cold]
fn name(writer: u64, kind: u32, reader: u64) {
    static SEEN: Mutex<BTreeSet<(u64, u64)>> = Mutex::new(BTreeSet::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if seen.len() < NAMED && seen.insert((writer, reader)) {
        let kind = match kind {
            0 | 1 => "draw",
            2 => "dispatch",
            _ => "mesh dispatch",
        };
        tracing::info!("indirect calls: the {kind} of {reader:016x} comes behind compute, {writer:016x} last, with no barrier of the title's to its counts");
    }
}

/// At the end of a run, which the loss of the card is too.
pub(crate) fn say_at_the_end() {
    let [first, behind, shown] = CALLS.each_ref().map(|n| n.load(Relaxed));
    if first + behind + shown != 0 {
        tracing::info!(
            calls = first + behind + shown,
            waits_behind_compute = behind,
            waits_first_of_a_list = first,
            "indirect calls, by the end of the run"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barriers::{ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, FULL, SYNC_COPY, SYNC_EXECUTE_INDIRECT};

    const TITLES: Global = Global {
        sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
        access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
    };

    #[test]
    fn it_is_on_for_the_cards_that_read_past_the_cache_and_as_told_for_any() {
        for rdna4 in [false, true] {
            for value in [None, Some(""), Some("auto")] {
                assert_eq!(asked(value, || rdna4), rdna4, "{value:?}");
            }
            assert!(!asked(Some(" 0 "), || rdna4) && asked(Some("1"), || rdna4));
        }
    }

    #[test]
    fn only_a_barrier_from_compute_to_indirect_calls_is_enough() {
        assert!(shows(&TITLES) && shows(&FULL));
        assert!(shows(&Global { sync: [SYNC_ALL; 2], access: [ACCESS_UNORDERED_ACCESS, ACCESS_COMMON] }));
        for g in [
            Global { sync: [SYNC_COPY, SYNC_EXECUTE_INDIRECT], ..TITLES },
            Global { sync: [SYNC_COMPUTE_SHADING; 2], ..TITLES },
            Global { access: [ACCESS_UNORDERED_ACCESS, ACCESS_SHADER_RESOURCE], ..TITLES },
            Global { access: [ACCESS_SHADER_RESOURCE, ACCESS_INDIRECT_ARGUMENT], ..TITLES },
        ] {
            assert!(!shows(&g), "{g:?}");
        }
    }

    /// What a list records.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Command {
        Compute,
        Call,
        /// The title's.
        Barrier(Global),
        /// The next list begins.
        List,
    }

    /// Whether some call reads ahead of compute before it, in this list or an earlier one, and the barriers put in.
    fn run(commands: &[Command], ours: bool) -> (bool, usize) {
        let (order, mut early, mut waits, mut written) = (OnList::default(), false, 0, false);
        for &c in commands {
            match c {
                Command::Compute => {
                    written = true;
                    order.ran(1);
                }
                Command::Barrier(g) => {
                    written &= !shows(&g);
                    order.barriers(&[g]);
                }
                Command::List => order.reset(),
                Command::Call => {
                    if ours && order.take() != Shown::Yes {
                        written = false;
                        waits += 1;
                    }
                    early |= written;
                }
            }
        }
        (early, waits)
    }

    #[test]
    fn no_call_reads_ahead_of_compute_in_any_order_of_these() {
        use Command::*;
        let all = [Compute, Call, Barrier(TITLES), Barrier(Global { sync: [SYNC_COMPUTE_SHADING; 2], ..TITLES }), List];
        let mut were_early = 0;
        for len in 1..=6 {
            for mut n in 0..all.len().pow(len) {
                let commands: Vec<_> = (0..len)
                    .map(|_| {
                        let c = all[n % all.len()];
                        n /= all.len();
                        c
                    })
                    .collect();
                were_early += usize::from(run(&commands, false).0);
                assert!(!run(&commands, true).0, "{commands:?}");
            }
        }
        assert!(were_early > 1_000, "as it was: {were_early}");
        // One for a run of calls, and none where the title has its own.
        assert_eq!(run(&[Compute, Compute, Call, Call, Call], true).1, 1);
        assert_eq!(run(&[Compute, Barrier(TITLES), Call, Call], true).1, 0);
        assert_eq!(run(&[Call, Call, List, Call], true).1, 2, "the first of each list");
        assert_eq!(run(&[Compute, Call, Compute, Call], true).1, 2);
    }

    /// The list tells it of the title's barriers, and the barrier it puts in is this one.
    #[test]
    fn a_list_has_the_barrier_in_it() {
        if crate::host::test_card::apart() {
            return;
        }
        let list = crate::host::stand_in::install().new_list().unwrap();
        let globals = || crate::host::stand_in::globals(windows::core::Interface::as_raw(&list.list) as usize);
        let found = || list.argument_wait.take();
        assert_eq!(found(), Shown::NotKnown);
        list.argument_wait.ran(7);
        crate::barriers::argument_wait(&list);
        assert_eq!(found(), Shown::Yes, "ours is one of them");
        list.argument_wait.ran(7);
        crate::barriers::compute_uav_wait(&list);
        assert_eq!(found(), Shown::No);
        list.argument_wait.ran(7);
        crate::barriers::sync_wait(&list);
        assert_eq!(found(), Shown::Yes, "the title waits for all");
        let ours = globals()[0];
        assert!(shows(&ours), "{ours:?}");
        // (The clamp and the guards read the record in compute.)
        assert!(ours.sync[1] & SYNC_COMPUTE_SHADING != 0 && ours.access[1] & ACCESS_SHADER_RESOURCE != 0);
        list.close();
        list.reset();
        assert_eq!(found(), Shown::NotKnown);
    }
}
