//! What of a buffer object goes up at a write lock's close.
//!
//! The title fills some 47 MiB of buffers anew every frame, each as large as
//! the most it may ever hold, and closes them without a word on how much it
//! wrote: all of each went up, 20 MiB a frame, 7 % of it other bytes than
//! before. Two ways to send less, both off by default. The bytes on the card
//! are the same with either:
//!
//! - `JAXE_UPLOAD_USED=1`: what lies behind the part in use is closed to
//!   writes ([`crate::watch::touched::Refilled`]) and is not sent, not even
//!   read. For buffers of 64 KiB and more that were closed [`KNOWN`] times.
//! - `JAXE_UPLOAD_RANGES=1`: the object is read, compared with what went up
//!   last, and the unchanged ends are left out ([`super::ranges`]). For
//!   objects of 4 KiB to 2 MiB. Cards of the RX 6000 series have it by their
//!   profile (`crate::cardmem::radeon`). It sends the least and costs the
//!   way through the object and what went up last in the PC's memory, on the
//!   title's thread.
//!
//! With both on, a buffer the first one watches is not compared.
//!
//! Both serve the copies that go up through upload memory and those written
//! in place over the bus (`JAXE_OBJECT_DIRECT=1`, [`super::objdirect`]: what
//! the launcher asks for on Radeon cards of the RX 6000 series and later).
//!
//! After hustler-amd-steady 01e8d94 (`system/used.rs`, GPL-3.0-or-later),
//! which measured the first way together with a table's changed entries:
//! 18.84 to 18.17 ms on an RX 9070 XT with a Ryzen 7 5800X.

use std::ops::Range;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use super::ranges::History;
use crate::bufobj::{Object, Sent};
use crate::turns::{Feature, named, on};
use crate::watch::touched::{Refilled, Watched};

/// The ways on at a close, asked once for each.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Ways {
    part_in_use: bool,
    compare: bool,
}

pub(super) fn ways() -> Ways {
    static USED: OnceLock<bool> = OnceLock::new();
    let used = crate::perf_flags::trial(&USED, "JAXE_UPLOAD_USED");
    let compare = ranges_asked() || crate::cardmem::radeon::tuning().upload_ranges;
    Ways {
        part_in_use: on(Feature::UploadUsed, used),
        compare: on(Feature::UploadRanges, compare),
    }
}

fn ranges_asked() -> bool {
    static RANGES: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::trial(&RANGES, "JAXE_UPLOAD_RANGES")
}

/// Whether an object made now keeps what went up last, for a compare: as the
/// run began, not as a turn has it at the moment. (The RX 6000 profile has it
/// for the copies that are not written in place.)
pub(super) fn may_compare(in_place: bool) -> bool {
    ranges_asked()
        || named(Feature::UploadRanges)
        || !in_place && crate::cardmem::radeon::tuning().upload_ranges
}

/// [`ways`] for the test of the turns.
#[cfg(test)]
pub(crate) fn close_ways() -> [bool; 2] {
    let w = ways();
    [w.part_in_use, w.compare]
}

/// [`may_compare`] for the same test.
#[cfg(test)]
pub(crate) fn image_kept() -> bool {
    may_compare(true)
}

/// Closes after which a buffer counts as one the title fills again and
/// again.
const KNOWN: u32 = 8;

/// Of a buffer object's copy: its closes so far, and what watches it.
#[derive(Default)]
pub(super) struct Used {
    closes: AtomicU32,
    watched: OnceLock<Option<Watched>>,
}

