//! The phone opens and closes without a flash of the whole picture (`phone-exposure` of `JAXE_PICTURE_FIXES`, build
//! 1.0.2.1 only).
//!
//! The title grades its picture by a modifier that a script sets and clears by name, and the phone has one. Both
//! functions end by asking for three frames in which the exposure does not glide to what the scene asks for, but is
//! there at once. That is right for a cut to another place. With the phone the place stays: the exposure leaves the value
//! it had glided to and jumps, and the picture flashes.
//!
//! Here the phone's modifier asks for nothing: what was asked for before it stays as it is. Every other modifier, and
//! clearing where none is set, asks as before. The load of the three is turned in both functions. The modifier that
//! matters is the one the title holds at that moment: the new one where it is set, the old one where it is cleared.
//!
//! Cause and places: Tequila 3ba0ebe9 (IB_U_Z_Z_A_R_Dl, #632) after Vodka Continued 65106414, both GPL-3.0-or-later. They
//! put functions of their own in the place of the title's. What the flash looks like was not seen by them.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use crate::detour::{self, DetourError};

/// `mov ecx, 3`: the frames asked for.
const THREE: [u8; 5] = [0xb9, 3, 0, 0, 0];
/// The function that sets a modifier by the hash in `ecx`, whole, and where its [`THREE`] stands. `lea` of [`TABLE`],
/// call of [`LOOKUP`], the outcome to [`MODIFIER`], -1 to the word two behind it, and on to [`ASK`].
#[rustfmt::skip]
const SET: (usize, &[u8]) = (0x3c2_3680, &[
    0x48, 0x83, 0xec, 0x28, 0x89, 0xca, 0x48, 0x8d, 0x0d, 0x33, 0x32, 0xf2, 0x06, 0xe8, 0xae, 0xe9, 0xa5, 0xfc,
    0x89, 0x05, 0x6c, 0x84, 0xf2, 0x06, 0xc7, 0x05, 0x6a, 0x84, 0xf2, 0x06, 0xff, 0xff, 0xff, 0xff,
    0xb9, 3, 0, 0, 0, 0x48, 0x83, 0xc4, 0x28, 0xe9, 0x40, 0xa2, 0xf5, 0x01,
]);
const SET_ASKS: usize = SET.0 + 34;
/// The one that clears it: `rax` is made first (-1, and a strength of 1.0), then [`THREE`], then `rax` goes to
/// [`MODIFIER`].
#[rustfmt::skip]
const CLEAR: (usize, &[u8]) = (0x3c3_5f40, &[
    0x48, 0xb8, 0xff, 0xff, 0xff, 0xff, 0, 0, 0x80, 0x3f, 0xb9, 3, 0, 0, 0, 0x48, 0x89, 0x05, 0xae, 0x5b, 0xf1, 0x06,
    0xc7, 0x05, 0xac, 0x5b, 0xf1, 0x06, 0xff, 0xff, 0xff, 0xff, 0xc6, 0x05, 0xb1, 0x5b, 0xf1, 0x06, 0,
    0xe9, 0x84, 0x79, 0xf4, 0x01,
]);
const CLEAR_ASKS: usize = CLEAR.0 + 10;
/// `mov [ASKED], ecx ; ret`.
const ASK: (usize, &[u8]) = (0x5b7_d8f0, &[0x89, 0x0d, 0x0a, 0xbf, 0xad, 0x01, 0xc3]);
const ASKED: usize = 0x765_9800;
/// The number of a modifier in the title's table by its hash, -1 for none: `i32(table, hash)`.
const LOOKUP: (usize, &[u8]) =
    (0x68_2040, &[0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce, 0xe8, 0xd3, 0x2c, 0xe1, 0xff]);
const TABLE: usize = 0xab4_68c0;
/// The number of the modifier that is set, -1 for none.
const MODIFIER: usize = 0xab4_bb04;
/// The phone's, by its hash.
const PHONE: u32 = 0x89fc_4a95;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// The frames asked for, where `set` is the modifier that comes or goes, `phone` the phone's and `asked` what is asked
/// for already.
fn frames(set: i32, phone: impl FnOnce() -> i32, asked: u32) -> u32 {
    if set >= 0 && set == phone() { asked } else { 3 }
}

