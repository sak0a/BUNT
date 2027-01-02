//! Everything prepared before the title has ever run (`BUNT_PREPARE_NEW=1`, off by
//! default).
//!
//! `bunt-engine.exe precompile` makes what earlier runs have written down ([`super::created`]).
//! On a new PC that is nothing, and the first start makes it all while the title shows
//! its menu, its loading screen and its world. With the switch the preparation takes the
//! list this program has ([`super::known::all`]) for it. The shaders it names come from
//! the player's own copy of the title: whoever calls [`search`] reads its files and
//! offers every container in them ([`Search::offer`]). One with another hash is not
//! listed, so with another version of the title there are fewer pipelines to make, and
//! the title's first start makes the rest as it does today.
//!
//! Only for a PC whose title has not loaded its world yet ([`new_here`]). After that its
//! own list is complete, and nothing here is read again.
//!
//! What the title is known to use in its world comes first ([`super::known::drawn`], as
//! with `BUNT_KNOWN_DRAWN_FIRST=2`), its shaders translated before any other. From then on
//! the player can stop and play. What was made by then is on disk, and a second
//! preparation passes over it. Nothing but the pipelines and their translations is
//! written: no list, so the title's first start writes down what it creates, as ever, and
//! no later one looks at more than that.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::blobs::Built;
use super::created::{self, Listed};
use super::known;
use super::make::Pending;

/// `BUNT_PREPARE_NEW`: off unless `1`, `on`, `true` or `yes`.
pub(super) fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("BUNT_PREPARE_NEW").is_ok_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        })
    })
}

/// A title that was only at its menu has created some 2,800 pipelines with a mesh stage,
/// one that has loaded its world 24,800.
const WORLD: usize = 5000;

/// Whether the title has not loaded its world here yet.
fn new_here(own: &[Listed]) -> bool {
    let meshes = |l: &&Listed| l.shaders.iter().any(|(stage, _)| *stage == "mesh");
    own.iter().filter(meshes).count() < WORLD
}

/// The containers to look for in the title's files.
pub struct Search {
    wanted: usize,
    state: Mutex<(HashSet<String>, Vec<u8>)>,
}

/// Those found, each behind its length, until the preparation takes them ([`add`]).
static FOUND: Mutex<Option<Vec<u8>>> = Mutex::new(None);

/// What to look for before a preparation. `None` if there is nothing to: not asked for,
/// or this PC's own list is complete.
pub fn search() -> Option<Search> {
    if !asked() || !new_here(&created::list()) {
        return None;
    }
    let wanted: HashSet<String> = known::all::records()
        .into_iter()
        .flat_map(|l| l.shaders.into_iter().map(|(_, hash)| hash))
        .collect();
    (!wanted.is_empty()).then(|| Search {
        wanted: wanted.len(),
        state: Mutex::new((wanted, Vec::new())),
    })
}

impl Search {
    /// Takes `container` if it is one of those. Whether others are still missing.
    pub fn offer(&self, container: &[u8]) -> bool {
        let hash = blake3::hash(container).to_hex();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let (missing, found) = &mut *state;
        if missing.remove(&hash[..16])
            && let Ok(len) = u32::try_from(container.len())
        {
            found.extend_from_slice(&len.to_le_bytes());
            found.extend_from_slice(container);
        }
        !missing.is_empty()
    }

    /// Hands what was found to the next [`super::precompile`]. How many containers, of how
    /// many.
    pub fn done(self) -> (usize, usize) {
        let (missing, found) = self
            .state
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        let count = self.wanted - missing.len();
        if count != 0 {
            *FOUND.lock().unwrap_or_else(PoisonError::into_inner) = Some(found);
        }
        (count, self.wanted)
    }
}

/// Whether this preparation is one of a new PC.
static RUNNING: AtomicBool = AtomicBool::new(false);

pub(super) fn running() -> bool {
    RUNNING.load(Relaxed)
}

/// Puts what was found behind the `list` of earlier runs and before their `containers`
/// (behind them, one that a killed run cut short would end the reading).
pub(super) fn add(list: &mut Vec<Listed>, containers: &mut Vec<u8>) {
    let found = FOUND.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(mut found) = found else { return };
    list.extend(known::all::records());
    let own = containers.strip_prefix(created::SHADERS_TAG).unwrap_or(&[]);
    found.splice(..0, *created::SHADERS_TAG);
    found.extend_from_slice(own);
    *containers = found;
    RUNNING.store(true, Relaxed);
}

