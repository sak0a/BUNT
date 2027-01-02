//! Faults of the title's own in the picture, put right in its code (build 1.0.2.1 only): the notes
//! of [`FIXES`]'s entries, of `near_detail`, `water_pace`, `long_noise` and `phone_exposure` say what goes wrong and why
//! what stands in its place is right.
//!
//! All are on but those of [`HELD`]. `JAXE_PICTURE_FIXES=0` leaves every one out, `JAXE_PICTURE_FIXES=<names>`
//! (between commas or spaces) those named and `+<name>` puts a held one in, `all` every one, to compare a picture
//! with and without. A fix goes in before the title runs, whole or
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
    /// A call of this code, which ends in `ret` (`detour::call_stub`).
    Stub(&'static [u8]),
}

const FIXES: &[Fix] = &[PROBE_SPACING, HAIR, FIRST_MOVE, WATER_GLASS];

/// Not in unless asked for: with these the picture is another than the console's, on purpose. Low is the
/// console's own setting for the lamps' shadows, so hair glows there too, and its windows may be black under
/// water as well. Hair also costs time on the card. Shallow water keeps the console's pace only with `water-pace`,
/// and the noise over 64 frames is ours. The phone's jump of the exposure is in the title's own code, so a console has it
/// too. Neither the pictures nor the cost were compared yet.
const HELD: &[&str] = &["hair", "water-glass", "water-pace", "long-noise", "phone-exposure"];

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

/// How far a thing just made is said to have moved.
///
/// When the title hands an object's state to its drawable (+0x8eee0) it stores the way the drawable came since
/// the last time at +0xf4 of it, three signed numbers of eight bits and one exponent. The ray-traced sun
/// shadows read that word in the record of what a ray hits: a caster that moved a metre or more takes the
/// smoothing over time from its shadow (`shaders/replace/002e93a6cc2aa355.compute.hlsl`, `>> 27u`). A drawable
/// just made, as at every change of level of detail, has no old place. Its way is then its whole place on the
/// map, and what stands still is not handed over again, so the word stays: the shadow of a fence or a palm
/// falls apart into dots, for as long as the camera moves.
///
/// Here a way from the place 0, 0, 0 or of 64 metres or more in one frame, faster than anything the title
/// moves, is stored as none. Every other way, and every register and flag, is as it was.
///
/// Cause and place: manupa14 (larp-more-better), by way of LarpCity 38fccbd2 and Clancy 64209480,
/// GPL-3.0-or-later.
const FIRST_MOVE: Fix = Fix {
    name: "first-move",
    // mov [rdi+0F4h], eax
    old: (0x8_fbd8, &[0x89, 0x87, 0xf4, 0, 0, 0]),
    new: New::Stub(&FIRST_MOVE_STUB),
    around: &[
        // or r11d, r10d ; and r11d, 0FFFBFC00h ; or eax, r11d
        (0x8_fbcb, &[0x45, 0x09, 0xd3, 0x41, 0x81, 0xe3, 0, 0xfc, 0xfb, 0xff, 0x44, 0x09, 0xd8]),
        // jmp past the store of a thing without an old matrix
        (0x8_fbde, &[0xeb, 0x05]),
    ],
};

/// `eax` is the way, `rdi` the drawable and `rsi` its old matrix, whose place in whole metres is three numbers
/// from +0x30. The exponent is the top five bits, over 24, and the largest part has nine bits (its lowest is
/// the sign's): 64 metres begin at the exponent 22.
#[rustfmt::skip]
const FIRST_MOVE_STUB: [u8; 46] = [
    0x9c,                               // pushfq
    0x3d, 0, 0, 0, 0xb0,                // cmp eax, 22 << 27
    0x73, 0x12,                         // jae still
    0x83, 0x7e, 0x30, 0, 0x75, 0x18,    // cmp dword [rsi+30h], 0 ; jne moved
    0x83, 0x7e, 0x34, 0, 0x75, 0x12,    // cmp dword [rsi+34h], 0 ; jne moved
    0x83, 0x7e, 0x38, 0, 0x75, 0x0c,    // cmp dword [rsi+38h], 0 ; jne moved
    0xc7, 0x87, 0xf4, 0, 0, 0, 0, 0, 0, 0, // still: mov dword [rdi+0F4h], 0
    0x9d, 0xc3,                         // popfq ; ret
    0x89, 0x87, 0xf4, 0, 0, 0,          // moved: mov [rdi+0F4h], eax
    0x9d, 0xc3,                         // popfq ; ret
];

