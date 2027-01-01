//! A part of an object that is gone is passed over.
//!
//! The title goes through the parts of an object. It looks whether a part is
//! there for the first question it has about it (`title+0xF4E6FD`), and then
//! reads what the part belongs to all the same (`title+0xF4E711`). A part
//! that another thread has taken away ends the run there with a read of 58h,
//! as after the player was put somewhere else out of a fight.
//!
//! Only when that one read was made from nothing, the thread goes on with
//! the next part, where the title goes itself for a part that belongs to
//! nothing (`title+0xF4E887`). No code of the title changes, and a part that
//! is there is not looked at.
//!
//! The fault, the place and the way on are from Tequila (2bbae26c and
//! e3e26a59, `crashguard.rs`), which changes the title's code so that it looks
//! first. Mandy answers the same read with the same way on (d1205768,
//! `title_faults.rs`). Both are GPL-3.0-or-later. That the way on leads to the
//! next part is their reading. What is checked here is that the read is the
//! one they name and that an instruction starts where the thread goes on.

use super::Image;
use iced_x86::{OpKind, Register};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = super::RARE_FAULTS;

/// `test rax, rax`, the part; `je` past the question to [`READS`]
const LOOKS: usize = 0xF4_E6FD;
const LOOKS_CODE: [u8; 5] = [0x48, 0x85, 0xC0, 0x74, 0x0F];
/// The read of what the part belongs to, [`OWNER`] into the part in `rax`.
const READS: usize = LOOKS + LOOKS_CODE.len() + LOOKS_CODE[4] as usize;
const OWNER: usize = 0x58;
/// Where the title goes on with the next part.
const NEXT: usize = 0xF4_E887;

/// The image whose read is answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// Has [`answered`] take the read of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&[(LOOKS, &LOOKS_CODE)])?;
    let read = image.instructions(READS..NEXT)?.next();
    let owner = |read: iced_x86::Instruction| {
        (0..read.op_count()).any(|n| read.op_kind(n) == OpKind::Memory)
            && read.memory_base() == Register::RAX
            && read.memory_index() == Register::None
            && read.memory_displacement64() == OWNER as u64
    };
    if !read.is_some_and(owner) {
        return Err(format!("title+{READS:#x} is not the read expected"));
    }
    image.reads_on(READS, NEXT)?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is the read from a part that is gone. The
