//! The title's two pools whose free places are the set bits of a word: 40
//! events that its batches of jobs wait on, and 16 locks for its shared
//! tables.
//!
//! What takes a place does not look whether one is free. The lowest set bit
//! of 0 is place 64 to it, which is past the end: a lock where an event is
//! asked for, and memory behind both pools where a lock is. A wait on that is
//! a wait on no event. It returns at once, and the batch goes away under the
//! jobs that still run. A lock there is the same one for everybody who comes
//! too late. Giving place 64 back frees place 0, which somebody else holds.
//!
//! Here all four functions are ours, or none is. The title's own places are
//! taken and given back as before, the lowest first. With none free there is
//! one of [`MORE`] of ours, made as it is needed and kept for the next time.
//! Waiting for a place to come back can last forever: an event is held by a
//! batch that may itself wait for a job which begins a batch, and a lock for
//! as long as its table lives. So that is only what is left when ours are
//! gone too.
//!
//! What a new place is comes from the title's own: an event of the kind its
//! first one is, and a lock as all 16 are before the first is handed out.
//!
//! After larp #1403 (e87c0bd62fdf, gamingwithhomie, GPL-3.0-or-later).

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Once, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::CreateEventW;

/// `0` leaves the title's functions, with the mask of the events repaired
/// (`crate::hooks::wait_events`).
const SWITCH: &str = "JAXE_JOB_POOLS";

/// BLAKE3 of build 1.0.2.1's image, the only one the offsets describe.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// The first instruction of each function, which the jump to ours goes over.
const ENTRY: usize = 7;

/// Offset in the image and code of a function, whole.
type Function = (usize, &'static [u8]);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A place is the handle of an event.
    Event,
    /// A place is a lock of the title's own, 32 bytes.
    Lock,
}

/// One of the title's pools, as offsets in its image.
struct Table {
    what: &'static str,
    kind: Kind,
    /// `take() -> place`.
    take: Function,
    /// `give(place)`.
    give: Function,
    /// The word with a bit set for each free place.
    free: usize,
    first: usize,
    stride: usize,
    count: usize,
}

const EVENTS: Table = Table {
    what: "wait events",
    kind: Kind::Event,
    // mov rax, [free]; tzcnt rcx, rax; mov edx, -2; rol edx, cl;
    // movsxd rdx, edx; and rdx, rax; lock cmpxchg [free], rdx; jne to the
    // tzcnt; lea rax, [first]; lea rax, [rax+rcx*8]; ret.
    take: (
        0x55D_43A0,
        &[
            0x48, 0x8B, 0x05, 0x59, 0x1B, 0xA1, 0x04, 0xF3, 0x48, 0x0F, 0xBC, 0xC8, 0xBA, 0xFE,
            0xFF, 0xFF, 0xFF, 0xD3, 0xC2, 0x48, 0x63, 0xD2, 0x48, 0x21, 0xC2, 0xF0, 0x48, 0x0F,
            0xB1, 0x15, 0x3E, 0x1B, 0xA1, 0x04, 0x75, 0xE3, 0x48, 0x8D, 0x05, 0xF5, 0x17, 0xA1,
            0x04, 0x48, 0x8D, 0x04, 0xC8, 0xC3,
        ],
    ),
    // lea rax, [first]; sub ecx, eax; mov eax, 1; shr ecx, 3;
    // shlx rax, rax, rcx; lock or [free], rax; ret.
    give: (
        0x503_0CD0,
        &[
            0x48, 0x8D, 0x05, 0xE9, 0x4E, 0xFB, 0x04, 0x29, 0xC1, 0xB8, 0x01, 0x00, 0x00, 0x00,
            0xC1, 0xE9, 0x03, 0xC4, 0xE2, 0xF1, 0xF7, 0xC0, 0xF0, 0x48, 0x09, 0x05, 0x12, 0x52,
            0xFB, 0x04, 0xC3,
        ],
    ),
    free: 0x9FE_5F00,
    first: 0x9FE_5BC0,
    stride: 8,
    count: 40,
};

