//! Bottom levels whose list is recorded behind a top level's and submitted ahead of it.
//!
//! A top level's instances name their bottom levels by address, and a pass of ours puts the host structures there by
//! a table of those alive ([`super::live`]). The table is the one of the moment the top level is recorded. The title
//! records its lists side by side, so the list that unpacks a structure just streamed in, or that copies one to its
//! place, may be recorded later and still go to the card first, as the title has it. The console reads the address
//! when it builds the top level, and the structure is there. Here the name was in no table: the instance was hidden
//! from every ray of that frame. Where it is the ground, what lives on the light it throws back goes dark at once, and
//! the title's light needs most of a second to fill again.
//!
//! So each first build or copy of a bottom level is noted as its list is submitted ([`tell`]), and as the list of a top
//! level is submitted, those that its table had not heard of are written beside it ([`Beside`]), sorted by name. The
//! pass asks there for a name it does not find in the table. What a submitted build has made is taken, never one only
//! recorded. A name the table has keeps its row.
//!
//! `JAXE_RT_LATE_BOTTOMS=0` leaves such an instance hidden, as before. The log counts them either way.
//! `JAXE_RT_MISSING=1` names, for the first top levels with such a one, every instance that no structure stands for.
//!
//! (After "resolve late BLAS arrivals at submit" of Tequila, 8671d966 by recompdev, GPL-3.0-or-later.)
use super::{BOTTOMS, Holds, Lease, Live, NONE, Range, Structure, map};
use crate::host::HostList;
use crate::sparse::Span;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;
use windows::core::Interface;

/// The most of them for one top level. More stay hidden for the frame.
const MOST: usize = 256;
/// A row: the name, the card address (two dwords each), and where the copy of its positions is ([`NONE`]: none).
const ROW: usize = 5;
/// The dwords beside a table: how many rows, and the rows.
const WORDS: usize = 1 + ROW * MOST;
/// How many of the newest submitted are kept in mind.
const NOTED: usize = 1024;

fn says(name: &str, unset: bool) -> bool {
    std::env::var(name).map_or(unset, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "" | "0" | "off" | "false" | "no"))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = says("JAXE_RT_LATE_BOTTOMS", true);
        tracing::info!(on, "host ray tracing: structures whose list goes to the card ahead of a top level recorded before it are seen by its rays (JAXE_RT_LATE_BOTTOMS)");
        on
    })
}

/// `JAXE_RT_MISSING=1`.
fn names_missing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("JAXE_RT_MISSING", false))
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// A bottom level built or copied for the first time under its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Arrival {
    /// [`BOTTOMS`] with it in the map: a table made at a lower count has not heard of it.
    change: u64,
    name: u64,
    gpu: u64,
    buffer: usize,
}

impl Arrival {
    /// Of `s`, just put into the map at `name`, whose lock is held.
    pub(super) fn of(name: u64, gpu: u64, buffer: &ID3D12Resource) -> Self {
        Arrival { change: BOTTOMS.load(Relaxed), name, gpu, buffer: buffer.as_raw() as usize }
    }

    fn is(&self, s: &Structure) -> bool {
        !s.top && s.gpu == self.gpu && s.resource.as_raw() as usize == self.buffer
    }
}

/// The newest submitted, and the highest `change` among all there ever were.
static SUBMITTED: Mutex<VecDeque<Arrival>> = Mutex::new(VecDeque::new());
static NEWEST: AtomicU64 = AtomicU64::new(0);

/// `l` builds or copies `arrivals`.
pub(super) fn tell(l: &HostList, arrivals: Vec<Arrival>) {
    if !arrivals.is_empty() {
        l.defer_host(move || stand(&arrivals));
    }
}

/// `arrivals` are built by what has been submitted.
pub(super) fn stand(arrivals: &[Arrival]) {
    let mut noted = lock(&SUBMITTED);
    noted.extend(arrivals);
    let over = noted.len().saturating_sub(NOTED);
    noted.drain(..over);
    if let Some(newest) = arrivals.iter().map(|a| a.change).max() {
        NEWEST.fetch_max(newest, Release);
    }
}