/// Glass seen from under water.
///
/// After the water the title draws glass again with a copy of the scene to show through it, and at +0x205046 it
/// binds its black picture over that copy for every pass of glass (`pass | 20h == 2Bh`): windows are black
/// with the camera under water. The flag in `edi` is set by the pass after the water alone. Here that pass
/// keeps the scene, and every other gets the black picture as before.
///
/// Cause and place: Coroq (761f18cf), by way of Clancy 64209480, GPL-3.0-or-later.
const WATER_GLASS: Fix = Fix {
    name: "water-glass",
    // mov eax, esi ; or eax, 20h ; cmp eax, 2Bh
    old: (0x20_5046, &[0x89, 0xf0, 0x83, 0xc8, 0x20, 0x83, 0xf8, 0x2b]),
    // lea eax, [rsi-0Bh] ; and al, 0DFh ; or al, dil: zero for glass, and not after the water
    new: New::Bytes(&[0x8d, 0x46, 0xf5, 0x24, 0xdf, 0x40, 0x08, 0xf8]),
    around: &[
        (0x20_4cc0, &[0x89, 0xd6]),                         // mov esi, edx
        (0x20_4cd8, &[0x44, 0x89, 0xcf, 0x44, 0x89, 0xc5]), // mov edi, r9d ; mov ebp, r8d
        // je to the black picture, then the arguments of the scene's, which write eax anew
        (0x20_504e, &[0x0f, 0x84, 0xea, 0x02, 0, 0, 0x89, 0xe9, 0x89, 0xfa, 0x41, 0x89, 0xd8]),
    ],
};