/// In place of [`THREE`]: `ecx` is the outcome, and `rax` is kept. (One function calls with the stack on 16 bytes, the
/// other not.)
#[unsafe(naked)]
extern "system" fn in_place_of_the_three() {
    core::arch::naked_asm!(
        "push rbp",
        "mov rbp, rsp",
        "push rax",
        "and rsp, -16",
        "sub rsp, 32",
        "call {ask}",
        "mov ecx, eax",
        "mov rax, [rbp - 8]",
        "leave",
        "ret",
        ask = sym ask,
    )
}

extern "system" fn ask() -> u32 {
    let base = BASE.load(Relaxed);
    // SAFETY: two words of the image, and the title's function by its bytes, which the caller's thread calls too.
    unsafe {
        let set = ((base + MODIFIER) as *const i32).read_volatile();
        let lookup: extern "system" fn(usize, u32) -> i32 = std::mem::transmute(base + LOOKUP.0);
        let asked = ((base + ASKED) as *const u32).read_volatile();
        frames(set, || lookup(base + TABLE, PHONE), asked)
    }
}

/// # Safety
/// As `picture::place`: `[base, base + size)` is mapped memory whose code no thread executes.
pub(crate) unsafe fn place(base: usize, size: usize) -> Result<(), DetourError> {
    for (at, bytes) in [SET, CLEAR, ASK, LOOKUP] {
        // SAFETY: inside the mapped image, asked first.
        if at + bytes.len() > size || unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            return Err(DetourError::OtherCode(base + at));
        }
    }
    BASE.store(base, Relaxed);
    // jmp [rip+0] ; the address
    let mut stub = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    stub[6..].copy_from_slice(&(in_place_of_the_three as *const () as u64).to_le_bytes());
    for at in [SET_ASKS, CLEAR_ASKS] {
        // SAFETY: a whole instruction, compared above, that nothing jumps to. Ours writes what it wrote and keeps what
        // the title goes on with. If the second cannot be turned, the first is right by itself.
        unsafe { detour::call_stub(base + at, &THREE, &stub) }?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::picture::tests::{Image, SIZE};

    #[test]
    fn only_the_phone_asks_for_nothing() {
        for asked in 0..=3 {
            assert_eq!(frames(7, || 7, asked), asked);
            assert_eq!(frames(5, || 7, asked), 3);
            // (Nothing was set, and then also where the title has no modifier for the phone.)
            assert_eq!(frames(-1, || panic!("nothing is set"), asked), 3);
            assert_eq!(frames(5, || -1, asked), 3);
        }
    }

    #[test]
    fn the_places_are_those_the_title_names() {
        let aimed = |(at, code): (usize, &[u8]), displacement: usize, behind: usize| {
            let to = i32::from_le_bytes(code[displacement..displacement + 4].try_into().unwrap());
            (at + behind).wrapping_add_signed(to as isize)
        };
        assert_eq!(aimed(SET, 9, 13), TABLE);
        assert_eq!(aimed(SET, 14, 18), LOOKUP.0);
        assert_eq!(aimed(SET, 20, 24), MODIFIER);
        assert_eq!(aimed(CLEAR, 18, 22), MODIFIER);
        assert_eq!((aimed(SET, 44, 48), aimed(CLEAR, 40, 44)), (ASK.0, ASK.0));
        assert_eq!(aimed(ASK, 2, 6), ASKED);
        for (at, whole) in [(SET_ASKS, SET), (CLEAR_ASKS, CLEAR)] {
            assert_eq!(whole.1[at - whole.0..][..5], THREE);
        }
    }

    const OTHER: u32 = 0x1234_5678;

    /// The title's functions in an image of ours, with a table in which the phone has number 7 and all others 5. The
    /// lookup leaves nothing in the registers a function may use.
    fn title() -> Image {
        let image = Image::new();
        for (at, bytes) in [SET, CLEAR, ASK, LOOKUP] {
            image.put(at, bytes);
        }
        image.put(ASKED, &[0; 4]);
        image.put(MODIFIER, &(-1i32).to_le_bytes());
        image.put(MODIFIER + 4, &[0; 20]);
        image
    }

    /// Behind the bytes that are compared the lookup is ours: the title's calls on from there.
    #[rustfmt::skip]
    fn with_a_lookup(image: &Image) {
        image.put(LOOKUP.0, &[
            0x31, 0xc0,                         // xor eax, eax
            0x81, 0xfa, 0x95, 0x4a, 0xfc, 0x89, // cmp edx, PHONE
            0x0f, 0x94, 0xc0,                   // sete al
            0x8d, 0x44, 0x00, 5,                // lea eax, [rax + rax + 5]
            0x48, 0x83, 0xc9, 0xff,             // or rcx, -1
            0x48, 0x89, 0xca,                   // mov rdx, rcx
            0x49, 0x89, 0xc8, 0x49, 0x89, 0xc9, // mov r8, rcx ; mov r9, rcx
            0x0f, 0x28, 0x44, 0x24, 8,          // movaps xmm0, [rsp + 8]: a fault if the stack is not as at every call
            0xc3,
        ]);
    }

    /// Sets a modifier, or clears it, with so many frames asked for before. Gives what is asked for then, and the
    /// modifier, its strength and the two words behind.
    fn run(image: &Image, set: Option<u32>, asked: u32) -> (u32, i32, [u8; 12]) {
        image.put(ASKED, &asked.to_le_bytes());
        // SAFETY: the title's two functions, whole, in the image.
        unsafe {
            match set {
                Some(hash) => std::mem::transmute::<usize, extern "system" fn(u32)>(image.0 + SET.0)(hash),
                None => std::mem::transmute::<usize, extern "system" fn()>(image.0 + CLEAR.0)(),
            }
        }
        (u32::from_le_bytes(image.at(ASKED)), i32::from_le_bytes(image.at(MODIFIER)), image.at(MODIFIER + 4))
    }

    #[test]
    fn the_phone_comes_and_goes_without_a_jump_and_every_other_modifier_as_before() {
        let image = title();
        // SAFETY: pages of the test's image.
        unsafe { place(image.0, SIZE) }.unwrap();
        with_a_lookup(&image);
        let cleared = {
            let mut behind = [0; 12];
            behind[..4].copy_from_slice(&1.0f32.to_le_bytes());
            behind[4..8].copy_from_slice(&[0xff; 4]);
            behind
        };
        for asked in [0, 2] {
            let (now, modifier, behind) = run(&image, Some(PHONE), asked);
            assert_eq!((now, modifier, &behind[4..8]), (asked, 7, &[0xff; 4][..]), "opened");
            assert_eq!(run(&image, None, asked), (asked, -1, cleared), "closed");
            assert_eq!(run(&image, None, asked), (3, -1, cleared), "nothing was set");
            assert_eq!(run(&image, Some(OTHER), asked).0, 3);
            // The phone over another one, and another one over the phone.
            assert_eq!(run(&image, Some(PHONE), asked).0, asked);
            assert_eq!(run(&image, Some(OTHER), asked), (3, 5, cleared));
            assert_eq!(run(&image, None, asked), (3, -1, cleared));
        }
    }

    #[test]
    fn the_titles_own_functions_ask_for_three_frames_with_the_phone_too() {
        let image = title();
        with_a_lookup(&image);
        assert_eq!(run(&image, Some(PHONE), 0).0, 3);
        assert_eq!(run(&image, None, 0).0, 3);
    }

    #[test]
    fn nothing_is_turned_where_a_byte_is_another() {
        let image = title();
        for (at, bytes) in [SET, CLEAR, ASK, LOOKUP] {
            for last in [at, at + bytes.len() - 1] {
                let was = image.at::<1>(last);
                image.put(last, &[!was[0]]);
                // SAFETY: pages of the test's image.
                assert!(unsafe { place(image.0, SIZE) }.is_err());
                image.put(last, &was);
                assert_eq!((image.at::<5>(SET_ASKS), image.at::<5>(CLEAR_ASKS)), (THREE, THREE));
            }
        }
    }
}