const LOCKS: Table = Table {
    what: "table locks",
    kind: Kind::Lock,
    // As that of the events up to the jne; shl ecx, 5; lea rax, [first-140h];
    // lea rax, [rcx+rax+140h]; ret.
    take: (
        0x0AD_5DB0,
        &[
            0x48, 0x8B, 0x05, 0x51, 0x01, 0x51, 0x09, 0xF3, 0x48, 0x0F, 0xBC, 0xC8, 0xBA, 0xFE,
            0xFF, 0xFF, 0xFF, 0xD3, 0xC2, 0x48, 0x63, 0xD2, 0x48, 0x21, 0xC2, 0xF0, 0x48, 0x0F,
            0xB1, 0x15, 0x36, 0x01, 0x51, 0x09, 0x75, 0xE3, 0xC1, 0xE1, 0x05, 0x48, 0x8D, 0x05,
            0xE2, 0xFD, 0x50, 0x09, 0x48, 0x8D, 0x84, 0x01, 0x40, 0x01, 0x00, 0x00, 0xC3,
        ],
    ),
    // lea rax, [first-140h]; sub ecx, eax; mov eax, 1; add ecx, -140h;
    // shr ecx, 5; shlx rax, rax, rcx; lock or [free], rax; ret.
    give: (
        0x044_8320,
        &[
            0x48, 0x8D, 0x05, 0x99, 0xD8, 0xB9, 0x09, 0x29, 0xC1, 0xB8, 0x01, 0x00, 0x00, 0x00,
            0x81, 0xC1, 0xC0, 0xFE, 0xFF, 0xFF, 0xC1, 0xE9, 0x05, 0xC4, 0xE2, 0xF1, 0xF7, 0xC0,
            0xF0, 0x48, 0x09, 0x05, 0xC4, 0xDB, 0xB9, 0x09, 0xC3,
        ],
    ),
    free: 0x9FE_5F08,
    first: 0x9FE_5D00,
    stride: 32,
    count: 16,
};

/// The most places of ours a pool can have. They are part of this program and
/// never let go, so there is no more of them than this whatever the title
/// does, and none is ever memory somebody freed.
const MORE: usize = 256;

/// A place of ours: as large as the larger of the title's, on a cache line of
/// its own.
#[repr(C, align(64))]
struct Place {
    words: [AtomicU64; 4],
    /// Whether the words are set. Only who holds the place looks at it.
    made: AtomicBool,
}

struct Pool {
    table: Table,
    /// Where the title's image is.
    base: AtomicUsize,
    /// [`Kind::Lock`]: the words of a lock nobody had yet, or none when the
    /// title's were not all the same.
    unused: OnceLock<Option<[u64; 4]>>,
    /// The free ones of `more`, as the title keeps its own.
    more_free: [AtomicU64; MORE / 64],
    more: [Place; MORE],
    /// How many of `more` are made: the most that were in use at once, since
    /// the lowest free one is taken.
    made: AtomicUsize,
    said_wait: Once,
    said_other: Once,
}

static EVENT_POOL: Pool = Pool::new(EVENTS);
static LOCK_POOL: Pool = Pool::new(LOCKS);

/// Takes the lowest of `places` that `free` has a bit set for.
fn take_bit(free: &AtomicU64, places: u64) -> Option<usize> {
    // Acquire: with `give_bit`, what the last holder wrote in the place is
    // there for the next.
    let taken = free.fetch_update(Ordering::Acquire, Ordering::Relaxed, |word| {
        let lowest = (word & places).trailing_zeros();
        (lowest < 64).then(|| word & !(1 << lowest))
    });
    taken
        .ok()
        .map(|word| (word & places).trailing_zeros() as usize)
}

fn give_bit(free: &AtomicU64, place: usize) {
    free.fetch_or(1 << place, Ordering::Release);
}

/// Which of `count` places `stride` bytes apart from `first` on `at` is in.
fn place_of(at: usize, first: usize, stride: usize, count: usize) -> Option<usize> {
    let place = at.checked_sub(first)? / stride;
    (place < count).then_some(place)
}

impl Pool {
    const fn new(table: Table) -> Self {
        Self {
            table,
            base: AtomicUsize::new(0),
            unused: OnceLock::new(),
            more_free: [const { AtomicU64::new(u64::MAX) }; MORE / 64],
            more: [const {
                Place {
                    words: [const { AtomicU64::new(0) }; 4],
                    made: AtomicBool::new(false),
                }
            }; MORE],
            made: AtomicUsize::new(0),
            said_wait: Once::new(),
            said_other: Once::new(),
        }
    }

    fn title(&self, rva: usize) -> &AtomicU64 {
        // SAFETY: an aligned word of the pool in the title's image, which is
        // mapped for good before `base` is set and any function here runs
        // (`install`). The title changes the word of free places with locked
        // instructions, and the places only as their holder.
        unsafe { &*((self.base.load(Ordering::Relaxed) + rva) as *const AtomicU64) }
    }

    fn free(&self) -> &AtomicU64 {
        self.title(self.table.free)
    }

    /// The bits of the title's places.
    fn places(&self) -> u64 {
        (1 << self.table.count) - 1
    }

    /// In place of the title's `take`: a place nobody else has.
    fn take(&self) -> usize {
        if self.table.kind == Kind::Lock {
            self.unused.get_or_init(|| self.unused_lock());
        }
        self.take_titles().unwrap_or_else(|| self.take_more())
    }

    fn take_titles(&self) -> Option<usize> {
        let place = take_bit(self.free(), self.places())?;
        let first = self.base.load(Ordering::Relaxed) + self.table.first;
        Some(first + place * self.table.stride)
    }

