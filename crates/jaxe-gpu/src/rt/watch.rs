//! What the ray tracing structures of a frame came to, for a light that goes at once (`crate::flash`'s `fall`), and the
//! safe forms of what may be behind it.
//!
//! Under a roof the light of other surfaces goes for a frame, with every reflection that needs the structures: the rays
//! find nothing in a top level that the engine has on record as built. So each top level is asked for on the card: the
//! pass that puts the host structures into its instances counts those it found one for and those it did not, in a cell
//! of their own ([`cell`]). The title's memory says how many there should have been, read as the list is submitted.
//!
//! Counted by frame as well: how many were built, how many of those while a list of the other queue that reads the same
//! one may still run, what rays were given in place of one, and how many structures came and went. With
//! `JAXE_PERF_LOG=1`, or where the picture is watched, the log has a line of it a second, and the line of a fall has the
//! frames around it.
//!
//! Each of these does without one thing that may go wrong. All are off:
//! - `JAXE_RT_OWN_INSTANCES=1`: a top level is built from a copy of the title's instances that its own list brings. The
//!   title's buffer, which shaders write as well, is not read;
//! - `JAXE_RT_TOPS_BY_TURNS=1`: no top level is built where another one stands. Each has memory of its own, for as long
//!   as a list may read it;
//! - `JAXE_RT_QUEUES_WAIT=1`: a submission that builds structures or sends rays waits for everything the other queue was
//!   given before it. `all`: every submission does.
//!
//! The title has graphics wait for the rays by a word in memory that the last list of them writes. `JAXE_STALE_MARKS=1`
//! looks for a word that said so before: one that holds its value already as the list that writes it is submitted, behind
//! a queue that has gone past the wait for it ([`marks`]).
use super::*;
use crate::queues::{COMPUTE, GRAPHICS};
use std::collections::VecDeque;

fn asked(name: &'static str, what: &str) -> bool {
    let on = std::env::var(name).is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true"));
    if on {
        tracing::info!("host ray tracing: {what} ({name})");
    }
    on
}

pub(super) fn own_instances() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked("JAXE_RT_OWN_INSTANCES", "top levels are built from a copy of the title's instances of their list's own"))
}

pub(super) fn by_turns() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked("JAXE_RT_TOPS_BY_TURNS", "no top level is built where another one stands"))
}

/// Asked at each submission too (`Host::submit`).
pub(crate) fn queues_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        all_wait() || asked("JAXE_RT_QUEUES_WAIT", "builds and rays wait for all that the other queue was given before")
    })
}

/// Whether every submission waits for all that the other queue was given before.
pub(crate) fn all_wait() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_RT_QUEUES_WAIT").is_ok_and(|v| v.trim().eq_ignore_ascii_case("all"));
        if on {
            tracing::info!("host queues: every submission waits for all that the other queue was given before (JAXE_RT_QUEUES_WAIT=all)");
        }
        on
    })
}

/// Whether anything is counted here.
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::flash::monitor() || crate::perflog::on())
}

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    /// Top levels built; of those, over one that a list of the other queue, or of the same, may still read.
    pub(super) tops: u32,
    pub(super) beside: u32,
    pub(super) behind: u32,
    /// The fewest instances that take part in one of them, and of the one the card found least of: how many it
    /// should have found, how many it did and for how many there was no structure.
    pub(super) fewest: Option<u32>,
    pub(super) worst: Option<[u32; 3]>,
    /// Bottom levels built or copied, and let go.
    pub(super) built: u32,
    pub(super) freed: u32,
    /// Chunks of memory given to the structures' and the positions' buffers, and taken from them.
    pub(super) mapped: u32,
    pub(super) unmapped: u32,
    /// Rays given the empty top level, the address of one not recorded yet, and dispatches left out.
    pub(super) empty: u32,
    pub(super) ahead: u32,
    pub(super) left_out: u32,
    /// With `JAXE_STALE_MARKS=1`: words that held their value before the list that writes it was submitted, and of
    /// those the ones a queue had gone past the wait for.
    pub(super) held: u32,
    pub(super) early: u32,
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        let Counts { tops, beside, behind, fewest, worst, built, freed, mapped, unmapped, empty, ahead, left_out, held, early } = *other;
        for (to, by) in [
            (&mut self.tops, tops), (&mut self.beside, beside), (&mut self.behind, behind), (&mut self.built, built),
            (&mut self.freed, freed), (&mut self.mapped, mapped), (&mut self.unmapped, unmapped), (&mut self.empty, empty), (&mut self.ahead, ahead), (&mut self.left_out, left_out),
            (&mut self.held, held), (&mut self.early, early),
        ] {
            *to += by;
        }
        if let Some(n) = fewest {
            self.part(n);
        }
        if let Some(w) = worst {
            self.found(w);
        }
    }

    fn part(&mut self, n: u32) {
        self.fewest = Some(self.fewest.map_or(n, |f| f.min(n)));
    }

    /// (By the share found, and among equals by what was hidden.)
    fn found(&mut self, new: [u32; 3]) {
        let share = |[should, found, hidden]: [u32; 3]| {
            (u64::from(found) * 1_000_000 / u64::from(should.max(1)), std::cmp::Reverse(hidden))
        };
        if self.worst.is_none_or(|old| share(new) < share(old)) {
            self.worst = Some(new);
        }
    }
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} tops ({} over one the other queue may read, {} over one its own may)", self.tops, self.beside, self.behind)?;
        if let Some(n) = self.fewest {
            write!(f, ", {n} instances at least")?;
        }
        if let Some([should, found, hidden]) = self.worst {
            write!(f, ", the card found {found} of {should} and no structure for {hidden}")?;
        }
        write!(f, ", {} built, {} gone, chunks {} mapped and {} unmapped", self.built, self.freed, self.mapped, self.unmapped)?;
        write!(f, ", rays: {} empty, {} ahead, {} left out", self.empty, self.ahead, self.left_out)?;
        if self.held != 0 {
            write!(f, ", words that held their value already: {}, {} behind their wait", self.held, self.early)?;
        }
        Ok(())
    }
}