/// thread then goes on with the next part.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || context.Rax != 0 || !super::read_nothing(base + READS, OWNER, record, context) {
        return false;
    }
    context.Rip = (base + NEXT) as u64;
    let parts = PASSED_OVER.fetch_add(1, Ordering::Relaxed) + 1;
    if parts.is_power_of_two() {
        tracing::warn!(
            parts,
            "guard: a part of an object was gone and was passed over ({SWITCH})"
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
    const SITES: [(usize, &[u8]); 1] = [(LOOKS, &LOOKS_CODE)];
    /// The stand-in's entry, and where the test sends a thread that was
    /// stopped.
    const WALK: usize = LOOKS - 0x30;
    const GAVE_UP: usize = 0xF4_E8C0;
    /// The title's way for a part whose owner it has.
    const HAS_OWNER: usize = READS + 13;

    /// A part: who it belongs to, and how often it was asked the first
    /// question.
    #[repr(C)]
    struct Part {
        before: [u8; OWNER],
        owner: usize,
        asked: u64,
    }

    /// The walk as `fn(parts, how many) -> how many have an owner`, or
    /// [`u64::MAX`] for a thread that was stopped. `owner` is what it reads
    /// the part's owner with.
    fn stand_in(owner: &[u8]) -> Title {
        let title = Title::new(0xF5_0000, &[(0xF4_E000, 0x1000)]);
        title.write(WALK, &[0x90; GAVE_UP - WALK]);
        // xor r8d, r8d; the loop's start: mov rax, [rcx]; jmp to the look
        title.write(WALK, &[0x45, 0x31, 0xC0, 0x48, 0x8B, 0x01]);
        title.write(LOOKS, &LOOKS_CODE);
        // The question: inc qword [rax+60h]
        title.write(LOOKS + 5, &[0x48, 0xFF, 0x40, 0x60]);
        title.write(READS, owner);
        // test rax, rax; je NEXT; inc r8; jmp NEXT
        let to = |from: usize| ((NEXT - from) as u32).to_le_bytes();
        title.write(READS + 4, &[0x48, 0x85, 0xC0, 0x0F, 0x84]);
        title.write(READS + 9, &to(HAS_OWNER));
        title.write(HAS_OWNER, &[0x49, 0xFF, 0xC0, 0xE9]);
        title.write(HAS_OWNER + 4, &to(HAS_OWNER + 8));
        // add rcx, 8; dec rdx; jne to the loop's start; mov rax, r8; ret
        let back = (WALK + 3).wrapping_sub(NEXT + 13) as u32;
        title.write(
            NEXT,
            &[0x48, 0x83, 0xC1, 0x08, 0x48, 0xFF, 0xCA, 0x0F, 0x85],
        );
        title.write(NEXT + 9, &back.to_le_bytes());
        title.write(NEXT + 13, &[0x4C, 0x89, 0xC0, 0xC3]);
        // mov rax, -1; ret
        title.write(GAVE_UP, &[0x48, 0xC7, 0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xC3]);
        title
    }

    /// `mov rax, [rax+58h]`
    const READ_OWNER: [u8; 4] = [0x48, 0x8B, 0x40, OWNER as u8];

    fn walk(title: Title, parts: &[*mut Part]) -> u64 {
        // SAFETY: the stand-in's code, which takes the two and returns.
        let walk: extern "system" fn(*const *mut Part, usize) -> u64 =
            unsafe { std::mem::transmute(title.base + WALK) };
        walk(parts.as_ptr(), parts.len())
    }

    #[test]
    fn a_part_that_is_gone_is_passed_over() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in(&READ_OWNER);
        let exits = [(READS, GAVE_UP)];
        let part = |owner| Part {
            before: [0; OWNER],
            owner,
            asked: 0,
        };
        let (mut first, mut none, mut last) = (part(1), part(0), part(2));
        let gone = std::ptr::null_mut();
        let parts = [&raw mut first, gone, &raw mut none, gone, &raw mut last];
        let (with, stopped) = testing::stops(title, &exits, || walk(title, &parts));
        assert_eq!((with, stopped), (u64::MAX, 1), "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let before = PASSED_OVER.load(Ordering::Relaxed);
        let (with, stopped) = testing::stops(title, &exits, || walk(title, &parts));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!((with, stopped), (2, 0));
        assert_eq!(PASSED_OVER.load(Ordering::Relaxed), before + 2);
        // The first was asked in both walks, those behind the gone one once.
        assert_eq!([first.asked, none.asked, last.asked], [2, 1, 1]);
    }

    /// A read from another address, or at another place, is none of ours.
    #[test]
    fn only_that_one_read_from_nothing_is_answered() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in(&READ_OWNER);
        // SAFETY: as above.
        unsafe { install(title.image()) }.unwrap();
        let fault = |at: usize, rax: u64, address: usize| {
            // SAFETY: both are plain numbers.
            let (mut record, mut context) = unsafe {
                (
                    std::mem::zeroed::<EXCEPTION_RECORD>(),
                    std::mem::zeroed::<CONTEXT>(),
                )
            };
            record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
            record.ExceptionAddress = (title.base + at) as _;
            record.NumberParameters = 2;
            record.ExceptionInformation[1] = address;
            (context.Rip, context.Rax) = ((title.base + at) as u64, rax);
            let answered = answered(&record, &mut context);
            (answered, context.Rip as usize - title.base)
        };
        assert_eq!(fault(READS, 0, OWNER), (true, NEXT));
        for (at, rax, address) in [
            (READS, 0x7777, 0x7777 + OWNER),
            (READS, 0, OWNER + 8),
            (READS + 4, 0, OWNER),
        ] {
            assert_eq!(
                fault(at, rax, address),
                (false, at),
                "{rax:#x} {address:#x}"
            );
        }
        BASE.store(0, Ordering::Relaxed);
    }

    #[test]
    fn other_code_leaves_the_read_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(&READ_OWNER), &SITES, install);
        for other in [
            [0x48, 0x8B, 0x40, 0x50], // mov rax, [rax+50h]
            [0x48, 0x8B, 0x41, 0x58], // mov rax, [rcx+58h]
            [0x48, 0x83, 0xC0, 0x58], // add rax, 58h
        ] {
            let title = stand_in(&other);
            // SAFETY: as above.
            assert!(unsafe { install(title.image()) }.is_err(), "{other:02x?}");
        }
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
