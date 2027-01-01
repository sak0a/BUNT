//! 71883e40: the reflections of a picture over time.
use super::*;

pub const HASH: &str = "71883e40620a567a";

/// What the scenes turn on, each with its own number, so that a fault names its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kin {
    /// Reflections at half the screen's size, with an image before.
    Half,
    /// At its full size.
    Full,
    /// No reflection found anything: no neighbour counts.
    Dark,
    /// The first image: nothing before it.
    First,
    /// Single points of one light, the same before: no spread and no change.
    Single,
    /// Not-a-number and infinity in every picture.
    Wild,
    /// A picture whose last groups are cut off.
    Cut,
    /// A picture of more than 2,048 points to one side, where a half holds every second number only.
    Long,
}

pub const KINS: [Kin; 8] = [
    Kin::Half,
    Kin::Full,
    Kin::Dark,
    Kin::First,
    Kin::Single,
    Kin::Wild,
    Kin::Cut,
    Kin::Long,
];

pub struct Mirrored {
    pub scene: Scene,
    pub size: [u32; 2],
    /// The light goes out as three numbers with one power.
    shared: bool,
}

pub fn scene(seed: u64, kin: Kin) -> Mirrored {
    let size = match kin {
        Kin::Cut => [124, 90],
        Kin::Long if seed / 2 % 2 == 0 => [2304, 32],
        Kin::Long => [32, 2304],
        _ => [128, 96],
    };
    sized(seed, kin, size)
}

/// A picture as large as one of a frame, to take times with.
pub fn large(seed: u64) -> Mirrored {
    sized(seed, Kin::Half, [1920, 1088])
}

