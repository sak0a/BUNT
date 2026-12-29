//! A batch of the title's frame jobs that finds no context free waits for one.
//!
//! Each batch of a parallel loop in the title's frame takes one context from a
//! small pool made at boot, and its last job gives it back. A batch takes the
//! head of the pool's list of free contexts (`title+0x8f6607`). With the list
//! empty it runs into an `int3` (`title+0x8f67e7`) and the game ends. On the
//! console that never happens. Here batches can begin faster than the ones
//! before them finish, most of all in a hitch, and the pool is empty for some
//! milliseconds.
//!
//! Only that stop is taken, on the way from the empty list: the title has its
//! number for "none" in `eax` and the mask it loads before the look in `rsi`
//! (0 on its other way to the same `int3`, a context without memory). The
//! thread waits until the list has a context, a millisecond at a time and for
//! [`WAIT_MOST`] in all, and goes on at the title's own read of the list. The
//! title's `lock cmpxchg` then decides who gets the context, so two threads
//! that waited cannot both have it. With none given back in time the title
//! stops as before.
//!
//! The way back to the title's own read was found by @switchboy and hosted
//! again by @BigBungus1234 (larp #1428 and #3402, in Vodka Continued 2b26043b,
//! `frame_batch_take.rs`). LarpCity (3d150012) and Clancy (a835f044) have the
//! same places and the same way back. All are GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "JAXE_BATCH_CONTEXT_WAIT";

/// Where the title keeps the pool's address, and in the pool the list's head:
/// the number of the first free context in the low bits, [`NONE`] there if
/// there is none.
const POOL: usize = 0x99A_AD38;
const HEAD: usize = 0x20;
const NUMBER: u64 = 0x1_FFFF;
const NONE: u64 = 0x1_FFFE;
/// The look: `mov rcx, [POOL]`, `mov rax, [rcx+20h]`, `cmp eax, 1FFFEh`,
/// `je STOP`.
const LOOK: usize = 0x8F_6607;
const LOOK_CODE: [u8; 22] = [
    0x48, 0x8B, 0x0D, 0x2A, 0x47, 0x0B, 0x09, 0x48, 0x8B, 0x41, 0x20, 0x3D, 0xFE, 0xFF, 0x01, 0x00,
    0x0F, 0x84, 0xCA, 0x01, 0x00, 0x00,
];
const STOP: usize = 0x8F_67E7;
const SITES: [(usize, &[u8]); 2] = [(LOOK, &LOOK_CODE), (STOP, &[0xCC])];
/// `rsi` from before the look until a context is taken.
const FROM_LOOK: u64 = 0xFFFF_FFFF_0000_0000;

/// The longest wait. Then the title stops where it did.
const WAIT_MOST: Duration = Duration::from_secs(5);

/// The image whose stop is taken, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static WAITS: AtomicU64 = AtomicU64::new(0);

/// Has [`waited`] take the stop of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    if image.at(POOL, size_of::<usize>()).is_none() {
        return Err("the pool of batch contexts is not in the image".into());
    }
    // Release: with `waited`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether a breakpoint is the stop of a batch that found no context free,
/// one is free now, and the thread goes on.
pub(super) fn waited(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let pause = || std::thread::sleep(Duration::from_millis(1));
    // SAFETY: `install` looked at this image, which stays mapped.
    let Some(waited) = (unsafe { wait(base, record, context, WAIT_MOST, pause) }) else {
        return false;
    };
    let count = WAITS.fetch_add(1, Ordering::Relaxed) + 1;
    if count.is_power_of_two() {
        tracing::warn!(
            count,
            "guard: a batch of frame jobs found no context free; the thread waited {:.1} ms and goes on ({SWITCH})",
            waited.as_secs_f64() * 1e3
        );
    }
    true
}