impl Used {
    /// At a close of `object`: the parts of it whose bytes can differ from
    /// what was sent before, as offsets. `None`: not known, all of them.
    fn parts(&self, object: &Object, ways: Ways) -> Option<[Range<usize>; 2]> {
        // (While this is off all of an object goes up, and what is closed
        // stays right: a write opens it whether asked for or not.)
        // Diagnostics: the watch that names writers protects these pages.
        #[cfg(feature = "diagnostics")]
        if crate::writers::observing() {
            return None;
        }
        if !ways.part_in_use || self.closes.fetch_add(1, Relaxed) < KNOWN {
            return None;
        }
        let watched = self.watched.get_or_init(|| {
            // Plain memory the title committed for good: no view, no guard.
            crate::regions::in_committed_heap(object.start, object.len)
                .then(|| Refilled::new(object.start..object.start + object.len))
                .flatten()
        });
        let parts = watched.as_ref()?.written();
        let [faults, tries] = watched.as_ref()?.take_counts();
        SENT[FAULTS].fetch_add(faults, Relaxed);
        SENT[TRIES].fetch_add(tries, Relaxed);
        Some(parts)
    }

    /// The last parts could not all be read. (A close that found no upload
    /// memory never came to [`Used::parts`]: what was open then is still.)
    fn start_over(&self) {
        if let Some(Some(watched)) = self.watched.get() {
            watched.start_over();
        }
    }

    /// The title gives the object's memory back.
    pub(super) fn end(&self) {
        if let Some(Some(watched)) = self.watched.get() {
            watched.end();
        }
    }
}

/// Puts `object`'s bytes as they are now into `into`, upload memory for all
/// of it or the card's copy itself: the parts that are returned (offsets, the
/// second behind the first), which are all that can differ from what the
/// card's copy holds once the uploads before this one have landed. Called in
/// the order they land: under the uploads' lock, and for a copy that is
/// written in place under its own.
pub(super) fn stage(
    object: &Object,
    why: Sent,
    used: &Used,
    history: Option<&Mutex<History>>,
    ways: Ways,
    into: &mut [u8],
) -> [Range<usize>; 2] {
    let whole = [0..into.len(), 0..0];
    let close = matches!(why, Sent::Close);
    let mut history = history.map(|h| h.lock().unwrap_or_else(|e| e.into_inner()));
    let (parts, how) = if close && let Some(parts) = used.parts(object, ways) {
        if !write_parts(object, why, into, &parts) {
            used.start_over();
        }
        (parts, How::PartInUse)
    } else if let Some(h) = history.as_deref_mut().filter(|_| ways.compare) {
        let changed = h.stage(into, |at, to| read_title(object, at, to));
        crate::bufobj::sent_range(object, why, h.current(), changed.len());
        ([changed, 0..0], How::Compared)
    } else {
        super::write_object(object, why, into);
        (whole, How::Whole)
    };
    if how != How::Compared
        && let Some(h) = &mut history
    {
        h.forget();
    }
    if close {
        sent(into.len() as u64, &parts, how);
    }
    parts
}

/// `object`'s bytes from the offset `at` on; false if they cannot be read.
fn read_title(object: &Object, at: usize, to: &mut [u8]) -> bool {
    #[cfg(test)]
    if tests::UNREADABLE.get() {
        return false;
    }
    crate::host::read_title((object.start + at) as *const u8, to)
}

/// [`super::write_object`] for these parts of it (offsets): the rest of `into`
/// stays as it is and is not sent. False if some could not be read: they are
/// zeros.
fn write_parts(object: &Object, why: Sent, into: &mut [u8], parts: &[Range<usize>]) -> bool {
    let mut read = true;
    for part in parts.iter().filter(|p| !p.is_empty()) {
        let to = &mut into[part.clone()];
        if !read_title(object, part.start, to) {
            to.fill(0);
            read = false;
        }
    }
    let sent = parts.iter().map(|p| p.len()).sum();
    #[cfg(feature = "diagnostics")]
    {
        let mut beside = vec![0u8; into.len()];
        if !crate::host::read_title(object.start as *const u8, &mut beside) {
            beside.fill(0);
        }
        crate::bufobj::sent_range(object, why, &beside, sent);
    }
    #[cfg(not(feature = "diagnostics"))]
    crate::bufobj::sent_range(object, why, into, sent);
    read
}

/// A buffer object of the title's: the one made, not another that lies at
/// its address later.
pub struct BufferMark(Weak<Object>);