fn sized(seed: u64, kin: Kin, size: [u32; 2]) -> Mirrored {
    let mut dice = Dice::new(seed * 89 + kin as u64 + 7);
    let f = f32::to_bits;
    let shared = seed % 2 == 0;
    let ratio = if kin == Kin::Full || seed % 5 == 4 && kin != Kin::Half {
        1
    } else {
        2
    };
    let small = size.map(|s| s / ratio);
    let (far, side) = stage(size);
    let count = far.len();
    let wild = |dice: &mut Dice, often: u32, x: f32| match kin {
        Kin::Wild if dice.one_in(often) => {
            f32::from_bits(dice.pick(&[0x7fc0_0000, 0x7f80_0000, 0xff80_0000]))
        }
        _ => x,
    };
    // As halves, which keep what is no number.
    let halves = |x: f32| match x {
        x if x.is_nan() => 0x7e00,
        x if x.is_infinite() => 0x7c00 | if x < 0.0 { 0x8000 } else { 0 },
        x => half(x),
    };
    let four = |out: &mut Vec<u8>, texel: [f32; 4]| {
        out.extend(texel.iter().flat_map(|&x| halves(x).to_le_bytes()))
    };
    // The eye was a little elsewhere.
    let moved: V = [0.05, -0.08, 0.02];
    let gains = [1.5, 0.7];
    let was = if kin == Kin::Single { gains[0] } else { 1.2 };
    let one = [0.4, 0.25, 0.3];
    let glow = |x: u32, y: u32| -> V {
        let (x, y) = (x as f32 * 0.09, y as f32 * 0.13);
        [
            0.5 + 0.4 * x.sin(),
            0.4 + 0.3 * y.cos(),
            0.3 + 0.2 * (x + y).sin(),
        ]
    };
    let (mut depth, mut normal, mut flags, mut class, mut moves) =
        (vec![], vec![], vec![], vec![], vec![]);
    let (mut colour, mut past_depth, mut past_normal, mut past_note, mut past_colour) =
        (vec![], vec![], vec![], vec![], vec![]);
    let across = size[0].div_ceil(4);
    let patches: Vec<[u32; 3]> = (0..across * size[1].div_ceil(4))
        .map(|_| [0; 3].map(|_| dice.next()))
        .collect();
    for y in 0..size[1] {
        for x in 0..size[0] {
            let i = (y * size[0] + x) as usize;
            let patch = patches[(y / 4 * across + x / 4) as usize];
            let near = dice.one_in(3);
            let bend = |dice: &mut Dice, much: f32| {
                let [a, b, c] = [0; 3].map(|_| much * (dice.unit() - 0.5));
                unit(add(side[i], [a, b, c]))
            };
            let d = 1.0 - NEAR / far[i];
            depth.push(f(wild(&mut dice, 60, d)));
            let rough = patch[0] as u8;
            let n = packed(bend(&mut dice, 0.02));
            normal.extend([n[0], n[1], n[2], rough]);
            // (Bit 2 is a surface that is not of this program, 0 no surface.)
            let flag = match patch[1] % 12 {
                0 => 0,
                1 => 4 | dice.next() as u8,
                _ => (dice.next() as u8 | 1) & !4,
            };
            flags.extend([
                0,
                if kin != Kin::Single && dice.one_in(30) {
                    0
                } else {
                    flag
                },
            ]);
            class.extend([0, patch[2] as u8]);
            let step = [0; 2].map(|_| {
                let by = 3.0 * dice.unit() - 1.5;
                wild(&mut dice, 60, by)
            });
            moves.extend(step.iter().flat_map(|&x| halves(x).to_le_bytes()));
            let shine = glow(x, y);
            let mut texel = match kin {
                Kin::Dark => [0.0; 3],
                Kin::Single if x % 8 < 2 && y % 8 < 2 => one,
                Kin::Single => [0.0; 3],
                _ if dice.one_in(40) => times(40.0, shine),
                _ if dice.one_in(6) => [0.0; 3],
                _ => times(dice.between(0.6, 1.4), shine),
            };
            texel[dice.next() as usize % 3] = wild(&mut dice, 40, texel[0]);
            four(&mut colour, [texel[0], texel[1], texel[2], 0.0]);
            // The image before: much the same, here and there something else.
            let first = kin == Kin::First;
            let gone = dice.one_in(12);
            let z = far[i]
                * if gone {
                    1.6
                } else {
                    dice.between(0.985, 1.015)
                };
            let z = wild(&mut dice, 60, if z.is_finite() { z } else { 1.0e6 });
            past_depth.push(f(if first {
                0.0
            } else if dice.one_in(9) {
                -z
            } else {
                z
            }));
            let n = packed(bend(&mut dice, if near { 0.02 } else { 0.35 }));
            let same = rough.saturating_add((dice.next() % 14) as u8);
            past_normal.extend(if first {
                [0; 4]
            } else {
                [n[0], n[1], n[2], if dice.one_in(4) { !same } else { same }]
            });
            let kind = if dice.one_in(15) {
                dice.next()
            } else {
                patch[2]
            } & 7;
            past_note.push(if first {
                0
            } else {
                dice.next() & 0x1fff | kind << 13
            });
            let mut texel = match kin {
                Kin::First => [0.0; 3],
                Kin::Single => one,
                _ if dice.one_in(20) => [0.0; 3],
                _ => times(dice.between(0.5, 2.0), shine),
            };
            texel[dice.next() as usize % 3] = wild(&mut dice, 40, texel[1]);
            four(&mut past_colour, [texel[0], texel[1], texel[2], 0.0]);
        }
    }
    let (mut cells, mut hits) = (vec![], vec![]);
    for _ in 0..small[0] * small[1] {
        // Which point of its four a reflection was traced from, or all.
        cells.push(match dice.next() % 4 {
            0 => u32::MAX,
            _ if ratio == 1 => 0,
            _ => (dice.next() & 3) << 24 | dice.next() & 0xffff,
        });
        let dist = match dice.next() % 8 {
            0 => 10_000.0,
            1 => 0.0,
            _ => dice.between(0.2, 25.0),
        };
        let dist = if dice.one_in(2) { -dist } else { dist };
        let slip = if dice.one_in(4) { 0.15 } else { 0.0 };
        let step = [0; 3].map(|_| {
            let by = slip * (dice.unit() - 0.5);
            wild(&mut dice, 60, by)
        });
        // (Without end is no distance here: nothing found is 10,000.)
        let dist = if kin == Kin::Wild && dice.one_in(60) {
            f32::NAN
        } else {
            dist
        };
        four(&mut hits, [dist, step[0], step[1], step[2]]);
    }
    // The tiles of 16 x 16 points that have reflections, in no order.
    let mut tiles: Vec<u32> = (0..size[1].div_ceil(16))
        .flat_map(|y| (0..size[0].div_ceil(16)).map(move |x| x * 16 | y * 16 << 16))
        .filter(|_| !dice.one_in(10))
        .collect();
    for n in (1..tiles.len()).rev() {
        tiles.swap(n, dice.next() as usize % (n + 1));
    }

    let mut pass = vec![0u32; 50 * 4];
    let mut set = |byte: usize, values: &[f32]| {
        for (n, v) in values.iter().enumerate() {
            pass[byte / 4 + n] = f(*v);
        }
    };
    let [whole, less] = [size, small].map(|s| s.map(|s| s as f32));
    set(0x0, &less);
    set(0x30, &[whole[0], whole[1], 1.0 / whole[0], 1.0 / whole[1]]);
    set(0x88, &[1.0, 2.5]);
    set(0x90, &[0.6]);
    set(0x194, &[0.1]);
    set(0x1b0, &[1.1, 0.0, 0.0]);
    set(0x1c0, &[0.0, 0.0, 1.0]);
    set(0x1d0, &[0.0, 0.8, 0.0]);
    set(0x1e0, &moved);
    set(0x284, &[0.2]);
    set(0x304, &[0.01]);
    for (byte, word) in [
        (0x80, dice.pick(&[7, 31, 64, 1])),
        (0xa0, u32::from(!dice.one_in(3))),
        (0x200, dice.next()),
        (0x204, dice.next()),
        (0x274, u32::from(kin != Kin::First)),
        (0x288, u32::from(!dice.one_in(3))),
        (0x2a0, u32::from(shared)),
    ] {
        pass[byte / 4] = word;
    }
    // To where a point was on the screen before.
    let mut past = vec![0u32; 30 * 4];
    let mut row =
        |byte: usize, v: [f32; 4]| past[byte / 4..byte / 4 + 4].copy_from_slice(&v.map(f));
    row(0xa0, [0.1, 1.0, 0.0, 0.0]);
    row(0x1a0, [1.0 / 1.1, 0.0, 0.0, 0.0]);
    row(0x1b0, [0.0, 0.0, 0.0, 1.0]);
    row(0x1c0, [0.0, 1.0 / 0.8, 0.0, 0.0]);
    row(0x1d0, [moved[0] / 1.1, moved[2] / 0.8, 0.0, moved[1]]);
    let mut eye = vec![0u32; 24];
    eye[2..13].copy_from_slice(&[NEAR, 0.0, 1.1, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.8, 0.0].map(f));
    eye[19..21].copy_from_slice(&[1.0 / whole[0], 1.0 / whole[1]].map(f));

    let mut scene = Scene {
        views: vec![],
        groups: [tiles.len() as u32 * 4, 1, 1],
        number: 0,
    };
    let flat = |form, [w, h]: [u32; 2], data| Kind::Picture(Shape::Flat, form, [w, h, 1], data);
    scene.list(0, 22, Kind::Raw(gains.map(f).to_vec()));
    scene.list(1, 1, Kind::Raw(eye));
    scene.list(0, 34, Kind::Raw(vec![f(was)]));
    scene.list(0, 129, Kind::Constants(pass));
    scene.list(1, 19, Kind::Constants(past));
    scene.list(1, 13, flat(Form::Rgba16Float, size, colour));
    scene.list(0, 94, flat(Form::R32Float, size, bytes(&depth)));
    scene.list(1, 6, flat(Form::R32Uint, small, bytes(&cells)));
    scene.list(1, 9, flat(Form::R32Float, size, bytes(&past_depth)));
    scene.list(1, 10, flat(Form::Rgba8, size, past_normal));
    scene.list(1, 7, flat(Form::Rg8Uint, size, flags));
    scene.list(0, 66, flat(Form::Rg16Float, size, moves));
    scene.list(0, 86, flat(Form::R32Float, [1, 1], bytes(&[f(1.3)])));
    scene.list(1, 0, Kind::Typed(Form::R32Uint, bytes(&tiles)));
    scene.list(1, 2, flat(Form::Rgba16Float, small, hits));
    scene.list(0, 56, flat(Form::Rg8Uint, size, class));
    scene.list(1, 5, flat(Form::R32Uint, size, bytes(&past_note)));
    scene.list(1, 8, flat(Form::Rgba16Float, size, past_colour));
    scene.list(1, 11, flat(Form::Rgba8, size, normal));
    scene.list(
        1,
        14,
        Kind::WrittenRaw {
            old: vec![0; 4],
            typed: false,
        },
    );
    scene.list(
        1,
        15,
        Kind::WrittenRaw {
            old: vec![u32::MAX; count / 64 + 256],
            typed: true,
        },
    );
    scene.list(1, 17, Kind::WrittenPicture(Form::R32Uint, size));
    scene.list(1, 18, Kind::WrittenPicture(Form::R32Uint, size));
    scene.list(1, 16, Kind::WrittenPicture(Form::Rgba16Float, size));
    Mirrored {
        scene,
        size,
        shared,
    }
}