/// Whether `asked`, the switch's value, leaves the fix `name` out, or nothing in it asks for a held one.
fn left_out(asked: Option<&str>, name: &str) -> bool {
    let said = |to: &[&str]| {
        let mut words = asked.unwrap_or("").split([',', ' ']).map(str::trim);
        words.any(|w| to.iter().any(|n| w.eq_ignore_ascii_case(n)))
    };
    let wanted = || said(&["all"]) || asked.unwrap_or("").split([',', ' ']).any(|w| {
        w.trim().strip_prefix('+').is_some_and(|w| w.eq_ignore_ascii_case(name))
    });
    said(&["0", "off", name]) || HELD.contains(&name) && !wanted()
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
    // SAFETY: as above.
    put("near-detail", &|| unsafe { crate::near_detail::place(base, size) });
    // SAFETY: as above.
    put("water-pace", &|| unsafe { crate::water_pace::place(base, size) });
    // SAFETY: as above.
    put("phone-exposure", &|| unsafe { crate::phone_exposure::place(base, size) });
    put("long-noise", &|| {
        crate::long_noise::turn_on();
        Ok(())
    });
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
        // SAFETY: as above; the stub leaves every register and flag the title goes on with.
        New::Stub(stub) => unsafe { detour::call_stub(at, old, stub) },
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc, VirtualFree,
    };

    /// An image of the title's size with only the pages a test writes.
    pub(crate) struct Image(pub(crate) usize);
    pub(crate) const SIZE: usize = 0x0ac0_0000;

    impl Image {
        pub(crate) fn new() -> Self {
            // SAFETY: reserves address space of the test's own.
            let base = unsafe { VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS) };
            assert!(!base.is_null());
            Self(base as usize)
        }

        pub(crate) fn put(&self, at: usize, bytes: &[u8]) {
            assert!(at + bytes.len() <= SIZE);
            let to = (self.0 + at) as *mut u8;
            // SAFETY: pages of the reservation above; a page committed already keeps what it holds.
            unsafe {
                assert!(!VirtualAlloc(to.cast(), bytes.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            }
        }

        pub(crate) fn at<const N: usize>(&self, at: usize) -> [u8; N] {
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

    /// The fixes with a file of their own.
    const BESIDE: [&str; 4] = ["near-detail", "water-pace", "long-noise", "phone-exposure"];

    #[test]
    fn what_differs_from_the_console_waits_until_it_is_asked_for() {
        let on = |asked: Option<&str>| {
            let names = FIXES.iter().map(|f| f.name).chain(BESIDE);
            names.filter(|n| !left_out(asked, n)).collect::<Vec<_>>()
        };
        let all = FIXES.iter().map(|f| f.name).chain(BESIDE).collect::<Vec<_>>();
        assert_eq!(all[..4], ["probe-spacing", "hair", "first-move", "water-glass"]);
        for asked in [None, Some(""), Some("1"), Some("+other")] {
            assert_eq!(on(asked), ["probe-spacing", "first-move", "near-detail"], "{asked:?}");
        }
        assert_eq!(on(Some("all")), all);
        assert_eq!(on(Some("+Hair")), ["probe-spacing", "hair", "first-move", "near-detail"]);
        assert_eq!(on(Some("+hair, +water-glass +water-pace,+long-noise +phone-exposure")), all);
        // What leaves one out is stronger.
        assert_eq!(on(Some("all,hair")), [&all[..1], &all[2..]].concat());
        assert!(on(Some("0,+hair")).is_empty() && on(Some("off all")).is_empty());
        assert!(HELD.iter().all(|h| all.contains(h)));
    }

    #[test]
    fn every_fix_stands_for_as_many_bytes_and_has_a_name_of_its_own() {
        for (i, fix) in FIXES.iter().enumerate() {
            match fix.new {
                New::Bytes(new) => {
                    assert_eq!(new.len(), fix.old.1.len(), "{}", fix.name);
                    assert_ne!(new, fix.old.1, "{}", fix.name);
                }
                New::Stub(stub) => assert_eq!(stub.last(), Some(&0xc3), "{}", fix.name),
            }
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

    /// The title's packing of a way in metres: a sign and eight bits for each part, one exponent.
    fn packed(way: [f32; 3]) -> u32 {
        let most = way.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let exponent = if most == 0.0 { 0 } else { (most.log2().floor() as i32 + 16).clamp(0, 31) };
        way.iter().enumerate().fold((exponent as u32) << 27, |word, (i, v)| {
            let part = (v.abs() / 2f32.powi(exponent - 24)) as u32 & 0x1fe;
            word | (part | u32::from(*v < 0.0)) << (9 * i)
        })
    }

    /// How far the sun shadows take a caster to have moved, 0 to 1, as their shader reads the word.
    fn moved(word: u32) -> f32 {
        let scale = ((word >> 27) as f32 - 24.0).exp2();
        let parts = [0, 9, 18].map(|by| (word >> by & 510) as f32 * scale);
        parts.iter().map(|p| p * p).sum::<f32>().sqrt().clamp(0.0, 1.0)
    }

    /// The word stored for a drawable whose old place was `old`, by the title's store or by the fix. Checks
    /// that nothing else changed.
    fn stored(fixed: bool, old: [i32; 3], way: u32) -> u32 {
        let image = Image::of(&FIRST_MOVE);
        let store = image.0 + FIRST_MOVE.old.0;
        // The jump behind the store goes to a return.
        let end = FIRST_MOVE.around[1].0 + 2 + 5;
        image.put(end, &[0xc3]);
        if fixed {
            // SAFETY: an image of the test's own that nothing runs yet.
            unsafe { place(&FIRST_MOVE, image.0, SIZE) }.unwrap();
        }
        let mut matrix = [0i32; 16];
        matrix[12..15].copy_from_slice(&old);
        matrix[15] = 0x1234; // (no part of the place)
        let mut drawable = [0xaaaa_aaaau32; 0x40];
        for flags in [0x202u64, 0x202 | 0x8d5] {
            let (mut a, mut after) = (u64::from(way) | 0x55 << 32, flags);
            // SAFETY: the code reads the matrix, writes the drawable and returns.
            unsafe {
                std::arch::asm!(
                    "push {flags}", "popfq", "call {code}", "pushfq", "pop {flags}",
                    code = in(reg) store, flags = inout(reg) after,
                    inout("rax") a, in("rsi") matrix.as_ptr(), in("rdi") drawable.as_mut_ptr(),
                );
            }
            assert_eq!((a, after & 0x8d5), (u64::from(way) | 0x55 << 32, flags & 0x8d5));
        }
        assert!(drawable.iter().enumerate().all(|(i, v)| i == 0xf4 / 4 || *v == 0xaaaa_aaaa));
        drawable[0xf4 / 4]
    }

    #[test]
    fn a_thing_just_made_stands_still_for_the_sun_and_real_moves_stay() {
        // A fence at its place on the map, made this frame.
        let fence = packed([-5332.0, 3505.0, 66.0]);
        assert_eq!(moved(stored(false, [0; 3], fence)), 1.0, "the title's own: it moved");
        for (old, way) in [
            ([0; 3], fence),
            ([0; 3], packed([12.0, -30.0, 5.0])), // near the middle of the map its place is a short way
            ([-5332, 3505, 66], packed([64.0, 0.0, 0.0])), // put somewhere else
            ([-5332, 3505, 66], fence),
        ] {
            assert_eq!(moved(stored(true, old, way)), 0.0, "{old:?} {way:#x}");
        }
        // At rest, on foot, in a car, in a jet at 30 frames a second, just below the limit. One part of an
        // old place is enough.
        for way in [[0.0f32; 3], [0.024, -0.05, 0.0], [1.5, 0.2, -0.01], [-10.0, 12.0, 3.0], [0.0, 63.0, -63.9]] {
            for old in [[-5332, 3505, 66], [7, 0, 0], [0, -7, 0], [0, 0, 7]] {
                assert_eq!(stored(true, old, packed(way)), packed(way), "{way:?} from {old:?}");
            }
        }
    }

    #[test]
    fn only_glass_after_the_water_keeps_the_scene_behind_it() {
        // Whether the title goes on to the black picture, by its own test and jump or by the fix's.
        let black = |fixed: bool, pass: u32, after_water: bool| {
            let image = Image::of(&WATER_GLASS);
            let test = WATER_GLASS.old.0;
            // push rsi ; push rdi ; mov esi, ecx ; mov edi, edx
            image.put(test - 6, &[0x56, 0x57, 0x89, 0xce, 0x89, 0xd7]);
            // The scene's path, behind the jump: xor eax, eax ; pop rdi ; pop rsi ; ret. The other gives 1.
            let jump = WATER_GLASS.around[2];
            image.put(jump.0 + 6, &[0x31, 0xc0, 0x5f, 0x5e, 0xc3]);
            image.put(aimed(jump.0, jump.1, 2), &[0xb8, 1, 0, 0, 0, 0x5f, 0x5e, 0xc3]);
            if fixed {
                // SAFETY: an image of the test's own that nothing runs. (The scene's path is ours by now.)
                unsafe { detour::patch(image.0 + test, WATER_GLASS.old.1, bytes_of(&WATER_GLASS)) }.unwrap();
            }
            // SAFETY: the function laid out above.
            let run: extern "system" fn(u32, u32) -> u32 = unsafe { std::mem::transmute(image.0 + test - 6) };
            run(pass, 0xa5a5_a500 | u32::from(after_water)) != 0
        };
        for pass in [0x0b, 0x2b, 0x00, 0x0a, 0x0c, 0x0e, 0x20, 0x2a, 0x2c, 0x4b] {
            let glass = pass == 0x0b || pass == 0x2b;
            assert_eq!(black(false, pass, false), glass, "{pass:#x}");
            assert_eq!(black(false, pass, true), glass, "the title's own, {pass:#x}");
            assert_eq!(black(true, pass, false), glass, "{pass:#x}");
            assert!(!black(true, pass, true), "{pass:#x}");
        }
    }

    fn bytes_of(fix: &Fix) -> &'static [u8] {
        match fix.new {
            New::Bytes(new) | New::Stub(new) => new,
        }
    }
}