/// The buffer object of `crate::bufobj`'s class that holds title address
/// `at`, if there is one: memory only the title's threads write.
pub fn buffer_mark(at: usize) -> Option<BufferMark> {
    let object = crate::bufobj::holding(at).filter(|o| o.in_class())?;
    Some(BufferMark(Arc::downgrade(&object)))
}

impl BufferMark {
    /// Whether it still holds `at` and nothing but the title wrote it.
    pub fn is_at(&self, at: usize) -> bool {
        // (The count keeps the object's own memory, so no other object can
        // have its address.)
        crate::bufobj::holding(at)
            .is_some_and(|o| o.in_class() && std::ptr::eq(Arc::as_ptr(&o), self.0.as_ptr()))
    }
}

/// Since the last line, in every build: closes that sent, their objects'
/// bytes, the bytes sent and their ranges; closes that knew the part in use
/// and closes that compared; then pages opened by a write, and tries to
/// close more.
static SENT: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const TIMES: usize = 0;
const WHOLE: usize = 1;
const BYTES: usize = 2;
const PIECES: usize = 3;
const KNEW: usize = 4;
const COMPARED: usize = 5;
const FAULTS: usize = 6;
const TRIES: usize = 7;

/// How the parts to send were found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Whole,
    PartInUse,
    Compared,
}

/// A close of an object of `whole` bytes sent `parts` of it.
fn sent(whole: u64, parts: &[Range<usize>], how: How) {
    SENT[TIMES].fetch_add(1, Relaxed);
    SENT[WHOLE].fetch_add(whole, Relaxed);
    SENT[BYTES].fetch_add(parts.iter().map(|p| p.len() as u64).sum(), Relaxed);
    SENT[PIECES].fetch_add(
        parts.iter().filter(|p| !p.is_empty()).count() as u64,
        Relaxed,
    );
    match how {
        How::Whole => {}
        How::PartInUse => _ = SENT[KNEW].fetch_add(1, Relaxed),
        How::Compared => _ = SENT[COMPARED].fetch_add(1, Relaxed),
    }
}

