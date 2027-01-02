//! Whose bytes a program reads as its constants, and by which way they come to it.
//!
//! `JAXE_CONSTANT_PATHS=<hashes>` (the first digits of programs, four at least, with commas
//! between) says it in the log for these programs, once for each way: where a constant view reads
//! its bytes, whether the list it is in writes them, and whether work in flight does. For the
//! question whether a program that does not end counts to old bytes.
//!
//! `JAXE_LIST_CONSTANTS=1` closes the one gap that is known of. A constant view of memory that the
//! processor and the card share is filled by the processor when its list is submitted. What an
//! earlier submission writes is waited for or copied on the card. But what the same list writes
//! ahead of the read is not there yet at that time: the program gets what stood there before, last
//! frame's bytes in play and anything after a load. With the switch such a view is copied on the
//! card, where the list stands, as it is for memory that is the card's alone.
//!
//! Of the same programs every constant and every table that is no more than read is held against the
//! title's memory when the list goes out, and what differs is told (`super::fresh`).
//!
//! Both are off unless asked for.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::host::HostList;
use crate::shadow::Shadow;

/// How a constant view gets its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Way {
    /// Read where they are in the heap of the title's that is fed on the card.
    Heap,
    /// Read where they are in the buffer on the card.
    InPlace,
    /// Copied on the card, ahead of the read in the list.
    CardCopy,
    /// Copied on the card because this list writes them (`JAXE_LIST_CONSTANTS`).
    ListCopy,
    /// From the system copy of a piece, now.
    Piece,
    /// Filled by the processor from the title's memory, at the submission or the list's close.
    Filled,
    Zeros,
    NotKnown,
}

fn hashes(value: Option<&str>) -> Vec<String> {
    let value = value.unwrap_or_default().trim().to_ascii_lowercase();
    let digits = |s: &&str| (4..=16).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit());
    value.split(',').map(str::trim).filter(digits).map(str::to_owned).collect()
}

fn watched() -> &'static [String] {
    static WATCHED: OnceLock<Vec<String>> = OnceLock::new();
    WATCHED.get_or_init(|| {
        let watched = hashes(std::env::var("JAXE_CONSTANT_PATHS").ok().as_deref());
        if !watched.is_empty() {
            tracing::info!(?watched, "constants: whose bytes these programs read is said (JAXE_CONSTANT_PATHS)");
        }
        watched
    })
}

pub(super) fn any() -> bool {
    !watched().is_empty()
}

/// Whether a view of what its own list writes is copied on the card.
pub(super) fn from_the_list() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_LIST_CONSTANTS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("constants: what a list writes and reads is copied on the card between the two (JAXE_LIST_CONSTANTS)");
        }
        on
    })
}

thread_local! {
    /// The watched program whose stage is being bound on this thread, 0 for none, and how the view
    /// at hand came to its bytes.
    static NOW: Cell<(u64, Way)> = const { Cell::new((0, Way::NotKnown)) };
}

/// The views of a stage of program `hash` are bound next.
#[inline(always)]
pub(super) fn binds(hash: &str) {
    let watched = watched();
    if !watched.is_empty() {
        let it = watched.iter().any(|w| hash.starts_with(w.as_str()));
        NOW.set((if it { u64::from_str_radix(hash, 16).unwrap_or(1) } else { 0 }, Way::NotKnown));
    }
}

/// The view at hand gets its bytes by `way`.
#[inline(always)]
pub(super) fn by(way: Way) {
    let (program, _) = NOW.get();
    if program != 0 {
        NOW.set((program, way));
    }
}

/// Whether a watched program is being bound: then each of its views is asked about anew.
#[inline(always)]
pub(super) fn watching() -> bool {
    NOW.get().0 != 0
}

/// The watched program being bound reads `len` bytes at the title's `address` in a table, from `shadow`.
#[inline(always)]
pub(super) fn table(list: &HostList, shadow: &Arc<Shadow>, address: u64, len: u64) {
    let (program, _) = NOW.get();
    if program != 0 {
        super::fresh::compared(list, shadow, program, "table", address, len);
    }
}

/// The view at hand was of `size` bytes at the title's `address`, in `list`.
#[inline(always)]
pub(super) fn read(list: &HostList, root: bool, address: u64, size: u64) {
    let (program, way) = NOW.get();
    if program != 0 {
        NOW.set((program, Way::NotKnown));
        say(list, program, way, root, address, size);
        // (Filled by the processor at the submission itself: as the title has it.)
        if !matches!(way, Way::Filled | Way::Zeros)
            && let Some(shadow) = crate::shadow::find(address, size)
        {
            super::fresh::compared(list, &shadow, program, if root { "root constants" } else { "constants" }, address, size);
        }
    }
}

#[cold]
fn say(list: &HostList, program: u64, way: Way, root: bool, address: u64, size: u64) {
    type Told = (u64, Way, bool, u64, bool, bool);
    static TOLD: Mutex<BTreeSet<Told>> = Mutex::new(BTreeSet::new());
    let range = (address as usize, (address + size) as usize);
    let this_list = list.writes_declared(range.0, range.1);
    let in_flight = crate::host::flights_write(range.0, range.1);
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    if told.len() >= 256 || !told.insert((program, way, root, size, this_list, in_flight)) {
        return;
    }
    let mut bytes = [0u8; 16];
    let title = (size >= 16 && crate::host::read_into(address as *const u8, &mut bytes))
        .then(|| std::array::from_fn::<u32, 4, _>(|i| u32::from_le_bytes(bytes[4 * i..][..4].try_into().unwrap())));
    tracing::info!(
        ?way,
        root,
        written_by_this_list = this_list,
        written_in_flight = in_flight,
        frame = crate::frame::current(),
        ?title,
        "constants: {program:016x} reads {size} bytes at {address:#x}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_named_by_their_first_digits() {
        assert_eq!(hashes(Some(" 2CFA4A6A, 5661fc67ffeefd94 ,xyz1,abc,, ")), ["2cfa4a6a", "5661fc67ffeefd94"]);
        assert!(hashes(None).is_empty() && hashes(Some("")).is_empty());
        assert!(watched().is_empty() && !from_the_list(), "off in a run that does not ask");
        by(Way::Heap);
        assert_eq!(NOW.get(), (0, Way::NotKnown), "no program is watched");
    }

    /// What a list was declared to write, by any byte of the range, and not what it reads.
    #[test]
    fn a_list_knows_what_it_writes() {
        if crate::host::test_card::apart() {
            return;
        }
        let list = crate::host::stand_in::install().new_list().unwrap();
        let memory = vec![0u64; 64].leak();
        let at = memory.as_ptr() as usize;
        let shadow = std::sync::Arc::new(crate::shadow::Shadow::without_a_card(at as u64, 512));
        assert!(!list.writes_declared(at, at + 512));
        list.defer_gpu_write(&shadow, at + 64, 16);
        // (Not to be dropped.)
        std::mem::forget(shadow.clone());
        for (from, to, met) in [(0, 64, false), (0, 65, true), (72, 76, true), (79, 200, true), (80, 200, false)] {
            assert_eq!(list.writes_declared(at + from, at + to), met, "{from} to {to}");
        }
    }
}
