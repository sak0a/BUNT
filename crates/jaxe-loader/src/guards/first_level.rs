//! A texture's first level has no level in front of it.
//!
//! When the title adds a texture to a streaming job (`title+0xFCFB0`), it
//! works out how much a level takes. In a class whose levels lie one behind
//! another, that is the level's end less the end of the one in front of it
//! (`title+0xFD188`). It does so for level 0 too: the index of the one in
//! front of it is then FFFFFFFFh, and the read is 8 GB past the class. That
//! ends the run (`title+0xFD193`), or takes a number that is not the class's.
//!
//! Level 0 now goes the way the title has for a class that is laid out
//! otherwise: nothing is taken off. Any other level is as before.
//!
//! From LarpCity (da3ec4e, `mips/first_range.rs`), GPL-3.0-or-later. No
//! other project has it. That the read is wrong and what level 0 takes
//! follows from the 17 bytes compared here.

use super::Image;

pub(super) const SWITCH: &str = "JAXE_FIRST_LEVEL_GUARD";

/// Where the function starts, and how far behind the code below it is looked
/// at for jumps into that code.
const ADD: usize = 0xF_CFB0;
const PAST: usize = 0x400;
/// `cmp byte [rsp+2Eh], 0`, whether the levels lie one behind another; `je`
/// past the rest; `lea r8d, [r14-1]`; `sub r9w, [r15+r8*2+18h]`
const LEVEL: usize = 0xF_D188;
const LEVEL_CODE: [u8; 17] = [
    0x80, 0x7C, 0x24, 0x2E, 0x00, 0x74, 0x0A, 0x45, 0x8D, 0x46, 0xFF, 0x66, 0x47, 0x2B, 0x4C, 0x47,
    0x18,
];
const SITES: [(usize, &[u8]); 1] = [(LEVEL, &LEVEL_CODE)];

/// The same, called, with a way out for level 0. The flags are then the ones
/// of the title's way past the rest.
const GUARDED: [u8; 23] = [
    0x80, 0x7C, 0x24, 0x36, 0x00, // cmp byte [rsp+36h], 0
    0x74, 0x0F, // je the ret
    0x45, 0x85, 0xF6, // test r14d, r14d
    0x74, 0x0A, // jz the ret
    0x45, 0x8D, 0x46, 0xFF, // lea r8d, [r14-1]
    0x66, 0x47, 0x2B, 0x4C, 0x47, 0x18, // sub r9w, [r15+r8*2+18h]
    0xC3, // ret
];

/// Has the function of `image` take nothing off level 0.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    let len = LEVEL_CODE.len();
    image.reads_on(ADD, LEVEL)?;
    image.no_jump_into(LEVEL..LEVEL + len, ADD..LEVEL + len + PAST)?;
    // SAFETY: whole instructions, compared, that no jump enters but at their
    // first, in code that does not run yet. The stub does what they did.
    unsafe { crate::call_stub(image.base + LEVEL, &LEVEL_CODE, &GUARDED) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{self, Title, refuses_every_changed_byte};
    use super::*;

    const ENTER: usize = LEVEL - 25;
    const LEAVE: usize = LEVEL + LEVEL_CODE.len();

    /// `fn(level, class, its end, whether they lie one behind another)` around
    /// the title's code: what the level takes, and its flags.
    fn stand_in() -> Title {
        let title = Title::new(0xF_E000, &[(ADD, 0x1000)]);
        title.write(ADD, &[0x90; 0x700]);
        title.write(LEVEL, &LEVEL_CODE);
        // push r14; push r15; sub rsp, 38h; mov r14, rcx; mov r15, rdx;
        // mov [rsp+2Eh], r9b; mov r9, r8; a nop of 3 bytes
        let enter = [
            0x41, 0x56, 0x41, 0x57, 0x48, 0x83, 0xEC, 0x38, 0x49, 0x89, 0xCE, 0x49, 0x89, 0xD7,
            0x44, 0x88, 0x4C, 0x24, 0x2E, 0x4D, 0x89, 0xC1, 0x0F, 0x1F, 0x00,
        ];
        title.write(ENTER, &enter);
        // pushfq; pop rax; shl rax, 10h; mov ax, r9w; add rsp, 38h; pop r15;
        // pop r14; ret
        let leave = [
            0x9C, 0x58, 0x48, 0xC1, 0xE0, 0x10, 0x66, 0x44, 0x89, 0xC8, 0x48, 0x83, 0xC4, 0x38,
            0x41, 0x5F, 0x41, 0x5E, 0xC3,
        ];
        title.write(LEAVE, &leave);
        title
    }

    /// What a level takes, and the flags the code behind meets.
    fn takes(title: Title, level: u64, end: u64, behind: bool) -> (u16, u64) {
        // The levels' ends are 18h into the class.
        let mut class = [0u16; 16];
        class[12..15].copy_from_slice(&[5, 9, 14]);
        // SAFETY: the stand-in's function, with a class it reads inside of
        // unless a test means it not to.
        let range: extern "system" fn(u64, *const u16, u64, bool) -> u64 =
            unsafe { std::mem::transmute(title.base + ENTER) };
        let answer = range(level, class.as_ptr(), end, behind);
        // Carry, parity, zero, sign, overflow.
        (answer as u16, answer >> 16 & 0x8C5)
    }

    #[test]
    fn the_first_level_takes_all_up_to_its_end() {
        let title = stand_in();
        let known = || {
            [
                takes(title, 1, 9, true),
                takes(title, 2, 14, true),
                takes(title, 1, 9, false),
                takes(title, 0, 5, false),
            ]
        };
        let as_it_was = known();
        assert_eq!(as_it_was.map(|(takes, _)| takes), [4, 5, 9, 5]);
        // The read past the class, where nothing is on this machine or a
        // number that is not the class's.
        let first = || takes(title, 0, 5, true);
        let exits = [(LEVEL + 11, LEAVE)];
        let (_, stopped) = testing::stops(title, &exits, first);
        assert_eq!(stopped, 1, "the title as it is");
        // SAFETY: the stand-in, which nothing runs now.
        unsafe { install(title.image()) }.unwrap();
        assert_eq!(known(), as_it_was);
        let (first, stopped) = testing::stops(title, &exits, first);
        assert_eq!((first, stopped), (as_it_was[3], 0));
    }

    #[test]
    fn code_with_a_jump_into_the_place_is_left_as_it_is() {
        // jmp to the lea from in front and from behind; to the first
        // instruction and past the last, which is as before.
        for (from, to, fine) in [
            (ADD, LEVEL + 7, false),
            (LEAVE + 0x100, LEVEL + 7, false),
            (ADD, LEVEL, true),
            (LEAVE + 0x100, LEAVE, true),
        ] {
            let title = stand_in();
            title.write(from, &[0xE9]);
            let by = (to as i64 - from as i64 - 5) as i32;
            title.write(from + 1, &by.to_le_bytes());
            // SAFETY: the stand-in, which nothing runs.
            let done = unsafe { install(title.image()) };
            assert_eq!(done.is_ok(), fine, "{from:#x} to {to:#x}: {done:?}");
            assert_eq!(title.read(LEVEL) == LEVEL_CODE, !fine);
        }
        // An instruction that starts in front of the place and ends in it.
        let title = stand_in();
        title.write(LEVEL - 2, &[0xB8]);
        // SAFETY: as above.
        assert!(unsafe { install(title.image()) }.is_err());
    }

    #[test]
    fn one_changed_byte_leaves_the_place_to_the_title() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
