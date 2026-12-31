//! `JAXE_FOCUSED_FLARES`: a streak's sample is weighted by where in the picture it was read, translated and run.
use super::whole_places_tests::{Texture, run_with};
use super::*;
use crate::emit::lower::int_image_load_tests::emit_image_load_cs;
use crate::emit::optics;

const SIDE: u32 = 1000;
const LAMP: f32 = 16.0;
/// As bright everywhere, so that what comes back is the weight.
const FLAT: Texture = Texture { side: SIDE, wide: 1, levels: 1, texel: |_, _, _| LAMP };

const FOCUSED: Lowering = Lowering {
    optics: optics::Rule { focus: true, ..optics::Rule::NATIVE },
    alike: false,
    halves: false,
    batch: false,
    counted: false,
    chosen_samplers: false,
    own_barriers: None,
    ordered_views: false,
    exchanged_adds: false,
    bounded_scalar_reads: false,
    cube_array: None,
    shared_texture_sizes: false,
    uint_buffer: None,
};

/// A program that samples a level at (v1, v2), level v3, and stores channel `k`.
fn sampler(k: u32) -> Vec<u32> {
    let mut body = Vec::new();
    // Clamped at the edges, linear, levels 0 to 12.
    for (n, word) in [2 | 2 << 3 | 2 << 6, 12 << 20, 1 << 20 | 1 << 22 | 1 << 26, 0].into_iter().enumerate() {
        body.extend([0xbe80_0000 | (24 + n as u32) << 16 | 0x03 << 8 | 255, word]); // s_mov_b32
    }
    body.extend([
        0x3c << 26 | 0x24 << 18 | 0xf << 8 | 1 << 3, // image_sample_l
        1 | 4 << 8 | 4 << 16 | 6 << 21,              // v4 to v7, the texture in s16, the sampler in s24
        0x7e00_0000 | 1 << 9 | (256 + 4 + k),        // v_mov_b32 v0
    ]);
    body
}

fn sampled(l: Lowering, texture: Texture, k: u32, u: f32, v: f32) -> f32 {
    let _lowering = enter_lowering(l);
    let dxil = emit_image_load_cs(&sampler(k));
    f32::from_bits(run_with(&dxil, [u, v, 0.0, 0.0].map(f32::to_bits), Some(texture)))
}

/// What is left of a source this far from the middle, in heights of the picture.
fn weight(far: f32) -> f32 {
    let (inner, outer) = (0.045f32 * 0.045, 0.18f32 * 0.18);
    let t = ((outer - far * far) / (outer - inner)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[test]
fn a_streak_fades_with_its_source_and_not_with_the_pixel_it_reaches() {
    for wide in [1, 2] {
        let texture = Texture { wide, ..FLAT };
        for (u, v) in [(0.5, 0.5), (0.52, 0.5), (0.5, 0.6), (0.58, 0.44), (0.5, 0.679), (0.5, 0.69), (0.95, 0.1)] {
            let far = f32::hypot((u - 0.5) * wide as f32, v - 0.5);
            for k in 0..3 {
                let got = sampled(FOCUSED, texture, k, u, v);
                assert!((got - LAMP * weight(far)).abs() < 1e-3, "{wide} ({u}, {v}) {k}: {got}");
                assert_eq!(sampled(Lowering::default(), texture, k, u, v), LAMP);
            }
            // What is no colour stays.
            assert_eq!(sampled(FOCUSED, texture, 3, u, v), LAMP);
        }
    }
    assert_eq!((weight(0.0), weight(0.044), weight(0.181)), (1.0, 1.0, 0.0));
}

/// A shader made with one look is not served for the other, and Native has the key it had before.
#[test]
fn the_look_keys_the_streaks_apart_and_leaves_the_rest() {
    let digest = |l: Lowering| {
        let mut f = Feed(blake3::Hasher::new());
        feed_lowering(&mut f, l).then(|| f.0.finalize())
    };
    assert_eq!(digest(Lowering::default()), None);
    let soft = Lowering { optics: optics::Rule { gain: Some(65), ..optics::Rule::NATIVE }, ..Lowering::default() };
    let focused = Lowering { optics: optics::Rule { focus: true, ..soft.optics }, ..soft };
    assert_ne!(digest(focused), digest(soft));
    // Soft as it was before there was another look.
    let mut was = Feed(blake3::Hasher::new());
    was.u64(4);
    for on in [false; 5] {
        was.bool(on);
    }
    was.u64(0);
    was.bool(false);
    was.bool(false);
    was.u64(10);
    was.u8(65);
    was.bool(false);
    was.bool(false);
    assert_eq!(digest(soft), Some(was.0.finalize()));
}