/// What there is to do takes some ten minutes, and its kinds differ by a factor of seventy, so neither their number nor the rate of the last seconds says how long it
/// still takes. These are the microseconds of driver time each took on an RX 9070 XT
/// (74,021 pipelines in one preparation). Only their relation counts.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Compute = 618_000,
    Mesh = 107_000,
    /// One whose host pipeline the other depth biases of its shadow pass share: of four
    /// one is compiled.
    Shadow = 25_000,
    Other = 9_000,
    Shader = 17_600,
}

impl Kind {
    pub(super) fn of(p: &Pending) -> Self {
        match p.stage() {
            "compute" => Self::Compute,
            "mesh" if p.leaves_bias_to_draws() => Self::Shadow,
            "mesh" => Self::Mesh,
            _ => Self::Other,
        }
    }
}

/// A translation from the cache is no work that says how fast this PC is.
const CACHED: Duration = Duration::from_millis(2);

/// What the first drive needs, and everything: all of it, what of it is done, and what of
/// that was not on disk.
static WORK: [[AtomicU64; 3]; 2] = [const { [const { AtomicU64::new(0) }; 3] }; 2];
/// When the first of it was done that was not on disk.
static BEGAN: OnceLock<Instant> = OnceLock::new();
/// The shaders of the first drive, which are translated first.
static FIRST_SHADERS: AtomicU64 = AtomicU64::new(0);

/// The pipelines are counted as they are queued, the shaders all at once.
fn expect(first: bool, kind: Kind) {
    let cost = kind as u64;
    if first {
        WORK[0][0].fetch_add(cost, Relaxed);
    }
    WORK[1][0].fetch_add(cost, Relaxed);
}

/// `new`: it was not on disk.
fn did(first: bool, kind: Kind, new: bool) {
    let cost = kind as u64;
    // (Of what is shared the cost has those in it that are found.)
    let new = new || matches!(kind, Kind::Shadow) && BEGAN.get().is_some();
    for work in &WORK[usize::from(!first)..] {
        work[1].fetch_add(cost, Relaxed);
        if new {
            work[2].fetch_add(cost, Relaxed);
        }
    }
    if new {
        BEGAN.get_or_init(Instant::now);
    }
}

pub(super) fn queued(p: &Pending, first: bool) {
    if running() {
        expect(first, Kind::of(p));
    }
}

pub(super) fn made(p: &Pending, first: bool) {
    if running() {
        let new = matches!(p.built(), Built::Compiled | Built::Replaced);
        did(first, Kind::of(p), new);
    }
}

/// So many shaders are to be translated, the `first` of them for the first drive.
pub(super) fn shaders(first: usize, all: usize) {
    if running() {
        FIRST_SHADERS.store(first as u64, Relaxed);
        for i in 0..all {
            expect(i < first, Kind::Shader);
        }
    }
}

/// The `nth` translation, from 0, took so long.
pub(super) fn translated(nth: u64, took: Duration) {
    if running() {
        did(
            nth < FIRST_SHADERS.load(Relaxed),
            Kind::Shader,
            took >= CACHED,
        );
    }
}

/// How much of `all` is done, in percent, and how many seconds the rest takes, once that
/// can be said: `new` of it took `ran`.
fn left([all, done, new]: [u64; 3], ran: Option<Duration>) -> (u64, Option<u64>) {
    let percent = (100 * done).checked_div(all).unwrap_or(0).min(100);
    let rest = all.saturating_sub(done);
    let seconds = ran
        .filter(|ran| ran.as_secs() >= 10 && new * 50 >= rest)
        .map(|ran| (rest as f64 * ran.as_secs_f64() / new as f64).ceil() as u64);
    (percent, seconds)
}

/// The preparation's progress, for the launcher. `made` and `total`: the pipelines of the
/// first drive.
pub(super) fn console(made: u64, total: u64) -> String {
    let (name, work) = if made < total {
        ("first drive", &WORK[0])
    } else {
        ("ready to play, the rest", &WORK[1])
    };
    let work = std::array::from_fn(|i| work[i].load(Relaxed));
    let (percent, seconds) = left(work, BEGAN.get().map(Instant::elapsed));
    let seconds = seconds.map_or_else(String::new, |s| format!(", {s} s left"));
    format!("{name} {percent}%{seconds}")
}

#[cfg(test)]
mod tests;
