//! A job about an object that is gone counts as done.
//!
//! A worker of the title takes the lock of the object a job is about, calls
//! the object's second method and gives the lock back (`title+0x27EFA9`). If
//! the object was destroyed while its job was queued, its memory is something
//! else by then. The lock is no lock, and the worker may wait for it for good,
//! or the call goes wherever the memory says and ends the run
//! (`title+0x27EFBE`).
//!
//! The call that takes the lock goes through here first. An object whose
//! first word is a table in the title's image, with a second method in the
//! image, has its lock taken as before. Anything else could only have been
//! called outside the title's code. The worker then goes on behind the place
//! where it gives the lock back, as after a job that is done. An object that
//! goes between this look and the call is not noticed, nor is one whose
//! memory already holds another object.
//!
//! LarpCity (f5b8188, `stale_job.rs`) and GIMZZY (d65f6af,
//! `title_guards/stubs.rs`, from Palmline by DismalWraps) have the same place
//! and the same way on, both GPL-3.0-or-later. They ask only whether the table
//! is in the title's constant data. The rule here cannot leave out an object
//! that has a method to call, wherever its table is.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

pub(super) const SWITCH: &str = "BUNT_STALE_JOB_GUARD";

/// `mov rcx, r13`, the lock 10h into the object; a call of [`LOCK`];
/// `cmp dword [r15+0Ch], 3`, the object's state; `je` to the last two;
/// `mov rax, [r15]`; `mov rcx, r15`; `call [rax+8]`; `mov rcx, r13`; a call
/// that gives the lock back.
const WORKER: usize = 0x27_EFA9;
const WORKER_CODE: [u8; 32] = [
    0x4C, 0x89, 0xE9, 0xE8, 0x8F, 0x5B, 0xD8, 0xFF, 0x41, 0x83, 0x7F, 0x0C, 0x03, 0x74, 0x09, 0x49,
    0x8B, 0x07, 0x4C, 0x89, 0xF9, 0xFF, 0x50, 0x08, 0x4C, 0x89, 0xE9, 0xE8, 0xE7, 0xEA, 0xB1, 0x04,
];
const TAKES: usize = 3;
/// `push r15`, `r14`, `rsi`, `rdi`, `rbp`, `rbx`
const LOCK: usize = 0x4B40;
const LOCK_CODE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const SITES: [(usize, &[u8]); 2] = [(WORKER, &WORKER_CODE), (LOCK, &LOCK_CODE)];

/// The image, its last place for a table with a second method, its size, and
/// the addresses of its lock function and of the code behind the worker's.
static BASE: AtomicUsize = AtomicUsize::new(0);
static LAST: AtomicUsize = AtomicUsize::new(0);
static SIZE: AtomicUsize = AtomicUsize::new(0);
static LOCK_AT: AtomicUsize = AtomicUsize::new(0);
static BEHIND: AtomicUsize = AtomicUsize::new(0);

/// In place of the worker's call of `lock(object + 10h)`. The lock function
/// has every register but `rax` and `rdx`, which are not its arguments, and
/// the stack as from the title.
#[unsafe(naked)]
extern "system" fn take_lock(_lock: usize) {
    core::arch::naked_asm!(
        "mov rax, [rcx - 0x10]",
        "mov rdx, rax",
        "sub rdx, [rip + {base}]",
        "cmp rdx, [rip + {last}]",
        "ja 2f",
        "mov rdx, [rax + 8]",
        "sub rdx, [rip + {base}]",
        "cmp rdx, [rip + {size}]",
        "jae 2f",
        "jmp [rip + {lock}]",
        "2:",
        "sub rsp, 0x28",
        "call {left_out}",
        // With the return address: the worker goes on elsewhere.
        "add rsp, 0x30",
        "jmp [rip + {behind}]",
        base = sym BASE,
        last = sym LAST,
        size = sym SIZE,
        lock = sym LOCK_AT,
        left_out = sym left_out,
        behind = sym BEHIND,
    )
}

static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

extern "system" fn left_out(_lock: usize) {
    let jobs = LEFT_OUT.fetch_add(1, Ordering::Relaxed) + 1;
    if jobs.is_power_of_two() {
        tracing::warn!(
            jobs,
            "guard: a job was left out because the object it was about is gone ({SWITCH})"
        );
    }
}

