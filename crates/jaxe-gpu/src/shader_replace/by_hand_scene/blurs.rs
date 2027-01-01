//! 3d002bca and f753697c: a blur along x and one along y that hold bright points back, and the same
//! worked out here, to say which way of rounding the title's programs have.
use super::*;

/// The pass along x, the pass along y.
pub const HASHES: [&str; 2] = ["3d002bca51069e01", "f753697c1c03772b"];

/// What the scenes turn on, each with its own number, so that a fault names its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kin {
    /// A lit picture with bright points and black ones.
    Lit,
    /// Light so small that its halves go in steps of 2^-24.
    Small,
    /// Nothing holds a bright point back.
    Plain,
    /// Black but for single points.
    Dark,
    /// A picture whose last groups are cut off.
    Cut,
    /// The size is another of the list than the first, and smaller than the picture.
    Other,
    /// More than 2,048 points to one side.
    Long,
    /// Light below nothing, which the picture's format holds.
    Below,
    /// Not-a-number, infinity and the largest half.
    Wild,
}

pub const KINS: [Kin; 9] = [
    Kin::Lit,
    Kin::Small,
    Kin::Plain,
    Kin::Dark,
    Kin::Cut,
    Kin::Other,
    Kin::Long,
    Kin::Below,
    Kin::Wild,
];

pub struct Blurred {
    pub scene: Scene,
    /// Of the picture, and of the part that is blurred.
    whole: [u32; 2],
    size: [u32; 2],
    light: Vec<[f32; 3]>,
    scale: [f32; 2],
    key: f32,
}

pub fn scene(seed: u64, kin: Kin) -> Blurred {
    let size = match kin {
        Kin::Cut => [61, 43],
        Kin::Long if seed % 2 == 0 => [2560, 13],
        Kin::Long => [13, 2560],
        _ => [96, 64],
    };
    sized(seed, kin, size)
}

/// A picture as large as the frame's, to take times with.
pub fn large(seed: u64, size: [u32; 2]) -> Blurred {
    sized(seed, Kin::Lit, size)
}

fn sized(seed: u64, kin: Kin, whole: [u32; 2]) -> Blurred {
    let mut dice = Dice::new(seed * 131 + kin as u64 + 11);
    let f = f32::to_bits;
    let size = if kin == Kin::Other {
        whole.map(|s| s - 9)
    } else {
        whole
    };
    // Brought to the eye's range for the weights and back.
    let scale = match kin {
        Kin::Small => [0.02, 0.75],
        _ => {
            let bright = dice.between(0.3, 4.0);
            [bright, 1.0 / bright]
        }
    };
    let held = kin != Kin::Plain;
    let key = if held { dice.between(0.2, 3.0) } else { 0.0 };
    let (mut light, mut texels) = (Vec::new(), Vec::new());
    for n in 0..whole[0] * whole[1] {
        let (x, y) = ((n % whole[0]) as f32, (n / whole[0]) as f32);
        let shine = [
            0.5 + 0.4 * (x * 0.21).sin(),
            0.4 + 0.3 * (y * 0.17).cos(),
            0.3 + 0.2 * ((x + y) * 0.11).sin(),
        ];
        let much = match kin {
            Kin::Small => 2f32.powf(-dice.between(4.0, 20.0)),
            Kin::Dark if !dice.one_in(60) => 0.0,
            _ if dice.one_in(50) => dice.between(20.0, 900.0),
            _ if dice.one_in(9) => 0.0,
            _ => dice.between(0.5, 1.5),
        };
        let point: [u16; 3] = std::array::from_fn(|c| {
            let way = if kin == Kin::Below && dice.one_in(3) {
                0x8000
            } else {
                0
            };
            match kin {
                // (One colour alone may be black.)
                _ if dice.one_in(25) => 0,
                Kin::Wild if dice.one_in(300) => {
                    dice.pick(&[0x7e00, 0x7c00, 0xfc00, 0x7bff, 0x8000, 0x0001])
                }
                _ => half(much * shine[c] * dice.between(0.9, 1.1)) | way,
            }
        });
        light.push(point.map(whole_of));
        texels.extend(point.iter().chain(&[0x3c00]).flat_map(|h| h.to_le_bytes()));
    }
    // Rows of eight numbers: the size in the one the constant names, others beside it.
    let number = dice.next() % 5;
    let mut sizes: Vec<u32> = (0..48).map(|_| 1 + dice.next() % 40).collect();
    sizes[number as usize * 8..][..2].copy_from_slice(&size);
    let mut rules: Vec<u32> = (0..32).map(|_| f(dice.unit())).collect();
    rules[14] = u32::from(held) * (1 + dice.next() % 9);
    let mut scene = Scene {
        views: vec![],
        groups: [size[0].div_ceil(8), size[1].div_ceil(8), 1],
        number,
    };
    let flat = |form, [w, h]: [u32; 2], data| Kind::Picture(Shape::Flat, form, [w, h, 1], data);
    // (The tone's texture holds another number where it must not be read.)
    let tone = if held { key } else { 7.5 };
    scene.list(0, 38, Kind::Raw(scale.map(f).to_vec()));
    scene.list(1, 0, Kind::Raw(sizes));
    scene.list(1, 3, Kind::Constants(rules));
    scene.list(0, 159, flat(Form::R32Float, [1, 1], bytes(&[f(tone)])));
    scene.list(1, 1, flat(Form::Rgba16Float, whole, texels));
    scene.list(1, 2, Kind::WrittenPicture(Form::Rgba32Float, whole));
    Blurred {
        scene,
        whole,
        size,
        light,
        scale,
        key,
    }
}

