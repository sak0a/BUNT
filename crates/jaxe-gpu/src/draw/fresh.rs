//! For `JAXE_WINDOW_TRACE` and `JAXE_CONSTANT_PATHS`: whether the card has what the title's memory
//! has of a range a list reads, when the list goes out. Off unless one of them asks.
//!
//! The title's graphics heap has no refresh: bytes of it reach the card when a hook hears the title
//! say that they are written (`crate::heapfeed`). What no hook hears, or hears when the list has
//! gone out, the card does not have: it reads what lay there a few frames ago. So the last of these
//! announcements are kept here, and a range that differs is told with those that had it. Where the
//! heap is written in place the card's own memory is read for it, which is slow: for a look only.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use crate::heapfeed::{Event, Region};
use crate::host::HostList;
use crate::shadow::Shadow;

/// Announcements kept: several frames of them.
const KEPT: usize = 1 << 16;
/// A range compared is at most so many bytes, its beginning.
const WIDEST: usize = 1 << 16;
/// The differing ranges told in a run, and those of one program at one place of it.
const TOLD: usize = 200;
const TOLD_EACH: u32 = 6;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::window_trace::on() || super::constant_paths::any())
}

struct Announced {
    from: usize,
    to: usize,
    event: Event,
    frame: u64,
    at: Instant,
}

static ANNOUNCED: Mutex<VecDeque<Announced>> = Mutex::new(VecDeque::new());
static PARTS: Mutex<Vec<Region>> = Mutex::new(Vec::new());

/// The title said that `[address, address + len)` of its graphics heap is written.
#[inline(always)]
pub(crate) fn announced(address: usize, len: usize, event: Event) {
    if on() {
        let it = Announced { from: address, to: address + len, event, frame: crate::frame::current(), at: Instant::now() };
        let mut kept = ANNOUNCED.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() == KEPT {
            kept.pop_front();
        }
        kept.push_back(it);
    }
}

/// The heap's parts by name.
pub(crate) fn parts(named: &[Region]) {
    if on() {
        PARTS.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&named.to_vec());
    }
}

/// Where in the heap `address` lies, and the last announcements that had it, the newest first.
pub(super) fn history(address: u64) -> String {
    let address = address as usize;
    let part = {
        let parts = PARTS.lock().unwrap_or_else(PoisonError::into_inner);
        let part = parts.iter().find(|p| (p.from..p.to).contains(&address));
        part.map_or("no named part".to_owned(), |p| format!("{} at +{:#x}", p.name, address - p.from))
    };
    let kept = ANNOUNCED.lock().unwrap_or_else(PoisonError::into_inner);
    let over: Vec<String> = kept
        .iter()
        .rev()
        .filter(|a| (a.from..a.to).contains(&address))
        .take(4)
        .map(|a| {
            format!(
                "{:?} in frame {} {:.2} ms ago, {:#x} bytes from {:#x}",
                a.event,
                a.frame,
                a.at.elapsed().as_secs_f64() * 1e3,
                a.to - a.from,
                a.from
            )
        })
        .collect();
    format!("{part}; announced: [{}]", over.join("; "))
}