/// How many frames are remembered: as long as a light may take to come back, and some.
const FRAMES: usize = 300;
static RECENT: Mutex<VecDeque<(u64, Counts)>> = Mutex::new(VecDeque::new());

/// The frame that what is recorded or submitted now will be in, as `crate::lighting_probe` counts them.
fn now() -> u64 {
    crate::queue::presented() + 1
}

fn note_in(recent: &mut VecDeque<(u64, Counts)>, frame: u64, change: impl FnOnce(&mut Counts)) {
    let at = recent.partition_point(|r| r.0 < frame);
    if recent.get(at).is_none_or(|r| r.0 != frame) {
        recent.insert(at, (frame, Counts::default()));
    }
    change(&mut recent[at].1);
    while recent.len() > FRAMES {
        recent.pop_front();
    }
}

pub(super) fn note(change: impl FnOnce(&mut Counts)) {
    if on() {
        note_in(&mut lock(&RECENT), now(), change);
    }
}

/// Under a submission: chunks mapped and unmapped ahead of its lists (`crate::sparse::send`).
pub(crate) fn tiles([mapped, unmapped]: [u32; 2]) {
    if mapped | unmapped != 0 {
        note(|c| (c.mapped, c.unmapped) = (c.mapped + mapped, c.unmapped + unmapped));
    }
}

/// Of the frames `from..=to`, each that had any, for the line of a fall.
pub(crate) fn around(from: u64, to: u64) -> String {
    settle();
    let recent = lock(&RECENT);
    let told: Vec<String> =
        recent.iter().filter(|r| (from..=to).contains(&r.0)).map(|(frame, c)| format!("{frame}: {c}")).collect();
    told.join("; ")
}

/// Once a second.
pub(crate) fn second() {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !on() || !armed() {
        return;
    }
    settle();
    // (What the card has yet to say of the last frames comes with the next line.)
    let to = now().saturating_sub(8);
    let from = SAID.swap(to, Ordering::Relaxed);
    let mut all = Counts::default();
    let mut frames = 0;
    for (_, c) in lock(&RECENT).iter().filter(|r| (from..to).contains(&r.0)) {
        all.add(c);
        frames += 1;
    }
    if frames != 0 {
        let [tops, instances, hidden] = late::counts();
        tracing::info!(
            frames,
            top_levels = lock(&USED).len(),
            late_tops = tops,
            late_instances = instances,
            hidden_since_the_start = hidden,
            "host ray tracing in the last second: {all}"
        );
    }
}

// ---- what the card found ----

/// The cells, two dwords each, in what is free of the counts buffer.
const CELLS: u32 = 1024;
const CELLS_AT: u32 = COUNT_DWORDS.next_multiple_of(4);
const _: () = assert!(CELLS_AT + 2 * CELLS <= POSITION_COUNTS_AT);

/// A cell of the instance pass.
#[derive(Clone, Copy)]
pub(super) struct Cell(u32);

