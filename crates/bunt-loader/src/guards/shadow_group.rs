//! The sun's shadows are drawn with a group of shaders the title keeps in a
//! global. As it makes its renderer's resources again (after an option of F10
//! or of its own that it lists for that, and after the engine's own request
//! that follows a load) it gives the 64 bytes of the group back and makes
//! another. An image that was prepared before keeps the address of the one
//! that is gone: the preparation copies it into the view, and the draw reads
//! the copy, on another thread and later. Once something else has the memory,
//! the title ends at +0x5387667. That is why most resets pass.
//!
//! The draw now reads the global itself, as the title's other passes that
//! draw with this group do. In every other image the two are the same. It is
//! one instruction in place of another of the same length, and nothing is
//! kept or freed by us.
//!
//! What goes wrong and the places are from Coroq 27e5567e
//! (`hooks/shadow_programs.rs`), and the one instruction is as in EngineHook
//! dfd0ad8 (`sites/title-fixes.toml`, `shadow_effect`). The code that gives
//! the group back is as in LarpCity c865049c (`option_change.rs`), after
//! TrustNo1 (Darner), who found the crash. All are GPL-3.0-or-later. Written
//! anew.

use super::Image;

pub(super) const SWITCH: &str = "BUNT_SHADOW_GROUP_GUARD";

/// The address of the group there is.
const GROUP: usize = 0x84D_CA20;

/// The preparation: mov rax, [GROUP] / mov [rsi+49E0h], rax
const COPY: usize = 0x7B_50D3;
const COPY_CODE: [u8; 14] = [
    0x48, 0x8B, 0x05, 0x46, 0x79, 0xD2, 0x07, 0x48, 0x89, 0x86, 0xE0, 0x49, 0x00, 0x00,
];

/// The draw: mov rcx, [rsi+49E0h]
const DRAW: usize = 0x53_748C;
const DRAW_CODE: [u8; 7] = [0x48, 0x8B, 0x8E, 0xE0, 0x49, 0x00, 0x00];
/// Behind it: add rsp, 28h / pop rdi / pop rsi / jmp +0x4E585E0
const DRAW_ON: [u8; 11] = [
    0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xE9, 0x42, 0x11, 0x92, 0x04,
];

/// The reset: mov rsi, [GROUP] / test rsi, rsi / je ... and, at the end, the
/// group is none: mov qword [GROUP], 0
const GIVE_BACK: usize = 0x328_F995;
const GIVE_BACK_CODE: [u8; 12] = [
    0x48, 0x8B, 0x35, 0x84, 0xD0, 0x24, 0x05, 0x48, 0x85, 0xF6, 0x74, 0x20,
];
const NO_GROUP: usize = 0x328_F9B6;
const NO_GROUP_CODE: [u8; 11] = [
    0x48, 0xC7, 0x05, 0x5F, 0xD0, 0x24, 0x05, 0x00, 0x00, 0x00, 0x00,
];

const SITES: [(usize, &[u8]); 5] = [
    (COPY, &COPY_CODE),
    (DRAW, &DRAW_CODE),
    (DRAW + DRAW_CODE.len(), &DRAW_ON),
    (GIVE_BACK, &GIVE_BACK_CODE),
    (NO_GROUP, &NO_GROUP_CODE),
];

/// mov rcx, [GROUP]
const fn from_the_global() -> [u8; DRAW_CODE.len()] {
    let [a, b, c, d] = ((GROUP - (DRAW + DRAW_CODE.len())) as i32).to_le_bytes();
    [0x48, 0x8B, 0x0D, a, b, c, d]
}

/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    image
        .at(GROUP, size_of::<usize>())
        .ok_or("the group's address is outside the image")?;
    // SAFETY: one whole instruction, compared above, in place of another that
    // writes the same register; no thread runs the title yet.
    unsafe { crate::patch(image.base + DRAW, &DRAW_CODE, &from_the_global()) }
        .map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::selected;
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::atomic::Ordering::Relaxed;

    /// What the draw goes on to, with the group in rcx.
    const USED: usize = 0x4E5_85E0;
    /// A view has the copy this far in.
    const COPIED: usize = 0x49E0;

    fn stand_in() -> Title {
        let at = |rva: usize| (rva, 0x40);
        let title = Title::new(
            GROUP + 8,
            &[at(COPY), at(DRAW), at(USED), at(GIVE_BACK), (GROUP, 8)],
        );
        for (rva, code) in SITES {
            title.write(rva, code);
        }
        // mov rax, rcx / ret
        title.write(USED, &[0x48, 0x89, 0xC8, 0xC3]);
        // The preparation as a function of the view.
        title.write(COPY - 4, &[0x56, 0x48, 0x89, 0xCE]); // push rsi / mov rsi, rcx
        title.write(COPY + COPY_CODE.len(), &[0x5E, 0xC3]); // pop rsi / ret
        // The draw's first steps.
        title.write(
            DRAW - 9,
            &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE], // push rsi, rdi / sub rsp, 28h / mov rsi, rcx
        );
        title
    }

    /// Prepares an image, has `between` happen, and gives the group the image
    /// is drawn with.
    fn drawn_with(title: Title, between: impl FnOnce()) -> u64 {
        let mut view = vec![0u64; COPIED / 8 + 1];
        // SAFETY: the title's code in the stand-in, on a view of ours.
        unsafe {
            let of = |rva: usize| {
                std::mem::transmute::<usize, extern "system" fn(*mut u64) -> u64>(title.base + rva)
            };
            of(COPY - 4)(view.as_mut_ptr());
            between();
            of(DRAW - 9)(view.as_mut_ptr())
        }
    }

    const GONE: u64 = 0xD_3385_7400;
    const THERE: u64 = 0xD_3411_2240;

    #[test]
    fn an_image_prepared_before_a_reset_is_drawn_with_the_group_the_reset_made() {
        let title = stand_in();
        let group = title.long(GROUP);
        let reset = || group.store(THERE, Relaxed);
        group.store(GONE, Relaxed);
        assert_eq!(drawn_with(title, reset), GONE, "the title's own fault");

        let guard = selected(|_| None).find(|g| g.switch == SWITCH).unwrap();
        // SAFETY: the stand-in, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        group.store(GONE, Relaxed);
        assert_eq!(drawn_with(title, reset), THERE);
        // With no reset between, the group is the one the image was prepared with.
        group.store(GONE, Relaxed);
        assert_eq!(drawn_with(title, || ()), GONE);
    }

    #[test]
    fn every_place_names_the_same_group() {
        let names = |at: usize, code: &[u8], behind: usize| {
            let end = code.len() - behind;
            let to = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
            (at + code.len()).wrapping_add_signed(to as isize)
        };
        assert_eq!(names(COPY, &COPY_CODE[..7], 0), GROUP);
        assert_eq!(names(GIVE_BACK, &GIVE_BACK_CODE[..7], 0), GROUP);
        assert_eq!(names(NO_GROUP, &NO_GROUP_CODE, 4), GROUP);
        assert_eq!(names(DRAW, &from_the_global(), 0), GROUP);
        assert_eq!(names(DRAW + 7, &DRAW_ON, 0), USED);
        assert_eq!(
            COPY_CODE[10..],
            DRAW_CODE[3..],
            "the draw reads what was copied"
        );
    }

    #[test]
    fn other_code_keeps_its_shadows_as_they_are() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
