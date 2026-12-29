//! A set of the title's records stays below the 64 KiB its fields can count.
//!
//! The title keeps small records of many kinds in sets. A set has one buffer,
//! which grows as records come in, and says in fields of 16 bits how much of
//! it is used and how large it is. The size to grow to is worked out in 32
//! bits (`title+0x4da2e30`), so a set past 0FFE0h bytes gets the size of a
//! nearly empty one, and the records that follow are written up to 64 KiB
//! below its buffer. Of most kinds a set keeps one record for each key. Of
//! kind 1Ah it keeps all that are put there, 30h bytes each, until it is
//! emptied: 1,365 of them fill it.
//!
//! The function that puts a record of that kind in a set (`title+0x4e4e010`)
//! is entered here first. When the set has no room for one more, the records
//! that are over already are taken out by the title's own function. If the
//! rest leaves no room either, the oldest of kind 1Ah are ended before that,
//! by the title's own function too, until they take half the room they may
//! have. Others only go if the set is full without any of that kind. A set
//! whose records do not add up is left alone. Below 0FF00h bytes nothing
//! changes. With the guard a full set loses its oldest records. Without it
//! the title writes them, and what follows, over other memory.
//!
//! The fault was found by the larp-more-better authors, by reading the code.
//! This follows Tequila (`recguard.rs`, with its correction 8a65aaa4: other
//! kinds last) and LarpCity (`hooks.rs`: a set with records that are over is
//! always cleared of them). Clancy (`record_set.rs`) compares the same code.
//! All are GPL-3.0-or-later.

use super::Image;
use crate::callhook::{self, Regs};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub(super) const SWITCH: &str = "JAXE_RECORD_SET_GUARD";

/// `fn(set, ...)`, puts a record of kind 1Ah in a set: `push r14`;
/// `push rsi`; `push rdi`; `push rbx`; `sub rsp, 28h`; `mov r14, r9`;
/// `mov rbx, r8`; `mov r8b, 1Ah`; `mov r9b, 20h`; `mov rsi, rcx`; the call of
/// the function that puts any record there, with 20h bytes behind its head.
const PUT: usize = 0x4E4_E010;
const PUT_CODE: [u8; 29] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x4D, 0x89, 0xCE, 0x4C, 0x89, 0xC3, 0x41,
    0xB0, 0x1A, 0x41, 0xB1, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x63, 0x4D, 0xF5, 0xFF,
];
/// The instructions in front of the first `mov`.
const PUT_ENTRY: usize = 9;
/// `fn(record)`, ends a record: kind 0, no key, and what it held let go if
/// its flag 1000h says so.
const END: usize = 0x4E4_E790;
const END_CODE: [u8; 36] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x0F, 0xB7, 0x41, 0x0C, 0xA9, 0x00, 0x10, 0x00, 0x00, 0x75, 0x1A,
    0x25, 0xFF, 0xEF, 0x00, 0x00, 0xC7, 0x41, 0x08, 0x00, 0x00, 0x00, 0x00, 0xC6, 0x41, 0x0F, 0x00,
    0x66, 0x89, 0x41, 0x0C,
];
/// Its call that lets go: `mov rcx, rsi`; `call`.
const LET_GO: usize = 0x4E4_E7BA;
const LET_GO_CODE: [u8; 8] = [0x48, 0x89, 0xCE, 0xE8, 0xDE, 0x34, 0xF8, 0xFF];
/// `fn(set)`, takes the records that are over out of a set.
const CLEAR_OUT: usize = 0x529_6600;
const CLEAR_OUT_CODE: [u8; 16] = [
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x18,
];
/// Where a set that grows gets its size: `mov [r14+8], rbx`;
/// `mov [r14+28h], di`.
const GROWN: usize = 0x4DA_2EAC;
const GROWN_CODE: [u8; 9] = [0x49, 0x89, 0x5E, 0x08, 0x66, 0x41, 0x89, 0x7E, 0x28];
/// Where the search for a second record of a key passes over this kind:
/// `cmp bl, 1Ah`; `je`.
const PASSED_OVER: usize = 0x4E4_E59E;
const PASSED_OVER_CODE: [u8; 5] = [0x80, 0xFB, 0x1A, 0x74, 0xB8];
const SITES: [(usize, &[u8]); 6] = [
    (PUT, &PUT_CODE),
    (END, &END_CODE),
    (LET_GO, &LET_GO_CODE),
    (CLEAR_OUT, &CLEAR_OUT_CODE),
    (GROWN, &GROWN_CODE),
    (PASSED_OVER, &PASSED_OVER_CODE),
];