/// The float a half stands for.
fn whole_of(half: u16) -> f32 {
    let (power, digits) = (i32::from(half >> 10 & 31), f32::from(half & 0x3ff));
    let size = match power {
        0 => digits * 2f32.powi(-24),
        31 if digits == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1024.0 + digits) * 2f32.powi(power - 25),
    };
    if half & 0x8000 != 0 { -size } else { size }
}

/// Where a program rounds its sums to halves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sums {
    /// Before the first and the fourth pair of neighbours.
    Twice,
    /// Every one, as a card with sums of halves does.
    Each,
    Never,
}

/// How a float becomes a half: to the nearest, or cut off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Round {
    Nearest,
    Cut,
}

/// The ways a program of this kind may have been made, the one of ours first.
pub const WAYS: [(Sums, Round, Round); 9] = [
    (Sums::Twice, Round::Nearest, Round::Nearest),
    (Sums::Twice, Round::Cut, Round::Nearest),
    (Sums::Twice, Round::Nearest, Round::Cut),
    (Sums::Twice, Round::Cut, Round::Cut),
    (Sums::Each, Round::Nearest, Round::Nearest),
    (Sums::Each, Round::Cut, Round::Nearest),
    (Sums::Each, Round::Nearest, Round::Cut),
    (Sums::Each, Round::Cut, Round::Cut),
    (Sums::Never, Round::Nearest, Round::Nearest),
];

/// `x` as the half next to it, as a float again.
pub fn rounded(x: f32, how: Round) -> f32 {
    let size = f64::from(x.abs());
    let power = ((x.to_bits() >> 23 & 255) as i32 - 127).max(-14);
    let steps = size / 2f64.powi(power - 10);
    let steps = match how {
        _ if !x.is_finite() => return x,
        Round::Nearest => steps.round_ties_even(),
        Round::Cut => steps.trunc(),
    };
    let near = steps * 2f64.powi(power - 10);
    let near = match how {
        Round::Nearest if near >= 65_536.0 => f64::INFINITY,
        Round::Cut => near.min(65_504.0),
        _ => near,
    };
    (near as f32).copysign(x)
}

const SHARES: [u32; 7] = [
    0x3e3a_e000,
    0x3e28_6000,
    0x3df6_0000,
    0x3d91_c000,
    0x3d0c_2000,
    0x3c5a_8000,
    0x3b8a_4000,
];

