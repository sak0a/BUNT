//! A child of an object that is gone is passed over.
//!
//! An object of the title that is made of others hands its state on to each
//! child with a call through the child's table (`title+0xDAB0F1`), and later
//! asks each what it is (`title+0xDAB162`). A child whose memory was given
//! back and cleared has no table any more, and either call ends the run with
//! a read of 28h or 90h.
//!
//! Only when one of the two calls has read from nothing in this way, the
//! thread goes on with the next child: at the test of the loop that hands the
//! state on (`title+0xDAB11F`), or where the questions end
//! (`title+0xDAB196`). Nothing is called on such a child, and nothing written
//! to it. No code of the title changes, and a child that is there is not
//! looked at.
//!
//! The fault, the two places and the two ways on are from larp-more-better
//! (af6892c, `crashguard.rs`). Tequila, GIMZZY and Clancy ship it as it is and
//! LNX (64c0c81, `childguard.rs`) in its own words, all GPL-3.0-or-later. They
//! change the title's code instead, so that it looks at each child first. That
//! the two ways on lead to the next child is their reading. What is checked
//! here is that an instruction starts there.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "JAXE_GONE_CHILD_GUARD";

/// `mov rax, [r15]`, the child's table; `call [rax+28h]`
const HANDS_ON: usize = 0xDA_B0EE;
const HANDS_ON_CODE: [u8; 6] = [0x49, 0x8B, 0x07, 0xFF, 0x50, 0x28];
/// `mov edx, 1D458290h`, the first question
const ASKS: usize = 0xDA_B157;
const ASKS_CODE: [u8; 5] = [0xBA, 0x90, 0x82, 0x45, 0x1D];
/// `call [rax+90h]`
const ASKED: usize = 0xDA_B162;
const ASKED_CODE: [u8; 6] = [0xFF, 0x90, 0x90, 0x00, 0x00, 0x00];
const SITES: [(usize, &[u8]); 3] = [
    (HANDS_ON, &HANDS_ON_CODE),
    (ASKS, &ASKS_CODE),
    (ASKED, &ASKED_CODE),
];

/// A call through a child's table: where it is, how far into the table it
/// reads, and where the thread goes on without the child.
struct Call {
    at: usize,
    field: usize,
    next: usize,
}
const CALLS: [Call; 2] = [
    Call {
        at: HANDS_ON + 3,
        field: 0x28,
        next: 0xDA_B11F,
    },
    Call {
        at: ASKED,
        field: 0x90,
        next: 0xDA_B196,
    },
];

/// The image whose calls are answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// Has [`answered`] take the calls of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    for call in &CALLS {
        image.reads_on(call.at, call.next)?;
    }
    image.reads_on(ASKS, ASKED)?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is one of the calls on a child without a
