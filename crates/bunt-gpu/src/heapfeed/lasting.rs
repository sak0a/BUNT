//! The title's lasting data: the part of its graphics heap that is written
//! back whole once a frame (its `gpupool` region, 11.5 MiB), though 25 to
//! 130 of its 2,941 pages change from one frame to the next.
//!
//! The title says nothing of where it writes there, so all of it went to the
//! card with every write-back. `BUNT_FEED_CHANGED=1` watches it by pieces
//! ([`crate::watch::touched::Pieces`]): what nothing wrote since it last went up
//! is not sent. The bytes of title memory on the card are the same either
//! way, since a piece that is left out is one no write can have reached.
//!
//! What the card itself writes there is the one difference there could be:
//! all of the memory sent every frame puts the title's bytes back over it.
//! Pieces a list declares it writes are therefore always sent
//! ([`card_writes`]). A declaration over all of the region is a program that
//! stores by address, which says nothing of where: it is counted, and what
//! such a program wrote stays, as it does on the console, whose write-back
//! touches only lines the processor changed. `BUNT_FEED_CHECK=1` reads the
//! card's memory back over the closed pieces, a few each frame, and says
//! whether anything there is other than the title's. It says at its beginning
//! what it cannot see ([`check_says`]): where the heap goes through upload
//! memory, that is everything.
//!
//! After hustler-amd-steady f3f8029 (what is watched, and its measurement on
//! an RX 9070 XT) and 6f3bd62 (the look at the card), GPL-3.0-or-later.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use super::{Event, all_written, direct, made};
use crate::watch::touched::Pieces;

/// `BUNT_FEED_CHANGED=1`, asked at each write-back.
pub(crate) fn changed_only() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    let asked = crate::perf_flags::trial(&ON, "BUNT_FEED_CHANGED");
    crate::turns::on(crate::turns::Feature::FeedChanged, asked)
}

/// The region, watched from the first write-back with the switch on.
static WATCHED: OnceLock<Option<Arc<Pieces>>> = OnceLock::new();

fn watched() -> Option<&'static Arc<Pieces>> {
    WATCHED.get()?.as_ref()
}

/// Since the last line, in every build: write-backs of the region, its
/// bytes, those sent and in how many ranges; then lists' declared writes in
/// it, and those over all of it.
static SENT: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
const TIMES: usize = 0;
const WHOLE: usize = 1;
const BYTES: usize = 2;
const RANGES: usize = 3;
const CARD: usize = 4;
const BY_ADDRESS: usize = 5;

/// The title wrote its lasting data `[address, address + len)` back from its
/// caches: the bytes are final. As [`written`], for what changed of them.
pub fn written_lasting(address: usize, len: usize) {
    if len == 0 {
        return;
    }
    SENT[TIMES].fetch_add(1, Relaxed);
    SENT[WHOLE].fetch_add(len as u64, Relaxed);
    let mut sent = (0, 0);
    let mut send = |at: usize, n: usize| {
        let went = all_written(at, n, Event::WriteBack);
        if went {
            sent = (sent.0 + n as u64, sent.1 + 1);
        }
        went
    };
    let pieces = pieces_for(address, len);
    if checking() && made() {
        say_check(pieces.map(|p| p.count()));
    }
    match pieces {
        Some(pieces) => {
            pieces.changed(send);
            if checking() {
                check(pieces);
            }
        }
        // (All of it goes again with the next frame, whatever went now.)
        None => _ = send(address, len),
    }
    SENT[BYTES].fetch_add(sent.0, Relaxed);
    SENT[RANGES].fetch_add(sent.1, Relaxed);
}

/// The region's pieces, if only what changed is to be sent now. (Before the
/// card buffer is made nothing is sent, and its first fill carries all.)
fn pieces_for(address: usize, len: usize) -> Option<&'static Arc<Pieces>> {
    if !changed_only() || !made() {
        return None;
    }
    // Diagnostics: the watch that names writers protects the same pages.
    #[cfg(feature = "diagnostics")]
    if crate::writers::observing() {
        return None;
    }
    WATCHED
        .get_or_init(|| {
            let pieces = Pieces::new(address..address + len);
            tracing::info!(
                "the fed graphics heap: of the title's lasting data {address:#x}+{len:#x} only what is written goes up (BUNT_FEED_CHANGED)"
            );
            pieces
        })
        .as_ref()
        .filter(|p| p.all() == (address..address + len))
}