impl Mirrored {
    /// How far two results are apart, by what they are of. The outputs in the order of their views:
    /// the count and the list of groups for the filter, notes, light packed and plain.
    pub fn apart(&self, a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<(&'static str, Apart)> {
        let words = |b: &[u8]| -> Vec<u32> {
            b.chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let [
            mut spread,
            mut images,
            mut kinds,
            mut lists,
            mut light,
            mut other,
        ] = [0; 6].map(|_| Apart::default());
        for (a, b) in words(&a[2]).into_iter().zip(words(&b[2])) {
            // (A point left alone is one in both.)
            if [a, b] == [0x1111_1111; 2] {
                continue;
            }
            spread.add((a & 127).into(), (b & 127).into());
            images.add((a >> 10 & 7).into(), (b >> 10 & 7).into());
            kinds.add(0, if a >> 13 == b >> 13 { 0 } else { 2 });
        }
        // The list of the groups has the order in which they ended.
        let sorted = |of: &[Vec<u8>]| {
            let mut list = words(&of[1]);
            list.truncate(words(&of[0])[0] as usize);
            list.sort_unstable();
            list
        };
        let (one, two) = (sorted(a), sorted(b));
        lists.add(one.len() as i64, two.len() as i64);
        lists.add(
            0,
            2 * one.iter().zip(&two).filter(|(a, b)| a != b).count() as i64,
        );
        light.shared(&a[3], &b[3]);
        other.halves(&a[4], &b[4]);
        if !self.shared {
            std::mem::swap(&mut light, &mut other);
        }
        vec![
            ("light", light),
            ("spread", spread),
            ("images counted", images),
            ("kinds and points left alone", kinds),
            ("groups for the filter", lists),
            ("the picture not written", other),
        ]
    }

    /// Points written, those that took up the image before, and groups for the filter.
    pub fn found(&self, out: &[Vec<u8>]) -> [usize; 3] {
        let notes: Vec<u32> = out[2]
            .chunks(4)
            .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
            .collect();
        let written = notes.iter().filter(|&&n| n != 0x1111_1111);
        let taken = written.clone().filter(|&&n| n >> 10 & 7 != 1).count();
        [
            written.count(),
            taken,
            u32::from_le_bytes(out[0][..4].try_into().unwrap()) as usize,
        ]
    }
}
