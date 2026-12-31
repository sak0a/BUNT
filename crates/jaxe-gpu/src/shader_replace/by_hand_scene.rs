//! What a made-up scene hands a program written by hand, in no terms of the host's: views by their
//! table and entry with the bytes in them. For the tests on a card.

#[path = "by_hand_scene/lamps.rs"]
pub mod lamps;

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

/// How a texel lies in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Rgba8,
    R8,
    Rg8Uint,
    R32Float,
    R32Uint,
}

impl Form {
    pub fn bytes(self) -> u32 {
        match self {
            Form::R8 => 1,
            Form::Rg8Uint => 2,
            Form::Rgba8 | Form::R32Float | Form::R32Uint => 4,
        }
    }
}

/// Of what dimensions a picture is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Flat,
    Layers,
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

    pub fn join(&mut self, other: &Apart) {
        self.values += other.values;
        self.differ += other.differ;
        self.further += other.further;
        self.most = self.most.max(other.most);
    }
}
