//! What a made-up scene hands a program written by hand, in no terms of the host's: views by their
//! table and entry with the bytes in them. For the tests on a card.

#[path = "by_hand_scene/blurs.rs"]
pub mod blurs;
#[path = "by_hand_scene/hits.rs"]
pub mod hits;
#[path = "by_hand_scene/lamps.rs"]
pub mod lamps;
#[path = "by_hand_scene/reflections.rs"]
pub mod reflections;

/// A row of numbers that look like chance and are the same in every run.
pub struct Dice(pub u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }
    pub fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16_777_216.0
    }
    pub fn one_in(&mut self, n: u32) -> bool {
        self.next().is_multiple_of(n)
    }
    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }
    pub fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.next() as usize % of.len()]
    }
}

/// The halves of a float below 65,504, rounded down.
pub fn half(x: f32) -> u16 {
    let bits = x.to_bits();
    let (sign, power, digits) = (
        bits >> 16 & 0x8000,
        (bits >> 23 & 255) as i32 - 112,
        bits >> 13 & 0x3ff,
    );
    (sign
        | if power > 0 {
            (power as u32) << 10 | digits
        } else {
            0
        }) as u16
}

pub type V = [f32; 3];
pub fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn times(k: f32, a: V) -> V {
    [k * a[0], k * a[1], k * a[2]]
}
pub fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn unit(a: V) -> V {
    times(1.0 / dot(a, a).sqrt(), a)
}

/// A direction folded onto a square, each side 0 to 1.
pub fn folded(n: V) -> [f32; 2] {
    let k = 1.0 / (n[0].abs() + n[1].abs() + n[2].abs());
    let (x, y) = (n[0] * k, n[1] * k);
    let (x, y) = if n[2] < 0.0 {
        (
            (1.0 - y.abs()) * if x < 0.0 { -1.0 } else { 1.0 },
            (1.0 - x.abs()) * if y < 0.0 { -1.0 } else { 1.0 },
        )
    } else {
        (x, y)
    };
    [0.5 * x + 0.5, 0.5 * y + 0.5]
}

/// The same in 12 bits a side, as three bytes.
pub fn packed(n: V) -> [u8; 3] {
    let [x, y] = folded(n).map(|c| (c * 4095.0 + 0.5) as u32);
    let bits = x | y << 12;
    [bits as u8, (bits >> 8) as u8, (bits >> 16) as u8]
}

/// A sight's length is NEAR / (1 - depth): 1 is without end.
pub const NEAR: f32 = 0.1;

/// The way through a point of a picture of `size`, for an eye that looks along y.
pub fn ray(size: [u32; 2], x: u32, y: u32) -> V {
    let at = [
        (x as f32 + 0.5) * 2.0 / size[0] as f32 - 1.0,
        1.0 - (y as f32 + 0.5) * 2.0 / size[1] as f32,
    ];
    [1.1 * at[0], 1.0, 0.8 * at[1]]
}

/// How far each point sees and the side of what is there: a floor 1.6 below, a wall at 14, blocks,
/// and sky above the wall.
pub fn stage(size: [u32; 2]) -> (Vec<f32>, Vec<V>) {
    let mut far = vec![0.0f32; (size[0] * size[1]) as usize];
    let mut side = vec![[0.0f32; 3]; far.len()];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let r = ray(size, x, y);
            let i = (y * size[0] + x) as usize;
            let mut hit = (f32::INFINITY, [0.0, -1.0, 0.0]);
            let mut meet = |t: f32, n: V, fits: bool| {
                if t > 0.0 && t < hit.0 && fits {
                    hit = (t, n);
                }
            };
            let t = -1.6 / r[2];
            meet(t, [0.0, 0.0, 1.0], t < 90.0);
            meet(14.0, [0.0, -1.0, 0.0], r[2] * 14.0 < 5.0);
            meet(
                6.0,
                [0.0, -1.0, 0.0],
                (r[0] * 6.0 - 1.5).abs() < 1.2 && r[2] * 6.0 < 0.8,
            );
            let t = 1.9 / r[0];
            meet(t, [-1.0, 0.0, 0.0], t < 9.0 && (r[2] * t).abs() < 1.0);
            far[i] = hit.0;
            side[i] = hit.1;
        }
    }
    (far, side)
}