/// Ranges looked at, those that could not be, and those that differed.
static SEEN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Program `program` of `list` reads `len` bytes at the title's `address` by its `what`, from `shadow`:
/// compared when the list goes out. Call behind the ask for the refresh.
pub(super) fn compared(list: &HostList, shadow: &Arc<Shadow>, program: u64, what: &'static str, address: u64, len: u64) {
    let len = (len as usize).min(WIDEST);
    // (What the card alone writes is nowhere else.)
    if len == 0 || crate::heapfeed::of_the_card(address, len) {
        return;
    }
    let (shadow, recorded) = (shadow.clone(), crate::frame::current());
    list.defer_host(move || {
        let (mut title, mut card) = (vec![0u8; len], vec![0u8; len]);
        if !shadow.seen_by_processor(address, &mut card) || !crate::host::read_into(address as *const u8, &mut title) {
            SEEN[1].fetch_add(1, Relaxed);
            return;
        }
        SEEN[0].fetch_add(1, Relaxed);
        if let Some(first) = title.iter().zip(&card).position(|(a, b)| a != b) {
            SEEN[2].fetch_add(1, Relaxed);
            let bytes = title.iter().zip(&card).filter(|(a, b)| a != b).count();
            if tells(program, what, first / 16) {
                let (at, pending) = (first & !3, shadow.writes_pending());
                let words = |of: &[u8]| -> Vec<u32> {
                    of[at..].chunks_exact(4).take(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect()
                };
                tracing::warn!(
                    what,
                    frame = crate::frame::current(),
                    recorded,
                    len,
                    differing = bytes,
                    copy = shadow.kind(),
                    pending,
                    "the card has other bytes than the title when {program:016x} goes out: {address:#x}+{at:#x}: title {:?}, \
                     card {:?}; {}",
                    words(&title),
                    words(&card),
                    history(address + at as u64)
                );
            }
        }
    });
}

/// Whether one more difference is told for `program` at this place of its `what`.
fn tells(program: u64, what: &'static str, place: usize) -> bool {
    type Told = (usize, BTreeMap<(u64, &'static str, usize), u32>);
    static SO_FAR: Mutex<Told> = Mutex::new((0, BTreeMap::new()));
    let mut so_far = SO_FAR.lock().unwrap_or_else(PoisonError::into_inner);
    let (all, each) = &mut *so_far;
    if *all >= TOLD {
        return false;
    }
    let of = each.entry((program, what, place)).or_default();
    *of += 1;
    let tells = *of <= TOLD_EACH;
    *all += usize::from(tells);
    tells
}

/// The last line of a run.
pub(super) fn say_end() {
    if on() {
        let [looked, blind, differing] = SEEN.each_ref().map(|n| n.load(Relaxed));
        tracing::info!(looked, blind, differing, "the card against the title's memory, by the end of the run");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (In a process of its own: what is kept is the whole program's.)
    #[test]
    fn a_range_the_card_has_not_got_is_known_with_who_announced_it_last() {
        if crate::host::test_card::apart_with(&[("JAXE_CONSTANT_PATHS", "2561af95")]) {
            return;
        }
        let list = crate::host::stand_in::install().new_list().unwrap();
        let (title, copy) = (vec![7u32; 64].leak(), vec![7u32; 64].leak());
        let at = title.as_ptr() as u64;
        let shadow = Arc::new(Shadow::of_memory(copy.as_mut_ptr().cast(), at, 256));
        std::mem::forget(shadow.clone());
        announced(at as usize, 64, Event::WriteBack);
        announced(at as usize + 64, 64, Event::Flip);
        parts(&[Region { name: "frame heap 1, buffer 0", from: at as usize - 16, to: at as usize + 256 }]);
        compared(&list, &shadow, 0x2561, "constants", at, 128);
        list.run_steps_for_test();
        let seen = || SEEN.each_ref().map(|n| n.load(Relaxed));
        assert_eq!(seen(), [1, 0, 0], "the same bytes");
        copy[3] = 9;
        compared(&list, &shadow, 0x2561, "constants", at + 16, 112);
        assert_eq!(seen(), [1, 0, 0], "nothing before the list goes out");
        list.run_steps_for_test();
        // (Both steps run again.)
        assert_eq!(seen(), [3, 0, 1], "the first range has the word, the second has not");
        let of = history(at + 12);
        assert!(of.starts_with("frame heap 1, buffer 0 at +0x1c; announced: [WriteBack in frame ") && !of.contains("Flip"), "{of}");
        assert!(history(at + 200).ends_with("announced: []"));
        for n in 1..=8 {
            assert_eq!(tells(1, "constants", 0), n <= TOLD_EACH, "{n}");
        }
        assert!(tells(1, "constants", 1) && tells(2, "constants", 0));
    }
}
