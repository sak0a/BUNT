//! Programs handed their views: made-up ones here, the title's own on the PC (`tools/lap/shader-rules/run.ps1 -Views`).

use super::*;
use crate::RootType;
use crate::emit::bitcode::opt::arms::census;
use crate::emit::by_hash::NO_RULES;
use crate::emit::{
    HostShader, SLOT_SHIFTS, SLOT_TABLES, SLOT_VIEW_WORDS, USER_CONSTANTS_AT, USER_VIEW_BYTES, USER_VIEW_SLOT, USER_VIEW_WORD,
    VIEW_WORDS, rules_for, translate,
};

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A compute program's container with this code: a table in s0 with constants, a buffer, a texture and a buffer to write at its
/// entries 0 to 3, a root constant in s1, and a table in s2 with a sampler at its 32nd byte.
pub(in crate::emit) fn container(code: &[u32]) -> Vec<u8> {
    const RECORD: usize = 0x80;
    const DATA: usize = RECORD + 0x54;
    let code = bytes(code);
    let code_at = DATA + 0x40;
    let layout = code_at + code.len();
    let mut all = vec![0u8; layout];
    let put = |all: &mut [u8], at: usize, words: &[u32]| all[at..at + 4 * words.len()].copy_from_slice(&bytes(words));
    put(&mut all, 0, &[6, 0]);
    for slot in [0x08, 0x10, 0x18, 0x20, 0x28, 0x30, 0x48, 0x60] {
        put(&mut all, slot, &[0xdead_beef; 2]);
    }
    put(&mut all, 0x60, &[RECORD as u32, 0]);
    put(&mut all, RECORD, &[code_at as u32, 0, code.len() as u32, 0]);
    put(&mut all, RECORD + 0x14, &[1 << 5]);
    put(&mut all, RECORD + 0x28, &[layout as u32, 0, layout as u32 + 60, 0, 3, 5]);
    put(&mut all, RECORD + 0x50, &[8]);
    put(&mut all, DATA + 0x24, &[3 << 1, 8, 8, 1]);
    all[code_at..layout].copy_from_slice(&code);
    for (root, user) in [(3, 0u8), (0, 1), (3, 2)] {
        all.extend(bytes(&[root, 0, 1, 0]));
        all.extend([user, user, 0, 0]);
    }
    for (kind, entry, dwords, table) in [(2u8, 0u32, 4u8, 0u8), (0, 1, 4, 0), (0, 2, 8, 0), (3, 3, 4, 0), (1, 1, 4, 2)] {
        all.extend([kind, 3, 0, 0]);
        all.extend(bytes(&[8 * entry, entry, 0]));
        all.extend([dwords, table, table, 0]);
    }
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
    let mut dxil = bytes(&[5 << 16 | 0x66, 0, 0, 0, 0, 0, u32::from_le_bytes(*b"XDAT"), 1, 0x24]);
    dxil.extend(bytes(&[0x0d, 48, 24 + stream.len() as u32]));
    dxil.extend(bytes(&[u32::from_le_bytes(*b"XBCH"), 3, stream.len() as u32, 0, native.len() as u32, 0]));
    dxil.extend(stream);
    let mut out = b"DXBC".to_vec();
    out.extend([0; 16]);
    out.extend(bytes(&[1, 36 + 8 + dxil.len() as u32, 1, 36]));
    out.extend(b"DXIL");
    out.extend(bytes(&[dxil.len() as u32]));
    out.extend(dxil);
    out
}

pub(in crate::emit) const fn load(op: u32, to: u32, offset: u32, by: u32) -> [u32; 2] {
    [0x3D << 26 | op << 18 | to << 6, by << 25 | offset]
}

/// Reads a constant, a buffer and a texture, this one by a sampler, and writes their sum. `picked`: the texture is at an entry
/// the root constant says.
fn program(picked: bool) -> Vec<u8> {
    const NULL: u32 = 125;
    let mov = |to: u32, from: u32| 0xBE80_0300 | to << 16 | from;
    let vmov = |to: u32, from: u32| 0x7E00_0200 | to << 17 | from;
    let mut code = vec![mov(25, 1), mov(1, 128), mov(3, 128)];
    code.extend([0x3D << 26 | 2 << 18 | 20 << 6 | 1, NULL << 25 | 0x20]); // s_load_dwordx4 s[20:23], s[2:3], 32: a sampler
    code.extend(load(2, 4, 0, NULL)); // s_load_dwordx4 s[4:7]: constants
    code.extend(load(2, 8, 0x20, NULL)); // s[8:11]: a buffer
    if picked {
        code.push(0x8F00_0000 | 25 << 16 | 133 << 8 | 25); // s_lshl_b32 s25, s25, 5
        code.extend(load(3, 32, 0, 25)); // s_load_dwordx8 s[32:39] at s25
    } else {
        code.extend(load(3, 32, 0x40, NULL)); // s[32:39]: a texture
    }
    code.extend(load(2, 12, 0x60, NULL)); // s[12:15]: a buffer to write
    code.extend([0x3D << 26 | 0x08 << 18 | 24 << 6 | 2, NULL << 25 | 0x10]); // s_buffer_load_dword s24, s[4:7], 16
    code.extend([vmov(1, 24), vmov(2, 128)]);
    code.extend([0x38 << 26 | 0x0C << 18 | 4, 0x80 << 24 | 2 << 16 | 3 << 8]); // buffer_load_dword v3, s[8:11], 4
    code.extend([0x3C << 26 | 0x27 << 18 | 1 << 8 | 1 << 3, 5 << 21 | 8 << 16 | 4 << 8 | 1]); // image_sample_lz v4, v[1:2], s[32:39], s[20:23]
    code.push(0x25 << 25 | 3 << 17 | 4 << 9 | (256 + 3)); // v_add_nc_u32 v3, v3, v4
    code.extend([0x38 << 26 | 0x1C << 18, 0x80 << 24 | 3 << 16 | 3 << 8, 0xBF81_0000]); // buffer_store_dword v3; s_endpgm
    container(&code)
}