/// A list writes `[at, at + len)` of the fed heap's copy on the card.
pub(crate) fn card_writes(at: u64, len: u64) {
    let Some(pieces) = watched() else { return };
    let (all, from) = (pieces.all(), at as usize);
    let to = from.saturating_add(len as usize);
    if from >= all.end || to <= all.start {
        return;
    }
    if from <= all.start && to >= all.end {
        SENT[BY_ADDRESS].fetch_add(1, Relaxed);
    } else {
        SENT[CARD].fetch_add(1, Relaxed);
        pieces.keep_open(from, to);
    }
}

fn checking() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("BUNT_FEED_CHECK").is_ok_and(|v| v.trim() == "1"))
}

/// Closed pieces held against the card at each write-back.
const EACH: usize = 4;

/// What the check looks at and what it cannot see. `pieces`: how many are
/// watched, if any are. `mapped`: the processor can read the card's buffer.
fn check_says(pieces: Option<usize>, mapped: bool) -> String {
    match pieces {
        None => "sees nothing: the region goes up whole (BUNT_FEED_CHANGED is off, or it is not watched)",
        Some(_) if !mapped => {
            "sees nothing: the heap goes through upload memory here, and the processor cannot read the \
             card's buffer. A missing copy would not be found"
        }
        Some(n) => return format!(
            "holds {EACH} closed pieces a frame against the card, all {n} in {} frames. Not seen: pieces that are \
             open; what is wrong for less than such a round; a write of the kernel's that failed on a closed page; \
             the buffers of BUNT_UPLOAD_USED and BUNT_UPLOAD_RANGES; the table of BUNT_TABLE_CHANGED, which is held \
             against its buffer at every 64th copy",
            n.div_ceil(EACH)
        ),
    }
    .to_owned()
}

/// [`check_says`], each of its answers once (they change by turns).
fn say_check(pieces: Option<usize>) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let mapped = direct().is_some();
    let bit = 1 << (u64::from(pieces.is_some()) + u64::from(pieces.is_some() && mapped));
    if SAID.load(Relaxed) & bit != 0 || SAID.fetch_or(bit, Relaxed) & bit != 0 {
        return;
    }
    let says = check_says(pieces, mapped);
    if pieces.is_some() && mapped {
        tracing::info!("the title's lasting data: BUNT_FEED_CHECK=1 {says}");
    } else {
        tracing::warn!("the title's lasting data: BUNT_FEED_CHECK=1 {says}");
    }
}

/// Closed pieces held against the card's memory, and those that differed.
static CHECKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Closed pieces, a few at each call, held against the card's memory, which
/// is read over the bus: slow, for checks only.
fn check(pieces: &Pieces) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    static BESIDE: Mutex<[Vec<u8>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
    let (Some(card), heap) = (direct(), super::RANGE[0].load(Relaxed) as usize) else {
        return;
    };
    let mut beside = BESIDE.lock().unwrap_or_else(|e| e.into_inner());
    let [there, here] = &mut *beside;
    let from = NEXT.load(Relaxed);
    let mut seen = 0;
    let mut last = 0;
    pieces.each_closed(from, &mut |at, n, still| {
        there.resize(n, 0);
        here.resize(n, 0);
        // SAFETY: the card buffer is mapped over the whole heap for the run,
        // and the piece lies in it.
        unsafe {
            std::ptr::copy_nonoverlapping((card + at - heap) as *const u8, there.as_mut_ptr(), n)
        };
        // (The runtime may take the view away at any moment.)
        let read = crate::host::read_title(at as *const u8, here);
        let other = there.iter().zip(here.iter()).position(|(a, b)| a != b);
        // (Opened meanwhile: someone has written there since.)
        if read && still() {
            CHECKED[0].fetch_add(1, Relaxed);
            if let Some(i) = other
                && CHECKED[1].fetch_add(1, Relaxed) < 16
            {
                tracing::warn!(
                    at = format_args!("{:#x}", at + i),
                    region = format_args!("{:#x}", pieces.all().start),
                    "the title's lasting data: the card holds other bytes in a piece that was not sent (BUNT_FEED_CHECK)"
                );
            }
        }
        seen += 1;
        last = at + n;
        seen < EACH
    });
    NEXT.store(if seen < EACH { 0 } else { last }, Relaxed);
}

