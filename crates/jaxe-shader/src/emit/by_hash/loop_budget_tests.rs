//! Runs the DXIL of loops in loops whose ends come from memory, here the first root constants.
use super::whole_places_tests::{V_MOV_B32, translated, vgpr, vop1, walk};
use super::*;

const VEHICLES: u64 = 0x2cfa_4a6a_d9ef_005a;
const BUDGET: u64 = 1 << 16;

const fn add(to: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | to << 16 | b << 8 | a // s_add_u32
}
const fn below(a: u32, b: u32) -> u32 {
    0xBF0A_0000 | b << 8 | a // s_cmp_lt_u32
}
/// s_cbranch_scc1, s_cbranch_scc0 or s_branch by so many words.
const fn scc1(words: i16) -> u32 {
    0xBF85_0000 | words as u16 as u32
}
const fn scc0(words: i16) -> u32 {
    0xBF84_0000 | words as u16 as u32
}
const fn jump(words: i16) -> u32 {
    0xBF82_0000 | words as u16 as u32
}
const ONE: u32 = 0x81;
const fn mov(to: u32, from: u32) -> u32 {
    0xBE80_0300 | to << 16 | from // s_mov_b32
}

/// v0 = the passes of the innermost of three loops, one in the other, with s0, s1 and s2 passes each.
fn three() -> Vec<u32> {
    vec![
        mov(12, 0x80), // all passes
        mov(13, 0x80),
        mov(14, 0x80), // of the outer loop
        mov(15, 0x80), // of the middle one
        add(12, 12, ONE), // of the inner one
        add(15, 15, ONE),
        below(15, 2),
        scc1(-4),
        add(14, 14, ONE),
        below(14, 1),
        scc1(-8),
        add(13, 13, ONE),
        below(13, 0),
        scc1(-12),
        vop1(V_MOV_B32, 0, 12),
    ]
}

/// The same of two loops, the inner one entered only in every second pass of the outer.
fn now_and_then() -> Vec<u32> {
    vec![
        mov(12, 0x80),
        mov(13, 0x80),
        0x8700_0000 | 15 << 16 | ONE << 8 | 13, // s_and_b32 s15, s13, 1
        scc0(5),
        mov(14, 0x80),
        add(12, 12, ONE),
        add(14, 14, ONE),
        below(14, 1),
        scc1(-4),
        add(13, 13, ONE),
        below(13, 0),
        scc1(-10),
        vop1(V_MOV_B32, 0, 12),
    ]
}

/// Two loops that ask at their start and go back by a jump. A lane stopped there leaves the program (`lower`).
fn asked_first() -> Vec<u32> {
    vec![
        mov(12, 0x80),
        mov(13, 0x80),
        below(13, 0),
        scc0(8),
        mov(14, 0x80),
        below(14, 1),
        scc0(3),
        add(12, 12, ONE),
        add(14, 14, ONE),
        jump(-5),
        add(13, 13, ONE),
        jump(-10),
        vop1(V_MOV_B32, 0, 12),
    ]
}

#[test]
fn loops_in_loops_give_the_same_where_a_lane_stays_within_the_budget() {
    for code in [three(), now_and_then(), asked_first()] {
        let (held, free) = (translated(VEHICLES, &code), translated(VEHICLES ^ 1, &code));
        assert!(held != free);
        for input in [[1, 1, 1, 0], [3, 5, 7, 0], [40, 40, 40, 0], [2, 4000, 3, 0], [15, 4000, 1, 0], [4000, 1, 1, 0], [0, 7, 1, 0]] {
            let (own, held) = (walk(&free, input, None), walk(&held, input, None));
            assert!(held.0.is_some() && held.0 == own.0, "{input:?}: {held:?}, {own:?}");
        }
    }
    let passes = |code: &[u32], input| walk(&translated(VEHICLES, code), input, None).0.unwrap();
    assert_eq!(passes(&three(), [3, 5, 7, 0]), 105);
    assert_eq!(passes(&now_and_then(), [6, 9, 0, 0]), 27);
}

/// Without a budget two such loops take 16.8 million passes, and three would take 69 billion.
#[test]
fn a_lane_leaves_loops_in_loops_when_its_passes_are_used_up() {
    for code in [three(), now_and_then(), asked_first()] {
        let (held, free) = (translated(VEHICLES, &code), translated(VEHICLES ^ 1, &code));
        for input in [[u32::MAX; 4], [u32::MAX, u32::MAX, 2, 0], [0x3F80_0000, 300, 300, 0], [4000, 4000, 4000, 0]] {
            let (_, blocks) = walk(&held, input, None);
            // A few blocks a pass, and each loop at most one pass more.
            assert!(blocks < BUDGET * 4, "{input:?}: {blocks} blocks");
        }
        let input = [3000, 3000, 1, 0];
        let (own, held) = (walk(&free, input, None).1, walk(&held, input, None).1);
        assert!(own > 4_000_000 && (BUDGET / 2..BUDGET * 4).contains(&held), "{own} and {held} blocks");
    }
}

/// A driver takes the program.
#[cfg(windows)]
#[test]
fn a_program_with_a_budget_is_valid() {
    use crate::emit::validator::Validator;
    let Some(path) = Validator::default_path() else { return };
    let mut validator = Validator::load(Some(&path)).unwrap();
    for code in [three(), now_and_then(), asked_first()] {
        validator.validate(&mut translated(VEHICLES, &code)).unwrap();
    }
}

/// One loop ends after 4,096 passes as before.
#[test]
fn one_loop_alone_keeps_its_own_limit() {
    let code = [mov(12, 0x80), add(12, 12, ONE), below(12, 0), scc1(-3), vop1(V_MOV_B32, 0, 12)];
    let (held, free) = (translated(VEHICLES, &code), translated(VEHICLES ^ 1, &code));
    for passes in [1, 2, 255, 4095, 4096, 4097, u32::MAX] {
        let input = [passes, 0, 0, 0];
        assert_eq!(walk(&held, input, None).0, Some(passes.min(4096)));
        assert_eq!(walk(&free, input, None).0, Some(passes.min(4096)));
    }
}

#[test]
fn only_the_vehicles_lights_are_keyed_apart() {
    let key = |hash: u64| {
        let mut f = Feed(blake3::Hasher::new());
        (loop_budget::feed(hash, &mut f), f.0.finalize())
    };
    let nothing = blake3::Hasher::new().finalize();
    assert_eq!(key(VEHICLES ^ 1), (false, nothing));
    let (any, digest) = key(VEHICLES);
    assert!(any && digest != nothing);
}