    /// The words that all of the title's locks have before one is handed out.
    /// No lock is while this reads them: every taker comes through `take`,
    /// which waits for it. Locks that are all the same hold nothing of their
    /// own, no handle and no address of themselves, so one more with the same
    /// words is as good as they are.
    fn unused_lock(&self) -> Option<[u64; 4]> {
        // Acquire: as in `take_bit`.
        if self.free().load(Ordering::Acquire) & self.places() != self.places() {
            return None;
        }
        let words = |place: usize| -> [u64; 4] {
            let at = self.table.first + place * self.table.stride;
            std::array::from_fn(|word| self.title(at + word * 8).load(Ordering::Relaxed))
        };
        let first = words(0);
        (1..self.table.count)
            .all(|place| words(place) == first)
            .then_some(first)
    }

    #[cold]
    fn take_more(&self) -> usize {
        loop {
            // The title's own again after ours: one may be back by now.
            if let Some(at) = self.take_own().or_else(|| self.take_titles()) {
                return at;
            }
            self.said_wait.call_once(|| {
                tracing::warn!(
                    "job pools: all {} of the title's {} and {} more are in use and there can be \
                     no other; threads that need one wait ({SWITCH})",
                    self.table.count,
                    self.table.what,
                    self.made.load(Ordering::Relaxed)
                )
            });
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn take_own(&self) -> Option<usize> {
        for (word, free) in self.more_free.iter().enumerate() {
            let Some(bit) = take_bit(free, u64::MAX) else {
                continue;
            };
            let place = &self.more[word * 64 + bit];
            if place.made.load(Ordering::Relaxed) || self.make(place) {
                return Some(std::ptr::from_ref(place) as usize);
            }
            give_bit(free, bit);
            return None;
        }
        None
    }

    /// Sets the words of `place`, which the caller holds, and says so.
    fn make(&self, place: &Place) -> bool {
        let words = match self.table.kind {
            Kind::Event => {
                let first = self.title(self.table.first).load(Ordering::Relaxed);
                event_like(first as HANDLE).map(|event| [event as u64, 0, 0, 0])
            }
            Kind::Lock => self.unused.get().copied().flatten(),
        };
        let Some(words) = words else { return false };
        for (to, word) in place.words.iter().zip(words) {
            to.store(word, Ordering::Relaxed);
        }
        place.made.store(true, Ordering::Relaxed);
        let made = self.made.fetch_add(1, Ordering::Relaxed) + 1;
        if made.is_power_of_two() {
            tracing::info!(
                "job pools: all {} of the title's {} were in use at once, {made} more made so far \
                 ({SWITCH})",
                self.table.count,
                self.table.what
            );
        }
        true
    }

    /// In place of the title's `give`: the place at `at` is free again.
    fn give(&self, at: usize) {
        let Table { stride, count, .. } = self.table;
        let first = self.base.load(Ordering::Relaxed) + self.table.first;
        if let Some(place) = place_of(at, first, stride, count) {
            return give_bit(self.free(), place);
        }
        let ours = self.more.as_ptr() as usize;
        if let Some(place) = place_of(at, ours, size_of::<Place>(), MORE) {
            return give_bit(&self.more_free[place / 64], place % 64);
        }
        self.said_other.call_once(|| {
            tracing::warn!(
                "job pools: {at:#x} is given back to the {} and is none of them (said once)",
                self.table.what
            )
        });
    }
}

/// A new event that is not set, one that a wait takes back down if `first`
/// is, or none if `first` is no event or the system makes none.
fn event_like(first: HANDLE) -> Option<HANDLE> {
    #[repr(C)]
    #[derive(Default)]
    struct BasicInformation {
        /// 0: stays set until it is reset. 1: a wait takes it back down.
        kind: i32,
        set: i32,
    }
    #[link(name = "ntdll", kind = "raw-dylib")]
    unsafe extern "system" {
        fn NtQueryEvent(
            event: HANDLE,
            class: i32,
            information: *mut BasicInformation,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    let mut like = BasicInformation::default();
    // SAFETY: class 0 writes these eight bytes, or answers with an error for
    // whatever the handle is.
    let status = unsafe {
        NtQueryEvent(
            first,
            0,
            &mut like,
            size_of::<BasicInformation>() as u32,
            std::ptr::null_mut(),
        )
    };
    if status < 0 {
        return None;
    }
    let stays_set = i32::from(like.kind == 0);
    // SAFETY: an unnamed event with the default security.
    let event = unsafe { CreateEventW(std::ptr::null(), stays_set, 0, std::ptr::null()) };
    (!event.is_null()).then_some(event)
}

extern "system" fn take_event() -> usize {
    EVENT_POOL.take()
}
extern "system" fn give_event(at: usize) {
    EVENT_POOL.give(at)
}
extern "system" fn take_lock() -> usize {
    LOCK_POOL.take()
}
extern "system" fn give_lock(at: usize) {
    LOCK_POOL.give(at)
}

/// The four functions and ours, in the order they are placed. What gives is
/// placed before what takes: it serves the title's own takers as well, while
/// the title's cannot give back a place of ours. So whatever part of the list
/// is placed works.
fn functions() -> [(Function, usize); 4] {
    [
        (EVENTS.give, give_event as *const () as usize),
        (LOCKS.give, give_lock as *const () as usize),
        (EVENTS.take, take_event as *const () as usize),
        (LOCKS.take, take_lock as *const () as usize),
    ]
}

/// Places all of `functions` with `place`, or takes back with `restore` those
/// that are when one is not. Neither goes on past a failure to restore.
fn all_or_none(
    functions: &[(Function, usize)],
    mut place: impl FnMut(Function, usize) -> Result<(), String>,
    mut restore: impl FnMut(Function) -> Result<(), String>,
) -> Result<(), String> {
    for (n, &(function, ours)) in functions.iter().enumerate() {
        let Err(mut why) = place(function, ours) else {
            continue;
        };
        why = format!("title+{:#x} not replaced: {why}", function.0);
        for &(function, _) in functions[..n].iter().rev() {
            if let Err(e) = restore(function) {
                why = format!("{why}; title+{:#x} not restored: {e}", function.0);
                break;
            }
        }
        return Err(why);
    }
    Ok(())
}

/// Puts the four functions in place in the image at `base`. Where that is not
/// possible or not wanted, only the mask of the title's events is repaired
/// (`crate::hooks::wait_events`), which is in one of the four. Whether they
/// are in.
///
/// # Safety
/// The image of the title with this hash is mapped at `base`, stays so, and
/// no thread runs its code yet.
pub unsafe fn install(blake3_hex: &str, base: usize) -> bool {
    let wanted = !off(std::env::var(SWITCH).ok().as_deref());
    // SAFETY: as this function's.
    unsafe { install_if(wanted, blake3_hex, base) }
}

pub(crate) fn off(word: Option<&str>) -> bool {
    word.is_some_and(|word| {
        ["0", "off", "false", "no"]
            .iter()
            .any(|off| word.trim().eq_ignore_ascii_case(off))
    })
}

/// # Safety
/// As [`install`].
unsafe fn install_if(wanted: bool, blake3_hex: &str, base: usize) -> bool {
    const WITHOUT: &str = "with more of them in use than it has, the title can crash or hang";
    if blake3_hex != BUILD {
        tracing::debug!("job pools: none for this build");
        return false;
    }
    if !wanted {
        tracing::info!("job pools: the title's own functions stay ({SWITCH})");
        crate::hooks::wait_events(blake3_hex, base);
        return false;
    }
    let functions = functions();
    // SAFETY: by contract, inside the image.
    let holds = |(rva, code): Function| unsafe {
        std::slice::from_raw_parts((base + rva) as *const u8, code.len()) == code
    };
    if let Some(((rva, _), _)) = functions.iter().find(|(function, _)| !holds(*function)) {
        tracing::warn!(
            "job pools: the code at title+{rva:#x} is not the code expected, and the title's \
             functions stay: {WITHOUT} ({SWITCH})"
        );
        if holds(EVENTS.take) {
            crate::hooks::wait_events(blake3_hex, base);
        }
        return false;
    }
    EVENT_POOL.base.store(base, Ordering::Relaxed);
    LOCK_POOL.base.store(base, Ordering::Relaxed);
    let placed = all_or_none(
        &functions,
        // SAFETY: compared above; whole functions, longer than their first
        // instruction, with the signatures of ours, and nothing runs them yet.
        |(rva, code), ours| {
            unsafe { jaxe_loader::replace(base + rva, &code[..ENTRY], ours) }
                .map_err(|e| e.to_string())
        },
        // SAFETY: the instruction `replace` wrote over, which nothing runs yet.
        |(rva, code)| unsafe {
            let now = ((base + rva) as *const [u8; ENTRY]).read();
            jaxe_loader::patch(base + rva, &now, &code[..ENTRY]).map_err(|e| e.to_string())
        },
    );
    if let Err(why) = placed {
        tracing::warn!("job pools: {why}: {WITHOUT} ({SWITCH})");
        crate::hooks::wait_events(blake3_hex, base);
        return false;
    }
    tracing::debug!("hook: the title's wait events and table locks do not run out");
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::sync::{Barrier, Mutex, mpsc};
    use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
        VirtualFree,
    };
    use windows_sys::Win32::System::Threading::{SetEvent, WaitForSingleObject};

    /// One past what the title's functions reach with no place free.
    const SIZE: usize = 0x9FE_7000;
    /// A free lock of the title's: no owner, no semaphore, 1000 looks.
    const UNUSED: [u64; 4] = [0xFFFF_FFFF_0000_0000, 0x7F, 0, 1000 << 32];

    /// Address space laid out as the title's image, with its four functions
    /// at their places and both pools free.
    struct Image(usize);

    impl Image {
        fn new() -> Self {
            // SAFETY: fresh memory of the test's own.
            let base = unsafe {
                let base = VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS);
                assert!(!base.is_null());
                let code = [EVENTS.take, EVENTS.give, LOCKS.take, LOCKS.give];
                let code = code.map(|(rva, code)| (rva, code.len()));
                for (rva, len) in code.into_iter().chain([(0x9FE_5000, 0x2000)]) {
                    let at = base.byte_add(rva);
                    let kind = PAGE_EXECUTE_READWRITE;
                    assert!(!VirtualAlloc(at, len, MEM_COMMIT, kind).is_null());
                }
                base as usize
            };
            let image = Self(base);
            image.restore_code();
            for place in 0..EVENTS.count {
                // SAFETY: an event of the test's own.
                let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
                image
                    .word(EVENTS.first + place * 8)
                    .store(event as u64, Ordering::Relaxed);
            }
            for place in 0..LOCKS.count {
                image.set(LOCKS.first + place * LOCKS.stride, UNUSED);
            }
            image.all_free();
            image
        }

        fn restore_code(&self) {
            for (rva, code) in [EVENTS.take, EVENTS.give, LOCKS.take, LOCKS.give] {
                // SAFETY: committed above, and nothing runs it now.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        code.as_ptr(),
                        (self.0 + rva) as *mut u8,
                        code.len(),
                    )
                };
            }
        }

        fn all_free(&self) {
            self.word(EVENTS.free)
                .store((1 << 40) - 1, Ordering::SeqCst);
            self.word(LOCKS.free).store((1 << 16) - 1, Ordering::SeqCst);
        }

        fn word(&self, rva: usize) -> &AtomicU64 {
            // SAFETY: an aligned word of the test's own.
            unsafe { &*((self.0 + rva) as *const AtomicU64) }
        }

        fn set(&self, rva: usize, words: [u64; 4]) {
            for (n, word) in words.into_iter().enumerate() {
                self.word(rva + n * 8).store(word, Ordering::Relaxed);
            }
        }

        fn code(&self, (rva, code): Function) -> &[u8] {
            // SAFETY: committed above.
            unsafe { std::slice::from_raw_parts((self.0 + rva) as *const u8, code.len()) }
        }

        /// Calls what stands at the title's `take`, as the title does.
        fn take(&self, table: &Table) -> usize {
            // SAFETY: the function's place and signature.
            unsafe {
                std::mem::transmute::<usize, extern "system" fn() -> usize>(self.0 + table.take.0)()
            }
        }

        fn give(&self, table: &Table, at: usize) {
            // SAFETY: as above.
            unsafe {
                std::mem::transmute::<usize, extern "system" fn(usize)>(self.0 + table.give.0)(at)
            }
        }

        /// A pool of its own over this image's places.
        fn pool(&self, table: Table) -> Pool {
            let pool = Pool::new(table);
            pool.base.store(self.0, Ordering::Relaxed);
            pool
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            // SAFETY: reserved by `new`, and nothing uses it any more.
            unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
        }
    }