pub(super) fn line(frames: f64) {
    let n: [f64; 8] = std::array::from_fn(|i| SENT[i].swap(0, Relaxed) as f64 / frames);
    if n[TIMES] == 0.0 {
        return;
    }
    let text = format!(
        "buffer objects at write locks' closes per frame: {:.2} of {:.2} MiB sent, in {:.1} ranges at {:.1} closes; {:.1} by \
         the part in use ({:.2} opened by a write, {:.2} tries to close more), {:.1} by a compare",
        n[BYTES] / f64::from(1 << 20),
        n[WHOLE] / f64::from(1 << 20),
        n[PIECES],
        n[TIMES],
        n[KNEW],
        n[FAULTS],
        n[TRIES],
        n[COMPARED],
    );
    let Ways {
        part_in_use,
        compare,
    } = ways();
    if part_in_use || compare {
        tracing::info!("{text}");
    } else {
        tracing::debug!("{text}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_buffer_made_anew_at_the_same_address_is_another() {
        let at = 0x7180_0000_0000usize;
        let make = || {
            let heap = crate::bufobj::Heap::WcHeap;
            Object::new(at, 0x1000, 0, 0, heap, false, false)
        };
        assert!(buffer_mark(at).is_none());
        crate::bufobj::created(&make());
        let mark = buffer_mark(at + 0x40).unwrap();
        assert!(mark.is_at(at) && mark.is_at(at + 0xFFF) && !mark.is_at(at + 0x1000));
        crate::bufobj::released(at);
        assert!(!mark.is_at(at));
        crate::bufobj::created(&make());
        assert!(!mark.is_at(at) && buffer_mark(at).unwrap().is_at(at));
        // Written by someone else as well from now on.
        let now = buffer_mark(at).unwrap();
        crate::bufobj::layer_writes(at + 9, 1);
        assert!(!now.is_at(at) && buffer_mark(at).is_none());
        crate::bufobj::released(at);
    }

    /// The image a compare goes by is of the last close it saw. What went up
    /// another way since is not in it.
    #[test]
    fn bytes_that_change_back_while_the_compare_rests_are_sent() {
        let mut title = vec![1u8; 9000];
        let (at, heap) = (title.as_ptr() as usize, crate::bufobj::Heap::Coherent);
        let object = Object::new(at, title.len(), 0, 0, heap, false, false);
        let (used, history) = (Used::default(), Mutex::new(History::new(9000).unwrap()));
        let mut card = vec![0u8; title.len()];
        let mut close = |value: u8, compare: bool| {
            title[4321] = value;
            let ways = Ways {
                part_in_use: false,
                compare,
            };
            stage(&object, Sent::Close, &used, Some(&history), ways, &mut card);
            card == title
        };
        assert!(close(1, true) && close(2, true));
        assert!(close(3, false) && close(2, true), "taken for unchanged");
    }

    thread_local! {
        /// Title memory cannot be read. (Wine reads pages with nothing behind
        /// them as zeros where Windows refuses.)
        pub(super) static UNREADABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// A close that found no upload memory sent nothing and is not counted:
    /// what was open and what went up last stand as before, for the next one.
    #[test]
    fn a_close_that_found_no_upload_memory_changes_nothing() {
        use crate::shadow::{Shadow, Upload, owned_upload};
        // (Here no device is, so the host makes none.)
        if crate::host::test_card::apart() {
            return;
        }
        for var in ["JAXE_UPLOAD_USED", "JAXE_UPLOAD_RANGES"] {
            // SAFETY: this process is the test's alone.
            unsafe { std::env::set_var(var, "1") };
        }
        let title = vec![1u8; 100_000];
        let (at, heap) = (title.as_ptr() as usize, crate::bufobj::Heap::Coherent);
        let object = Object::new(at, title.len(), 0, 0, heap, false, false);
        let mut shadow = Shadow::without_a_card(at as u64, title.len() as u64);
        shadow.uploaded = Some(object);
        let mut history = History::new(title.len() as u64).unwrap();
        history.stage(&mut vec![0u8; title.len()], |_, to| {
            to.fill(9);
            true
        });
        shadow.history = Some(Box::new(Mutex::new(history)));
        let shadow = std::mem::ManuallyDrop::new(Arc::new(shadow));
        for why in [Upload::First, Upload::Written, Upload::Written] {
            owned_upload(&shadow, why);
        }
        assert_eq!(shadow.filled.closes.load(Relaxed), 0);
        let mut history = shadow.history.as_ref().unwrap().lock().unwrap();
        // It is compared with what went up last, the nines, not with these.
        let mut upload = vec![0u8; title.len()];
        let whole = history.stage(&mut upload, |from, to| {
            to.copy_from_slice(&title[from..from + to.len()]);
            true
        });
        assert_eq!(whole, 0..title.len());
    }

    /// While the title's bytes cannot be read zeros go up for them. What is
    /// closed meanwhile is among them.
    #[test]
    fn a_part_that_could_not_be_read_is_sent_again() {
        use windows_sys::Win32::System::Memory::*;
        const LEN: usize = 400_000;
        // SAFETY: committed memory of the test's, never given back.
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                LEN,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        } as usize;
        crate::regions::reserved(at, LEN, 0x3000, 0x183, 0x2_2004, false);
        let heap = crate::bufobj::Heap::Coherent;
        let object = Object::new(at, LEN, 0, 0, heap, false, false);
        // SAFETY: the test's memory, which nothing else writes.
        unsafe { std::ptr::write_bytes(at as *mut u8, 7, LEN) };
        for compare in [false, true] {
            let used = Used::default();
            let history = Mutex::new(History::new(LEN as u64).unwrap());
            let mut card = vec![0u8; LEN];
            let ways = Ways {
                part_in_use: !compare,
                compare,
            };
            let mut close = || {
                stage(&object, Sent::Close, &used, Some(&history), ways, &mut card);
                card.iter().filter(|&&b| b != 7).count()
            };
            (0..KNOWN + 2).for_each(|_| assert_eq!(close(), 0));
            UNREADABLE.set(true);
            (0..60).for_each(|_| assert_eq!(close(), LEN));
            UNREADABLE.set(false);
            assert_eq!(close(), 0, "zeros that stay on the card");
            used.end();
        }
    }

    /// Buffers of the title's heap, filled and closed while both ways are
    /// turned on and off in every order: the card holds the title's bytes
    /// after each close.
    #[test]
    fn a_close_sends_every_changed_byte_whichever_way_is_on() {
        use windows_sys::Win32::System::Memory::*;
        const LENS: [usize; 4] = [700_001, 70_000, (2 << 20) + 5, 9_000];
        let len = LENS.iter().sum::<usize>() + 0x1_0000;
        // SAFETY: committed memory of the test's, never given back: the
        // reservation below stands for the run.
        let heap = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                len,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        } as usize;
        crate::regions::reserved(heap, len, 0x3000, 0x183, 0x2_2004, false);
        let mut at = heap + 0x30;
        let mut buffers: Vec<_> = LENS
            .iter()
            .map(|&len| {
                let heap = crate::bufobj::Heap::Coherent;
                let object = Object::new(at, len, 0, 0, heap, false, false);
                at += len;
                let history = History::new(len as u64).map(Mutex::new);
                (object, Used::default(), history, vec![0xEEu8; len])
            })
            .collect();
        assert!(buffers[2].2.is_none(), "too large to compare");
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut sent = [(0, 0); 4];
        for round in 0..8_000usize {
            let mode = round / 400 % 4;
            let ways = Ways {
                part_in_use: mode & 1 != 0,
                compare: mode & 2 != 0,
            };
            let (object, used, history, card) = &mut buffers[round % LENS.len()];
            let part = object.len / 10 * (1 + (round / 2500) % 3);
            for _ in 0..dice(5) {
                let far = dice(900) == 0;
                let off = dice(if far { object.len } else { part });
                let n = dice(300).min(object.len - off);
                // SAFETY: inside the buffer; what is closed opens.
                unsafe {
                    std::ptr::write_bytes((object.start + off) as *mut u8, dice(256) as u8, n)
                };
            }
            if dice(50) == 0 {
                // On the last page, which it shares and which never closes.
                let last = (object.start + object.len - 1) as *mut u8;
                // SAFETY: the buffer's last byte.
                unsafe { last.write(dice(256) as u8) };
            }
            let why = if round < LENS.len() {
                Sent::First
            } else {
                Sent::Close
            };
            // Through upload memory, whose other bytes nobody looks at, or
            // into the card's copy where it lies.
            let in_place = dice(2) == 0;
            let mut upload = vec![0x77u8; if in_place { 0 } else { object.len }];
            let into = if in_place { &mut *card } else { &mut upload };
            let parts = stage(object, why, used, history.as_ref(), ways, into);
            for p in parts.into_iter().filter(|p| !p.is_empty()) {
                sent[mode].0 += p.len();
                if !in_place {
                    card[p.clone()].copy_from_slice(&upload[p]);
                }
            }
            sent[mode].1 += object.len;
            // SAFETY: the buffer, which nothing writes just now.
            let title =
                unsafe { std::slice::from_raw_parts(object.start as *const u8, object.len) };
            assert!(card[..] == *title, "round {round}");
        }
        let share = sent.map(|(n, all)| 100.0 * n as f64 / all as f64);
        let [off, in_use, compared, both] = share;
        println!(
            "% of the bytes sent: off {off:.0}, in use {in_use:.0}, compared {compared:.0}, both {both:.0}"
        );
        assert!(off == 100.0 && in_use < 75.0 && compared < 90.0 && both < 75.0);
        buffers.iter().for_each(|b| b.1.end());
        // SAFETY: open again, all of it.
        unsafe { std::ptr::write_bytes(heap as *mut u8, 1, len) };
    }
}