impl Cell {
    /// Its byte from the pass's counter of misses on ([`INSTANCES`]).
    pub(super) fn offset(self) -> u32 {
        (CELLS_AT + 2 * self.0 - jaxe_shader::emit::sites::RT_COUNTS) * 4
    }

    fn at(self, ready: &Ready) -> Option<*mut u32> {
        // SAFETY: within the mapping's COUNTS_DWORDS dwords, by the assertion above.
        (ready.counts_data != 0).then(|| unsafe { (ready.counts_data as *mut u32).add((CELLS_AT + 2 * self.0) as usize) })
    }
}

/// The next one. It is empty again by the time its list is submitted: the card was done with it a thousand top levels ago.
pub(super) fn cell() -> Cell {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    Cell(NEXT.fetch_add(1, Ordering::Relaxed) as u32 % CELLS)
}

/// A top level the card builds: its cell, the frame, its submission and how many instances take part.
struct Sent {
    cell: Cell,
    frame: u64,
    number: u64,
    part: u32,
}
static SENT: Mutex<VecDeque<Sent>> = Mutex::new(VecDeque::new());

/// Reads the cells of those the card has built by now.
fn settle() {
    let Some(ready) = made() else { return };
    let finished = crate::host::finished();
    let mut sent = lock(&SENT);
    while sent.front().is_some_and(|s| s.number <= finished) {
        let Some(s) = sent.pop_front() else { break };
        let Some(at) = s.cell.at(ready) else { continue };
        // SAFETY: two dwords of the mapping, which the card has written.
        let [found, hidden] = [0, 1].map(|i| unsafe { at.add(i).read_volatile() });
        note_in(&mut lock(&RECENT), s.frame, |c| c.found([s.part, found, hidden]));
        static SAID: AtomicU64 = AtomicU64::new(0);
        if u64::from(found) * 10 < u64::from(s.part) * 9 {
            let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 64 || n.is_power_of_two() {
                tracing::info!(
                    frame = s.frame,
                    should = s.part,
                    found,
                    hidden,
                    so_far = n,
                    "host ray tracing: the card built a top level with fewer instances than the title's memory has"
                );
            }
        }
    }
}

// ---- the words the queues wait for ----

fn stale_marks() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| asked("JAXE_STALE_MARKS", "the words one queue waits for are looked at before they are written"))
}

/// The newest waits that memory itself met, so with no order on the card, and the frame.
static PAST: Mutex<VecDeque<(crate::list::ValueWait, usize, u64)>> = Mutex::new(VecDeque::new());

/// Host queue `queue` goes past `wait`: memory holds the value.
pub(crate) fn past(wait: &crate::list::ValueWait, queue: usize) {
    if stale_marks() {
        let mut past = lock(&PAST);
        if past.len() == 512 {
            past.pop_front();
        }
        past.push_back((*wait, queue, now()));
    }
}

/// A submission to host queue `queue` writes each of `values` (address, value, bytes) at the end of a list.
pub(crate) fn marks(queue: usize, values: impl Iterator<Item = (usize, u64, usize)>) {
    if !stale_marks() {
        return;
    }
    for (at, value, bytes) in values {
        let mut raw = [0u8; 8];
        let bytes = bytes.min(8);
        if !crate::host::read_into(at as *const u8, &mut raw[..bytes]) || raw[..bytes] != value.to_le_bytes()[..bytes] {
            continue;
        }
        let frame = now();
        let gone_past = lock(&PAST)
            .iter()
            .rev()
            .find(|(wait, _, when)| wait.place().0 == at && frame - when <= 1 && wait.holds_for(value))
            .map(|p| (p.1, p.2));
        note(|c| {
            c.held += 1;
            c.early += u32::from(gone_past.is_some());
        });
        static SAID: AtomicU64 = AtomicU64::new(0);
        if let Some((other, when)) = gone_past.filter(|p| p.0 != queue) {
            let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
            if n <= 64 || n.is_power_of_two() {
                tracing::info!(
                    frame,
                    at = format_args!("{at:#x}"),
                    value,
                    writer = crate::queues::name(queue),
                    waiter = crate::queues::name(other),
                    passed_in = when,
                    so_far = n,
                    "host queues: a queue went past a wait for a word that its list had not been sent to write"
                );
            }
        }
    }
}

// ---- who reads a top level, and where it is built ----

/// By a top level's name, the last submission on each queue that reads or builds it.
static USED: Mutex<BTreeMap<u64, [u64; 2]>> = Mutex::new(BTreeMap::new());