/// table. The thread then goes on with the next child.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    let here = |call: &&Call| super::read_nothing(base + call.at, call.field, record, context);
    if base == 0 || context.Rax != 0 {
        return false;
    }
    let Some(call) = CALLS.iter().find(here) else {
        return false;
    };
    // The call has pushed nothing yet.
    context.Rip = (base + call.next) as u64;
    let children = PASSED_OVER.fetch_add(1, Ordering::Relaxed) + 1;
    if children.is_power_of_two() {
        tracing::warn!(
            children,
            "guard: a child of an object was gone and was passed over ({SWITCH})"
        );
    }
    true
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// Where the test sends a thread that was stopped.
    const GAVE_UP: [usize; 2] = [0xDA_B130, 0xDA_B1B0];
    const HAND: usize = HANDS_ON - 13;
    const ASK: usize = ASKS - 13;

    /// A child: its table, and how often it was called.
    type Child = [usize; 2];

    extern "system" fn method(child: *mut Child) -> u32 {
        // SAFETY: the stand-in passes the child it was given.
        unsafe { (*child)[1] += 1 };
        7
    }

    /// The two pieces of code, each as `fn(child) -> eax`: 7 from the child,
    /// 0 where the next child would be next, 9 for a thread that was stopped.
    fn stand_in() -> Title {
        let title = Title::new(0xDA_C000, &[(0xDA_B000, 0x200)]);
        title.write(0xDA_B000, &[0x90; 0x200]);
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // push r15; push rdi; sub rsp, 28h; mov r15, rcx; mov rdi, rcx; nop
        let enter = [
            0x41, 0x57, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x49, 0x89, 0xCF, 0x48, 0x89, 0xCF,
        ];
        title.write(HAND, &enter);
        title.write(ASK, &enter);
        // mov rax, [rdi]; mov rcx, rdi
        title.write(ASKS + 5, &[0x48, 0x8B, 0x07, 0x48, 0x89, 0xF9]);
        let leave = [0x48, 0x83, 0xC4, 0x28, 0x5F, 0x41, 0x5F, 0xC3];
        title.write(HANDS_ON + 6, &leave);
        title.write(ASKED + 6, &leave);
        for (at, eax) in [
            (CALLS[0].next, 0),
            (CALLS[1].next, 0),
            (GAVE_UP[0], 9),
            (GAVE_UP[1], 9),
        ] {
            title.write(at, &[0xB8, eax, 0, 0, 0]);
            title.write(at + 5, &leave);
        }
        title
    }

    /// Each piece of code run on `child`.
    fn both(title: Title, child: &mut Child) -> [u32; 2] {
        [HAND, ASK].map(|at| {
            // SAFETY: a function written by `stand_in`, which reads a child.
            let run: extern "system" fn(*mut Child) -> u32 =
                unsafe { std::mem::transmute(title.base + at) };
            run(child)
        })
    }

    #[test]
    fn a_child_without_a_table_is_passed_over() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = [(CALLS[0].at, GAVE_UP[0]), (CALLS[1].at, GAVE_UP[1])];
        let gone = || both(title, &mut [0, 0]);
        assert_eq!(testing::stops(title, &exits, gone), ([9, 9], 2));
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let passed = testing::stops(title, &exits, gone);
        // A child that is there, in the title with the guard.
        let table = [method as *const () as usize; 0x98 / 8];
        let mut child = [table.as_ptr() as usize, 0];
        let there = testing::stops(title, &exits, || both(title, &mut child));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(passed, ([0, 0], 0));
        assert_eq!((there, child[1]), (([7, 7], 0), 2));
    }

    #[test]
    fn only_a_call_through_no_table_at_one_of_the_two_is_answered() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which nothing runs.
        unsafe { install(title.image()) }.unwrap();
        let answers = |at: usize, rax: usize, address: usize| {
            // SAFETY: plain data.
            let (mut context, mut record): (CONTEXT, EXCEPTION_RECORD) =
                unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
            (context.Rip, context.Rax) = ((title.base + at) as u64, rax as u64);
            record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
            record.ExceptionAddress = (title.base + at) as *mut _;
            record.NumberParameters = 2;
            record.ExceptionInformation[1] = address;
            let went_on = answered(&record, &mut context);
            assert_eq!(went_on, context.Rip != (title.base + at) as u64);
            went_on
        };
        for call in &CALLS {
            assert!(answers(call.at, 0, call.field));
            // A table elsewhere, another read there, another place.
            assert!(!answers(call.at, 8, 8 + call.field));
            assert!(!answers(call.at, 0, call.field + 8));
            assert!(!answers(call.at + 3, 0, call.field));
        }
        BASE.store(0, Ordering::Relaxed);
        assert!(!answers(CALLS[0].at, 0, 0x28), "not installed");
    }

    #[test]
    fn code_that_does_not_lead_on_leaves_the_calls_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for call in &CALLS {
            let title = stand_in();
            // mov eax, imm32, over the place to go on at.
            title.write(call.next - 2, &[0xB8]);
            // SAFETY: the stand-in, which nothing runs.
            assert!(unsafe { install(title.image()) }.is_err());
        }
        refuses_every_changed_byte(stand_in(), &SITES, install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
