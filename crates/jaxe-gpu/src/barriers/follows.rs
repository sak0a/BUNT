//! The title's waits that were left out until 2027.01.01.1 and are kept now: those of a call that only begin where the
//! entry ahead of them ends (`Read::coalesce_globals`). With `JAXE_LIGHTING_MONITOR=1`, which the lighting test sets and
//! nobody's play, they are counted, and each pair of programs such a wait stands between is named once: the one dispatched last ahead of it in its list, and
//! the one dispatched first behind it. Without the wait those two could run at once.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

use super::Global;

/// A list's: what it dispatched last, and the wait kept since.
#[derive(Default)]
pub(crate) struct Watch {
    /// The program as a number; 0: none yet.
    last: AtomicU64,
    /// Place in [`PAIRS`], from 1.
    wait: AtomicU8,
}

/// Each kind of wait kept, with the entry ahead of it.
static PAIRS: Mutex<Vec<[Global; 2]>> = Mutex::new(Vec::new());
/// The programs on both sides of one, by number.
static SAID: Mutex<Option<HashSet<(u64, u64)>>> = Mutex::new(None);
/// Since the last line: waits kept, and those right ahead of a program of the light probes.
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

fn place(pair: [Global; 2]) -> u8 {
    let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let at = pairs.iter().position(|p| *p == pair).unwrap_or_else(|| {
        pairs.push(pair);
        pairs.len() - 1
    });
    // (More kinds than that are told as the last one.)
    u8::try_from(at + 1).unwrap_or(u8::MAX)
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("JAXE_LIGHTING_MONITOR").is_ok_and(|v| v.trim() == "1"))
}

impl Watch {
    pub(super) fn reset(&self) {
        self.last.store(0, Relaxed);
        self.wait.store(0, Relaxed);
    }

    /// The list keeps a wait, the second of `pair`.
    pub(super) fn kept(&self, pair: [Global; 2]) {
        if on() {
            self.wait.store(place(pair), Relaxed);
            COUNTS[0].fetch_add(1, Relaxed);
        }
    }

    /// The list dispatches the program `hash`.
    pub(crate) fn dispatched(&self, hash: &str) {
        if !on() {
            return;
        }
        let now = u64::from_str_radix(hash, 16).unwrap_or(0);
        let last = self.last.swap(now, Relaxed);
        let wait = self.wait.swap(0, Relaxed);
        if wait == 0 {
            return;
        }
        let probes = crate::lighting::chain_role(hash);
        COUNTS[1].fetch_add(u64::from(probes.is_some()), Relaxed);
        let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
        let said = said.get_or_insert_default();
        if said.len() < 256 && said.insert((last, now)) {
            let pair = PAIRS.lock().unwrap_or_else(|e| e.into_inner())[usize::from(wait) - 1];
            let [ahead, kept] = pair.map(|g| format!("sync {:#x}>{:#x} access {:#x}>{:#x}", g.sync[0], g.sync[1], g.access[0], g.access[1]));
            tracing::info!(
                before = format_args!("{last:016x}"),
                behind = hash,
                light_probes = probes.unwrap_or("no"),
                kept,
                ahead,
                "barriers: a wait of the title's between two programs that was left out before"
            );
        }
    }
}

/// Once a second.
pub(crate) fn second() {
    let [kept, probes] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if kept != 0 {
        tracing::info!(kept, ahead_of_light_probes = probes, "barriers: waits of the title's that were left out before, since the last line");
    }
}