/// The host queue of `l`'s submissions. Without a compute queue of the card's all lists are of one kind, and count as the
/// graphics queue's.
fn queue_of(l: &HostList) -> usize {
    // SAFETY: a plain query of a live list.
    if unsafe { l.list.GetType() } == D3D12_COMMAND_LIST_TYPE_COMPUTE { COMPUTE } else { GRAPHICS }
}

/// Rays of `l` read the top level `title`.
pub(super) fn read(l: &HostList, title: u64) {
    // (Names lie on 256 bytes, so this is no other thing's address.)
    if on() && l.first(title as usize | 1) {
        let queue = queue_of(l);
        l.defer_host(move || lock(&USED).entry(title).or_default()[queue] = crate::host::started());
    }
}

/// `l` builds the top level `title` of the instances `listed`, which the pass counts in `cell`.
pub(super) fn top(l: &HostList, title: u64, listed: late::Listed, cell: Cell) {
    if !on() {
        return;
    }
    let queue = queue_of(l);
    l.defer_host(move || {
        let number = crate::host::started();
        let before = std::mem::replace(&mut lock(&USED).entry(title).or_default()[queue], number);
        let other = lock(&USED).get(&title).map_or(0, |u| u[crate::queues::other(queue)]);
        let finished = crate::host::finished();
        let part = listed.read().len() as u32;
        if let Some(at) = made().and_then(|ready| cell.at(ready)) {
            // SAFETY: two dwords of the mapping that nobody else has now ([`cell`]).
            unsafe {
                at.write_volatile(0);
                at.add(1).write_volatile(0);
            }
        }
        note(|c| {
            c.tops += 1;
            c.beside += u32::from(other > finished);
            c.behind += u32::from(before > finished && before != number);
            c.part(part);
        });
        fewer(title, part);
        lock(&SENT).push_back(Sent { cell, frame: now(), number, part });
        settle();
    });
}

/// A line where the title itself has far fewer instances than at the last build there.
fn fewer(title: u64, part: u32) {
    static LAST: Mutex<BTreeMap<u64, u32>> = Mutex::new(BTreeMap::new());
    static SAID: AtomicU64 = AtomicU64::new(0);
    let before = lock(&LAST).insert(title, part).unwrap_or(0);
    if part * 2 < before {
        let n = SAID.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 64 || n.is_power_of_two() {
            tracing::info!(frame = now(), part, before, so_far = n, "host ray tracing: the title builds a top level with less than half the instances it had");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_adds_its_frames_and_keeps_the_least_found() {
        let mut recent = VecDeque::new();
        note_in(&mut recent, 7, |c| (c.tops, c.beside) = (2, 1));
        note_in(&mut recent, 9, |c| c.found([400, 400, 0]));
        note_in(&mut recent, 8, |c| c.found([300, 0, 300]));
        note_in(&mut recent, 8, |c| c.found([10, 9, 1]));
        note_in(&mut recent, 7, |c| c.part(12));
        note_in(&mut recent, 7, |c| c.part(450));
        assert_eq!(recent.iter().map(|r| r.0).collect::<Vec<_>>(), [7, 8, 9]);
        let mut all = Counts::default();
        recent.iter().for_each(|r| all.add(&r.1));
        let wanted = Counts { tops: 2, beside: 1, fewest: Some(12), worst: Some([300, 0, 300]), ..Counts::default() };
        assert_eq!(all, wanted);
        // None found of a hidden many is worse than none found of instances that say nothing.
        all.found([300, 0, 2]);
        assert_eq!(all.worst, wanted.worst);
        for frame in 10..1000 {
            note_in(&mut recent, frame, |c| c.built += 1);
        }
        assert_eq!((recent.len(), recent.back().unwrap().0), (FRAMES, 999));
    }

    #[test]
    fn a_cell_lies_in_what_is_free_of_the_counts() {
        for n in [0, CELLS - 1] {
            let at = Cell(n).offset() / 4 + jaxe_shader::emit::sites::RT_COUNTS;
            assert!(at >= COUNT_DWORDS && at + 2 <= POSITION_COUNTS_AT);
        }
        assert_eq!(Cell(1).offset() - Cell(0).offset(), 8);
    }

    #[test]
    fn the_frames_of_a_fall_are_said_each_with_what_it_had() {
        let c = Counts { tops: 1, beside: 1, fewest: Some(440), worst: Some([440, 0, 440]), freed: 3, ..Counts::default() };
        assert_eq!(
            c.to_string(),
            "1 tops (1 over one the other queue may read, 0 over one its own may), 440 instances at least, the card found 0 of \
             440 and no structure for 440, 0 built, 3 gone, chunks 0 mapped and 0 unmapped, rays: 0 empty, 0 ahead, 0 left out"
        );
    }
}
