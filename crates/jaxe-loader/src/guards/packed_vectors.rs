//! A record's vector is copied wherever it starts.
//!
//! The title copies vectors of four numbers from one record to another
//! (`title+0x4DB9C3E`). Both places are counted in numbers of four bytes, so
//! a vector behind a single number starts at four bytes past a multiple of
//! sixteen. The title copies with `vmovaps`, which takes multiples of sixteen
//! alone: at any other place the processor ends the run, at the load or at
//! the store behind it (`title+0x4DB9C47`, where it was met on an RX 7800 XT).
//!
//! Load and store are now the ones that take any place (`vmovups`). On a
//! multiple of sixteen both do the same. Length, registers and places stay.
//!
//! From Jaxe #1178 (ce2eda80, `hooks/packed_vectors.rs`, SovietBearz0r),
//! GPL-3.0-or-later. That the places are counted in fours follows from the
//! fifteen bytes compared here.

use super::Image;

pub(super) const SWITCH: &str = super::RARE_FAULTS;

const COPY: usize = 0x4DB_9C3E;
/// `vmovaps xmm0, [r15+r12*4]`; `inc r9d`; `vmovaps [r14+r11*4], xmm0`
const COPY_CODE: [u8; 15] = [
    0xC4, 0x81, 0x78, 0x28, 0x04, 0xA7, 0x41, 0xFF, 0xC1, 0xC4, 0x81, 0x78, 0x29, 0x04, 0x9E,
];
const SITES: [(usize, &[u8]); 1] = [(COPY, &COPY_CODE)];
/// The same with `vmovups` twice.
const ANYWHERE: [u8; 15] = [
    0xC4, 0x81, 0x78, 0x10, 0x04, 0xA7, 0x41, 0xFF, 0xC1, 0xC4, 0x81, 0x78, 0x11, 0x04, 0x9E,
];

/// Has the copy of `image` take a vector at any place.
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    image.holds(&SITES)?;
    // SAFETY: whole instructions, compared, each at its place and as long as
    // before, in code that does not run yet.
    unsafe { crate::patch(image.base + COPY, &COPY_CODE, &ANYWHERE) }.map_err(|why| why.to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::selected;
    use super::super::testing::{Title, refuses_every_changed_byte, stops};
    use super::*;

    /// `push r12`; `push r14`; `push r15`; `mov r15, rcx`; `mov r14, rdx`;
    /// `mov r12, r8`; `mov r11, r9`; `mov r9d, 7`
    const ENTER: [u8; 24] = [
        0x41, 0x54, 0x41, 0x56, 0x41, 0x57, 0x49, 0x89, 0xCF, 0x49, 0x89, 0xD6, 0x4D, 0x89, 0xC4,
        0x4D, 0x89, 0xCB, 0x41, 0xB9, 0x07, 0x00, 0x00, 0x00,
    ];
    /// `mov eax, r9d`; `pop r15`; `pop r14`; `pop r12`; `ret`
    const LEAVE: [u8; 10] = [0x44, 0x89, 0xC8, 0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5C, 0xC3];
    const BEHIND: usize = COPY + COPY_CODE.len();

    /// `fn(from, to, the place in from, the place in to)` around the copy.
    fn stand_in() -> Title {
        let start = COPY - ENTER.len();
        let title = Title::new(0x4DB_B000, &[(start, 0x100)]);
        title.write(start, &ENTER);
        title.write(COPY, &COPY_CODE);
        title.write(BEHIND, &LEAVE);
        title
    }

    #[repr(align(16))]
    struct Record([u32; 16]);

    #[test]
    fn a_vector_is_copied_from_any_place_to_any_place() {
        let title = stand_in();
        // What the copy left in the record, what it counted, and how often
        // the title was ended.
        let copy = |from_at: usize, to_at: usize| {
            let from = Record(std::array::from_fn(|i| i as u32 + 1));
            let mut to = Record([0; 16]);
            let exits = [(COPY, BEHIND), (COPY + 9, BEHIND)];
            let (counted, ended) = stops(title, &exits, || {
                // SAFETY: the stand-in's function, on two records with room for
                // a vector at both places.
                unsafe {
                    let copy: extern "system" fn(*const u32, *mut u32, usize, usize) -> u32 =
                        std::mem::transmute(title.base + COPY - ENTER.len());
                    copy(from.0.as_ptr(), to.0.as_mut_ptr(), from_at, to_at)
                }
            });
            (to.0, counted, ended)
        };
        let copied = |from_at: usize, to_at: usize| {
            let at = to_at..to_at + 4;
            let into = |i| if at.contains(&i) { (i - to_at + from_at) as u32 + 1 } else { 0 };
            (std::array::from_fn(into), 8, 0)
        };
        assert_eq!(copy(4, 8), copied(4, 8));
        assert_eq!(copy(4, 5).2, 1, "the title's own fault, at the store");
        assert_eq!(copy(3, 4).2, 1, "the title's own fault, at the load");

        let guard = selected(|_| None).find(|g| g.does.contains("vector")).unwrap();
        assert_eq!(guard.switch, SWITCH);
        // SAFETY: the stand-in, which no thread runs.
        unsafe { (guard.install)(title.image()) }.unwrap();
        for from_at in 0..8 {
            for to_at in 0..8 {
                assert_eq!(copy(from_at, to_at), copied(from_at, to_at), "{from_at} to {to_at}");
            }
        }
    }

    #[test]
    fn the_copy_differs_in_how_it_loads_and_stores_alone() {
        use iced_x86::{Decoder, DecoderOptions, Mnemonic};
        let read = |code: &[u8]| {
            let all: Vec<_> = Decoder::with_ip(64, code, COPY as u64, DecoderOptions::NONE)
                .into_iter()
                .collect();
            let names: Vec<_> = all.iter().map(|i| i.mnemonic()).collect();
            // (All else is compared without the name of the instruction.)
            let rest: Vec<_> = all
                .iter()
                .map(|i| {
                    let (base, index, scale) = (i.memory_base(), i.memory_index(), i.memory_index_scale());
                    (i.ip(), i.len(), i.op0_register(), i.op1_register(), base, index, scale)
                })
                .collect();
            (names, rest)
        };
        let ((was, places), (now, same)) = (read(&COPY_CODE), read(&ANYWHERE));
        assert_eq!(was, [Mnemonic::Vmovaps, Mnemonic::Inc, Mnemonic::Vmovaps]);
        assert_eq!(now, [Mnemonic::Vmovups, Mnemonic::Inc, Mnemonic::Vmovups]);
        assert_eq!(places, same);
    }

    #[test]
    fn other_code_keeps_its_copy() {
        refuses_every_changed_byte(stand_in(), &SITES, install);
    }
}
