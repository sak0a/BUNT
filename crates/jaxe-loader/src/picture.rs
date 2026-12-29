//! Faults of the title's own in the picture, put right in its code (build 1.0.2.1 only): the notes
//! of [`FIXES`]'s entries say what goes wrong and why what stands in its place is right.
//!
//! All are on. `JAXE_PICTURE_FIXES=0` leaves every one out, and `JAXE_PICTURE_FIXES=<names>` (between commas
//! or spaces) those named, to compare a picture with and without. A fix goes in before the title runs, whole or
//! not at all, and only where the code it counts on is, byte for byte, the code it was written for.

use crate::detour::{self, DetourError};

/// The one build these offsets are for (1.0.2.1), the BLAKE3 of its image.
const RETAIL_BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const SWITCH: &str = "JAXE_PICTURE_FIXES";

/// Bytes of the title at an offset in its image.
type Bytes = (usize, &'static [u8]);

struct Fix {
    /// The name in the switch and in the log.
    name: &'static str,
    /// The instructions replaced, whole ones.
    old: Bytes,
    new: New,
    /// What the fix counts on besides: compared first, left as it is.
    around: &'static [Bytes],
}

/// What stands in the place of the instructions replaced.
enum New {
    /// As many bytes.
    Bytes(&'static [u8]),
}

const FIXES: &[Fix] = &[PROBE_SPACING, HAIR];

/// The light probes' spacing after a change of the global illumination setting.
///
/// Bounced light is gathered with probes on the screen, on two grids: rays go out from the first, and the
/// filters behind them work on the second. When the title makes the grids for a setting (+0x1ee803f) it
/// takes the setting's own spacing for the second (in `esi`), but no more than a limit it holds in a global
/// (+0x6b4dc88), and then writes the outcome over the limit. The limit is 32 pixels at first, the spacing of
/// every setting but Ultra, which has 8. So Ultra, once chosen, leaves 8 there, and High, Medium and Low get
/// 8 from then on until the game is started again: 16 times the probes on the second grid, at Ultra's cost,
/// over rays that went out for one of them in 16. On the screen: dark dots in the shade. A console never
/// changes the setting while the game runs.
///
/// Here the load of the limit is the number it holds at first. Every setting gets the spacing it has after a
/// fresh start.
///
/// Cause and places: CoinTosser (Hustler) and LMB (larp-more-better), by way of LarpCity c68e4f02,
/// GPL-3.0-or-later. Clancy 15ec8b10 takes the setting's own spacing at +0x1ee805e, which is the same number.
const PROBE_SPACING: Fix = Fix {
    name: "probe-spacing",
    // mov r15d, [rip+...] ; mov r15d, 32 ; nop
    old: (0x1ee_803f, &[0x44, 0x8b, 0x3d, 0x42, 0x5c, 0xc6, 0x04]),
    new: New::Bytes(&[0x41, 0xbf, 32, 0, 0, 0, 0x90]),
    around: &[
        // the limit, before the title runs
        (0x6b4_dc88, &[32, 0, 0, 0]),
        // cmp r15d, esi ; cmovae r15d, esi
        (0x1ee_805e, &[0x41, 0x39, 0xf7, 0x44, 0x0f, 0x43, 0xfe]),
    ],
};

/// Hair in the sun with ray-traced local shadows at Low.
///
/// The sun's shadows are drawn by tiles of the screen. A tile goes to the programs made for hair only where it
/// lies in a box of the hair's own kind (the classifier 9991e29feaa26e3e, bit 0x8000 of a tile). The title puts
/// that box around a character's hair (+0x3b14b9) when bit 28 of the hair's draw flags is set, and it sets the
/// bit (+0x3b10a5) from three bytes it fills once, as it starts, and only with ray-traced local shadows above
/// Low. At Low the hair's tiles go to the programs for see-through things, and hair the sun lights from behind
/// or from the side glows through and through.
///
/// Here the bit is set whatever the bytes say. They stay as they are, and with them the lamps' ray-traced
/// shadows, which hang on them too. The list of boxes drops what it has no room for. Above Low nothing
/// changes.
///
/// Cause and place: Pipodi and VGLALALA, by way of LarpCity f3e2ea0c, GPL-3.0-or-later.
const HAIR: Fix = Fix {
    name: "hair",
    // cmp byte [the first of the bytes], 0 ; je to the path without the bit ; mov cl, [the second]
    old: (0x3b_10a5, &[0x80, 0x3d, 0x34, 0x9a, 0x9c, 0x08, 0, 0x74, 0x1a, 0x8a, 0x0d, 0x75, 0x8b, 0x9a, 0x08]),
    // mov eax, [rbp-10h] ; mov ecx, 1 << 28 ; jmp to where both paths go on ; nop
    new: New::Bytes(&[0x8b, 0x45, 0xf0, 0xb9, 0, 0, 0, 0x10, 0xeb, 0x1e, 0x0f, 0x1f, 0x44, 0, 0]),
    // The rest of the block, never reached now, and the path without the bit up to where both go on. Nothing
    // enters the block but at its first byte.
    around: &[(
        0x3b_10b4,
        &[
            0x0a, 0x0d, 0x6e, 0x8b, 0x9a, 0x08, // or cl, [the third]
            0x8b, 0x45, 0xf0, // mov eax, [rbp-10h]
            0x0f, 0xb6, 0xc9, 0x83, 0xe1, 0x01, 0xc1, 0xe1, 0x1c, // movzx ecx, cl ; and ecx, 1 ; shl ecx, 28
            0xeb, 0x05, // jmp past the other path
        ],
    )],
};

/// Whether `asked`, the switch's value, leaves the fix `name` out.
fn left_out(asked: Option<&str>, name: &str) -> bool {
    let words = asked.unwrap_or("").split([',', ' ']).map(str::trim);
    words.into_iter().any(|w| ["0", "off", name].iter().any(|n| w.eq_ignore_ascii_case(n)))
}

/// Puts the fixes in the image (BLAKE3 `blake3_hex`) of `size` bytes at `base`, and says in the log what
/// became of each.
///
/// # Safety
/// `[base, base + size)` is the mapped title image; no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize, size: usize) {
    if !blake3_hex.eq_ignore_ascii_case(RETAIL_BUILD) {
        tracing::info!("picture: nothing put right in this build ({SWITCH})");
        return;
    }
    let asked = std::env::var(SWITCH).ok();
    let put = |name: &str, place: &dyn Fn() -> Result<(), DetourError>| {
        if left_out(asked.as_deref(), name) {
            tracing::info!("picture: {name} left as the title has it ({SWITCH})");
            return;
        }
        match place() {
            Ok(()) => tracing::info!("picture: {name} put right ({SWITCH})"),
            Err(e) => tracing::warn!("picture: {name} left as the title has it: {e}"),
        }
    };
    for fix in FIXES {
        // SAFETY: the retail image by its hash, and no title thread runs.
        put(fix.name, &|| unsafe { place(fix, base, size) });
    }
}

/// # Safety
/// `[base, base + size)` is mapped memory whose code no thread executes. If it holds what `fix` names, it is
/// the title's code there.
unsafe fn place(fix: &Fix, base: usize, size: usize) -> Result<(), DetourError> {
    for (at, bytes) in fix.around.iter().chain([&fix.old]) {
        // SAFETY: inside the mapped image, asked first.
        if at + bytes.len() > size
            || unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != *bytes
        {
            return Err(DetourError::OtherCode(base + at));
        }
    }
    let (at, old) = (base + fix.old.0, fix.old.1);
    match fix.new {
        // SAFETY: whole instructions of the title's for whole ones, by the entry's notes.
        New::Bytes(new) => unsafe { detour::patch(at, old, new) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc, VirtualFree,
    };

    /// An image of the title's size with only the pages a test writes.
    struct Image(usize);
    const SIZE: usize = 0x0ac0_0000;

    impl Image {
        fn new() -> Self {
            // SAFETY: reserves address space of the test's own.
            let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS) };
            assert!(!base.is_null());
            Self(base as usize)
        }

        fn put(&self, at: usize, bytes: &[u8]) {
            assert!(at + bytes.len() <= SIZE);
            let to = (self.0 + at) as *mut u8;
            // SAFETY: pages of the reservation above; a page committed already keeps what it holds.
            unsafe {
                assert!(!VirtualAlloc(to.cast(), bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            }
        }

        fn at<const N: usize>(&self, at: usize) -> [u8; N] {
            // SAFETY: a page `put` committed.
            unsafe { std::ptr::read((self.0 + at) as *const [u8; N]) }
        }

        /// The image with the bytes `fix` counts on.
        fn of(fix: &Fix) -> Self {
            let image = Self::new();
            for (at, bytes) in fix.around.iter().chain([&fix.old]) {
                image.put(*at, bytes);
            }
            image
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            // SAFETY: the reservation of `new`, whole.
            unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn a_fix_is_left_out_by_its_name_or_with_all() {
        for asked in [None, Some(""), Some("1"), Some("other"), Some("probe-spacing-2")] {
            assert!(!left_out(asked, "probe-spacing"), "{asked:?}");
        }
        for asked in ["0", " off ", "probe-spacing", "other,Probe-Spacing", "other probe-spacing"] {
            assert!(left_out(Some(asked), "probe-spacing"), "{asked}");
        }
    }

    #[test]
    fn every_fix_stands_for_as_many_bytes_and_has_a_name_of_its_own() {
        for (i, fix) in FIXES.iter().enumerate() {
            let New::Bytes(new) = fix.new;
            assert_eq!(new.len(), fix.old.1.len(), "{}", fix.name);
            assert_ne!(new, fix.old.1, "{}", fix.name);
            assert!(FIXES[..i].iter().all(|f| f.name != fix.name));
        }
    }

    /// One byte that is not the title's, in the code or around it, and nothing is written.
    #[test]
    fn other_code_is_left_alone() {
        for fix in FIXES {
            let counted: Vec<Bytes> = fix.around.iter().chain([&fix.old]).copied().collect();
            for (at, bytes) in counted {
                let image = Image::of(fix);
                image.put(at + bytes.len() - 1, &[!bytes[bytes.len() - 1]]);
                let before: [u8; 5] = image.at(fix.old.0);
                // SAFETY: an image of the test's own that nothing runs.
                assert!(unsafe { place(fix, image.0, SIZE) }.is_err(), "{} at {at:#x}", fix.name);
                assert_eq!(image.at::<5>(fix.old.0), before);
            }
            // SAFETY: as above; an image that ends before what the fix counts on.
            assert!(unsafe { place(fix, Image::of(fix).0, fix.old.0) }.is_err());
        }
    }

    /// What the title's code reads and writes is told by its own displacement.
    fn aimed(at: usize, code: &[u8], displacement: usize) -> usize {
        let to = i32::from_le_bytes(code[displacement..displacement + 4].try_into().unwrap());
        (at + displacement + 4).wrapping_add_signed(to as isize)
    }

    /// The second grid's spacing for the settings of `chosen` one after another, by the title's own
    /// instructions with or without the fix: the load, the comparison, the store over the limit.
    fn spacings(fixed: bool, chosen: &[u32]) -> Vec<u32> {
        const LIMIT: usize = 0x6b4_dc88;
        let (load, smaller) = (PROBE_SPACING.old, PROBE_SPACING.around[1]);
        assert_eq!(aimed(load.0, load.1, 3), LIMIT);
        let image = Image::of(&PROBE_SPACING);
        // push r15 ; push rsi ; mov esi, ecx ; the load ; nops ; the comparison
        image.put(load.0 - 5, &[0x41, 0x57, 0x56, 0x89, 0xce]);
        let end = load.0 + load.1.len();
        image.put(end, &vec![0x90; smaller.0 - end]);
        // mov [the limit], r15d ; mov eax, r15d ; pop rsi ; pop r15 ; ret
        let store = smaller.0 + smaller.1.len();
        image.put(store, &[0x44, 0x89, 0x3d]);
        image.put(store + 3, &((LIMIT - (store + 7)) as u32).to_le_bytes());
        image.put(store + 7, &[0x44, 0x89, 0xf8, 0x5e, 0x41, 0x5f, 0xc3]);
        if fixed {
            // SAFETY: an image of the test's own that nothing runs yet.
            unsafe { place(&PROBE_SPACING, image.0, SIZE) }.unwrap();
        }
        // SAFETY: the function laid out above, which keeps the registers it has to.
        let make: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(image.0 + load.0 - 5) };
        chosen.iter().map(|&own| make(own)).collect()
    }

    #[test]
    fn a_lower_setting_after_ultra_has_the_spacing_of_a_fresh_start() {
        const ULTRA: u32 = 8;
        const HIGH: u32 = 32;
        let chosen = [HIGH, ULTRA, HIGH, ULTRA, HIGH];
        assert_eq!(spacings(false, &chosen), [32, 8, 8, 8, 8], "the title's own");
        assert_eq!(spacings(true, &chosen), chosen);
        // A fresh start at either is as it was.
        for own in [HIGH, ULTRA] {
            assert_eq!(spacings(false, &[own]), spacings(true, &[own]));
        }
    }

    /// The flags the title goes on with for a hair draw given `flags`, by its own instructions with or without
    /// the fix. The three bytes are `set`.
    fn hair_flags(fixed: bool, set: [u8; 3], flags: u32) -> u32 {
        let (start, rest) = (HAIR.old, HAIR.around[0]);
        let image = Image::of(&HAIR);
        for (value, at) in set.into_iter().zip([
            aimed(start.0, start.1, 2) + 1, // (an immediate follows the displacement)
            aimed(start.0, start.1, 11),
            aimed(rest.0, rest.1, 2),
        ]) {
            image.put(at, &[value]);
        }
        // push rbp ; mov rbp, rsp ; sub rsp, 20h ; mov [rbp-10h], ecx
        image.put(start.0 - 11, &[0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xec, 0x20, 0x89, 0x4d, 0xf0]);
        // The path without the bit: mov eax, [rbp-10h] ; xor ecx, ecx. Both go on: and eax, ~(1 << 28) ;
        // or eax, ecx ; leave ; ret
        let end = rest.0 + rest.1.len();
        image.put(end, &[0x8b, 0x45, 0xf0, 0x33, 0xc9, 0x25, 0xff, 0xff, 0xff, 0xef, 0x09, 0xc8, 0xc9, 0xc3]);
        if fixed {
            // SAFETY: an image of the test's own that nothing runs yet.
            unsafe { place(&HAIR, image.0, SIZE) }.unwrap();
        }
        // SAFETY: the function laid out above.
        let run: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(image.0 + start.0 - 11) };
        run(flags)
    }

    #[test]
    fn hair_is_told_as_hair_at_every_setting_of_the_lamps_shadows() {
        const HAIR_BOX: u32 = 1 << 28;
        for flags in [0, 1, 0x0123_4567, !HAIR_BOX, HAIR_BOX, u32::MAX] {
            // At Low none of the bytes is set, above it all are.
            assert_eq!(hair_flags(false, [0, 0, 0], flags), flags & !HAIR_BOX, "the title's own, {flags:#x}");
            assert_eq!(hair_flags(false, [1, 1, 1], flags), flags | HAIR_BOX);
            assert_eq!(hair_flags(true, [0, 0, 0], flags), flags | HAIR_BOX);
            assert_eq!(hair_flags(true, [1, 1, 1], flags), flags | HAIR_BOX);
        }
    }
}