    fn words(at: usize) -> [u64; 4] {
        // SAFETY: a lock of a test's image or of a pool of ours.
        std::array::from_fn(|n| unsafe {
            (*((at + n * 8) as *const AtomicU64)).load(Ordering::Relaxed)
        })
    }

    fn wait(at: usize) -> u32 {
        // SAFETY: the word at `at` is a handle, or the wait fails.
        unsafe { WaitForSingleObject((at as *const usize).read() as HANDLE, 0) }
    }

    /// Whether everybody has a place of their own with more in use than there
    /// are, and what they give back frees nobody else's.
    fn every_holder_has_its_own(image: &Image, table: &Table) -> Result<(), String> {
        image.all_free();
        let held: Vec<_> = (0..table.count + 3).map(|_| image.take(table)).collect();
        let last = &held[table.count..];
        for &at in last {
            let good = match table.kind {
                Kind::Event => wait(at) == WAIT_TIMEOUT,
                Kind::Lock => words(at) == UNUSED,
            };
            if !good {
                return Err(format!("title+{:#x} is no place", at.wrapping_sub(image.0)));
            }
        }
        if held.iter().collect::<HashSet<_>>().len() != held.len() {
            return Err("two have the same".into());
        }
        for &at in last {
            image.give(table, at);
        }
        if image.word(table.free).load(Ordering::SeqCst) != 0 {
            return Err("place 0 is free with its holder still there".into());
        }
        for &at in &held[..table.count] {
            image.give(table, at);
        }
        if image.word(table.free).load(Ordering::SeqCst) != (1 << table.count) - 1 {
            return Err("a place is lost".into());
        }
        Ok(())
    }

