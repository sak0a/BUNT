//! Walks over words as that of the particles' trails, made up here, translated and run.
use super::light_words::{LAST, PROGRAM, Walk, feed, walks};
use super::whole_places_tests::{V_MOV_B32, run, translated, vgpr, vop1};
use super::*;

const V_READFIRSTLANE_B32: u32 = 0x02;
const S_ADD_U32: u32 = 0;
const S_AND_B32: u32 = 14;
const S_OR_B32: u32 = 16;
const S_LSHL_B32: u32 = 30;
const S_LSHR_B32: u32 = 32;
const S_MAX_U32: u32 = 9;
/// Numbers as a source: 0 to 64, and -1.
const fn n(k: u32) -> u32 {
    128 + k
}
const LESS_ONE: u32 = 193;

const fn sop2(op: u32, dst: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | dst << 16 | b << 8 | a
}
const fn s_cmp(op: u32, a: u32, b: u32) -> u32 {
    0xBF00_0000 | op << 16 | b << 8 | a
}
const fn s_cbranch(op: u32, words: i32) -> u32 {
    0xBF80_0000 | op << 16 | words as u32 & 0xFFFF
}
const EQ: u32 = 6;
const GT: u32 = 8;
const LT: u32 = 10;
const SCC0: u32 = 4;
const SCC1: u32 = 5;
const VCCZ: u32 = 6;

/// What of the walk is another than in the title's form.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Other {
    Nothing,
    /// The end is asked by a scalar compare.
    Scalar,
    /// The highest light comes from two, ahead of one scalar.
    OfTwo,
    Shift,
    EndsBelow,
    NoEntry,
    Begins,
    ByTwos,
    /// The highest light is in a register of the lanes.
    Lanes,
    Twice,
}

/// The lowest and the highest light are the first two root constants. Stored are the highest word, and above
/// its eight bits those of the highest light in it; then the walk comes.
fn program(other: Other) -> Vec<u32> {
    use Other::*;
    let by = if other == Shift { 4 } else { 5 };
    let mut code = vec![vop1(V_READFIRSTLANE_B32, 24, vgpr(1))];
    let light = match other {
        OfTwo => {
            code.extend([vop1(V_READFIRSTLANE_B32, 25, vgpr(2)), sop2(S_MAX_U32, 25, 25, n(0))]);
            25
        }
        Lanes => {
            code.push(vop1(V_MOV_B32, 7, vgpr(2)));
            vgpr(7)
        }
        _ => {
            code.push(vop1(V_READFIRSTLANE_B32, 25, vgpr(2)));
            25
        }
    };
    if other == Lanes {
        // v_lshrrev_b32 v8, 5, v7; v_readfirstlane_b32 s27 and s25
        code.extend([0x2C00_0000 | 8 << 17 | 7 << 9 | n(5)]);
        code.extend([vop1(V_READFIRSTLANE_B32, 27, vgpr(8)), vop1(V_READFIRSTLANE_B32, 25, vgpr(7))]);
    } else {
        code.push(sop2(S_LSHR_B32, 27, light, n(by)));
    }
    code.extend([
        sop2(S_AND_B32, 28, 25, n(31)),
        sop2(S_LSHL_B32, 28, 28, n(8)),
        sop2(S_OR_B32, 28, 28, 27),
        vop1(V_MOV_B32, 0, 28),
        // buffer_store_dword v0, s[8:11], 0
        0xE070_0000,
        0x8002_0000,
    ]);
    code.push(if other == Begins { sop2(S_ADD_U32, 26, 24, n(0)) } else { sop2(S_LSHR_B32, 26, 24, n(5)) });
    let walk = |code: &mut Vec<u32>| {
        // Not entered where the lowest word is above the highest; the count is one less until the loop adds it.
        let compare = if other == NoEntry { s_cmp(GT, 26, n(20)) } else { s_cmp(GT, 26, 27) };
        code.extend([compare, s_cbranch(SCC1, if other == Scalar || other == EndsBelow { 4 } else { 5 })]);
        code.push(sop2(S_ADD_U32, 26, 26, LESS_ONE));
        code.push(sop2(S_ADD_U32, 26, 26, n(if other == ByTwos { 2 } else { 1 })));
        match other {
            Scalar => code.extend([s_cmp(EQ, 26, 27), s_cbranch(SCC0, -3)]),
            EndsBelow => code.extend([s_cmp(LT, 26, 27), s_cbranch(SCC1, -3)]),
            // v_mov_b32 v5, s27; v_cmp_eq_u32 vcc, s26, v5
            _ => code.extend([vop1(V_MOV_B32, 5, 27), 0x7C00_0000 | 0xC2 << 17 | 5 << 9 | 26, s_cbranch(VCCZ, -4)]),
        }
    };
    walk(&mut code);
    if other == Twice {
        code.push(sop2(S_LSHR_B32, 26, 24, n(5)));
        walk(&mut code);
    }
    code
}

/// The IR of it, as the translation has it.
fn found(other: Other) -> Vec<Walk> {
    let code: Vec<u8> = program(other).into_iter().chain([0xBF81_0000]).flat_map(u32::to_le_bytes).collect();
    walks(&crate::ir::build(&code, false, 16).unwrap())
}

#[test]
fn the_walk_is_found_by_what_it_does() {
    for other in [Other::Nothing, Other::Scalar, Other::OfTwo] {
        let [walk] = &found(other)[..] else { panic!("{other:?}") };
        let more = if other == Other::OfTwo { 4 } else { 0 };
        let at = |word: usize| 4 * word + more;
        assert_eq!((walk.light, &walk.highest[..], &walk.lowest[..]), (Some((at(1), true)), &[at(2)][..], &[at(9)][..]), "{other:?}");
        assert_eq!((&walk.entry[..], walk.head), (&[at(10)][..], at(13)), "{other:?}");
        assert_eq!(walk.end, at(if other == Other::Scalar { 14 } else { 15 }), "{other:?}");
        assert_eq!(walk.again, [at(3)], "{other:?}: the bits of the last word");
        assert!(walk.fits());
    }
}

