//! Translates the few instructions by which the title reads a material back, and runs the DXIL that comes out over depths
//! of 16, 24 and 32 bits.
use super::whole_places_tests::{Texture, V_MOV_B32, run_with, translated, vgpr, vop1, vop2};
use super::*;

const WINDOWS: u64 = 0xb611_cae9_27f4_1d36;
/// The float nearest 1/65535, which the title multiplies a number by to write it.
const STEP: f32 = f32::from_bits(0x3780_0080);
const SIDE: u32 = 1 << 16;
const V_CVT_U32_F32: u32 = 0x07;
const V_CVT_I32_F32: u32 = 0x08;
const V_MUL_LEGACY_F32: u32 = 0x07;
const LITERAL: u32 = 255;

/// Number x, as a depth of so many steps gives it back.
fn kept(x: u32, most: f64) -> f32 {
    ((f64::from(x as f32 * STEP) * most).round() / most) as f32
}
const fn depth(texel: fn(u32, u32, u32) -> f32) -> Texture {
    Texture { side: SIDE, levels: 1, texel }
}
const OF_16_BITS: Texture = depth(|_, x, _| kept(x, 65535.0));
const OF_24_BITS: Texture = depth(|_, x, _| kept(x, 16_777_215.0));
/// The same a step of 24 bits lower, as a card may round.
const A_STEP_LOWER: Texture = depth(|_, x, _| kept(x, 16_777_215.0) - 1.0 / 16_777_215.0);
const A_FLOAT: Texture = depth(|_, x, _| x as f32 * STEP);

/// Part `dmask` of the texel at (v1, v2) of the image in s16, into v5.
const fn load(dmask: u32) -> [u32; 2] {
    [0x3c << 26 | dmask << 8 | 1 << 3, 4 << 16 | 5 << 8 | 1]
}
/// v5 = v5 * 65535
const PRODUCT: [u32; 2] = [vop2(V_MUL_LEGACY_F32, 5, LITERAL, 5), 65535.0f32.to_bits()];
/// v0 = v5, cut to a whole number
const CUT: u32 = vop1(V_CVT_U32_F32, 0, vgpr(5));

fn read() -> Vec<u32> {
    [&load(1)[..], &PRODUCT, &[CUT]].concat()
}

fn with<T>(on: bool, f: impl FnOnce() -> T) -> T {
    let was = night_windows::ON.replace(Some(on));
    let r = f();
    night_windows::ON.set(was);
    r
}

#[test]
fn every_material_of_a_far_window_comes_back_as_it_was_written() {
    let program = |on| with(on, || translated(WINDOWS, &read()));
    let (before, after) = (program(false), program(true));
    let back = |program: &[u8], depth, n| run_with(program, [n, 0, 0, 0], Some(depth));
    for n in 0..32 {
        // The title's own depth, and one that stays a float: right before and after.
        for depth in [OF_16_BITS, A_FLOAT] {
            assert_eq!((back(&before, depth, n), back(&after, depth, n)), (n, n));
        }
        // The one that stands in: each material was taken for the one before it.
        for depth in [OF_24_BITS, A_STEP_LOWER] {
            assert_eq!((back(&before, depth, n), back(&after, depth, n)), (n.saturating_sub(1), n));
        }
    }
    // Every number that 16 bits can hold.
    for n in (32..SIDE).step_by(997).chain([SIDE - 1]) {
        for depth in [OF_16_BITS, OF_24_BITS, A_STEP_LOWER, A_FLOAT] {
            assert_eq!(back(&after, depth, n), n);
        }
    }
}

#[test]
fn nothing_else_of_the_three_programs_and_no_other_program_changes() {
    let mut other_factor = read();
    other_factor[3] = 255.0f32.to_bits();
    for (what, body) in [
        ("a texel of 8 bits", other_factor),
        ("a texel's second part", [&load(2)[..], &PRODUCT, &[CUT]].concat()),
        ("a texel as it is", [&load(1)[..], &[CUT]].concat()),
        ("no texel", [&[vop1(V_MOV_B32, 5, vgpr(1))][..], &PRODUCT, &[CUT]].concat()),
        ("a number with a sign", [&load(1)[..], &PRODUCT, &[vop1(V_CVT_I32_F32, 0, vgpr(5))]].concat()),
    ] {
        let program = |on| with(on, || translated(WINDOWS, &body));
        assert!(program(true) == program(false), "{what}");
    }
    for hash in night_windows::PROGRAMS {
        let program = |on, hash| with(on, || translated(hash, &read()));
        assert!(program(true, hash) != program(false, hash), "{hash:016x}");
        assert!(program(true, hash ^ 1) == program(false, hash), "{hash:016x}: another program");
    }
}

#[test]
fn only_the_three_programs_are_keyed_apart_and_only_where_it_is_on() {
    let key = |on, hash: u64| {
        let mut f = Feed(blake3::Hasher::new());
        (with(on, || night_windows::feed(hash, &mut f)), f.0.finalize())
    };
    let nothing = blake3::Hasher::new().finalize();
    for hash in night_windows::PROGRAMS {
        assert_eq!(key(false, hash), (false, nothing));
        assert_eq!(key(true, hash ^ 1), (false, nothing));
        let (any, digest) = key(true, hash);
        assert!(any && digest != nothing);
    }
}

/// The title's three programs are not in the source: that the rule finds its place in each, and that no other program of
/// the title has another key, is for a PC that has played.
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, and asks the DXIL validator where it finds one"]
fn the_rule_finds_its_place_in_the_titles_three_programs() {
    use crate::emit::{self, validator::Validator};
    let data = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = data.strip_prefix(b"VICPSHD1").expect("created-shaders.bin");
    let mut validator = Validator::load(Validator::default_path().as_deref()).ok();
    let (mut found, mut others) = (std::collections::BTreeSet::new(), 0);
    while let Some((size, rest)) = records.split_first_chunk::<4>() {
        let (input, next) = rest.split_at(u32::from_le_bytes(*size) as usize);
        records = next;
        let name = blake3::hash(input).to_hex()[..16].to_owned();
        let listed = night_windows::PROGRAMS.contains(&u64::from_str_radix(&name, 16).unwrap());
        let key = |on| with(on, || emit::rules_for(input));
        assert_eq!(key(true) != key(false), listed, "{name}");
        if !listed {
            others += 1;
            continue;
        }
        let made = |on| with(on, || emit::translate(input)).unwrap_or_else(|e| panic!("{name}: {e}")).dxil;
        let (before, mut after) = (made(false), made(true));
        assert!(before != after, "{name}: the rule does not find its place");
        if let Some(validator) = &mut validator {
            validator.validate(&mut after).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        found.insert(name);
    }
    println!("night windows: changed {found:?} of 3, {others} others keep their keys, validated: {}", validator.is_some());
    assert!(!found.is_empty(), "none of the three was created in this cache: look at far windows at night first");
}