    /// The only test that places the functions and so sets the pools' base.
    #[test]
    fn with_all_in_use_the_title_gets_places_of_our_own() {
        let image = Image::new();
        assert!(crate::hooks::wait_events(BUILD, image.0));
        // With the mask repaired: a lock's address for an event, and the same
        // address behind both pools for every lock.
        for (table, no_place) in [(&EVENTS, 0x9FE_5DC0), (&LOCKS, 0x9FE_6500)] {
            let why = every_holder_has_its_own(&image, table).unwrap_err();
            assert_eq!(why, format!("title+{no_place:#x} is no place"));
            image.all_free();
            let first = image.take(table);
            for _ in 1..table.count {
                image.take(table);
            }
            let (one, other) = (image.take(table), image.take(table));
            assert_eq!((one, other), (image.0 + no_place, image.0 + no_place));
            image.give(table, one);
            assert_eq!(image.take(table), first, "which has a holder");
        }
        image.restore_code();
        image.all_free();

        // SAFETY: the test's image, whose code nothing runs now.
        assert!(unsafe { install_if(true, BUILD, image.0) });
        for table in [&EVENTS, &LOCKS] {
            every_holder_has_its_own(&image, table).unwrap();
            every_holder_has_its_own(&image, table).unwrap();
        }
        assert_eq!(EVENT_POOL.made.load(Ordering::Relaxed), 3, "and used again");
        assert_eq!(LOCK_POOL.made.load(Ordering::Relaxed), 3);
        // Neither the mask's repair nor this goes over ours.
        assert_eq!(image.code(EVENTS.take)[ENTRY..], EVENTS.take.1[ENTRY..]);
        // SAFETY: as above.
        assert!(!unsafe { install_if(true, BUILD, image.0) }, "in already");
        every_holder_has_its_own(&image, &EVENTS).unwrap();
        std::mem::forget(image);
    }

