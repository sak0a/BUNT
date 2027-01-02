//! Runs the DXIL of loops in loops whose ends come from memory, here the first root constants.
use super::whole_places_tests::{V_MOV_B32, vop1, walk};
use super::loop_budget::{Asked, TEST, opens, parse};
use super::*;

const VEHICLES: u64 = 0x2cfa_4a6a_d9ef_005a;
const BUDGET: u64 = 1 << 16;

fn with<T>(asked: Asked, f: impl FnOnce() -> T) -> T {
    TEST.set(Some(asked));
    let out = f();
    TEST.set(None);
    out
}

/// The program `hash` with this body, the switch at `1`.
fn translated(hash: u64, body: &[u32]) -> Vec<u8> {
    with(Asked::Listed, || super::whole_places_tests::translated(hash, body))
}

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
fn the_switch_is_off_and_says_which_programs_have_a_budget() {
    for (value, asked) in [(None, Asked::Off), (Some(""), Asked::Off), (Some("0"), Asked::Off), (Some(" 1 "), Asked::Listed), (Some("all"), Asked::All)] {
        assert_eq!(parse(value), asked, "{value:?}");
    }
    let of = |asked, hash, code: &[u32]| with(asked, || super::whole_places_tests::translated(hash, code));
    let one = [mov(12, 0x80), add(12, 12, ONE), below(12, 0), scc1(-3), vop1(V_MOV_B32, 0, 12)];
    for (code, nested) in [(three(), true), (now_and_then(), true), (asked_first(), true), (one.to_vec(), false)] {
        let off = of(Asked::Off, VEHICLES, &code);
        assert!(off == of(Asked::Off, VEHICLES ^ 1, &code) && off == of(Asked::Listed, VEHICLES ^ 1, &code));
        assert_eq!(off != of(Asked::All, VEHICLES ^ 1, &code), nested);
        assert!(off != of(Asked::Listed, VEHICLES, &code));
        assert!(!nested || of(Asked::All, VEHICLES ^ 1, &code) == of(Asked::Listed, VEHICLES, &code));
    }
}

#[test]
fn only_programs_with_a_budget_are_keyed_apart() {
    let build = |code: &[u32]| {
        let bytes: Vec<u8> = code.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        crate::ir::build(&bytes, false, 16).ok()
    };
    let key = |asked, hash: u64, code: &[u32]| {
        let mut f = Feed(blake3::Hasher::new());
        let any = with(asked, || loop_budget::feed(hash, &mut f, || build(code)));
        assert_eq!(any, f.0.finalize() != blake3::Hasher::new().finalize());
        any
    };
    let (nested, one) = (three(), vec![mov(12, 0x80), add(12, 12, ONE), below(12, 0), scc1(-3)]);
    for code in [&nested, &one] {
        assert!(!key(Asked::Off, VEHICLES, code) && !key(Asked::Listed, VEHICLES ^ 1, code));
        assert!(key(Asked::Listed, VEHICLES, code));
    }
    assert!(key(Asked::All, VEHICLES ^ 1, &nested) && !key(Asked::All, VEHICLES ^ 1, &one));
    let depths = |code: &[u32]| opens(&build(code).unwrap()).iter().map(|l| l.depth).collect::<Vec<_>>();
    assert_eq!((depths(&nested).len(), depths(&nested).into_iter().max()), (3, Some(3)));
    assert_eq!(depths(&one), [1]);
}

/// For the PC: which of the title's programs have loops in each other that no number in the code ends. It takes the
/// containers of a `created-shaders.bin` and prints hashes and numbers alone:
///
/// `cargo test --locked --release -p jaxe-shader --lib which_programs_have_open_loops -- --ignored --nocapture`
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, a created-shaders.bin"]
fn which_programs_have_open_loops_in_each_other() {
    let data = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = data.strip_prefix(b"VICPSHD1").expect("a created-shaders.bin");
    let (mut all, mut read, mut rows, mut seen) = (0, 0, Vec::new(), std::collections::HashSet::new());
    while let Some((size, rest)) = records.split_first_chunk::<4>() {
        let (input, tail) = rest.split_at(u32::from_le_bytes(*size) as usize);
        records = tail;
        let Ok(c) = Container::parse(input) else { continue };
        if !seen.insert(hash(&c)) {
            continue;
        }
        all += 1;
        let Ok(program) = crate::emit::translated_program(&c) else { continue };
        let Ok(p) = crate::ir::build(&program.patched_code(), program.wave64, program.vgprs) else { continue };
        read += 1;
        let loops = opens(&p);
        // A walk over the bits of a word ends after 32 passes, so what multiplies are the others.
        let wide = loops.iter().filter(|l| !l.bits).count();
        let deepest = loops.iter().map(|l| l.depth).max().unwrap_or(0);
        let barrier = loops.iter().any(|l| l.depth > 1 && l.waits);
        if deepest > 1 {
            rows.push((deepest, loops.len(), wide, barrier, format!("{:?}", program.stage), hash(&c)));
        }
    }
    rows.sort();
    println!("programs {all}, read {read}, with open loops in each other {}", rows.len());
    println!("depth loops not_over_bits barrier_inside stage hash");
    for (depth, loops, wide, barrier, stage, hash) in rows.iter().rev() {
        println!("{depth} {loops} {wide} {} {stage} {hash:016x}", if *barrier { "yes" } else { "no" });
    }
    for stage in ["Vs", "Ps", "Cs", "Ms"] {
        for depth in 2..=rows.iter().map(|r| r.0).max().unwrap_or(1) {
            let of: Vec<_> = rows.iter().filter(|r| r.4 == stage && r.0 == depth).collect();
            println!("{stage}, {depth} deep: {}, {} with a barrier inside", of.len(), of.iter().filter(|r| r.3).count());
        }
    }
    assert!(read > 0);
}