/// Per frame since the last line: what of the region went up.
pub(super) fn line(frames: f64) {
    let n: [u64; 6] = std::array::from_fn(|i| SENT[i].swap(0, Relaxed));
    if n[TIMES] == 0 {
        return;
    }
    let kb = |i: usize| n[i] as f64 / 1024.0 / frames;
    let text = format!(
        "the title's lasting data per frame: {:.0} of {:.0} KiB sent in {:.1} ranges",
        kb(BYTES),
        kb(WHOLE),
        n[RANGES] as f64 / frames
    );
    let Some(pieces) = watched() else {
        tracing::debug!("{text} (BUNT_FEED_CHANGED off)");
        return;
    };
    let [faults, closed, told, missed] = pieces.take_counts();
    let [now, kept] = pieces.closed_and_kept();
    let checked = match (checking(), direct()) {
        (false, _) => "not held against the card (BUNT_FEED_CHECK)".to_owned(),
        (_, None) => "cannot be held against the card here".to_owned(),
        _ => format!(
            "held against the card since the start: {}, other {}",
            CHECKED[0].load(Relaxed),
            CHECKED[1].load(Relaxed)
        ),
    };
    tracing::info!(
        "{text}; pieces of 16 KiB: {now} closed, {:.1} opened by a write, {:.1} closed, {:.1} opened as told; {missed} \
         ranges did not go and go again; {kept} stay open for the card's writes, declared {} times and {} times over \
         all of it; {checked}",
        faults as f64 / frames,
        closed as f64 / frames,
        told as f64 / frames,
        n[CARD],
        n[BY_ADDRESS],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_says_what_it_cannot_see() {
        for mapped in [false, true] {
            let off = check_says(None, mapped);
            assert!(off.starts_with("sees nothing: the region goes up whole"));
        }
        let queued = check_says(Some(735), false);
        assert!(queued.starts_with("sees nothing: the heap goes through upload memory"));
        let mapped = check_says(Some(735), true);
        assert!(mapped.contains("all 735 in 184 frames"));
        for unseen in [
            "BUNT_UPLOAD_USED",
            "BUNT_UPLOAD_RANGES",
            "BUNT_TABLE_CHANGED",
            "kernel",
        ] {
            assert!(mapped.contains(unseen), "{unseen}");
        }
    }

    /// The host makes no upload memory: nothing of the region goes, so nothing
    /// of it may count as being on the card.
    #[test]
    fn what_found_no_upload_memory_is_not_taken_for_sent() {
        // (The feed is the process's, and here no device is.)
        if crate::host::test_card::apart() {
            return;
        }
        // SAFETY: this process is the test's alone.
        unsafe { std::env::set_var("BUNT_FEED_CHANGED", "1") };
        let mut memory = vec![0u8; (1 << 20) + (64 << 10)];
        let start = (memory.as_mut_ptr() as usize).next_multiple_of(64 << 10);
        super::super::fed_without_a_card(start, 1 << 20);
        super::super::hooked();
        for frame in 0..200u32 {
            // SAFETY: the test's memory.
            unsafe { ((start + 0x9000) as *mut u8).write_volatile(frame as u8) };
            written_lasting(start, 1 << 20);
        }
        let pieces = watched().expect("the region is watched");
        assert_eq!(
            (pieces.closed_and_kept(), super::super::queued()),
            ([0, 0], false)
        );
        // Every frame's one range, and none goes.
        assert_eq!(pieces.take_counts()[3], 200);
        // Without the watch it is the same: all of it, every frame.
        assert_eq!(
            (SENT[TIMES].load(Relaxed), SENT[BYTES].load(Relaxed)),
            (200, 0)
        );
        std::mem::forget(memory);
    }
}