/// How long the thread at `context` waited for a free context, with `context`
/// at the title's look. `None`, and `context` as it was, for any other stop
/// and if none is free after `most`.
///
/// # Safety
/// The title's image is mapped at `base`, and the pool its word at [`POOL`]
/// names, if it names one.
unsafe fn wait(
    base: usize,
    record: &EXCEPTION_RECORD,
    context: &mut CONTEXT,
    most: Duration,
    mut pause: impl FnMut(),
) -> Option<Duration> {
    if !super::stopped_at(base + STOP, record, context)
        // The title compares `eax` alone; its upper half is a count.
        || context.Rax as u32 != NONE as u32
        || context.Rsi != FROM_LOOK
    {
        return None;
    }
    let word = |at: usize| {
        // SAFETY: by contract. Other threads give contexts back meanwhile.
        unsafe { AtomicU64::from_ptr(at as *mut u64) }.load(Ordering::Acquire)
    };
    let pool = word(base + POOL) as usize;
    if pool == 0 {
        return None;
    }
    let began = Instant::now();
    while word(pool + HEAD) & NUMBER == NONE {
        if began.elapsed() >= most {
            return None;
        }
        pause();
    }
    context.Rip = (base + LOOK) as u64;
    Some(began.elapsed())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;
    use windows_sys::Win32::Foundation::EXCEPTION_BREAKPOINT;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    const FUNCTION: usize = LOOK - 0x17;
    /// Behind the stop: the function gives back [`NONE`].
    const GAVE_UP: usize = STOP + 2;
    const CONTEXTS: usize = 2;

    /// The pool: the head, and behind it the next free one of each context.
    #[repr(C, align(64))]
    struct Pool {
        _0: [u64; 4],
        head: AtomicU64,
        _28: [u64; 3],
        next: [AtomicU64; CONTEXTS],
    }

    impl Pool {
        fn new() -> Self {
            Self {
                _0: [0; 4],
                head: AtomicU64::new(0),
                _28: [0; 3],
                next: [AtomicU64::new(1), AtomicU64::new(NONE)],
            }
        }

        /// The last job of a batch gives its context back.
        fn give_back(&self, context: u64) {
            let mut head = self.head.load(Ordering::Acquire);
            loop {
                self.next[context as usize].store(head & NUMBER, Ordering::Relaxed);
                let new = ((head >> 32) + 1) << 32 | context;
                let set =
                    self.head
                        .compare_exchange(head, new, Ordering::AcqRel, Ordering::Acquire);
                match set {
                    Ok(_) => return,
                    Err(now) => head = now,
                }
            }
        }
    }

    /// The title's look with a take around it, as `fn() -> context`.
    fn stand_in() -> Title {
        let title = Title::new(0x99A_B000, &[(FUNCTION, 0x300), (POOL, 8)]);
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push rsi; mov rsi, FROM_LOOK; jmp LOOK
        title.write(FUNCTION, &[0x56, 0x48, 0xBE]);
        title.write(FUNCTION + 3, &FROM_LOOK.to_le_bytes());
        title.write(FUNCTION + 11, &[0xEB, 0x0A]);
        // r9d = eax & 1FFFFh; r11 = (rax >> 32) + 1 << 32 | [rcx+r9*8+40h];
        // lock cmpxchg [rcx+20h], r11; jne LOOK; mov eax, r9d; pop rsi; ret
        let take = [
            0x41, 0x89, 0xC1, 0x41, 0x81, 0xE1, 0xFF, 0xFF, 0x01, 0x00, 0x49, 0x89, 0xC3, 0x49,
            0xC1, 0xEB, 0x20, 0x49, 0xFF, 0xC3, 0x49, 0xC1, 0xE3, 0x20, 0x4E, 0x0B, 0x5C, 0xC9,
            0x40, 0xF0, 0x4C, 0x0F, 0xB1, 0x59, 0x20, 0x75, 0xC5, 0x44, 0x89, 0xC8, 0x5E, 0xC3,
        ];
        title.write(LOOK + LOOK_CODE.len(), &take);
        // mov eax, 1FFFEh; pop rsi; ret
        title.write(GAVE_UP, &[0xB8, 0xFE, 0xFF, 0x01, 0x00, 0x5E, 0xC3]);
        title
    }

    /// Four threads begin 25 batches each, with two contexts for them all. No
    /// two batches have the same context at once. How many got one.
    fn batches(title: Title) -> usize {
        let pool = Pool::new();
        title.write(POOL, &(&raw const pool as usize).to_le_bytes());
        // SAFETY: the function written by `stand_in`.
        let take: extern "system" fn() -> u32 =
            unsafe { std::mem::transmute(title.base + FUNCTION) };
        let users = [AtomicU32::new(0), AtomicU32::new(0)];
        let got = AtomicUsize::new(0);
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| {
                    for _ in 0..25 {
                        let context = take();
                        if u64::from(context) == NONE {
                            continue;
                        }
                        got.fetch_add(1, Ordering::Relaxed);
                        let user = &users[context as usize];
                        assert_eq!(user.fetch_add(1, Ordering::AcqRel), 0, "it is its own");
                        std::thread::sleep(Duration::from_millis(1));
                        assert_eq!(user.fetch_sub(1, Ordering::AcqRel), 1);
                        pool.give_back(u64::from(context));
                    }
                });
            }
        });
        got.into_inner()
    }

    #[test]
    fn a_batch_that_finds_no_context_free_is_not_stopped() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = [(STOP, GAVE_UP)];
        let (got, stopped) = testing::stops(title, &exits, || batches(title));
        assert_eq!(got + stopped, 100);
        assert_ne!(stopped, 0, "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let (got, stopped) = testing::stops(title, &exits, || batches(title));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!((got, stopped), (100, 0));
    }

    #[test]
    fn the_look_is_at_the_pool_and_leads_to_the_stop() {
        let four = |at: usize| i32::from_le_bytes(LOOK_CODE[at..at + 4].try_into().unwrap());
        assert_eq!((LOOK + 7).wrapping_add_signed(four(3) as isize), POOL);
        assert_eq!(usize::from(LOOK_CODE[10]), HEAD);
        assert_eq!(four(12) as u64, NONE);
        let end = LOOK + LOOK_CODE.len();
        assert_eq!(end.wrapping_add_signed(four(18) as isize), STOP);
    }

    #[test]
    fn one_changed_byte_leaves_the_stop_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_pool_that_stays_empty_and_any_other_stop_stay_the_titles() {
        let title = stand_in();
        let pool = Pool::new();
        let stop = title.base + STOP;
        // SAFETY: plain data.
        let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        (context.Rip, context.Rax, context.Rsi) = (stop as u64, 5 << 32 | NONE, FROM_LOOK);
        record.ExceptionCode = EXCEPTION_BREAKPOINT;
        record.ExceptionAddress = stop as *mut _;
        let turns = std::cell::Cell::new(0);
        let look = |record: &EXCEPTION_RECORD, context: &mut CONTEXT, most| {
            let pause = || turns.set(turns.get() + 1);
            // SAFETY: the stand-in and its pool.
            unsafe { wait(title.base, record, context, most, pause) }.is_some()
        };
        assert!(!look(&record, &mut context, WAIT_MOST), "no pool yet");
        title.write(POOL, &(&raw const pool as usize).to_le_bytes());
        pool.head.store(9 << 32 | NONE, Ordering::Relaxed);
        assert!(!look(&record, &mut context, Duration::ZERO), "none in time");
        assert_eq!(context.Rip, stop as u64);
        pool.head.store(9 << 32 | 1, Ordering::Relaxed);
        // The other way to the same stop, and a word that is not "none".
        context.Rsi = 0;
        assert!(!look(&record, &mut context, WAIT_MOST));
        (context.Rsi, context.Rax) = (FROM_LOOK, 1);
        assert!(!look(&record, &mut context, WAIT_MOST));
        context.Rax = NONE;
        let mut other = record;
        other.ExceptionAddress = (stop - 1) as *mut _;
        assert!(!look(&other, &mut context, WAIT_MOST));
        assert_eq!(turns.get(), 0, "none of them waits");
        assert!(look(&record, &mut context, WAIT_MOST));
        assert_eq!(context.Rip, (title.base + LOOK) as u64);
    }
}
