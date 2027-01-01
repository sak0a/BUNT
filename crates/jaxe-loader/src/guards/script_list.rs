//! A script that reads an entry of a list that is not there gets the title's
//! answer for an empty one.
//!
//! The title's script interpreter reads an entry of a list by its number. It
//! compares the number with the list's length first (`title+0x3de39f1`) and
//! answers 0 for one past the end. It does not look whether there is a list.
//! A script that begins while a save or a mission loads can hold the address
//! of one that is not there yet, and the read of its length ends the game.
//!
//! At this one read, and only when the address is 8 with nothing in `rax`,
//! the thread goes on behind the compare with the flags of a length of 0. The
//! title then takes its own way for a number past the end. A list that is
//! there is read as before, and no code of the title changes.
//!
//! The place was found by trustno1-coder (paales/Darner e9f9f360), whose
//! answer 0 Vodka Continued, Tequila, Suspect and Clancy have too. The way
//! through the title's own test is LarpCity's (3d150012, `empty_reads.rs`),
//! after the Coroq contributors. All are GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD};

pub(super) const SWITCH: &str = "JAXE_SCRIPT_LIST_GUARD";

/// The list's length, in the list.
const LENGTH: usize = 8;
/// `cmp edx, [rax+8]`; `jae` to the way for a number past the end;
/// `imul edx, [rax+10h]`.
const LOOK: usize = 0x3DE_39F1;
const LOOK_CODE: [u8; 9] = [0x3B, 0x50, 0x08, 0x73, 0x11, 0x0F, 0xAF, 0x50, 0x10];
const COMPARE_LEN: usize = 3;

/// The flags a compare sets.
const CARRY: u32 = 1;
const PARITY: u32 = 1 << 2;
const ADJUST: u32 = 1 << 4;
const ZERO: u32 = 1 << 6;
const SIGN: u32 = 1 << 7;
const OVERFLOW: u32 = 1 << 11;

/// The image whose read is answered, 0 for none.
static BASE: AtomicUsize = AtomicUsize::new(0);
static ANSWERS: AtomicU64 = AtomicU64::new(0);

/// Has [`answered`] take the read of `image`.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&[(LOOK, &LOOK_CODE)])?;
    // Release: with `answered`, for the code compared.
    BASE.store(image.base, Ordering::Release);
    Ok(())
}

/// Whether an access violation is the read of a list that is not there. The
/// thread then goes on behind the compare.
pub(super) fn answered(record: &EXCEPTION_RECORD, context: &mut CONTEXT) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || context.Rax != 0 || !super::read_nothing(base + LOOK, LENGTH, record, context) {
        return false;
    }
    context.EFlags = compared_with_0(context.EFlags, context.Rdx as u32);
    context.Rip += COMPARE_LEN as u64;
    let answers = ANSWERS.fetch_add(1, Ordering::Relaxed) + 1;
    if answers.is_power_of_two() {
        tracing::warn!(
            answers,
            "guard: a script read an entry of a list that is not there and gets 0; if a mission does not go on, load an earlier save ({SWITCH})"
        );
    }
    true
}

/// `flags` behind a `cmp number, 0`.
pub(super) fn compared_with_0(flags: u32, number: u32) -> u32 {
    let mut flags = flags & !(CARRY | PARITY | ADJUST | ZERO | SIGN | OVERFLOW);
    if number == 0 {
        flags |= ZERO;
    }
    if number >> 31 != 0 {
        flags |= SIGN;
    }
    if (number as u8).count_ones() % 2 == 0 {
        flags |= PARITY;
    }
    flags
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;

    /// [`BASE`] is one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    /// The title's way for a number past the end.
    const PAST_THE_END: usize = LOOK + 5 + 0x11;
    /// What the stand-in answers there.
    const NONE: u32 = u32::MAX;
    /// Where the test sends a thread that was stopped.
    const GAVE_UP: usize = LOOK + 0x20;
    const NUMBERS: [u32; 7] = [0, 1, 2, 3, 255, 0x8000_0000, u32::MAX];

    /// The title's look, with `mov eax, edx; ret` behind it for an entry.
    fn stand_in() -> Title {
        let title = Title::new(0x3DE_4000, &[(LOOK, 0x40)]);
        title.write(LOOK, &LOOK_CODE);
        title.write(LOOK + LOOK_CODE.len(), &[0x89, 0xD0, 0xC3]);
        title.write(PAST_THE_END, &[0xB8, 0xFF, 0xFF, 0xFF, 0xFF, 0xC3]);
        title.write(GAVE_UP, &[0xB8, 0xFE, 0xFF, 0xFF, 0xFF, 0xC3]);
        title
    }

    /// Where each of [`NUMBERS`] lies in the list, or [`NONE`].
    fn entries(title: Title, list: *const u32) -> [u32; NUMBERS.len()] {
        NUMBERS.map(|number| {
            let at: usize;
            // SAFETY: the code reads the list, changes `edx` and `eax` and
            // returns.
            unsafe {
                std::arch::asm!(
                    "call {code}",
                    code = in(reg) title.base + LOOK,
                    inout("rax") list => at,
                    inout("edx") number => _,
                );
            }
            at as u32
        })
    }

    #[test]
    fn a_list_that_is_not_there_is_read_like_an_empty_one() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let exits = [(LOOK, GAVE_UP)];
        // A list of 3 entries, 24 bytes each, and one with none.
        let (three, empty) = ([0u32, 0, 3, 0, 24], [0u32, 0, 0, 0, 24]);
        let none = std::ptr::null();
        let (_, stopped) = testing::stops(title, &exits, || entries(title, none));
        assert_eq!(stopped, NUMBERS.len(), "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let (gone, stopped) = testing::stops(title, &exits, || entries(title, none));
        BASE.store(0, Ordering::Relaxed);
        assert_eq!(stopped, 0);
        assert_eq!(gone, entries(title, empty.as_ptr()));
        assert_eq!(gone, [NONE; NUMBERS.len()]);
        let there = entries(title, three.as_ptr());
        assert_eq!(there, [0, 24, 48, NONE, NONE, NONE, NONE]);
    }

    #[test]
    fn the_flags_are_those_of_a_compare_with_0() {
        const ALL: u32 = CARRY | PARITY | ADJUST | ZERO | SIGN | OVERFLOW;
        for number in NUMBERS {
            let flags: u64;
            // SAFETY: only the flags are read, by way of the stack.
            unsafe {
                std::arch::asm!(
                    "cmp {number:e}, 0", "pushfq", "pop {flags}",
                    number = in(reg) number, flags = out(reg) flags,
                );
            }
            for before in [0, u32::MAX] {
                let ours = compared_with_0(before, number);
                assert_eq!(ours & ALL, flags as u32 & ALL, "{number:#x}");
                assert_eq!(ours & !ALL, before & !ALL, "no other flag changes");
            }
        }
    }

    #[test]
    fn one_changed_byte_leaves_the_read_to_the_title() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        refuses_every_changed_byte(stand_in(), &[(LOOK, &LOOK_CODE)], install);
        assert_eq!(BASE.load(Ordering::Relaxed), 0);
    }
}
