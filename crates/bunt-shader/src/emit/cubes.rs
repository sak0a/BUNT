//! Arrays of cubes that a program's own container declares, on a card that is no Radeon.
//!
//! The console's image instructions have one dimension for a 2D array and an array of cubes. A program names a texel of the
//! latter by a cube's face coordinates and, as its layer, the face plus 8 times the cube. Declared as a 2D array over such a
//! view, Direct3D leaves the read undefined. A Radeon goes by the view, as the console does. The title has nine programs that
//! declare one: six have their sample named for every card (`by_hash::CUBE_ARRAYS`), the others are found here, by the kind
//! their list of resources gives the register. Where another texture has that number too, in another space, the read stays as
//! it was, as what a program uses names no space.
//!
//! From Jaxe 11a0a496 (E1kka, after larp 65c09fb2 by gamingwithhomie and vanya890, found by PandaChanMan) and 4737d64e
//! (SovietBearz0r), GPL-3.0-or-later.

use std::cell::RefCell;

use crate::ir::Inst;
use crate::native::{ResourceType, UsedResource};
use crate::{Container, FourCC};

thread_local! {
    /// The registers of the program at hand.
    static REGISTERS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// The registers of the arrays of cubes a container's `PSV0` part declares: behind the runtime info and its size come the
/// number of resources, the size of a record, and the records (type, space, first and last register, kind, flags).
fn registers(psv: &[u8]) -> Vec<u32> {
    const TEXTURE: u32 = 3;
    const CUBES: u32 = 9;
    let word = |at: usize| crate::dxbc::u32_at(psv, at).unwrap_or(0);
    let at = 4 + word(0) as usize;
    let (count, size) = (word(at) as usize, word(at + 4) as usize);
    if size < 24 {
        return Vec::new();
    }
    let textures: Vec<[u32; 3]> = (0..count)
        .map(|k| at + 8 + k * size)
        .take_while(|r| r + 24 <= psv.len())
        .filter(|&r| word(r) == TEXTURE)
        .map(|r| [word(r + 8), word(r + 12), word(r + 16)])
        .collect();
    let others = |x: u32| textures.iter().any(|t| t[2] != CUBES && (t[0]..=t[1]).contains(&x));
    textures.iter().filter(|t| t[2] == CUBES && !others(t[0])).map(|t| t[0]).collect()
}

/// Those of this program that are to be read as arrays of cubes and are not named by its hash: none for a Radeon.
fn of(c: &Container) -> Vec<u32> {
    match c.part(FourCC::PSV0) {
        Some(psv) if !super::lower::host_is_amd_vendor() && !super::by_hash::names_its_cubes(super::by_hash::hash(c)) => registers(psv.data),
        _ => Vec::new(),
    }
}

/// Whether the program has such.
pub(super) fn has(c: &Container) -> bool {
    !of(c).is_empty()
}

/// Puts back what was there before.
pub(super) struct Known(Vec<u32>);

impl Drop for Known {
    fn drop(&mut self) {
        REGISTERS.set(std::mem::take(&mut self.0));
    }
}

/// While what this gives is held, [`kind`] knows the program's.
pub(super) fn of_program(c: &Container) -> Known {
    Known(REGISTERS.replace(of(c)))
}

/// The host's kind of view for an access of the console's 2D array dimension: `kind`, or an array of cubes (9) where the
/// program samples a register that is one.
pub(super) fn kind(kind: u32, inst: &Inst, used: Option<&UsedResource>) -> u32 {
    let cubes = inst.name().starts_with("image_sample")
        && used.is_some_and(|u| u.kind == ResourceType::Srv && REGISTERS.with_borrow(|r| r.contains(&u.lower_bound)));
    if cubes { 9 } else { kind }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::emit::lower::{TEST_HOST_AMD, int_image_load_tests::emit_image_load_cs};
    use crate::emit::{by_hash::NO_RULES, rules_for, translate};

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// A pixel program's container with this native code, which has an input of four numbers (interpolated at the pixel's
    /// middle, its weights in v0 and v1), one target, and the table in s0 with a texture of register 325 first. `textures`:
    /// what its `PSV0` part declares, by space, register and kind.
    pub(in crate::emit) fn pixel_container(code: &[u32], textures: &[[u32; 3]]) -> Vec<u8> {
        const RECORD: usize = 0x80;
        const DATA: usize = RECORD + 0x54;
        let code = bytes(code);
        let code_at = DATA + 0x14c + 8 * (4 + 400);
        let tables = code_at + code.len();
        let mut all = vec![0u8; tables];
        let put = |all: &mut [u8], at: usize, words: &[u32]| all[at..at + 4 * words.len()].copy_from_slice(&bytes(words));
        put(&mut all, 0, &[6, 0]);
        for slot in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x48, 0x60] {
            put(&mut all, slot, &[0xdead_beef; 2]);
        }
        put(&mut all, 0x30, &[RECORD as u32, 0]);
        // The record: its code, waves of 32, its root layout and what it uses, with their counts, and its registers.
        put(&mut all, RECORD, &[code_at as u32, 0, code.len() as u32, 0]);
        put(&mut all, RECORD + 0x14, &[1 << 5]);
        put(&mut all, RECORD + 0x28, &[tables as u32, 0, tables as u32 + 20, 0, 1, 1]);
        put(&mut all, RECORD + 0x50, &[16]);
        // The stage's: one input, its weights at the middle, a target of four channels, no other exports.
        all[DATA + 0x24..DATA + 0x2c].copy_from_slice(&[6, 0, 0xf, 0, 0, 0, 0, 0]);
        put(&mut all, DATA + 0x124, &[1]);
        put(&mut all, DATA + 0x134, &[2, 0, 0xf]);
        (0..8).for_each(|n| put(&mut all, DATA + 0x14c + n * 404, &[u32::MAX]));
        all[code_at..tables].copy_from_slice(&code);
        all.extend(bytes(&[3, 0, 1, 0, 0]));
        all.extend([0, 3, 0, 0]);
        all.extend(bytes(&[0, 325, 0]));
        all.extend([8, 0, 0, 0]);
        // Packed as it is: one stored block of a zlib stream.
        let mut native = bytes(&[u32::from_le_bytes(*b"FSSM"), 0x101, all.len() as u32, 0]);
        native.extend(&all);
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &native {
            a = (a + u32::from(x)) % 65521;
            b = (b + a) % 65521;
        }
        let size = u16::try_from(native.len()).unwrap();
        let mut stream = vec![0x78, 0x01, 1];
        stream.extend(size.to_le_bytes());
        stream.extend((!size).to_le_bytes());
        stream.extend(&native);
        stream.extend((b << 16 | a).to_be_bytes());
        let blob = [u32::from_le_bytes(*b"XBCH"), 3, stream.len() as u32, 0, native.len() as u32, 0];
        let mut dxil = bytes(&[0x66, 0, 0, 0, 0, 0, u32::from_le_bytes(*b"XDAT"), 1, 0x24]);
        dxil.extend(bytes(&[0x0d, 48, 24 + stream.len() as u32]));
        dxil.extend(bytes(&blob));
        dxil.extend(stream);
        let signature = |name: &str, system, mask: u32| {
            let mut part = bytes(&[1, 8, 0, 40, 0, system, 3, 0, mask, 0]);
            part.extend(name.as_bytes());
            part.push(0);
            part
        };
        let mut psv = bytes(&[0, textures.len() as u32, 24]);
        for [space, register, kind] in textures {
            psv.extend(bytes(&[3, *space, *register, *register, *kind, 0]));
        }
        let parts =
            [(b"ISG1", signature("TEXCOORD", 0, 0xf)), (b"OSG1", signature("SV_Target", 64, 0xf)), (b"PSV0", psv), (b"DXIL", dxil)];
        let table = 32 + 4 * parts.len();
        let total = table + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>();
        let mut out = b"DXBC".to_vec();
        out.extend([0; 16]);
        out.extend(bytes(&[1, total as u32, parts.len() as u32]));
        let mut at = table;
        for (_, data) in &parts {
            out.extend(bytes(&[at as u32]));
            at += 8 + data.len();
        }
        for (name, data) in &parts {
            out.extend(*name);
            out.extend(bytes(&[data.len() as u32]));
            out.extend(data);
        }
        out
    }

    /// `v_interp_p1_f32` and `_p2_f32` of the input's four numbers into v2 to v5, and the texture of the table into s0 to s7
    /// with a sampler of zeros in s8 to s11.
    pub(in crate::emit) fn first_words() -> Vec<u32> {
        let mut words: Vec<u32> = (0..4)
            .flat_map(|c| [0, 1].map(|half| 0x32 << 26 | (2 + c) << 18 | half << 16 | c << 8 | half))
            .collect();
        words.extend([0xBE81_0380, 0xF40C_0000, 0xFA00_0000]); // s_mov_b32 s1, 0; s_load_dwordx8 s[0:7], s[0:1]
        words.extend([0xBE88_0380, 0xBE89_0380, 0xBE8A_0380, 0xBE8B_0380]);
        words
    }

    #[test]
    fn a_container_says_which_textures_are_arrays_of_cubes() {
        // No runtime info; a 2D array, an array of cubes and constants.
        let psv = bytes(&[0, 3, 24, 3, 1, 324, 324, 7, 0, 3, 1, 325, 325, 9, 0, 2, 0, 9, 9, 13, 0]);
        assert_eq!(registers(&psv), [325]);
        // A part cut short names what is whole.
        for end in 0..psv.len() {
            assert_eq!(registers(&psv[..end]).len(), usize::from(end >= 60), "{end}");
        }
        // Register 4 is a 2D array in another space. At 5 there is a view to write beside it, which is no texture to read.
        let psv = bytes(&[
            0, 4, 24, 3, 1, 4, 4, 9, 0, 3, 1, 5, 5, 9, 0, 3, 0, 3, 4, 7, 0, 6, 0, 5, 5, 7, 0,
        ]);
        assert_eq!(registers(&psv), [5]);
    }

    /// A declared array of cubes is read as the one a table names is, and no other access of it, and no other texture.
    #[test]
    fn a_declared_array_of_cubes_is_read_as_a_named_one() {
        use crate::emit::by_hash::{Lowering, enter_lowering};
        // (a sampler in s24 to s27, then a sample of the array dimension, as the tests of the named ones have it)
        let body = |op: u32| {
            let mut words: Vec<u32> = [(24, 0x92), (25, 0), (26, 1 << 26), (27, 0)]
                .iter()
                .flat_map(|&(reg, word)| [0xBE80_03FF | reg << 16, word])
                .collect();
            words.extend([0x3C << 26 | op << 18 | 1 << 8 | 5 << 3, 6 << 21 | 4 << 16 | 1]);
            words
        };
        let declared = |registers: &[u32], body: &[u32]| {
            let _known = Known(REGISTERS.replace(registers.to_vec()));
            emit_image_load_cs(body)
        };
        let plain = emit_image_load_cs(&body(0x27));
        let named = {
            let _scope = enter_lowering(Lowering { cube_array: Some(4 * 20), ..Default::default() });
            emit_image_load_cs(&body(0x27))
        };
        assert!(named != plain);
        assert!(declared(&[7, 0], &body(0x27)) == named);
        assert!(declared(&[7], &body(0x27)) == plain);
        // By a level of its own too, which no table names.
        assert!(declared(&[0], &body(0x24)) != emit_image_load_cs(&body(0x24)));
    }

    /// From the container to what is kept: on a Radeon neither the program nor its key knows of the declaration.
    #[test]
    fn only_another_card_than_a_radeon_reads_what_a_container_declares() {
        let mut code = first_words();
        // image_sample_lz v6, v[2:4], s[0:7], s[8:11] of the array dimension; exp mrt0 v6, v6, v6, v6 done vm; s_endpgm
        code.extend([0xF09C_0128, 0x0040_0602, 0xF800_180F, 0x0606_0606, 0xBF81_0000]);
        let (cubes, flat) = (pixel_container(&code, &[[1, 325, 9]]), pixel_container(&code, &[[1, 325, 7]]));
        let on = |amd: bool, container: &[u8]| {
            let was = TEST_HOST_AMD.replace(Some(amd));
            let made = (translate(container).unwrap().dxil, rules_for(container));
            TEST_HOST_AMD.set(was);
            made
        };
        let [radeon, other] = [true, false].map(|amd| [on(amd, &flat), on(amd, &cubes)]);
        assert!(radeon[0] == radeon[1]);
        assert!(other[0].0 != other[1].0);
        assert_eq!([radeon[0].1, radeon[1].1, other[0].1], [NO_RULES; 3]);
        assert_ne!(other[1].1, NO_RULES);
    }
}
