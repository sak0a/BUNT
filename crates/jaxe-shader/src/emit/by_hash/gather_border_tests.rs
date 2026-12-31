//! `image_gather4_l` and `image_gather4_l_o` through an immediate sampler, translated and run:
//! over the middle of a level, across each of its edges and past them, and past the last level.
use super::whole_places_tests::{Texture, run_with};
use super::*;
use crate::emit::lower::int_image_load_tests::emit_image_load_cs;
use crate::native::TEST_GATHER_BORDER;

const SIDE: u32 = 8;
const LEVELS: u32 = 3;
/// `SQ_TEX_CLAMP_LAST_TEXEL` and `SQ_TEX_CLAMP_BORDER`.
const CLAMP: u32 = 2;
const BORDER: u32 = 6;

/// Never 0, and which texel it is.
fn texel(mip: u32, x: u32, y: u32) -> f32 {
    (1 + x + 100 * y + 10_000 * mip) as f32
}
const TEXTURE: Texture = Texture { side: SIDE, wide: 1, levels: LEVELS, texel };

#[derive(Clone, Copy, Debug)]
struct Sampler {
    address: [u32; 2],
    /// 0 transparent black, 1 opaque black, 2 opaque white.
    border: u32,
    /// Whether it chooses among levels.
    levels: bool,
}

/// A program that gathers red at (v1, v2) and level v3, all floats, and stores texel `k`.
fn gather(s: Sampler, offset: Option<[i32; 2]>, k: usize) -> Vec<u32> {
    let mut body = Vec::new();
    let words = [
        s.address[0] | s.address[1] << 3 | CLAMP << 6,
        12 << 20, // levels 0 to 12
        1 << 20 | 1 << 22 | u32::from(s.levels) << 26,
        s.border << 30,
    ];
    for (n, word) in words.into_iter().enumerate() {
        body.extend([0xbe80_0000 | (24 + n as u32) << 16 | 0x03 << 8 | 255, word]); // s_mov_b32
    }
    let mov = |to: u32, from: u32| 0x7e00_0000 | to << 17 | 1 << 9 | from;
    let (op, first) = match offset {
        None => (0x44, 1),
        Some([x, y]) => {
            // v4 the offset, v5 to v7 the coordinates and the level
            body.extend([mov(4, 255), x as u32 & 0x3f | (y as u32 & 0x3f) << 8]);
            body.extend((1..=3).map(|n| mov(4 + n, 256 + n)));
            (0x54, 4)
        }
    };
    body.extend([
        0x3c << 26 | op << 18 | 1 << 8 | 1 << 3,
        first | 4 << 8 | 4 << 16 | 6 << 21, // v4 to v7, the texture in s16, the sampler in s24
        mov(0, 256 + 4 + k as u32),
    ]);
    body
}

/// What the console takes at texel (x, y) of a level.
fn wanted(s: Sampler, mip: u32, x: i32, y: i32) -> f32 {
    let side = (SIDE >> mip) as i32;
    let past = |k: usize, at: i32| s.address[k] == BORDER && !(0..side).contains(&at);
    if past(0, x) || past(1, y) {
        return if s.border == 2 { 1.0 } else { 0.0 };
    }
    texel(mip, x.clamp(0, side - 1) as u32, y.clamp(0, side - 1) as u32)
}

/// Runs every case with the switch `on`; (texels, those not as the console's, of these the ones
/// that lie inside the level).
fn run_all(on: bool) -> (u32, u32, u32) {
    let sampler = |x, y, border| Sampler { address: [x, y], border, levels: true };
    let samplers = [
        sampler(BORDER, BORDER, 0),
        sampler(BORDER, CLAMP, 2),
        sampler(CLAMP, BORDER, 1),
        sampler(CLAMP, CLAMP, 2),
    ];
    let (mut texels, mut wrong, mut inside) = (0, 0, 0);
    TEST_GATHER_BORDER.set(Some(on));
    for s in samplers {
        for offset in [None, Some([2, -1])] {
            // The console's order: (u0, v1), (u1, v1), (u1, v0), (u0, v0).
            for (k, (dx, dy)) in [(-1, 0), (0, 0), (0, -1), (-1, -1)].into_iter().enumerate() {
                let dxil = emit_image_load_cs(&gather(s, offset, k));
                for (lod, mip) in [(0.0f32, 0u32), (1.0, 1), (9.0, 2), (30.0, 2)] {
                    let side = (SIDE >> mip) as f32;
                    // The corner the gather stands on, in texels of the level.
                    for (x, y) in [-3, 0, 1, 7, 8, 11].iter().flat_map(|&x| [-2, 0, 5, 8].map(|y| (x, y))) {
                        let at = [x as f32 / side, y as f32 / side, lod, 0.0].map(f32::to_bits);
                        let got = f32::from_bits(run_with(&dxil, at, Some(TEXTURE)));
                        let [ox, oy] = offset.unwrap_or([0; 2]);
                        let (x, y) = (x + dx + ox, y + dy + oy);
                        texels += 1;
                        if got != wanted(s, mip, x, y) {
                            assert!(!on, "{s:?} {offset:?} ({x}, {y}) of {lod}: {got}");
                            wrong += 1;
                            let level = 0..SIDE as i32 >> mip;
                            inside += u32::from(level.contains(&x) && level.contains(&y) && lod < 3.0);
                        }
                    }
                }
            }
        }
    }
    TEST_GATHER_BORDER.set(None);
    (texels, wrong, inside)
}

#[test]
fn a_gather_at_a_level_takes_the_border_past_its_edges() {
    let (texels, wrong, _) = run_all(true);
    assert_eq!((texels, wrong), (4 * 2 * 4 * 4 * 24, 0));
    // As before the change: wrong past an edge or the last level, right inside.
    let (_, wrong, inside) = run_all(false);
    assert!(wrong > 0 && inside == 0, "{wrong} {inside}");
}

#[test]
fn a_sampler_that_chooses_no_level_leaves_the_named_one() {
    let s = Sampler { address: [BORDER; 2], border: 0, levels: false };
    TEST_GATHER_BORDER.set(Some(true));
    let dxil = emit_image_load_cs(&gather(s, None, 1));
    TEST_GATHER_BORDER.set(None);
    let at = [0.5f32, 0.5, 1.0, 0.0].map(f32::to_bits);
    assert_eq!(f32::from_bits(run_with(&dxil, at, Some(TEXTURE))), texel(1, 2, 2));
}

#[test]
fn only_programs_that_gather_at_a_level_are_keyed_apart() {
    let bytes = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let s = Sampler { address: [BORDER; 2], border: 0, levels: true };
    assert!(gathers_at_a_level(&bytes(&gather(s, None, 0))));
    assert!(gathers_at_a_level(&bytes(&gather(s, Some([2, 0]), 0))));
    // image_sample, image_gather4_lz, a buffer load, nothing
    for word in [0xf080_0f08, 0xf11c_0108, 0xe030_0000, 0xbf80_0000] {
        assert!(!gathers_at_a_level(&bytes(&[word, 0])), "{word:08x}");
    }
}