impl Blurred {
    /// What is written along x (`way` 0) or y, by sums and products as a card with fused ones makes
    /// them, four numbers for a point of the blurred part.
    pub fn worked(&self, way: usize, (sums, texel, total): (Sums, Round, Round)) -> Vec<f32> {
        let weigh = |light: &[f32; 3]| -> [f32; 4] {
            let light = light.map(|c| self.scale[0] * c);
            let [r, g, b] = [0x3e59_999a, 0x3f37_2474, 0x3d93_a92a].map(f32::from_bits);
            let luma = b.mul_add(light[2], r.mul_add(light[0], g * light[1]));
            let weight = 1.0 / luma.mul_add(self.key, 1.0);
            let part = |c: f32| {
                let p = if c == 0.0 || weight == 0.0 {
                    0.0
                } else {
                    c * weight
                };
                rounded(p * self.scale[1], texel)
            };
            let lit = light.iter().any(|&c| c < 0.0 || c > 0.0);
            let weight = if lit { rounded(weight, texel) } else { 0.0 };
            [part(light[0]), part(light[1]), part(light[2]), weight]
        };
        let points: Vec<[f32; 4]> = self.light.iter().map(weigh).collect();
        let shares = SHARES.map(f32::from_bits);
        let mut out = Vec::new();
        for y in 0..self.size[1] as i32 {
            for x in 0..self.size[0] as i32 {
                let at = |n: i32| {
                    let step = if way == 0 { [n, 0] } else { [0, n] };
                    let x = (x + step[0]).clamp(0, self.size[0] as i32 - 1) as usize;
                    let y = (y + step[1]).clamp(0, self.size[1] as i32 - 1) as usize;
                    points[y * self.whole[0] as usize + x]
                };
                let mut sum = at(0).map(|v| shares[0] * v);
                if sums == Sums::Each {
                    sum = sum.map(|v| rounded(v, total));
                }
                for n in 1..7 {
                    if sums == Sums::Twice && (n == 1 || n == 4) {
                        sum = sum.map(|v| rounded(v, total));
                    }
                    for side in [n, -n] {
                        let cell = at(side);
                        sum = std::array::from_fn(|c| {
                            let v = shares[n as usize].mul_add(cell[c], sum[c]);
                            if sums == Sums::Each {
                                rounded(v, total)
                            } else {
                                v
                            }
                        });
                    }
                }
                let whole = 1.0 / sum[3].max(f32::from_bits(0x38d1_c000));
                let point = [sum[0] * whole, sum[1] * whole, sum[2] * whole];
                out.extend(point.into_iter().chain([1.0]));
            }
        }
        out
    }

    /// The blurred part of what was written.
    pub fn part(&self, out: &[u8]) -> Vec<f32> {
        out.chunks(self.whole[0] as usize * 16)
            .take(self.size[1] as usize)
            .flat_map(|row| row[..self.size[0] as usize * 16].chunks(4))
            .map(|v| f32::from_le_bytes(v.try_into().unwrap()))
            .collect()
    }

    /// How far two results are apart: in steps of a half, in the last bit of a whole float (only
    /// whether), and in what lies outside the blurred part.
    pub fn apart(&self, a: &[u8], b: &[u8]) -> Vec<(&'static str, Apart)> {
        let [mut light, mut bits, mut outside] = [0; 3].map(|_| Apart::default());
        for (&a, &b) in self.part(a).iter().zip(&self.part(b)) {
            light.add(step(a), step(b));
            bits.add(0, i64::from(a != b && !(a.is_nan() && b.is_nan())));
        }
        let line = self.whole[0] as usize * 16;
        for (y, (a, b)) in a.chunks(line).zip(b.chunks(line)).enumerate() {
            let from = if y < self.size[1] as usize {
                self.size[0] as usize * 16
            } else {
                0
            };
            outside.whole(&a[from..], &b[from..]);
        }
        vec![
            ("light", light),
            ("last bits of whole floats", bits),
            ("outside", outside),
        ]
    }
}

/// The place of the half next to `x` on the line of all halves. What is no number lies beyond it.
pub fn step(x: f32) -> i64 {
    let near = rounded(x.abs(), Round::Nearest);
    let place = match near {
        s if s.is_nan() => 0xffff,
        s if s.is_infinite() => 0x7c00,
        s if s < 2f32.powi(-14) => (s * 2f32.powi(24)) as i64,
        s => i64::from((s.to_bits() >> 13) - 0x1_c000),
    };
    if x < 0.0 { -place } else { place }
}