/// How a texel lies in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Rgba8,
    R8,
    R8Uint,
    Rg8Uint,
    R32Float,
    R32Uint,
    Rg32Uint,
    Rgba32Uint,
    Rg16Float,
    Rgba16Float,
    Rgba32Float,
}

impl Form {
    pub fn bytes(self) -> u32 {
        match self {
            Form::R8 | Form::R8Uint => 1,
            Form::Rg8Uint => 2,
            Form::Rgba8 | Form::R32Float | Form::R32Uint | Form::Rg16Float => 4,
            Form::Rgba16Float | Form::Rg32Uint => 8,
            Form::Rgba32Float | Form::Rgba32Uint => 16,
        }
    }
}

/// Of what dimensions a picture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Of one row, seen as a line.
    Line,
    Flat,
    Layers,
    /// Six layers, seen as a cube.
    Cube,
    Volume,
}

pub enum Kind {
    /// Read or written as raw bytes, a view of a table or, where the program picks it, the heap.
    Raw(Vec<u32>),
    Constants(Vec<u32>),
    Typed(Form, Vec<u8>),
    Picture(Shape, Form, [u32; 3], Vec<u8>),
    /// Written by the program: raw bytes with their first contents, also seen as numbers of 32 bits
    /// (`typed`), and a picture, which begins as bytes of 0x11.
    WrittenRaw {
        old: Vec<u32>,
        typed: bool,
    },
    /// Written by the program: a buffer of texels with its first contents.
    WrittenTyped(Form, Vec<u32>),
    WrittenPicture(Form, [u32; 2]),
}

/// Where a program finds a view: the root parameter and entry of a table, or its place in the heap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    List(usize, usize),
    Heap(u32),
}

pub struct View {
    pub place: Place,
    pub kind: Kind,
}

pub struct Scene {
    pub views: Vec<View>,
    pub groups: [u32; 3],
    /// The constant of a program that has one beside its tables.
    pub number: u32,
}

impl Scene {
    pub fn list(&mut self, table: usize, entry: usize, kind: Kind) {
        let place = Place::List(table, entry);
        self.views.push(View { place, kind });
    }
}

/// Bytes of numbers of 32 bits.
pub fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// How far two results are apart: values, those that differ, those more than one step apart, and
/// the most steps.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Apart {
    pub values: u64,
    pub differ: u64,
    pub further: u64,
    pub most: u64,
}

impl Apart {
    pub fn add(&mut self, a: i64, b: i64) {
        let steps = a.abs_diff(b);
        self.values += 1;
        self.differ += u64::from(steps > 0);
        self.further += u64::from(steps > 1);
        self.most = self.most.max(steps);
    }

    /// Halves, as their place on the line of all halves.
    pub fn halves(&mut self, a: &[u8], b: &[u8]) {
        let place = |h: &[u8]| {
            let h = i64::from(u16::from_le_bytes([h[0], h[1]]));
            if h & 0x8000 != 0 { -(h & 0x7fff) } else { h }
        };
        a.chunks(2)
            .zip(b.chunks(2))
            .for_each(|(a, b)| self.add(place(a), place(b)));
    }

    /// Three numbers of nine bits with one power of two: in steps of the larger power.
    pub fn shared(&mut self, a: &[u8], b: &[u8]) {
        for (a, b) in a.chunks(4).zip(b.chunks(4)) {
            let [a, b] = [a, b].map(|w| u32::from_le_bytes(w.try_into().unwrap()));
            let power = (a >> 27).max(b >> 27);
            for k in 0..3 {
                let [x, y] = [a, b].map(|w| {
                    f64::from(w >> (9 * k) & 511) * 2f64.powi((w >> 27) as i32 - power as i32)
                });
                self.add(0, (x - y).abs().ceil() as i64);
            }
        }
    }

    pub fn whole(&mut self, a: &[u8], b: &[u8]) {
        a.iter()
            .zip(b)
            .for_each(|(&a, &b)| self.add(a.into(), b.into()));
    }

    pub fn join(&mut self, other: &Apart) {
        self.values += other.values;
        self.differ += other.differ;
        self.further += other.further;
        self.most = self.most.max(other.most);
    }
}
