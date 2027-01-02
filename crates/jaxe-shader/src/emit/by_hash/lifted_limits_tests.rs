//! Runs the DXIL of small programs whose compares stand where those of the tile classifier do.
use super::whole_places_tests::{V_MOV_B32, run, translated, vgpr, vop1, vop2};
use super::*;

const CLASSIFIER: u64 = 0x2620_6188_6907_2a85;
/// The bytes of code `emit_image_load_cs` puts before a body.
const BEFORE: usize = 48;
const V_CNDMASK_B32: u32 = 0x01;
const V_CMP_GT_F32: u32 = 0x04;
const V_CMP_GT_I32: u32 = 0x84;

/// `op vcc, src0, v[vsrc1]`
const fn vopc(op: u32, src0: u32, vsrc1: u32) -> u32 {
    0x7c00_0000 | op << 17 | vsrc1 << 9 | src0
}

/// The classifier's seven compares at `at`: v1 lamps before this one, 16 at the most, then six times
/// whether v2 is below 1.0. Bit k of what it stores is the k-th compare. (The title compares with other
/// numbers. Which way each comes out for a lamp over the limit is the rule's to say.)
fn classifier(at: [usize; 7]) -> Vec<u32> {
    let mut code = vec![vop1(V_MOV_B32, 0, 128), vop1(V_MOV_B32, 5, 129)];
    let pad = |code: &mut Vec<u32>, to: usize| {
        assert!(BEFORE + 4 * code.len() <= to, "no room before {to:#x}");
        code.resize((to - BEFORE) / 4, S_NOP);
    };
    // A result waits in its register until there is room for `v0 = v << k | v0`.
    let mut waiting: Vec<(u32, u32)> = Vec::new();
    for (k, &offset) in at.iter().enumerate() {
        while BEFORE + 4 * code.len() + 8 <= offset
            && let Some((v, bit)) = waiting.pop()
        {
            code.extend([0xd76f_0000, vgpr(v) | (128 + bit) << 9 | vgpr(0) << 18]);
        }
        pad(&mut code, offset);
        let v = [6, 7, 3, 4].into_iter().find(|v| waiting.iter().all(|w| w.0 != *v)).unwrap();
        code.push(if k == 0 { vopc(V_CMP_GT_I32, 144, 1) } else { vopc(V_CMP_GT_F32, 242, 2) });
        code.push(vop2(V_CNDMASK_B32, v, 128, 5));
        waiting.push((v, k as u32));
    }
    for (v, bit) in waiting {
        code.extend([0xd76f_0000, vgpr(v) | (128 + bit) << 9 | vgpr(0) << 18]);
    }
    code
}

const PLACES: [usize; 7] = [0x255c, 0x2714, 0x2720, 0x2734, 0x2754, 0x275c, 0x2764];

#[test]
fn a_lamp_past_the_sixteenth_is_traced_as_the_dimmest_are() {
    let code = classifier(PLACES);
    let (lifted, title) = (translated(CLASSIFIER, &code), translated(CLASSIFIER ^ 1, &code));
    for lamps in [0u32, 1, 15, 16, 17, 39] {
        for light in [0.25f32, 4.0] {
            let input = [lamps, light.to_bits(), 0, 0];
            let below = if light < 1.0 { 0b111_1110 } else { 0 };
            let own = below | u32::from(lamps < 16);
            assert_eq!(run(&title, input), own, "{lamps} lamps, {light}: the title's");
            // Below 0.75, 0.25 and 0.5; not below a bound for no ray, not one that counts by itself.
            let want = if lamps < 16 { own } else { 0b000_1111 };
            assert_eq!(run(&lifted, input), want, "{lamps} lamps, {light}");
        }
    }
}

/// A program whose compares are elsewhere keeps its limit: every offset counts.
#[test]
fn a_classifier_with_other_code_keeps_its_limit() {
    for moved in 0..PLACES.len() {
        let mut at = PLACES;
        match moved {
            // Two words lie between these three: they move together.
            4 | 5 => at[4..=moved].iter_mut().for_each(|at| *at -= 8),
            _ => at[moved] += 4,
        }
        let code = classifier(at);
        assert!(translated(CLASSIFIER, &code) == translated(CLASSIFIER ^ 1, &code), "compare {moved}");
    }
}

/// The limit's compare has to be on every way to the others: here a branch goes past it.
#[test]
fn a_limit_some_path_does_not_test_is_not_lifted() {
    let mut code = classifier(PLACES);
    // s_cmp_eq_u32 s0, 0; s_cbranch_scc1 to the first compare behind the limit's
    let from = BEFORE + 4 * 2;
    code[2] = 0xbf06_8000;
    code[3] = 0xbf85_0000 | ((PLACES[1] - (from + 8)) / 4) as u32;
    assert!(translated(CLASSIFIER, &code) == translated(CLASSIFIER ^ 1, &code));
}

#[test]
fn only_the_classifier_is_keyed_apart() {
    let key = |hash: u64| {
        let mut f = Feed(crate::key_sources::Hasher::new());
        (lifted_limits::feed(hash, &mut f), f.0.finalize())
    };
    let nothing = blake3::Hasher::new().finalize();
    assert_eq!(key(CLASSIFIER ^ 1), (false, nothing));
    let (any, digest) = key(CLASSIFIER);
    assert!(any && digest != nothing);
}