fn made(on: bool, container: &[u8]) -> (HostShader, [u8; 32]) {
    let was = ON.replace(Some(on));
    let made = (translate(container).unwrap(), rules_for(container));
    ON.set(was);
    made
}

#[test]
fn a_view_at_a_fixed_place_is_handed_over_and_a_picked_one_is_looked_up() {
    for picked in [false, true] {
        let container = program(picked);
        let [(old, key), (new, other)] = [false, true].map(|on| made(on, &container));
        assert_eq!(key, NO_RULES);
        assert_ne!(other, NO_RULES);
        assert!(old.root_srvs.contains(&SLOT_TABLES) && old.root_srvs.contains(&SLOT_SHIFTS));
        assert!(!old.root_cbvs.contains(&SLOT_VIEW_WORDS) && old.user_data.iter().all(|u| u.index < VIEW_WORDS));
        // The list stays for the picked one alone, and nobody asks for a shift.
        assert_eq!(new.root_srvs.contains(&SLOT_TABLES), picked);
        assert!(!new.root_srvs.contains(&SLOT_SHIFTS) && new.root_cbvs.contains(&SLOT_VIEW_WORDS));
        // (the words have no part in the root constants)
        assert_eq!((old.user_data_dwords(), new.user_data_dwords()), (4, 4));
        let asked = |kind| {
            let of = new.user_data.iter().filter(|u| u.index >= VIEW_WORDS && u.root == RootType::Other(kind));
            of.map(|u| (u.slot, u.dword)).collect::<Vec<_>>()
        };
        for (kind, entries) in [(USER_VIEW_SLOT, [0, 1].as_slice()), (USER_CONSTANTS_AT, &[0]), (USER_VIEW_BYTES, &[1, 3])] {
            let mut got = asked(kind);
            got.sort_unstable();
            assert_eq!(got, entries.iter().map(|&e| (0, e)).collect::<Vec<_>>(), "{kind:#x}");
        }
        assert!(asked(USER_VIEW_WORD).contains(&(0, 3)) && asked(USER_VIEW_WORD).contains(&(0, 2)) == !picked);
        // The sampler's place is a number of its own still.
        assert!(new.user_data.iter().all(|u| u.index < VIEW_WORDS || u.slot == 0));
        // What the host is told of the entries is what it was.
        assert_eq!((&old.slot_views, &old.root_indexed_views), (&new.slot_views, &new.root_indexed_views));
        #[cfg(windows)]
        if let Some(mut v) =
            crate::emit::validator::Validator::default_path().and_then(|p| crate::emit::validator::Validator::load(Some(&p)).ok())
        {
            [old.dxil, new.dxil].iter_mut().for_each(|dxil| v.validate(dxil).unwrap());
        }
    }
}

#[test]
fn the_switch_names_programs() {
    let h = 0x776d_835d_a5ff_a646;
    for (text, here, other) in [
        ("", false, false),
        ("0", false, false),
        ("1", true, false),
        ("all", true, true),
        ("776d835da5ffa646", true, false),
        ("12345678, 776d835d", true, false),
        ("12345678", false, false),
        ("776d", false, false),
        ("776d835d, what", false, false),
    ] {
        let asked = asked(text);
        assert_eq!((asked.has(h), asked.has(!h)), (here, other), "{text:?}");
    }
    assert!(DEAREST.iter().enumerate().all(|(n, h)| !DEAREST[..n].contains(h)));
    // None that the engine has a text of its own for.
    assert!(census::with_a_text().all(|h| !DEAREST.contains(&h)));
}

/// What is gone from each of the title's programs when it is handed its views, and, where asked (`JAXE_TEST_ARMS_ONCE_OUT`), both
/// forms of the dearest for AMD's compiler.
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, a created-shaders.bin of the title's programs"]
fn what_handing_views_over_removes() {
    census::direct_views(&|on| {
        ON.set(on);
    });
}