    /// The same calls to the title's own code (its mask repaired) and to ours:
    /// the same places and the same word after each, for as long as the title
    /// has one.
    #[test]
    fn up_to_the_titles_last_place_all_is_as_before() {
        let (title, ours) = (Image::new(), Image::new());
        assert!(crate::hooks::wait_events(BUILD, title.0));
        let mut random = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            random
        };
        for table in [EVENTS, LOCKS] {
            let (count, first, free) = (table.count, table.first, table.free);
            let pool = ours.pool(table);
            let table = &pool.table;
            let same = |what: &str| {
                let word = |image: &Image| image.word(free).load(Ordering::SeqCst);
                assert_eq!(word(&title), word(&ours), "{what}");
            };
            let mut held = Vec::new();
            let mut most = 0;
            for _ in 0..100_000 {
                // Long climbs to the last place and back.
                let up = next() % 100 < if held.len() * 2 < count { 60 } else { 52 };
                if held.len() < count && (held.is_empty() || up) {
                    let (theirs, mine) = (title.take(table) - title.0, pool.take() - ours.0);
                    assert_eq!(theirs, mine);
                    held.push(mine);
                    most = most.max(held.len());
                } else {
                    let at = held.swap_remove(next() as usize % held.len());
                    title.give(table, title.0 + at);
                    pool.give(ours.0 + at);
                }
                same("the word of free places");
            }
            assert_eq!(most, count);
            // Any word with a place free in it, bits past the last too.
            for _ in 0..100_000 {
                let word = next() & next() | 1 << (next() % count as u64);
                for image in [&title, &ours] {
                    image.word(free).store(word, Ordering::SeqCst);
                }
                let lowest = (word & ((1 << count) - 1)).trailing_zeros() as usize;
                assert_eq!(title.take(table) - title.0, first + lowest * table.stride);
                assert_eq!(pool.take() - ours.0, first + lowest * table.stride);
                same("a taken place");
                let place = first + next() as usize % count * table.stride;
                title.give(table, title.0 + place);
                pool.give(ours.0 + place);
                same("a place given back");
            }
            assert_eq!(pool.made.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn an_event_of_ours_works_as_the_titles() {
        for stays_set in [false, true] {
            let image = Image::new();
            // SAFETY: an event of the test's own.
            let first =
                unsafe { CreateEventW(std::ptr::null(), stays_set.into(), 0, std::ptr::null()) };
            image
                .word(EVENTS.first)
                .store(first as u64, Ordering::Relaxed);
            let pool = image.pool(EVENTS);
            image.word(EVENTS.free).store(0, Ordering::Relaxed);
            let more = [pool.take(), pool.take()];
            assert_eq!(more.map(wait), [WAIT_TIMEOUT; 2]);
            // SAFETY: the handle of an event of ours.
            unsafe { SetEvent((more[1] as *const usize).read() as HANDLE) };
            assert_eq!(more.map(wait), [WAIT_TIMEOUT, WAIT_OBJECT_0]);
            let again = [WAIT_TIMEOUT, WAIT_OBJECT_0][usize::from(stays_set)];
            assert_eq!(wait(more[1]), again);

            // Twice is once, and an address of no place frees none.
            for at in [more[0], more[0], image.0 + 0x9FE_5DC0, 0, usize::MAX] {
                pool.give(at);
            }
            assert_eq!(image.word(EVENTS.free).load(Ordering::Relaxed), 0);
            assert_eq!(pool.take(), more[0]);
            assert!(!more.contains(&pool.take()));
            // One of the title's that comes back goes first.
            pool.give(image.0 + EVENTS.first + 35 * 8);
            assert_eq!(pool.take(), image.0 + EVENTS.first + 35 * 8);
        }
        assert_eq!(event_like(std::ptr::null_mut()), None);
        let no_event = 0xFFFF_FFFF_0000_0000u64;
        assert_eq!(wait(std::ptr::from_ref(&no_event) as usize), WAIT_FAILED);
        assert_eq!(event_like(no_event as HANDLE), None);
    }

    #[test]
    fn a_lock_of_ours_is_as_the_titles_are_before_their_first_use() {
        let image = Image::new();
        let pool = image.pool(LOCKS);
        for place in 0..LOCKS.count {
            let at = pool.take();
            assert_eq!(at, image.0 + LOCKS.first + place * LOCKS.stride);
            image.set(at - image.0, [7 << 32 | 1, 3, 1, 1000 << 32]);
        }
        let ours = pool.take();
        assert_eq!(ours % 32, 0);
        assert_eq!(words(ours), UNUSED);
        // Used and let go, it comes back as its last holder left it.
        let left = [UNUSED[0], 5, 0, 1000 << 32];
        for (n, word) in left.into_iter().enumerate() {
            // SAFETY: a lock of ours that this test holds.
            unsafe { (*((ours + n * 8) as *const AtomicU64)).store(word, Ordering::Relaxed) };
        }
        pool.give(ours);
        assert_eq!((pool.take(), words(ours)), (ours, left));
    }

    /// Whether `pool` hands out nothing until the title's `place` comes back.
    fn waits(pool: &Pool, image: &Image, place: usize) {
        let at = image.0 + pool.table.first + place * pool.table.stride;
        let (send, got) = mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| send.send(pool.take()).unwrap());
            assert!(got.recv_timeout(Duration::from_millis(50)).is_err());
            pool.give(at);
            assert_eq!(got.recv_timeout(Duration::from_secs(20)), Ok(at));
        });
    }

    #[test]
    fn with_none_of_ours_left_a_thread_waits_for_a_place() {
        let image = Image::new();
        let pool = image.pool(EVENTS);
        let held: HashSet<_> = (0..EVENTS.count + MORE).map(|_| pool.take()).collect();
        assert_eq!(held.len(), EVENTS.count + MORE);
        assert_eq!(pool.made.load(Ordering::Relaxed), MORE);
        waits(&pool, &image, 17);

        // No event can be made: the title's first is none.
        let pool = image.pool(EVENTS);
        image
            .word(EVENTS.first)
            .store(0xFFFF_FFFF_0000_0000, Ordering::Relaxed);
        waits(&pool, &image, 39);

        // A lock that has something of its own is not copied.
        image
            .word(LOCKS.first + 15 * 32 + 8)
            .store(0x1234, Ordering::Relaxed);
        let pool = image.pool(LOCKS);
        for _ in 0..LOCKS.count {
            pool.take();
        }
        waits(&pool, &image, 3);
        assert_eq!(pool.made.load(Ordering::Relaxed), 0);
    }

    /// More batches than there are events, each of which begins another before
    /// it ends. Were a taker to wait for an event, none would ever come back.
    #[test]
    fn a_batch_can_begin_another_while_all_events_are_held() {
        const BATCHES: usize = 44;
        let image = Image::new();
        let pool = image.pool(EVENTS);
        let all = Barrier::new(BATCHES);
        std::thread::scope(|s| {
            for _ in 0..BATCHES {
                s.spawn(|| {
                    let outer = pool.take();
                    all.wait();
                    let inner = pool.take();
                    all.wait();
                    pool.give(inner);
                    pool.give(outer);
                });
            }
        });
        assert_eq!(
            pool.made.load(Ordering::Relaxed),
            2 * BATCHES - EVENTS.count
        );
        assert_eq!(pool.free().load(Ordering::Relaxed), pool.places());
    }

    #[test]
    fn threads_never_share_a_place_and_lose_none() {
        const THREADS: usize = 12;
        let image = Image::new();
        for table in [EVENTS, LOCKS] {
            let pool = image.pool(table);
            let held = Mutex::new(HashSet::new());
            std::thread::scope(|s| {
                for thread in 0..THREADS {
                    let (pool, held) = (&pool, &held);
                    s.spawn(move || {
                        for round in 0..3000 {
                            let mine: Vec<_> =
                                (0..(round + thread) % 7).map(|_| pool.take()).collect();
                            for &at in &mine {
                                assert!(held.lock().unwrap().insert(at), "{at:#x} twice");
                            }
                            for at in mine {
                                assert!(held.lock().unwrap().remove(&at));
                                pool.give(at);
                            }
                        }
                    });
                }
            });
            assert_eq!(pool.free().load(Ordering::Relaxed), pool.places());
            assert!(
                pool.more_free
                    .iter()
                    .all(|word| word.load(Ordering::Relaxed) == u64::MAX)
            );
            let made = pool.made.load(Ordering::Relaxed);
            assert!(made <= THREADS * 6, "{made} for no more than that in use");
        }
    }

    #[test]
    fn one_byte_that_differs_leaves_all_four_functions() {
        let image = Image::new();
        let all = [EVENTS.take, EVENTS.give, LOCKS.take, LOCKS.give];
        for (rva, code) in all {
            for at in 0..code.len() {
                let byte = image.0 + rva + at;
                // SAFETY: a byte of code that nothing runs.
                unsafe { (byte as *mut u8).write(code[at] ^ 0x40) };
                // SAFETY: the test's image.
                assert!(
                    !unsafe { install_if(true, BUILD, image.0) },
                    "title+{:#x}",
                    rva + at
                );
                // SAFETY: as above.
                unsafe { (byte as *mut u8).write(code[at]) };
                for function in all {
                    let mut left = function.1.to_vec();
                    if function.0 == EVENTS.take.0 && rva != function.0 {
                        // `mov rdx, -2; rol rdx, cl`: the repaired mask.
                        let mask = [0x48, 0xC7, 0xC2, 0xFE, 0xFF, 0xFF, 0xFF, 0x48, 0xD3, 0xC2];
                        left[12..22].copy_from_slice(&mask);
                    }
                    assert_eq!(image.code(function), left, "title+{:#x}", function.0);
                }
                image.restore_code();
            }
        }
    }

    #[test]
    fn off_and_for_another_build_the_titles_functions_stay() {
        assert!(
            ["0", " off", "FALSE", "no"]
                .into_iter()
                .all(|word| off(Some(word)))
        );
        assert!(
            [None, Some(""), Some("1"), Some("on")]
                .into_iter()
                .all(|word| !off(word))
        );
        let image = Image::new();
        // SAFETY: the test's image.
        assert!(!unsafe { install_if(true, "0000", image.0) });
        assert_eq!(image.code(EVENTS.take), EVENTS.take.1);
        // SAFETY: as above.
        assert!(!unsafe { install_if(false, BUILD, image.0) });
        assert_eq!(image.code(EVENTS.take)[..ENTRY], EVENTS.take.1[..ENTRY]);
        for function in [EVENTS.give, LOCKS.take, LOCKS.give] {
            assert_eq!(image.code(function), function.1);
        }
        let first = image.0 + EVENTS.first;
        for place in 0..EVENTS.count {
            assert_eq!(
                image.take(&EVENTS),
                first + place * 8,
                "the mask is repaired"
            );
        }
    }

    /// With one of the four not placed the others are taken back, what takes
    /// first. Whatever part of the list is in at any moment, no taker of ours
    /// is without its giver.
    #[test]
    fn all_four_functions_are_placed_or_none() {
        let functions = functions();
        let whole = |placed: &[usize]| {
            [&EVENTS, &LOCKS]
                .iter()
                .all(|t| !placed.contains(&t.take.0) || placed.contains(&t.give.0))
        };
        for fails in 0..=functions.len() {
            for stuck in [None, Some(0), Some(1), Some(2)] {
                let placed = std::cell::RefCell::new(Vec::new());
                let result = all_or_none(
                    &functions,
                    |(rva, _), _| {
                        assert!(whole(&placed.borrow()));
                        if functions.get(fails).is_some_and(|(f, _)| f.0 == rva) {
                            return Err("no room".into());
                        }
                        placed.borrow_mut().push(rva);
                        Ok(())
                    },
                    |(rva, _)| {
                        if stuck.is_some_and(|n: usize| functions[n].0.0 == rva) {
                            return Err("read only".into());
                        }
                        assert_eq!(placed.borrow_mut().pop(), Some(rva));
                        assert!(whole(&placed.borrow()));
                        Ok(())
                    },
                );
                let placed = placed.into_inner();
                assert_eq!(result.is_ok(), fails == functions.len());
                assert!(whole(&placed));
                match (result, stuck) {
                    (Ok(()), _) => assert_eq!(placed.len(), 4),
                    (Err(why), Some(n)) if n < fails => {
                        assert_eq!(placed.len(), n + 1);
                        assert!(why.contains("not restored"), "{why}");
                    }
                    (Err(why), _) => {
                        assert!(placed.is_empty());
                        assert!(why.contains("no room"), "{why}");
                    }
                }
            }
        }
    }

    /// The offsets are those the functions' own operands name.
    #[test]
    fn the_tables_are_what_the_titles_code_says() {
        let named = |(rva, code): Function, end: usize| {
            let away = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
            (rva + end).wrapping_add_signed(away as isize)
        };
        for (table, before, lea) in [(&EVENTS, 0, 43), (&LOCKS, 0x140, 46)] {
            assert_eq!(named(table.take, 7), table.free);
            assert_eq!(named(table.take, 34), table.free);
            assert_eq!(named(table.take, lea) + before, table.first);
            assert_eq!(named(table.give, 7) + before, table.first);
            assert_eq!(named(table.give, table.give.1.len() - 1), table.free);
        }
        // One behind the other, and the words behind both.
        assert_eq!(EVENTS.first + EVENTS.count * EVENTS.stride, LOCKS.first);
        assert_eq!(LOCKS.first + LOCKS.count * LOCKS.stride, EVENTS.free);
        assert_eq!(EVENTS.free + 8, LOCKS.free);
    }
}