/// What the card needs of a late one for as long as the top level stands.
pub(super) struct Late {
    gpu: u64,
    offset: u32,
    size: u64,
    _resource: ID3D12Resource,
    _lease: Option<Arc<Lease>>,
    _span: Option<Arc<Span>>,
    _range: Option<Arc<Range>>,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Late {}
// SAFETY: as above.
unsafe impl Sync for Late {}

/// The instances of a top level in title memory.
#[derive(Clone, Copy, Debug)]
pub(super) struct Listed {
    pub(super) at: u64,
    pub(super) count: u32,
}

impl Listed {
    /// Upload memory of `l`'s own that holds the title's instances as they are when it is submitted.
    pub(super) fn brought(self, l: &HostList) -> Option<u64> {
        let bytes = self.count as usize * 64;
        let (gpu, data) = l.scratch(bytes as u64)?;
        let data = data as usize;
        l.defer_host(move || {
            // SAFETY: the list's own memory of that many bytes, which the card reads once the list is submitted.
            let into = unsafe { std::slice::from_raw_parts_mut(data as *mut u8, bytes) };
            if !crate::host::read_title(self.at as *const u8, into) {
                into.fill(0);
            }
        });
        Some(gpu)
    }

    /// Its instances as they are now that take part: the description of each, with the name of its bottom level.
    pub(super) fn read(self) -> Vec<([u32; 16], u64)> {
        let mut all = vec![[0u32; 16]; self.count.min(1 << 16) as usize];
        // SAFETY: plain data of that many bytes.
        let bytes = unsafe { std::slice::from_raw_parts_mut(all.as_mut_ptr().cast::<u8>(), all.len() * 64) };
        if !crate::host::read_title(self.at as *const u8, bytes) {
            return Vec::new();
        }
        all.into_iter()
            .map(|d| (d, u64::from(d[14]) | u64::from(d[15]) << 32))
            .filter(|&(d, name)| name != 0 && d[12] >> 24 != 0)
            .collect()
    }
}

/// The rows beside the table of one top level, zero until its list is submitted.
pub(super) struct Beside {
    /// Where the pass reads them.
    pub(super) gpu: u64,
    /// What the top level holds: the table's bottom levels, and these.
    pub(super) holds: Arc<Holds>,
}

impl Beside {
    /// For the top level of the instances `listed` that `l` builds by the table of `live`. `None`: no memory.
    pub(super) fn of(l: &HostList, live: &Arc<Live>, listed: Listed) -> Option<Self> {
        let (gpu, data) = l.scratch(4 * WORDS as u64)?;
        // SAFETY: memory of the list's own, which nothing reads before it is submitted.
        unsafe { data.cast::<u32>().write_unaligned(0) };
        let holds = Arc::new(Holds { pages: Vec::new(), table: Some(live.holds.clone()), late: OnceLock::new() });
        let (live, filled, data) = (live.clone(), holds.clone(), data as usize);
        // (Once: a list may be submitted again while the card still reads what the first time wrote.)
        l.defer_host(move || {
            filled.late.get_or_init(|| {
                let late = behind(&live);
                if !late.is_empty() && on() {
                    let words = rows(&late);
                    // SAFETY: as above, no more than [`WORDS`]. The rows first, then how many.
                    unsafe {
                        std::ptr::copy_nonoverlapping(words[1..].as_ptr(), (data as *mut u32).add(1), words.len() - 1);
                        (data as *mut u32).write_volatile(words[0]);
                    }
                }
                say(&live.table, &late, listed);
                late.into_iter().map(|(_, s)| s).collect()
            });
        });
        Some(Self { gpu, holds })
    }
}

/// The bottom levels submitted by now that the table of `live` has not heard of, by name.
fn behind(live: &Live) -> Vec<(u64, Late)> {
    if NEWEST.load(Acquire) <= live.at {
        return Vec::new();
    }
    let unheard: Vec<Arrival> = lock(&SUBMITTED).iter().filter(|a| a.change > live.at).copied().collect();
    let m = map();
    let Some(m) = m.as_ref() else { return Vec::new() };
    let mut late: Vec<(u64, Late)> = unheard
        .iter()
        .filter(|a| row_of(&live.table, a.name).is_none())
        .filter_map(|a| {
            // (Gone again, or another by now whose list may still be open: not what was submitted.)
            let s = m.get(&a.name).filter(|s| a.is(s))?;
            Some((a.name, Late {
                gpu: s.gpu,
                offset: s.range.as_ref().map_or(NONE, |r| r.at as u32),
                size: s.size,
                _resource: s.resource.clone(),
                _lease: s.lease.clone(),
                _span: s.span.clone(),
                _range: s.range.clone(),
            }))
        })
        .collect();
    late.sort_by_key(|l| l.0);
    late.dedup_by_key(|l| l.0);
    late.truncate(MOST);
    late
}

fn rows(late: &[(u64, Late)]) -> Vec<u32> {
    let mut words = vec![late.len() as u32];
    for (name, s) in late {
        words.extend([*name as u32, (name >> 32) as u32, s.gpu as u32, (s.gpu >> 32) as u32, s.offset]);
    }
    words
}

/// The row of `name` in a table of (name, card address).
fn row_of(table: &[u64], name: u64) -> Option<usize> {
    let rows = table.as_chunks::<2>().0;
    let row = rows.partition_point(|r| r[0] < name);
    rows.get(row).is_some_and(|r| r[0] == name).then_some(row)
}

// ---- the log ----

/// Top levels with such instances, those instances, and instances the card found no structure for.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

pub(super) fn counts() -> [u64; 3] {
    COUNTS.each_ref().map(|n| n.load(Relaxed))
}

/// Says `n` of them: the first 32, then ever fewer.
fn worth_a_line(n: u64) -> bool {
    n <= 32 || n.is_power_of_two()
}

fn say(table: &[u64], late: &[(u64, Late)], listed: Listed) {
    if late.is_empty() && !names_missing() {
        return;
    }
    let instances = listed.read();
    let row = |name: u64| late.binary_search_by_key(&name, |l| l.0).ok();
    let named: Vec<usize> = instances.iter().filter_map(|&(_, name)| row(name)).collect();
    if !named.is_empty() {
        COUNTS[1].fetch_add(named.len() as u64, Relaxed);
        let so_far = COUNTS[0].fetch_add(1, Relaxed) + 1;
        if worth_a_line(so_far) {
            tracing::info!(
                frame = crate::queue::presented() + 1,
                instances = named.len(),
                of = instances.len(),
                largest_kib = named.iter().map(|&i| late[i].1.size >> 10).max().unwrap_or(0),
                seen = on(),
                so_far,
                "host ray tracing: instances whose structure was recorded behind their top level and submitted ahead of it"
            );
        }
    }
    if names_missing() {
        say_missing(&instances, |name| row_of(table, name).is_some() || on() && row(name).is_some());
    }
}

/// What became of a name last, and in which frame, with `JAXE_RT_MISSING=1`.
static LAST: Mutex<Option<HashMap<u64, (&'static str, u64)>>> = Mutex::new(None);

pub(super) fn became(name: u64, what: &'static str) {
    if names_missing() {
        lock(&LAST).get_or_insert_default().insert(name, (what, crate::queue::presented() + 1));
    }
}

fn say_missing(instances: &[([u32; 16], u64)], stands: impl Fn(u64) -> bool) {
    static BEFORE: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    static SAID: AtomicU64 = AtomicU64::new(0);
    let missing: Vec<_> = instances.iter().filter(|i| !stands(i.1)).collect();
    // (Those that were missing in the top level before are not said again.)
    let new: Vec<_> = {
        let mut before = lock(&BEFORE);
        let new = missing.iter().filter(|i| !before.contains(&i.1)).collect();
        *before = missing.iter().map(|i| i.1).collect();
        new
    };
    if new.is_empty() || !worth_a_line(SAID.fetch_add(1, Relaxed) + 1) {
        return;
    }
    let last = lock(&LAST);
    let told: Vec<String> = new
        .iter()
        .take(8)
        .map(|(d, name)| {
            let at = [3, 7, 11].map(|i| f32::from_bits(d[i]).round());
            let (what, when) = last.as_ref().and_then(|l| l.get(name)).copied().unwrap_or(("never seen", 0));
            format!("{name:#x} at {at:?}: {what} {when}")
        })
        .collect();
    tracing::info!(
        frame = crate::queue::presented() + 1,
        missing = missing.len(),
        new = new.len(),
        of = instances.len(),
        ?told,
        "host ray tracing: instances without a structure (JAXE_RT_MISSING)"
    );
}

/// `now`: the card's count of instances that take part and name no structure, as it stands while a structure of `frame`
/// is recorded. A line where a frame had more than the one before.
pub(super) fn counted_by_the_card(frame: u64, now: u32) {
    static THEN: Mutex<(u64, u32, u32)> = Mutex::new((0, 0, 0));
    static SAID: AtomicU64 = AtomicU64::new(0);
    let mut then = lock(&THEN);
    let (at, count, usual) = *then;
    if frame == at {
        return;
    }
    let hidden = now.wrapping_sub(count);
    *then = (frame, now, hidden);
    drop(then);
    COUNTS[2].fetch_add(u64::from(hidden), Relaxed);
    if hidden > usual && worth_a_line(SAID.fetch_add(1, Relaxed) + 1) {
        tracing::info!(
            frame,
            hidden,
            in_the_frame_before = usual,
            "host ray tracing: the card found no structure for more instances than in the frame before, up to three frames ago"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::{map_tests, put};
    use super::*;
    use crate::host::{stand_in, test_card};

    const MASK: u32 = 0xFF << 24;

    fn instance(name: u64, mask: u32) -> [u32; 16] {
        let mut words = [0; 16];
        (words[12], words[14], words[15]) = (mask, name as u32, (name >> 32) as u32);
        words
    }

    /// Three lists side by side: a top level's, then one that brings a structure it names and one that brings another.
    /// The second is sent ahead of the first, the third is not.
    #[test]
    fn a_top_level_takes_the_structures_submitted_ahead_of_it_and_none_only_recorded() {
        for (switch, seen) in [("1", "true"), ("0", "false")] {
            if let Some(log) = test_card::apart_log(&[("JAXE_CARD_TIMES", "0"), ("JAXE_RT_LATE_BOTTOMS", switch)]) {
                assert!(!log.contains("panicked"), "{seen}: {log}");
                continue;
            }
            let host = stand_in::install();
            stand_in::scratch(2);
            let [known, sent, open] = [0x5000_0000u64, 1 << 32 | 0x60, 0x7000_0000];
            let brings = |name: u64, n: usize| {
                let list = host.new_list().unwrap();
                let mut m = map();
                put(m.get_or_insert_default(), name, map_tests::structure(false, name + 0x100, map_tests::buffer(n)));
                tell(&list, vec![Arrival::of(name, name + 0x100, &map_tests::buffer(n))]);
                list
            };
            let submit = |list: &HostList| {
                list.close();
                host.execute(&[list]);
            };
            submit(&brings(known, 1));
            let of = [(known, MASK), (sent, MASK), (open, MASK), (sent, 1 << 24), (sent, 0)].map(|(n, m)| instance(n, m));
            let listed = Listed { at: of.as_ptr() as u64, count: of.len() as u32 };
            let top = || {
                let list = host.new_list().unwrap();
                let beside = Beside::of(&list, &super::super::live(), listed).unwrap();
                (list, beside)
            };
            let words = |b: &Beside, n: usize| {
                // SAFETY: the stand-in's scratch memory, of [`WORDS`] dwords.
                let all = unsafe { std::slice::from_raw_parts(b.gpu as *const u32, WORDS) };
                all[..n].to_vec()
            };
            let held = |b: &Beside| b.holds.late.get().map(|late| late.iter().map(|s| s.gpu).collect::<Vec<_>>());
            let (tops, beside) = top();
            let [second, third] = [brings(sent, 2), brings(open, 3)];
            submit(&second);
            assert_eq!((held(&beside), words(&beside, 1)), (None, vec![0]), "looked for before its list is submitted");
            submit(&tops);
            // (In a process of its own the loop's first switch is not the one it was given.)
            let row = if on() { vec![1, 0x60, 1, 0x160, 1, NONE] } else { vec![0; 6] };
            assert_eq!((held(&beside), words(&beside, 6)), (Some(vec![sent + 0x100]), row.clone()));
            assert_eq!(counts(), [1, 2, 0], "one top level, its two instances that take part");
            // Sent again: what the card may be reading stays as it is.
            submit(&third);
            host.execute(&[&tops]);
            assert_eq!((held(&beside), words(&beside, 6)), (Some(vec![sent + 0x100]), row));
            // One recorded now has them all in its table.
            let (tops, beside) = top();
            submit(&tops);
            assert_eq!((held(&beside), words(&beside, 1)), (Some(vec![]), vec![0]));
            assert_eq!(counts(), [1, 2, 0]);
            return;
        }
    }

    fn live(at: u64, names: &[u64]) -> Live {
        let table = names.iter().flat_map(|&n| [n, n]).collect();
        Live { at, uploaded: OnceLock::new(), table, offsets: vec![0; names.len()], holds: Arc::default(), ranges: Arc::default() }
    }

    #[test]
    fn only_what_stands_as_it_was_submitted_is_taken_and_in_order_of_the_names() {
        if test_card::apart() {
            return;
        }
        let built = |name: u64, n: usize| {
            let mut m = map();
            put(m.get_or_insert_default(), name, map_tests::structure(false, name * 16, map_tests::buffer(n)));
            Arrival::of(name, name * 16, &map_tests::buffer(n))
        };
        let old = BOTTOMS.load(Relaxed);
        let all: Vec<Arrival> = [(9, 1), (3, 2), (5, 3), (7, 4), (4, 5)].map(|(name, n)| built(name, n)).to_vec();
        let taken = |live: &Live| behind(live).into_iter().map(|(name, s)| [name, s.gpu]).collect::<Vec<_>>();
        assert!(taken(&live(old, &[])).is_empty(), "recorded and not submitted");
        stand(&all);
        // 5 has gone, 7 stands in another buffer by now, 4 is in the table, as it was.
        super::super::gone(map().as_mut().unwrap(), 5);
        built(7, 6);
        assert_eq!(taken(&live(old, &[4])), [[3, 48], [9, 144]]);
        // A table made behind the first two has heard of them.
        assert_eq!(taken(&live(all[1].change, &[3, 4, 9])), [] as [[u64; 2]; 0]);
        assert_eq!(rows(&behind(&live(old, &[4])))[..6], [2, 3, 0, 48, 0, NONE]);
    }

    #[test]
    fn a_table_is_asked_by_the_whole_name() {
        let table = [1 << 32, 0, 1 << 32 | 8, 0, 2 << 32, 0];
        assert_eq!([1 << 32 | 8, 8, 2 << 32, 3 << 32].map(|n| row_of(&table, n)), [Some(1), None, Some(2), None]);
        assert_eq!(row_of(&[], 1), None);
    }

    #[test]
    fn hidden_instances_are_said_where_their_number_rises() {
        if test_card::apart() {
            return;
        }
        let said = crate::shortcuts::tests::said(|| {
            for (frame, now) in [(1, 0), (2, 2), (2, 3), (3, 4), (4, 9), (5, 9)] {
                counted_by_the_card(frame, now);
            }
        });
        let hidden: Vec<bool> = [2, 5].map(|n| said.iter().any(|l| l.contains(&format!("hidden={n} ")))).to_vec();
        assert_eq!((said.len(), hidden), (2, vec![true; 2]), "{said:?}");
        assert_eq!(counts()[2], 9);
    }
}