/// The highest word as stored, the bits of the last light in it, and the words the walk takes.
fn walked(dxil: &[u8], lowest: u32, highest: u32) -> (u32, u32, u32) {
    let stored = run(dxil, [lowest, highest, 0, 0]);
    let word = (highest >> 5).min(stored & 0xFF);
    (word, stored >> 8 & 31, (word + 1).saturating_sub(lowest >> 5))
}

#[test]
fn a_foreign_highest_light_ends_the_walk_at_the_last_word_of_a_cell_and_a_true_one_as_ever() {
    for other in [Other::Nothing, Other::Scalar, Other::OfTwo] {
        let code = program(other);
        let (held, title) = (translated(PROGRAM, &code), translated(PROGRAM ^ 1, &code));
        for highest in [0, 1, 31, 32, 200, 352, 382, LAST] {
            for lowest in [0, 33, LAST] {
                let input = [lowest, highest, 0, 0];
                assert_eq!(run(&held, input), run(&title, input), "{other:?}: {lowest} to {highest}");
            }
        }
        // 1.0, an index, a light just past the last, all ones.
        for highest in [1.0f32.to_bits(), 228_091, LAST + 1, u32::MAX] {
            let input = [0, highest, 0, 0];
            assert_ne!(run(&title, input), 31 << 8 | 11, "{other:?}: {highest:#x}, as it was");
            assert_eq!(run(&held, input), 31 << 8 | 11, "{other:?}: {highest:#x}");
            assert_eq!(walked(&held, 0, highest), (11, 31, 12));
            assert_eq!(walked(&held, 380, highest).2, 1);
            assert_eq!(walked(&held, 384, highest).2, 0, "the lowest is past the last: not begun");
        }
    }
}

#[test]
fn a_program_of_another_form_is_left_as_it_is() {
    use Other::*;
    for other in [Shift, EndsBelow, NoEntry, Begins, ByTwos, Lanes, Twice] {
        let code = program(other);
        assert!(translated(PROGRAM, &code) == translated(PROGRAM ^ 1, &code), "{other:?}: {:?}", found(other));
    }
    assert!(found(EndsBelow).is_empty() && found(ByTwos).is_empty());
    assert_eq!(found(Twice).iter().filter(|w| w.fits()).count(), 2, "which of two is not said");
}

#[test]
fn only_the_particles_trails_are_keyed_apart() {
    let key = |hash: u64| {
        let mut f = Feed(blake3::Hasher::new());
        (feed(hash, &mut f), f.0.finalize())
    };
    let nothing = blake3::Hasher::new().finalize();
    for hash in [PROGRAM ^ 1, 0x2561_af95_77c4_7289, 0xcabb_8759_9722_e59a] {
        assert_eq!(key(hash), (false, nothing), "{hash:016x}");
    }
    let (any, digest) = key(PROGRAM);
    assert!(any && digest != nothing);
}

/// For the PC, over the title's own program: whether the rule finds its places. Prints offsets and numbers.
/// `cargo test --locked --release -p jaxe-shader --lib light_words -- --ignored --nocapture`
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, a created-shaders.bin"]
fn what_is_found_in_the_title_s_program() {
    let data = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = data.strip_prefix(b"VICPSHD1").expect("a created-shaders.bin");
    let wanted = format!("{PROGRAM:016x}");
    while let Some((size, rest)) = records.split_first_chunk::<4>() {
        let (input, tail) = rest.split_at(u32::from_le_bytes(*size) as usize);
        records = tail;
        if blake3::hash(input).to_hex()[..16] != wanted {
            continue;
        }
        let container = crate::Container::parse(input).unwrap();
        let part = container.part(crate::FourCC::DXIL).unwrap();
        let hex = |of: &[usize]| of.iter().map(|o| format!("{o:#x}")).collect::<Vec<_>>().join(" ");
        for program in crate::native_programs(part.data).unwrap() {
            let p = crate::ir::build(&program.patched_code(), program.wave64, program.vgprs).unwrap();
            let all = walks(&p);
            let fit = all.iter().filter(|w| w.fits()).count();
            println!("{wanted}: fits {}, walks that end by equality with a word {}, of the form {fit}", if fit == 1 { "yes" } else { "NO" }, all.len());
            for w in &all {
                println!(
                    "  loop from {:#x}, ends at {:#x}: of the form {}; highest word at {}; lowest word at {}; entry at {}; \
                     highest light made at {}, a scalar: {}; read elsewhere: {} at {}",
                    w.head,
                    w.end,
                    if w.fits() { "yes" } else { "NO" },
                    hex(&w.highest),
                    hex(&w.lowest),
                    hex(&w.entry),
                    w.light.map_or("no instruction".to_owned(), |l| format!("{:#x}", l.0)),
                    w.light.is_some_and(|l| l.1),
                    if w.again.is_empty() { "no" } else { "yes" },
                    hex(&w.again),
                );
            }
        }
        // Whether the limit gets into the translation.
        crate::emit::set_host_amd(true);
        crate::emit::set_host_rdna(true);
        crate::emit::set_host_max_wave(64);
        HELD.set(0);
        let made = crate::emit::translate(input).map(|s| s.dxil.len());
        println!("  translated: {made:?} bytes, the limit put in {} times", HELD.get());
        return;
    }
    panic!("{wanted} is not in this cache");
}

thread_local! {
    /// How often a light's number was held, in this thread.
    pub(in crate::emit) static HELD: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