/// In a set: its buffer (`u64`), its records, the bytes they take and the
/// buffer's size (`u16`). The records lie at the buffer's end, the newest
/// first.
const BUFFER: usize = 0x8;
const COUNT: usize = 0x24;
const USED: usize = 0x26;
const SIZE: usize = 0x28;
/// In a record: its length and kind (`u8`). The kind is 0 once it is over.
const HEAD: usize = 0x10;
const LENGTH: usize = 0xE;
const KIND: usize = 0xF;
const KINDS: u8 = 0x24;
/// The kind of which a set keeps all.
const KEPT: u8 = 0x1A;
const KEPT_LENGTH: usize = 0x30;

/// Bytes a set may take. The title would still count some more.
const MOST: usize = 0xFF00;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// Sets that had no room for one more, those whose records do not add up,
/// and those that had no room after this either.
static FULL: AtomicU64 = AtomicU64::new(0);
static ODD: AtomicU64 = AtomicU64::new(0);
static STILL_FULL: AtomicU64 = AtomicU64::new(0);

thread_local! {
    /// The title's functions run for the guard on this thread.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

/// Whether `used` bytes leave no room for one record more.
fn full(used: usize) -> bool {
    used + KEPT_LENGTH > MOST
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Record {
    at: usize,
    length: usize,
    kind: u8,
}

/// The records of the set at `set`, the newest first. None if they do not
/// add up to what the set says of them.
///
/// # Safety
/// `set` is a set of the title that this thread is putting a record in.
unsafe fn records(set: usize) -> Option<Vec<Record>> {
    // SAFETY: the set's own fields.
    let field = |at: usize| usize::from(unsafe { ((set + at) as *const u16).read() });
    // SAFETY: as above.
    let buffer = unsafe { ((set + BUFFER) as *const usize).read() };
    let (count, used, size) = (field(COUNT), field(USED), field(SIZE));
    if buffer == 0 || used > size || count * HEAD > used {
        return None;
    }
    let end = buffer + size;
    let mut at = end - used;
    let mut records = Vec::with_capacity(count);
    for _ in 0..count {
        if at + HEAD > end {
            return None;
        }
        // SAFETY: inside the set's buffer.
        let (length, kind) = unsafe {
            let length = ((at + LENGTH) as *const u8).read();
            (usize::from(length), ((at + KIND) as *const u8).read())
        };
        if length < HEAD || kind > KINDS || at + length > end {
            return None;
        }
        records.push(Record { at, length, kind });
        at += length;
    }
    (at == end).then_some(records)
}

/// Which of `records`, the newest first, to end so that one more has room:
/// none if the ones that are not over leave enough.
fn to_end(records: &[Record]) -> Vec<Record> {
    let bytes = |of: &dyn Fn(&Record) -> bool| -> usize {
        let of = records.iter().filter(|r| r.kind != 0 && of(r));
        of.map(|r| r.length).sum()
    };
    let (mut kept, mut others) = (bytes(&|r| r.kind == KEPT), bytes(&|r| r.kind != KEPT));
    let mut end = Vec::new();
    if !full(kept + others) {
        return end;
    }
    let oldest_first = || records.iter().rev().filter(|r| r.kind != 0);
    let half = MOST.saturating_sub(others) / 2;
    for &record in oldest_first().filter(|r| r.kind == KEPT) {
        if kept <= half {
            break;
        }
        kept -= record.length;
        end.push(record);
    }
    // Of these each is the only one of its key.
    for &record in oldest_first().filter(|r| r.kind != KEPT) {
        if !full(kept + others) {
            break;
        }
        others -= record.length;
        end.push(record);
    }
    end
}

/// Before the title puts a record of kind [`KEPT`] in the set in `rcx`.
unsafe extern "C" fn before_put(regs: *mut Regs) {
    // SAFETY: the thunk's saved registers.
    let set = unsafe { (*regs).rcx } as usize;
    // SAFETY: the set the title puts a record in next.
    let used = || usize::from(unsafe { ((set + USED) as *const u16).read() });
    // What cannot be a set is for the title.
    if set == 0 || !set.is_multiple_of(8) || !full(used()) || BUSY.replace(true) {
        return;
    }
    // SAFETY: as above.
    unsafe { make_room(set) };
    BUSY.set(false);
}

/// Makes room for one record more in the set at `set`.
///
/// # Safety
/// `set` is a set of the title that this thread is putting a record in.
#[cold]
unsafe fn make_room(set: usize) {
    // SAFETY: by contract.
    let Some(before) = (unsafe { records(set) }) else {
        let odd = ODD.fetch_add(1, Ordering::Relaxed) + 1;
        if odd.is_power_of_two() {
            tracing::warn!(
                odd,
                "guard: a full set of records does not add up and is left as it is ({SWITCH})"
            );
        }
        return;
    };
    let ended = to_end(&before);
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the title's own two functions, compared in `install`, each
    // with one address: records of this set that are not over, then the set,
    // on the thread that puts a record there. The title does both itself
    // when a set grows.
    unsafe {
        let end: extern "system" fn(usize) = std::mem::transmute(base + END);
        let clear_out: extern "system" fn(usize) = std::mem::transmute(base + CLEAR_OUT);
        ended.iter().for_each(|record| end(record.at));
        clear_out(set);
    }
    // SAFETY: by contract.
    let after = unsafe { records(set) };
    let room = after
        .as_ref()
        .is_some_and(|after| !full(after.iter().map(|r| r.length).sum()));
    let times = FULL.fetch_add(1, Ordering::Relaxed) + 1;
    if room && times.is_power_of_two() {
        tracing::warn!(
            times,
            records = before.len(),
            ended = ended.len(),
            left = after.map_or(0, |after| after.len()),
            "guard: a set of records was full; its oldest made room ({SWITCH})"
        );
    }
    if !room {
        let still_full = STILL_FULL.fetch_add(1, Ordering::Relaxed) + 1;
        if still_full.is_power_of_two() {
            tracing::error!(
                still_full,
                "guard: a full set of records has no room after its oldest were ended ({SWITCH})"
            );
        }
    }
}

/// Enters the title's function that puts a record in a set here first.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    BASE.store(image.base, Ordering::Relaxed);
    // SAFETY: the function's first instructions, compared above, whole and
    // with no address in them; no thread runs the title yet.
    unsafe { callhook::hook_entry(image.base + PUT, &PUT_CODE[..PUT_ENTRY], before_put) }
        .map_err(|why| format!("title+{PUT:#x}: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records of `kinds`, the newest first, each `length` long.
    fn some(kinds: impl IntoIterator<Item = u8>, length: usize) -> Vec<Record> {
        let record = |(n, kind)| Record {
            at: n * length,
            length,
            kind,
        };
        kinds.into_iter().enumerate().map(record).collect()
    }

    fn bytes(records: &[Record]) -> usize {
        records.iter().map(|r| r.length).sum()
    }

    #[test]
    fn a_set_with_room_loses_nothing() {
        assert!(to_end(&[]).is_empty());
        // 1,359 records of 30h take FED0h bytes.
        let most = some([KEPT; 1359], 0x30);
        assert_eq!(bytes(&most), MOST - KEPT_LENGTH);
        assert!(to_end(&most).is_empty());
        // More than fit, but half of them are over.
        let over = some((0..1365).map(|n| if n % 2 == 0 { KEPT } else { 0 }), 0x30);
        assert!(to_end(&over).is_empty());
    }

    #[test]
    fn a_full_set_loses_the_older_half() {
        let all = some([KEPT; 1360], 0x30);
        let ended = to_end(&all);
        assert_eq!(ended.len(), 680);
        assert!(all[680..].iter().rev().eq(ended.iter()), "the oldest first");
    }

    #[test]
    fn other_kinds_stay_while_there_are_records_of_this_one() {
        // The oldest are of kind 3, each the only one of its key.
        let kinds = || (0..1360).map(|n| if n < 460 { KEPT } else { 3 });
        let all = some(kinds(), 0x30);
        let ended = to_end(&all);
        assert!(ended.iter().all(|r| r.kind == KEPT));
        // They keep half of what the others leave of the room.
        let others = 900 * 0x30;
        let kept = 460 * 0x30 - bytes(&ended);
        let half = (MOST - others) / 2;
        assert!((half - 0x30..=half).contains(&kept), "{kept} of {half}");
    }

    #[test]
    fn other_kinds_go_only_to_make_room_for_one() {
        let ended = to_end(&some([3; 1361], 0x30));
        assert_eq!(ended.len(), 2);
        assert_eq!(ended[0].at, 1360 * 0x30, "the oldest first");
    }
}

#[cfg(all(test, windows))]
mod title_tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// The function the title's code calls to put a record of any kind in a
    /// set, and the one that lets go of what a record held.
    const PUT_ANY: usize = 0x4DA_2D90;
    const LETS_GO: usize = 0x4DD_1CA0;

    /// Memory for a buffer, with 64 KiB in front of it for what is written
    /// below it.
    const FOR_EACH: usize = 0x3_0000;
    const IN_FRONT: usize = 0x1_0000;
    static MEMORY: AtomicUsize = AtomicUsize::new(0);
    static NEXT_BUFFER: AtomicUsize = AtomicUsize::new(0);
    static LET_GOES: AtomicUsize = AtomicUsize::new(0);

    fn new_buffer() -> usize {
        let n = NEXT_BUFFER.fetch_add(1, Ordering::Relaxed) % 4;
        MEMORY.load(Ordering::Relaxed) + n * FOR_EACH + IN_FRONT
    }

    /// A set as the title lays it out.
    #[repr(C, align(16))]
    struct Set([u8; 0x30]);

    impl Set {
        fn new() -> Box<Self> {
            Box::new(Self([0; 0x30]))
        }

        fn at(&self) -> usize {
            self.0.as_ptr() as usize
        }

        fn field(&self, at: usize) -> usize {
            // SAFETY: aligned and inside the set. Volatile: code the compiler
            // does not see writes it.
            usize::from(unsafe { ((self.at() + at) as *const u16).read_volatile() })
        }

        /// The numbers in the records of kind [`KEPT`], the newest first.
        fn numbers(&self) -> Option<Vec<usize>> {
            // SAFETY: a set of the test's own.
            let records = unsafe { records(self.at()) }?;
            let kept = records.iter().filter(|r| r.kind == KEPT);
            // SAFETY: a record of the set.
            Some(kept.map(|r| unsafe { *(r.at as *const usize) }).collect())
        }
    }

    fn set_fields(set: usize, buffer: usize, count: usize, used: usize, size: usize) {
        // SAFETY: a set of a test's own.
        unsafe {
            ((set + BUFFER) as *mut usize).write(buffer);
            for (at, value) in [(COUNT, count), (USED, used), (SIZE, size)] {
                ((set + at) as *mut u16).write(value as u16);
            }
        }
    }

    fn fields(set: usize) -> (usize, usize, usize, usize) {
        // SAFETY: as above.
        unsafe {
            let field = |at: usize| usize::from(((set + at) as *const u16).read());
            let buffer = ((set + BUFFER) as *const usize).read();
            (buffer, field(COUNT), field(USED), field(SIZE))
        }
    }

    /// In place of the title's function: puts a record of `kind` in front of
    /// the others. A set that is full to its size grows by a quarter, and the
    /// new size is stored with 16 bits, as the title stores it. Its number is
    /// `number`.
    extern "system" fn put_any(set: usize, number: usize, kind: u8, behind: u8) -> usize {
        let length = HEAD + usize::from(behind);
        let (mut buffer, count, used, mut size) = fields(set);
        if used + length > size {
            size = (size + size / 4 & !0xF).min(0xFFE0).max(used + length);
            let new = new_buffer();
            // SAFETY: both in the test's memory.
            unsafe {
                let old = (buffer + fields(set).3 - used) as *const u8;
                if used != 0 {
                    std::ptr::copy_nonoverlapping(old, (new + size - used) as *mut u8, used);
                }
            }
            buffer = new;
            size &= 0xFFFF;
        }
        let at = (buffer + size).wrapping_sub(used + length);
        // SAFETY: in the buffer, or in what is in front of it.
        unsafe {
            (at as *mut usize).write(number);
            ((at + 8) as *mut [u8; 8]).write([1, 0, 0, 0, 0, 0, length as u8, kind]);
        }
        set_fields(set, buffer, count + 1, used + length, size);
        at
    }

    /// In place of the title's function: the records that are not over, in
    /// their order, in a buffer of their size.
    extern "system" fn clear_out(set: usize) {
        // SAFETY: a set of a test's own.
        let records = unsafe { records(set) }.expect("a sound set");
        let buffer = new_buffer();
        let left: Vec<_> = records.iter().filter(|r| r.kind != 0).collect();
        let used: usize = left.iter().map(|r| r.length).sum();
        let mut at = buffer;
        for record in &left {
            // SAFETY: both in the test's memory.
            unsafe {
                let to = at as *mut u8;
                std::ptr::copy_nonoverlapping(record.at as *const u8, to, record.length)
            };
            at += record.length;
        }
        set_fields(set, buffer, left.len(), used, used);
    }

    extern "system" fn lets_go(_record: usize) {
        LET_GOES.fetch_add(1, Ordering::Relaxed);
    }

    type Put = extern "system" fn(usize, usize, usize, usize) -> usize;

    /// A stand-in with the title's code at each place.
    struct Sets {
        title: Title,
        put: Put,
        _alone: MutexGuard<'static, ()>,
    }

    impl Sets {
        fn new() -> Self {
            let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
            let memory = Title::new(4 * FOR_EACH, &[(0, 4 * FOR_EACH)]);
            MEMORY.store(memory.base, Ordering::Relaxed);
            LET_GOES.store(0, Ordering::Relaxed);
            let title = Title::new(
                0x529_8000,
                &[
                    (PUT_ANY, 0x200),
                    (LETS_GO, 0x20),
                    (END & !0xFFF, 0x1000),
                    (CLEAR_OUT, 0x40),
                ],
            );
            for (rva, code) in SITES {
                title.write(rva, code);
            }
            title.jump_to(PUT_ANY, put_any as *const () as usize);
            title.jump_to(LETS_GO, lets_go as *const () as usize);
            // `add rsp, 28h`; `pop rbx`; `pop rdi`; `pop rsi`; `pop r14`;
            // `ret`
            let leave = [0x48, 0x83, 0xC4, 0x28, 0x5B, 0x5F, 0x5E, 0x41, 0x5E, 0xC3];
            title.write(PUT + PUT_CODE.len(), &leave);
            // `add rsp, 20h`; `pop rsi`; `ret`, which just fits in front of
            // the call that lets go. Behind that, the record is ended too.
            let leave = [0x48, 0x83, 0xC4, 0x20, 0x5E, 0xC3];
            assert_eq!(END + END_CODE.len() + leave.len(), LET_GO);
            title.write(END + END_CODE.len(), &leave);
            // `mov byte ptr [rsi+0Fh], 0`
            title.write(LET_GO + LET_GO_CODE.len(), &[0xC6, 0x46, 0x0F, 0x00]);
            title.write(LET_GO + LET_GO_CODE.len() + 4, &leave);
            // `add rsp, 18h`, and the eight registers back.
            let undo = [
                0x48, 0x83, 0xC4, 0x18, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41,
                0x5F, 0x5D,
            ];
            let behind = CLEAR_OUT + CLEAR_OUT_CODE.len();
            title.write(behind, &undo);
            title.jump_to(behind + undo.len(), clear_out as *const () as usize);
            // SAFETY: the title's code for it, with what it calls above.
            let put = unsafe { std::mem::transmute::<usize, Put>(title.base + PUT) };
            Self { title, put, _alone }
        }

        fn guarded() -> Self {
            let sets = Self::new();
            // SAFETY: the stand-in, which nothing runs yet.
            unsafe { install(sets.title.image()) }.unwrap();
            sets
        }
    }

    #[test]
    fn an_image_with_other_code_stays_as_it_is() {
        let sets = Sets::new();
        refuses_every_changed_byte(sets.title, &SITES, install);
    }

    /// Five times what fits: the set stays sound, holds the newest, and each
    /// record is where the title was told it is.
    #[test]
    fn a_set_that_only_grows_never_passes_what_it_can_count() {
        let sets = Sets::guarded();
        let set = Set::new();
        let mut most = 0;
        for number in 1..=7000 {
            let at = (sets.put)(set.at(), number, 0, 0);
            let numbers = set.numbers().unwrap_or_else(|| {
                panic!(
                    "record {number}: {} records, {:#x} bytes used of {:#x}",
                    set.field(COUNT),
                    set.field(USED),
                    set.field(SIZE)
                )
            });
            // SAFETY: the set's newest record.
            assert_eq!(unsafe { *(at as *const usize) }, number);
            // The newest ones, with none missing between them.
            let newest = (1..=number).rev().take(numbers.len());
            assert!(newest.eq(numbers.iter().copied()), "record {number}");
            assert!(numbers.len() >= number.min(680), "record {number}");
            most = most.max(set.field(USED));
        }
        assert_eq!(most, MOST);
        assert_eq!(LET_GOES.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_set_with_room_is_left_to_the_title() {
        let sets = Sets::guarded();
        let set = Set::new();
        (1..=1360).for_each(|number| _ = (sets.put)(set.at(), number, 0, 0));
        assert_eq!(set.field(COUNT), 1360);
        assert!(set.numbers().unwrap().into_iter().eq((1..=1360).rev()));
    }

    /// What is over is taken out, with what it held let go before, and no
    /// record that counts is lost for it.
    #[test]
    fn records_that_are_over_make_room_first() {
        let sets = Sets::guarded();
        let set = Set::new();
        (1..=1360).for_each(|number| _ = (sets.put)(set.at(), number, 0, 0));
        // SAFETY: the set, whose records are looked at only.
        let all = unsafe { records(set.at()) }.unwrap();
        // SAFETY: the title's code that ends a record, with one of the set
        // that holds something and one that does not.
        unsafe {
            let end: extern "system" fn(usize) = std::mem::transmute(sets.title.base + END);
            ((all[1359].at + 0xC) as *mut u16).write(0x1000);
            end(all[1359].at);
            end(all[1358].at);
        }
        assert_eq!(LET_GOES.load(Ordering::Relaxed), 1);
        (sets.put)(set.at(), 1361, 0, 0);
        assert!(set.numbers().unwrap().into_iter().eq((3..=1361).rev()));
        assert_eq!(set.field(COUNT), 1359);
    }

    #[test]
    fn a_full_set_that_does_not_add_up_is_left_as_it_is() {
        let sets = Sets::guarded();
        let set = Set::new();
        (1..=1360).for_each(|number| _ = (sets.put)(set.at(), number, 0, 0));
        // SAFETY: the set's records, one of which gets a length none has.
        unsafe {
            let all = records(set.at()).unwrap();
            ((all[700].at + LENGTH) as *mut u8).write(8);
            assert_eq!(records(set.at()), None);
        }
        (sets.put)(set.at(), 1361, 0, 0);
        assert_eq!(set.field(COUNT), 1361);
        assert_eq!(set.field(USED), 1361 * 0x30);
    }
}
