//! A thread that asks a frame pool for memory before the pool is set up
//! waits for it.
//!
//! The memory of each frame comes from six pools. What a pool has left is
//! one word (`title+0x77ae340`, the low end in the low half, the high end in
//! the high half). The boot writes the pools on one thread while others
//! begin. A thread that asks first reads 0, which looks like a pool with no
//! room, and the title ends itself at an `int3` (`title+0x31f50`).
//!
//! Only that stop is taken, with a word that was read as 0 in a pool that
//! has no base yet. The thread waits until the boot has written the whole
//! pool (its word, base, offset and first buffer, in that order), a
//! millisecond at a time and for [`WAIT_MOST`] in all. It goes on right
//! behind the `int3`. The title took a lock just before the stop and gives it
//! back just behind it, then compares the word with what it wanted: with 0
//! for both it tries to change the word from 0, sees that the word is
//! something else, and begins anew with the word as it is. What it had worked
//! out of the pool's other fields (`rbx`) is worked out again here.
//!
//! A pool that is set up and has no room stops the title as before. So does
//! a pool that is not set up when the time is over.
//!
//! The stop, and that a wait for the word is enough to go on, were found by
//! trustno1-coder (paales/Darner 94172d25ee). The way back through the lock
//! and the wait for the whole pool are ka1qux's (Clancy abcfd73c, c09c2f77).
//! Both are GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "JAXE_FRAME_POOL_WAIT";

const POOLS: u64 = 6;
/// By pool: its first buffer (`u64`, three a pool), how many buffers it has
/// (`u32`), its offset (`u32`), its base (`u64`) and its word (`u64`).
const BUFFERS: usize = 0x77A_E1D0;
const COUNTS: usize = 0x77A_E280;
const OFFSETS: usize = 0x77A_E2A0;
const BASES: usize = 0x77A_E310;
const WORDS: usize = 0x77A_E340;

/// The read of the word: `lea rax, [WORDS]`, `mov r14, [rax+r12*8]`.
const LOOK: usize = 0x3_1EE0;
const LOOK_CODE: [u8; 11] = [
    0x48, 0x8D, 0x05, 0x59, 0xC4, 0x77, 0x07, 0x4E, 0x8B, 0x34, 0xE0,
];
/// The compare the title comes back to: `cmp r14d, r15d`, `jle` to the
/// change of the word.
const COMPARE: usize = 0x3_1F1E;
const COMPARE_CODE: [u8; 5] = [0x45, 0x39, 0xFE, 0x0F, 0x8E];
/// `mov rcx, rbp`, `call lock`, `int3`, `mov rcx, rbp`, `call unlock`,
/// `jmp COMPARE`.
const LOCKED: usize = 0x3_1F48;
const STOP: usize = 0x3_1F50;
const LOCKED_CODE: [u8; 19] = [
    0x48, 0x89, 0xE9, 0xE8, 0xF0, 0x2B, 0xFD, 0xFF, 0xCC, 0x48, 0x89, 0xE9, 0xE8, 0x57, 0xBB, 0xD6,
    0x04, 0xEB, 0xC3,
];
const SITES: [(usize, &[u8]); 3] = [
    (LOOK, &LOOK_CODE),
    (COMPARE, &COMPARE_CODE),
    (LOCKED, &LOCKED_CODE),
];

/// The longest wait. Then the title stops where it did.
const WAIT_MOST: Duration = Duration::from_secs(10);

/// The image whose stop is taken, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static WAITS: AtomicU64 = AtomicU64::new(0);

/// Has [`waited`] take the stop of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    if image.at(WORDS, 8 * POOLS as usize).is_none() {
        return Err("the frame pools are not in the image".into());
    }
    // Release: with `waited`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether a breakpoint is the stop of a pool that was not set up yet, is