/// Has the worker of `image` look at a job's object first.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    let call = WORKER_CODE[TAKES..][..5].try_into().unwrap();
    // The title's threads start later.
    for (place, value) in [
        (&BASE, image.base),
        (&LAST, image.size - 16),
        (&SIZE, image.size),
        (&LOCK_AT, image.base + LOCK),
        (&BEHIND, image.base + WORKER + WORKER_CODE.len()),
    ] {
        place.store(value, Ordering::Relaxed);
    }
    // SAFETY: the call compared above, in code that does not run yet.
    // `take_lock` goes on in the lock function, or behind the worker's code
    // with the worker's stack and no lock held.
    unsafe {
        crate::call_site(
            image.base + WORKER + TAKES,
            &call,
            take_lock as *const () as usize,
        )
    }
    .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    /// [`BASE`] and the others are one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const UNLOCK: usize = 0x4D9_DAB0;
    const BEHIND_IT: usize = WORKER + WORKER_CODE.len();
    /// Constant data and a method of the stand-in's.
    const TABLES: usize = 0x5F4_1000;
    const METHOD: usize = 0x5F4_2000;

    /// An object: its table, its state (the upper half), its lock and how
    /// often its method ran.
    type Object = [u64; 4];

    /// The worker, `fn(object)`, with the title's code where it is known.
    fn stand_in() -> Title {
        let title = Title::new(
            0x5F4_3000,
            &[
                (WORKER - 16, 0x40),
                (LOCK, 0x20),
                (UNLOCK, 0x10),
                (TABLES, 0x1010),
            ],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push r13; push r15; sub rsp, 28h; mov r15, rcx; lea r13, [rcx+10h]
        let enter = [
            0x41, 0x55, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x49, 0x89, 0xCF, 0x4C, 0x8D, 0x69,
            0x10,
        ];
        title.write(WORKER - enter.len(), &enter);
        // add rsp, 28h; pop r15; pop r13; ret
        title.write(
            BEHIND_IT,
            &[0x48, 0x83, 0xC4, 0x28, 0x41, 0x5F, 0x41, 0x5D, 0xC3],
        );
        // pop rbx, rbp, rdi, rsi, r14, r15; inc dword [rcx]; ret
        title.write(
            LOCK + LOCK_CODE.len(),
            &[
                0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0x41, 0x5F, 0xFF, 0x01, 0xC3,
            ],
        );
        // inc dword [rcx+4], what the lock was for; dec dword [rcx]; ret
        title.write(UNLOCK, &[0xFF, 0x41, 0x04, 0xFF, 0x09, 0xC3]);
        // inc qword [rcx+18h]; ret
        title.write(METHOD, &[0x48, 0xFF, 0x41, 0x18, 0xC3]);
        // A table, and one whose second method is not in the image.
        title.write(TABLES + 8, &(title.base + METHOD).to_le_bytes());
        title.write(TABLES + 0x28, &0x10usize.to_le_bytes());
        title
    }

    /// Runs the worker on an object, and gives the object's lock word and how
    /// often its method ran.
    fn work(title: Title, table: usize, state: u64) -> [u64; 2] {
        // SAFETY: the stand-in's worker.
        let worker: extern "system" fn(*mut Object) =
            unsafe { std::mem::transmute(title.base + WORKER - 15) };
        let mut object: Object = [table as u64, state << 32, 0, 0];
        worker(&mut object);
        [object[2], object[3]]
    }

    /// What an object's first word may be once it is gone: a number, the next
    /// free place, an address in the image that is no table, one behind it.
    fn gone(title: Title) -> [usize; 4] {
        let free = Box::leak(Box::new([0usize; 4])).as_ptr() as usize;
        let image = title.base + TABLES;
        [0x8000_0001, free, image + 0x20, title.base + title.size]
    }

    #[test]
    fn a_job_whose_object_is_gone_takes_no_lock_and_calls_nothing() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // The call through the table that is none.
        let exits = [(WORKER + 21, BEHIND_IT)];
        let (_, stopped) = testing::stops(title, &exits, || work(title, 0, 1));
        assert_eq!(stopped, 1, "the title as it is");
        // SAFETY: the stand-in, which nothing runs now.
        unsafe { install(title.image()) }.unwrap();
        let before = LEFT_OUT.load(Ordering::Relaxed);
        let left_out = testing::stops(title, &exits, || work(title, 0, 1));
        assert_eq!(left_out, ([0, 0], 0));
        // Without the guard these would send the thread anywhere.
        for table in gone(title) {
            assert_eq!(work(title, table, 1), [0, 0], "{table:#x}");
        }
        assert_eq!(LEFT_OUT.load(Ordering::Relaxed), before + 5);
    }

    #[test]
    fn a_job_whose_object_is_there_runs_as_before() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let table = title.base + TABLES;
        // Taken and given back once, with the method unless the state is 3.
        let both = || [1, 3].map(|state| work(title, table, state));
        let as_it_was = both();
        assert_eq!(as_it_was, [[1 << 32, 1], [1 << 32, 0]]);
        // SAFETY: the stand-in, which nothing runs now.
        unsafe { install(title.image()) }.unwrap();
        let before = LEFT_OUT.load(Ordering::Relaxed);
        assert_eq!(both(), as_it_was);
        assert_eq!(LEFT_OUT.load(Ordering::Relaxed), before);
    }

    #[test]
    fn the_worker_calls_the_lock_and_skips_to_what_gives_it_back() {
        let to = |end: usize| {
            let by = &WORKER_CODE[end - 4..end];
            (WORKER + end).wrapping_add_signed(i32::from_le_bytes(by.try_into().unwrap()) as isize)
        };
        assert_eq!(to(TAKES + 5), LOCK);
        assert_eq!(to(WORKER_CODE.len()), UNLOCK);
        // The je of an object in state 3, to the second mov rcx, r13.
        assert_eq!(WORKER_CODE[13], 0x74);
        let last = 15 + usize::from(WORKER_CODE[14]);
        assert_eq!(WORKER_CODE[last..][..4], [0x4C, 0x89, 0xE9, 0xE8]);
        assert_eq!(last + 8, WORKER_CODE.len());
    }

    #[test]
    fn one_changed_byte_leaves_the_worker_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