/// now, and the thread goes on.
pub(super) fn waited(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let pool = context.R12;
    let pause = || std::thread::sleep(Duration::from_millis(1));
    // SAFETY: `install` looked at this image, which stays mapped.
    let Some(waited) = (unsafe { wait(base, record, context, WAIT_MOST, pause) }) else {
        return false;
    };
    let count = WAITS.fetch_add(1, Ordering::Relaxed) + 1;
    if count.is_power_of_two() {
        tracing::warn!(
            count,
            pool,
            "guard: the title asked a frame pool for memory before it was set up; the thread waited {:.1} ms and goes on ({SWITCH})",
            waited.as_secs_f64() * 1e3
        );
    }
    true
}

/// How long the thread at `context` waited for its pool, with `context` where
/// it goes on. `None`, and `context` as it was, for any other stop and for a
/// pool that is not set up after `most`.
///
/// # Safety
/// The title's image is mapped at `base` as far as its frame pools.
unsafe fn wait(
    base: usize,
    record: &EXCEPTION_RECORD,
    context: &mut CONTEXT,
    most: Duration,
    mut pause: impl FnMut(),
) -> Option<Duration> {
    if !super::stopped_at(base + STOP, record, context)
        // A word that was there is a pool with no room.
        || context.R14 != 0
        || context.R12 >= POOLS
    {
        return None;
    }
    let pool = context.R12 as usize;
    // SAFETY: by contract. The boot writes these while they are read.
    let long =
        |at: usize| unsafe { AtomicU64::from_ptr((base + at) as *mut u64) }.load(Ordering::Acquire);
    let short = |at: usize| {
        // SAFETY: as above.
        unsafe { std::sync::atomic::AtomicU32::from_ptr((base + at) as *mut u32) }
            .load(Ordering::Acquire)
    };
    let word = || long(WORDS + 8 * pool);
    let start = || long(BASES + 8 * pool);
    // The word is written before the base: a base with no word is a pool that
    // was used up.
    if start() != 0 && word() == 0 {
        return None;
    }
    let began = Instant::now();
    loop {
        let first = long(BUFFERS + 24 * pool);
        if word() != 0 && start() != 0 && (first != 0 || short(COUNTS + 4 * pool) == 0) {
            // A pool with no buffer says nothing of its offset: one more turn.
            pause();
            context.Rbx = u64::from(short(OFFSETS + 4 * pool))
                .wrapping_add(start())
                .wrapping_sub(long(BUFFERS + 24 * pool));
            (context.R14, context.R15) = (0, 0);
            context.Rip = (base + STOP + 1) as u64;
            return Some(began.elapsed());
        }
        if began.elapsed() >= most {
            return None;
        }
        pause();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_BREAKPOINT};

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const LOCK: usize = 0x4B40;
    const UNLOCK: usize = 0x4D9_DAB0;
    const ALIGN_DOWN: usize = 0x55B_0C00;
    const FUNCTION: usize = 0x3_1E30;
    /// Where the test sends a thread that ran into the stop: it gives the lock
    /// back and returns 0.
    const GAVE_UP: usize = 0x3_2000;

    /// `fn(pool, size, alignment) -> address`, the title's take from the high
    /// end of a pool, with the title's own bytes at [`SITES`] and at
    /// `title+0x31eeb`, `title+0x31f13` and `title+0x55b0c00`. Between them
    /// stands code of the test's that does what the title's does there.
    const ALLOCATE: [(usize, &[u8]); 8] = [
        // push r15, r14, r12, rsi, rdi, rbx, rbp; sub rsp, 30h; mov r12, rcx;
        // mov [rsp+20h], edx; mov rdi, r8
        (
            FUNCTION,
            &[
                0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x55, 0x48, 0x83, 0xEC, 0x30,
                0x49, 0x89, 0xCC, 0x89, 0x54, 0x24, 0x20, 0x4C, 0x89, 0xC7,
            ],
        ),
        // ebx = OFFSETS[r12]; rbx += BASES[r12]; rbx -= BUFFERS[3 * r12];
        // mov ebp, 1; jmp LOOK
        (
            0x3_1E48,
            &[
                0x48, 0x8D, 0x0D, 0x51, 0xC4, 0x77, 0x07, 0x42, 0x8B, 0x1C, 0xA1, 0x48, 0x8D, 0x35,
                0xB6, 0xC4, 0x77, 0x07, 0x4A, 0x03, 0x1C, 0xE6, 0x48, 0x8D, 0x0D, 0x6B, 0xC3, 0x77,
                0x07, 0x4B, 0x8D, 0x04, 0x64, 0x48, 0x2B, 0x1C, 0xC1, 0xBD, 0x01, 0x00, 0x00, 0x00,
                0xEB, 0x6C,
            ],
        ),
        // (LOOK_CODE); test bpl, bpl; je: the title's. mov rcx, r14;
        // shr rcx, 32; sub ecx, [rsp+20h]; mov rdx, rbx; mov r8, rdi; jmp
        (
            0x3_1EEB,
            &[
                0x40, 0x84, 0xED, 0x0F, 0x84, 0xE1, 0x00, 0x00, 0x00, 0x4C, 0x89, 0xF1, 0x48, 0xC1,
                0xE9, 0x20, 0x2B, 0x4C, 0x24, 0x20, 0x48, 0x89, 0xDA, 0x49, 0x89, 0xF8, 0xEB, 0x0C,
            ],
        ),
        // The title's: and ecx, -80h; call ALIGN_DOWN; mov r15, rax;
        // cmp r14d, r15d; jle +80h. lea rbp, [the lock]; jmp LOCKED
        (
            0x3_1F13,
            &[
                0x83, 0xE1, 0x80, 0xE8, 0xE5, 0xEC, 0x57, 0x05, 0x49, 0x89, 0xC7, 0x45, 0x39, 0xFE,
                0x0F, 0x8E, 0x80, 0x00, 0x00, 0x00, 0x48, 0x8D, 0x2D, 0x7A, 0xC5, 0x77, 0x07, 0xEB,
                0x18,
            ],
        ),
        // The new word (r15d high, r14d low) for r14, or r14 = the word as it
        // is and once more from the look on.
        (
            0x3_1FA7,
            &[
                0x44, 0x89, 0xF0, 0x4C, 0x89, 0xF9, 0x48, 0xC1, 0xE1, 0x20, 0x48, 0x09, 0xC1, 0x4C,
                0x89, 0xF0, 0x48, 0x8D, 0x15, 0x82, 0xC3, 0x77, 0x07, 0xF0, 0x4A, 0x0F, 0xB1, 0x0C,
                0xE2, 0x74, 0x11, 0x49, 0x89, 0xC6, 0xE9, 0x26, 0xFF, 0xFF, 0xFF,
            ],
        ),
        // eax = r15d; rax += BASES[r12]; the epilogue
        (
            0x3_1FD7,
            &[
                0x44, 0x89, 0xF8, 0x48, 0x8D, 0x0D, 0x2F, 0xC3, 0x77, 0x07, 0x4A, 0x03, 0x04, 0xE1,
                0x48, 0x83, 0xC4, 0x30, 0x5D, 0x5B, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5E, 0x41, 0x5F,
                0xC3,
            ],
        ),
        // mov rcx, rbp; call UNLOCK; xor eax, eax; jmp to the epilogue
        (
            GAVE_UP,
            &[
                0x48, 0x89, 0xE9, 0xE8, 0xA8, 0xBA, 0xD6, 0x04, 0x31, 0xC0, 0xEB, 0xD9,
            ],
        ),
        // The title's: lea rax, [rdx+rcx]; xor edx, edx; div r8;
        // sub rcx, rdx; mov rax, rcx; ret
        (
            ALIGN_DOWN,
            &[
                0x48, 0x8D, 0x04, 0x0A, 0x31, 0xD2, 0x49, 0xF7, 0xF0, 0x48, 0x29, 0xD1, 0x48, 0x89,
                0xC8, 0xC3,
            ],
        ),
    ];

    static HELD: AtomicBool = AtomicBool::new(false);
    /// Threads that came to the lock, right before the stop.
    static CAME: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn lock(_: usize) {
        CAME.fetch_add(1, Ordering::Relaxed);
        while HELD.swap(true, Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    extern "system" fn unlock(_: usize) {
        assert!(HELD.swap(false, Ordering::Release));
    }

    fn stand_in() -> Title {
        let title = Title::new(
            0x77A_F000,
            &[
                (LOCK, 0x10),
                (FUNCTION, 0x200),
                (UNLOCK, 0x10),
                (ALIGN_DOWN, 0x10),
                (BUFFERS, 0x300),
            ],
        );
        for (rva, code) in ALLOCATE {
            title.write(rva, code);
        }
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        title.jump_to(LOCK, lock as *const () as usize);
        title.jump_to(UNLOCK, unlock as *const () as usize);
        title
    }

    /// Six rounds of a boot that writes a pool while three threads take
    /// from it: how many of the 18 got memory. Each has its own inside the
    /// pool, aligned as it asked.
    fn boots(title: Title) -> usize {
        const POOL: usize = 1;
        const SIZE: usize = 0x400;
        const ALIGN: usize = 0x300;
        const START: u64 = 0x7000_0000_1000;
        const BUFFER: u64 = 0x7000_0000_0000;
        const ROOM: u64 = 0x10_0000;
        // SAFETY: the function written above.
        let allocate: extern "system" fn(usize, usize, usize) -> usize =
            unsafe { std::mem::transmute(title.base + FUNCTION) };
        let mut given = 0;
        for _ in 0..6 {
            title.write(BUFFERS, &[0; WORDS + 48 - BUFFERS]);
            title.word(COUNTS + 4 * POOL).store(1, Ordering::Relaxed);
            CAME.store(0, Ordering::Relaxed);
            let mut taken = std::thread::scope(|threads| {
                let threads: Vec<_> = (0..3)
                    .map(|_| threads.spawn(|| allocate(POOL, SIZE, ALIGN)))
                    .collect();
                // All have read the word by then.
                while CAME.load(Ordering::Relaxed) != 3 {
                    std::thread::sleep(Duration::from_millis(1));
                }
                let pause = || std::thread::sleep(Duration::from_millis(4));
                title
                    .long(WORDS + 8 * POOL)
                    .store(ROOM << 32, Ordering::Release);
                pause();
                title.long(BASES + 8 * POOL).store(START, Ordering::Release);
                pause();
                title
                    .word(OFFSETS + 4 * POOL)
                    .store(0x30, Ordering::Release);
                title
                    .long(BUFFERS + 24 * POOL)
                    .store(BUFFER, Ordering::Release);
                threads
                    .into_iter()
                    .map(|t| t.join().unwrap())
                    .collect::<Vec<_>>()
            });
            assert!(!HELD.load(Ordering::Relaxed), "the title's lock is free");
            taken.retain(|&at| at != 0);
            given += taken.len();
            taken.sort_unstable();
            for &at in &taken {
                assert!((START as usize..(START + ROOM) as usize).contains(&at));
                assert_eq!((at + 0x30 - BUFFER as usize) % ALIGN, 0, "{at:#x}");
            }
            assert!(taken.windows(2).all(|two| two[0] + SIZE <= two[1]));
        }
        given
    }

    #[test]
    fn a_thread_that_asks_before_the_boot_wrote_the_pool_is_not_stopped() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = [(STOP, GAVE_UP)];
        let (given, stopped) = testing::stops(title, &exits, || boots(title));
        assert_eq!((given, stopped), (0, 18), "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let (given, stopped) = testing::stops(title, &exits, || boots(title));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!((given, stopped), (18, 0), "each waits for its pool");
    }

    #[test]
    fn the_code_leads_to_the_words_the_lock_and_the_compare() {
        let to = |end: usize, by: [u8; 4]| end.wrapping_add_signed(i32::from_le_bytes(by) as isize);
        let four = |code: &[u8], at: usize| code[at..at + 4].try_into().unwrap();
        assert_eq!(to(LOOK + 7, four(&LOOK_CODE, 3)), WORDS);
        assert_eq!(LOCKED_CODE[STOP - LOCKED], 0xCC);
        assert_eq!(to(LOCKED + 8, four(&LOCKED_CODE, 4)), LOCK);
        assert_eq!(to(LOCKED + 17, four(&LOCKED_CODE, 13)), UNLOCK);
        let back = LOCKED_CODE[18] as i8 as isize;
        assert_eq!((LOCKED + 19).wrapping_add_signed(back), COMPARE);
    }

    #[test]
    fn one_changed_byte_leaves_the_stop_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        refuses_every_changed_byte(title, &SITES, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
        let short = Image {
            size: WORDS,
            ..title.image()
        };
        // SAFETY: the stand-in, which nothing runs.
        assert!(unsafe { install(short) }.is_err(), "no pools in the image");
        // SAFETY: as above.
        unsafe { install(title.image()) }.unwrap();
        assert_eq!(BASE.swap(0, Ordering::Relaxed), title.base);
    }

    #[test]
    fn a_pool_with_no_room_and_any_other_stop_stay_the_titles() {
        let title = stand_in();
        let stop = title.base + STOP;
        // SAFETY: plain data.
        let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        (context.Rip, context.R12, context.R15, context.Rbx) = (stop as u64, 2, 0x100, 5);
        record.ExceptionCode = EXCEPTION_BREAKPOINT;
        record.ExceptionAddress = stop as *mut _;
        let turns = Cell::new(0);
        let look = |record: &EXCEPTION_RECORD, context: &mut CONTEXT, most| {
            // SAFETY: the stand-in has its pools.
            unsafe {
                wait(title.base, record, context, most, || {
                    turns.set(turns.get() + 1)
                })
            }
        };
        // Nobody sets it up in time.
        assert!(look(&record, &mut context, Duration::ZERO).is_none());
        assert_eq!(
            (context.Rip, context.R15, context.Rbx),
            (stop as u64, 0x100, 5)
        );
        // Set up and used up to the last byte.
        title.long(BASES + 16).store(0x7000, Ordering::Relaxed);
        assert!(look(&record, &mut context, WAIT_MOST).is_none());
        title.long(WORDS + 16).store(1 << 54, Ordering::Relaxed);
        title.word(OFFSETS + 8).store(0x30, Ordering::Relaxed);
        title.long(BUFFERS + 48).store(0x1000, Ordering::Relaxed);
        // The word was read, and there was no room in it.
        context.R14 = 7;
        assert!(look(&record, &mut context, WAIT_MOST).is_none());
        // No pool of that number.
        (context.R14, context.R12) = (0, POOLS);
        assert!(look(&record, &mut context, WAIT_MOST).is_none());
        context.R12 = 2;
        // Another exception, another place, one that cannot be continued.
        let mut other = record;
        other.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        assert!(look(&other, &mut context, WAIT_MOST).is_none());
        other = record;
        other.ExceptionAddress = (stop - 1) as *mut _;
        assert!(look(&other, &mut context, WAIT_MOST).is_none());
        other = record;
        other.ExceptionFlags = 1;
        assert!(look(&other, &mut context, WAIT_MOST).is_none());
        assert_eq!(turns.get(), 0, "none of them waits");
        // The same pool, set up by now.
        assert!(look(&record, &mut context, WAIT_MOST).is_some());
        assert_eq!(context.Rip, stop as u64 + 1);
        assert_eq!((context.R14, context.R15), (0, 0));
        assert_eq!(context.Rbx, 0x30 + 0x7000 - 0x1000);
    }
}
