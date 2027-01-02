//! a53a7977, 5a51983c and 2fe07814: the light of what the rays of the light probes hit, and what each
//! of them keeps of it. One kind of scene for the three, which find their views in other places.
use super::*;

/// Which of the three, with where its table 1 and its lists differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// Shades the 8 x 8 rays of a probe.
    Near,
    /// Looks at one ray of each probe again and lists the probes whose light has changed.
    Again,
    /// Shades the rays of the large tiles.
    Whole,
}

pub const PROGRAMS: [(&str, Which); 3] = [
    ("a53a7977fe762268", Which::Near),
    ("5a51983c7d66607b", Which::Again),
    ("2fe078146e7045ff", Which::Whole),
];

/// What the scenes turn on, each with its own number, so that a fault names its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kin {
    /// Everything at once.
    All,
    /// The sun and its shadows, no lamps.
    Day,
    /// Lamps of every kind and no sun.
    Night,
    /// Air, its layers and the puffs in it.
    Haze,
    /// Water, from above and below.
    Sea,
    /// Most rays find nothing but the sky, and the air is thin.
    Sky,
    /// Inside rooms.
    Rooms,
    /// No probes around give light.
    Bare,
}

pub const KINS: [Kin; 8] = [
    Kin::All,
    Kin::Day,
    Kin::Night,
    Kin::Haze,
    Kin::Sea,
    Kin::Sky,
    Kin::Rooms,
    Kin::Bare,
];

pub struct Shaded {
    pub scene: Scene,
    pub which: Which,
}

/// Probes of a level along x and y, and up. Levels. Places for light in the atlas.
const WIDE: [u32; 2] = [8, 4];
const LEVELS: u32 = 5;
const SLAB: u32 = WIDE[0] * WIDE[0] * WIDE[1];
const SEATS: u32 = 256;
const EYE: V = [10.0, -20.0, 8.0];
const RADIUS: f32 = 20_000.0;
/// The first slot of the heap the lamps' pictures lie at.
const HEAP: u32 = 5_000;
const LAMPS: u32 = 56;

fn f(x: f32) -> u32 {
    x.to_bits()
}

/// Two halves in a word.
fn two(a: f32, b: f32) -> u32 {
    u32::from(half(a)) | u32::from(half(b)) << 16
}

/// A record of numbers, written by the place of their bytes.
struct Words(Vec<u32>);

impl Words {
    /// `bytes` of them, each between 0 and 1.
    fn some(dice: &mut Dice, bytes: usize) -> Self {
        Self((0..bytes / 4).map(|_| f(dice.unit())).collect())
    }
    fn set(&mut self, byte: u32, values: &[f32]) {
        for (n, v) in values.iter().enumerate() {
            self.0[byte as usize / 4 + n] = f(*v);
        }
    }
    fn word(&mut self, byte: u32, value: u32) {
        self.0[byte as usize / 4] = value;
    }
    fn row(&mut self, row: u32, values: [f32; 4]) {
        self.set(row * 16, &values);
    }
}

fn colour(dice: &mut Dice, most: f32) -> V {
    [0; 3].map(|_| most * dice.between(0.1, 1.0))
}

fn way(dice: &mut Dice) -> V {
    loop {
        let v = [0; 3].map(|_| dice.between(-1.0, 1.0));
        if (0.05..1.0).contains(&dot(v, v)) {
            return unit(v);
        }
    }
}

/// A picture of numbers between `low` and `high`, four to a texel.
fn light(dice: &mut Dice, shape: Shape, size: [u32; 3], low: f32, high: f32) -> Kind {
    let texels = (0..size.iter().product::<u32>() * 4)
        .flat_map(|_| half(dice.between(low, high)).to_le_bytes())
        .collect();
    Kind::Picture(shape, Form::Rgba16Float, size, texels)
}

pub fn scene(which: Which, seed: u64, kin: Kin) -> Shaded {
    let mut dice = Dice::new(seed * 197 + kin as u64 * 3 + which as u64 + 29);
    let dice = &mut dice;
    let groups = if which == Which::Again { 16 } else { 24 };
    made(which, dice, kin, groups)
}

/// As many probes as a frame has, to take times with.
pub fn large(which: Which, seed: u64) -> Shaded {
    made(which, &mut Dice::new(seed * 197 + 5), Kin::All, 1_024)
}

fn made(which: Which, dice: &mut Dice, kin: Kin, groups: u32) -> Shaded {
    let side = if which == Which::Whole { 16 } else { 8 };
    let kept = which != Which::Whole;
    let bright = 0.8;
    let sun = unit([0.35, -0.45, if kin == Kin::Sea { 0.9 } else { 0.6 }]);

    // What is asked for, by bit: 0 lamps and sun, 1 lamps, 2 the probes, 5 air, 6 to keep what is
    // known, 7 sun in rooms, 11 sun, 20 softness, 22 water, 28 no shadow map, 31 another form.
    let mut kind: u32 = match kin {
        Kin::Day => 0x10_0885,
        Kin::Night => 0x10_0007,
        Kin::Haze => 0x10_08a7,
        Kin::Sea => 0x50_08a7,
        Kin::Bare => 0x50_08a3,
        _ => 0x50_08a7,
    };
    kind |= if dice.one_in(3) { 64 } else { 0 };
    kind |= if dice.one_in(8) { 1 << 28 } else { 0 };
    let mut pass = Words::some(dice, 40 * 16);
    pass.set(8, &[dice.between(0.2, 1.0), 0.05]);
    pass.word(16, SLAB);
    pass.word(20, SLAB);
    pass.set(2 * 16 + 4, &[0.4]);
    pass.set(3 * 16, &[90.0, 70.0]);
    pass.word(5 * 16 + 4, kind);
    pass.word(5 * 16 + 8, dice.next());
    pass.set(6 * 16 + 4, &[0.02]);
    pass.word(19 * 16 + 8, u32::from(dice.one_in(2)));
    pass.set(19 * 16 + 12, &[if kin == Kin::Sea { 3.0 } else { -1000.0 }]);
    pass.set(33 * 16 + 4, &[0.05]);
    pass.set(33 * 16 + 12, &[dice.between(0.3, 0.9)]);
    pass.word(34 * 16, u32::from(dice.one_in(3)));

    let mut air = Words::some(dice, 190 * 16);
    air.row(33, [0.0025, 0.0025, 0.0, 0.0]);
    air.row(34, [0.5, 0.5, 0.0, 0.0]);
    for (row, most) in [
        (50, 0.004),
        (51, 0.01),
        (52, 0.006),
        (56, 0.006),
        (57, 0.012),
        (58, 0.008),
    ] {
        let [x, y, z] = colour(dice, most);
        air.row(row, [x, y, z, 0.0]);
    }
    air.row(
        62,
        match kin {
            // The air ends just above the eye, so that some rays leave it and some come into it.
            Kin::Sky => [10.0, 6.0, 0.5, 0.0],
            _ => [260.0, 180.0, 0.02, 0.0],
        },
    );
    air.row(63, [0.004, 0.0, 0.0, 0.0]);
    air.row(66, [6.0, 0.02, 0.8, 0.0]);
    air.row(67, [20.0, 0.006, 0.5, 0.0]);
    air.row(68, [0.0, 0.05, 0.9, 0.0]);
    air.row(69, [3.0, 2.6, 2.1, 0.0]);
    air.row(72, [0.5, 0.35, 0.0, 0.0]);
    air.row(73, [sun[0], sun[1], sun[2], 0.0]);
    air.row(112, [0.2, 0.4, 0.5, 0.35]);
    air.row(113, [0.05, 0.1, 0.12, 0.0]);
    air.row(115, [0.03, 0.06, 0.08, 0.0]);
    air.word(115 * 16 + 12, dice.pick(&[0, 8, 16, 24, 40, 56]));
    air.row(116, [0.2, 0.09, 0.06, 0.0]);
    air.row(117, [0.8, 0.75, 0.7, 0.0]);
    air.set(128 * 16 + 8, &[3_000.0]);
    air.set(131 * 16 + 12, &[0.45]);
    air.set(132 * 16 + 8, &[14.0, -9.0]);
    air.set(134 * 16 + 12, &[0.02]);
    air.set(135 * 16, &[if dice.one_in(2) { 4.0 } else { 1.0e6 }]);
    air.row(139, [0.5, 0.5, 0.01, 0.012]);
    air.row(
        141,
        [3.0, 5.0, if dice.one_in(3) { -1.0 } else { 0.03 }, 0.3],
    );
    air.row(145, [0.0, 0.0, RADIUS, 4_000.0]);
    air.set(148 * 16 + 8, &[20.0]);
    air.row(
        161,
        [0.001, 0.4, if dice.one_in(4) { 0.0 } else { 0.6 }, 0.0],
    );
    air.set(162 * 16 + 12, &[if dice.one_in(3) { 0.0 } else { 0.2 }]);
    air.set(167 * 16 + 12, &[12.0]);
    air.set(169 * 16 + 12, &[0.6]);
    air.word(173 * 16 + 12, 4);
    air.set(174 * 16, &[300.0]);
    air.word(177 * 16, 16);
    air.set(179 * 16, &[5.0]);
    air.row(180, [0.0, 0.1, 0.12, 0.15]);
    air.row(183, [0.02, 0.1, 0.001, 0.5]);

    // From the eye along the sun's light, four shadow maps of growing size.
    let across = unit(cross(sun, [0.0, 0.0, 1.0]));
    let up = cross(across, sun);
    let mut rays = Words::some(dice, 44 * 16);
    for (row, c) in [(0, 0), (1, 1), (2, 2)] {
        rays.row(row, [across[c], up[c], sun[c], 0.0]);
    }
    rays.set(3 * 16 + 12, &[if dice.one_in(6) { 0.0 } else { 4.0 }]);
    for n in 0..4 {
        let size = 1.0 / (10.0 * 3f32.powi(n as i32));
        rays.row(9 + n, [size, size, -0.004, 0.0]);
        rays.row(13 + n, [0.01, -0.02, 0.5, 0.0]);
    }
    rays.row(17, [0.001, 0.002, 0.003, 0.004]);
    rays.row(18, [0.002, 0.003, 0.004, 0.006]);
    rays.row(19, [0.01, 0.01, 0.02, 0.02]);
    rays.row(20, [1.5, 1.4, 1.3, 1.2]);
    rays.set(21 * 16, &[2.0]);
    rays.set(23 * 16 + 8, &[0.02]);
    rays.word(28 * 16 + 8, dice.next() & 1);
    let veil = 1.0 / 160.0;
    rays.row(
        33,
        [veil * across[0], veil * across[1], veil * across[2], 0.5],
    );
    rays.row(34, [veil * up[0], veil * up[1], veil * up[2], 0.5]);
    rays.row(35, [-sun[0], -sun[1], -sun[2], 40.0]);
    for (row, v) in [
        (37, [1.0, 0.0, 0.1, 0.0]),
        (38, [0.0, 1.0, 0.1, 0.0]),
        (39, [0.0, 0.0, 1.0, 0.0]),
    ] {
        rays.row(row, v);
    }
    rays.row(
        40,
        [0.0, 0.0, 20.0, if dice.one_in(3) { 0.0 } else { 120.0 }],
    );

    let mut haze = Words::some(dice, 16 * 16);
    haze.row(2, [RADIUS / 1_000.0, 0.0, 0.0, 0.0]);
    haze.row(11, [0.0, 0.6, 0.3, 0.2]);
    haze.row(12, [0.6, 1.2, 0.0, 0.0]);
    haze.row(14, [0.004, 0.0005, -9.9, 0.0]);
    let mut pond = Words::some(dice, 2 * 16);
    pond.row(0, [-300.0, -300.0, 600.0, 600.0]);
    pond.row(1, [-60.0, -60.0, 120.0, 120.0]);
    let mut eye = Words::some(dice, 13 * 16);
    eye.row(12, [EYE[0], EYE[1], EYE[2], 0.0]);

    let mut frame = Words::some(dice, 1_808);
    frame.set(1_224, &[4.0]);
    frame.set(1_276, &[0.5, 0.6, 0.4]);
    frame.set(1_324, &[if dice.one_in(3) { 0.0 } else { 1.0 }]);
    frame.set(1_744, &[1.0]);
    frame.set(1_756, &[30.0, 0.008, 0.009]);
    frame.set(1_772, &[0.5, 0.45]);
    let shadows = if dice.one_in(4) { 0 } else { 32 };
    frame.word(1_804, 64 | shadows | if dice.one_in(4) { 0 } else { 16 });

    let mut grid = Words::some(dice, 2_032);
    grid.set(220, &[0.0, 0.0, 0.0]);
    grid.set(236, &sun);
    grid.set(580, &[0.9, 0.05]);
    grid.set(600, &[2.0, -3.0]);
    grid.set(1_000, &[0.4]);
    for byte in [1_032, 1_420] {
        grid.0[byte / 4..][..2].copy_from_slice(&WIDE);
    }
    let far = match kin {
        Kin::Haze | Kin::Sky => 40.0,
        _ => 9.0,
    };
    for level in 0..LEVELS {
        // Half a level's length along x and y, and up, around a point near the eye.
        let (long, high) = (
            far * 2f32.powi(level as i32),
            0.5 * far * 2f32.powi(level as i32),
        );
        let row = 16 * level;
        for (first, slip) in [(1_040, 0.3), (1_428, 0.0), (1_508, 0.4)] {
            let at = add(EYE, [slip, -slip, 0.5 * slip]);
            grid.set(first + row, &[at[0], at[1], at[2]]);
        }
        for byte in [1_052, 1_440] {
            grid.set(byte + row, &[long]);
        }
        for byte in [1_132, 1_520] {
            grid.set(byte + row, &[high]);
        }
        // (1,120 is the second row of three of the large tiles.)
        grid.set(1_120 + row, &[EYE[0], EYE[1], EYE[2]]);
        // And from a place to the level's square from -1 to 1.
        for (first, slip) in [(1_588, 0.0), (1_668, 0.4)] {
            let at = add(EYE, [slip, -slip, 0.5 * slip]);
            grid.set(first + row, &[-at[0] / long, -at[1] / long, -at[2] / high]);
        }
        grid.set(1_600 + row, &[1.0 / long]);
        grid.set(1_680 + row, &[1.0 / high]);
    }
    grid.word(1_416, side);
    let atlas = [1_280, 20, 1];
    grid.set(1_748, &[1.0 / atlas[0] as f32, 1.0 / atlas[1] as f32]);
    grid.set(1_756, &EYE);
    grid.set(1_768, &[1.1]);
    grid.word(1_772, 8);
    grid.set(1_784, &[256.0, 1.3, 0.25]);
    grid.set(1_808, &[if kin == Kin::Night { 0.0 } else { 1.4 }]);
    grid.set(1_820, &[0.7, 150.0, 0.0, 0.9]);
    grid.set(1_828, &[0.9]);
    grid.word(1_840, dice.pick(&[LEVELS, LEVELS, 3]));
    grid.set(1_864, &[if dice.one_in(3) { 0.0 } else { 0.6 }, 2.0]);
    grid.set(1_888, &[0.05, 0.6]);
    grid.set(1_896, &[-0.001, 1.2, 0.05, 0.3]);
    grid.set(1_944, &[0.002, 0.1, 6.0]);
    grid.set(1_960, &[0.3, 0.35, 0.4, 0.8, 0.85, 0.9, 1.0, 0.1]);
    grid.set(1_996, &[0.5, 0.5, 0.004]);
    grid.set(2_012, &[0.3, 0.02, 0.03, 0.04]);
    grid.word(2_028, if dice.one_in(3) { 0 } else { HEAP | 1 << 27 });

    // The rays: six bytes each.
    let mut bytes_of_rays = Vec::new();
    let mut reach = Vec::new();
    let in_rooms = kin == Kin::Rooms;
    for _ in 0..SEATS * side * side {
        let known = dice.one_in(6);
        let word = match known {
            true => dice.next() | 1,
            false => {
                let (gloss, flags) = (
                    dice.pick(&[0, 0, 0, 2, 5, 7]),
                    dice.pick(&[0, 0, 0, 2, 4, 4, 6]),
                );
                let alive = if dice.one_in(8) { 0 } else { 1 << 31 };
                alive | dice.next() & 0x7fff_ffc0 | gloss << 3 | flags
            }
        };
        let room = match dice.next() % if in_rooms { 6 } else { 24 } {
            0 => 3,
            1 => 8_189,
            2 => 8_190,
            3 => 8_191,
            4 => 7,
            _ => 0,
        };
        bytes_of_rays.extend(word.to_le_bytes());
        bytes_of_rays.push((room & 63) as u8 | if dice.one_in(2) { 64 } else { 0 });
        bytes_of_rays.push((room >> 6) as u8 | (dice.next() & 128) as u8);
    }
    let tile = if which == Which::Whole { 18 } else { 10 };
    let reach_size = [128 * tile, SEATS / 128 * tile, 1];
    for _ in 0..reach_size[0] * reach_size[1] {
        let long = match dice.next() % if kin == Kin::Sky { 2 } else { 7 } {
            0 => 10_000.0,
            1 => dice.between(20.0, 400.0),
            _ => dice.between(0.05, 14.0),
        };
        reach.push(f(if kept && dice.one_in(2) { -long } else { long }));
    }

    // The probes: which place each has its light at, in which room it is, whether it counts.
    let probes = LEVELS * SLAB;
    let mut probe = |loose: u32| -> Vec<u32> {
        (0..probes)
            .map(|_| {
                let room: u32 = dice.pick(if in_rooms {
                    &[0, 3, 3, 7]
                } else {
                    &[0, 0, 0, 0, 0, 3]
                });
                let odd = dice.pick(&[0, 0, 0, 0, 0, 0, 0, 0, 1 << 31]);
                let bare = kin == Kin::Bare && which != Which::Again;
                let gone = if bare || dice.one_in(loose) {
                    1 << 29
                } else {
                    0
                };
                dice.next() % SEATS | room << 17 | odd | gone
            })
            .collect()
    };
    let (near, kept_words) = (probe(6), probe(7));
    let entries: Vec<u32> = (0..groups.max(64) * 32)
        .flat_map(|n| match which {
            Which::Near | Which::Whole => {
                [dice.next() % SLAB | (dice.next() % LEVELS) << 29, n % SEATS]
            }
            Which::Again => [dice.next() % probes, dice.next() % probes],
        })
        .collect();

    // Eight sides of light for each place, as 27 halves, and the same as pictures.
    let lobes = (0..SEATS * 14)
        .map(|n| {
            let low = if n % 14 < 2 { 0.1 } else { -0.3 };
            two(dice.between(low, 0.9), dice.between(low, 0.9))
        })
        .collect();

    let mut scene = Scene {
        views: vec![],
        groups: match which {
            Which::Whole => [groups * 8, 1, 1],
            _ => [groups, 1, 1],
        },
        number: 0,
    };
    // Where table 1 and a few lists differ: rows of the sun, the eye, the pass, the moon, the rays.
    let [
        rays_at,
        eye_at,
        pass_at,
        moon_at,
        bytes_at,
        lobe_at,
        glow_at,
        kept_at,
    ] = match which {
        Which::Near => [14, 15, 16, 8, 7, 32, 84, 2],
        Which::Again => [16, 17, 18, 8, 7, 32, 84, 2],
        Which::Whole => [15, 16, 17, 7, 8, 8, 69, 37],
    };
    let level = match kin {
        Kin::Sea => half(4.0),
        _ if dice.one_in(3) => half(2.0),
        _ => half(-1_000.0),
    };
    let levels: Vec<u32> = (0..SEATS)
        .map(|_| {
            let none = dice.one_in(4);
            u32::from(if none { half(-1_000.0) } else { level }) | dice.next() << 16
        })
        .collect();
    let mut cells = vec![0u32; 6 * 512 * 8];
    for cell in cells.chunks_mut(8) {
        let words = if dice.one_in(2) { 1 } else { 0 };
        let few = dice.next() & dice.next() & dice.next() & dice.next() & 0xffff_ff00;
        cell[0] = words | few | if dice.one_in(2) { 128 } else { 0 };
        cell[1] = 1 << (dice.next() % (LAMPS - 24));
    }
    let mut things = Words::some(dice, 32 * 8);
    for n in 0..8 {
        things.word(
            n * 32 + 24,
            dice.pick(&[0, 0x10_0000, 0x20_0000, 0x30_0000]),
        );
    }
    let world = vec![0, 0, 0, (dice.next() % 8) << 16];
    let moon = Words(vec![f(0.5); 15]);
    let glow = Words(vec![f(1.2); 61]);
    let mut shine = Words::some(dice, 340);
    shine.set(272, &sun);
    shine.set(288, &times(-1.0, sun));
    shine.set(300, &[2.0, 1.8, 1.5]);
    shine.set(316, &[2.2, 1.9, 1.6, 0.8, 0.7, 0.6]);

    scene.list(
        0,
        17,
        Kind::Raw([0.0, 0.0, bright, 1.0 / bright].map(f).to_vec()),
    );
    scene.list(0, 23, Kind::Raw(frame.0));
    scene.list(0, 26, Kind::Raw(glow.0));
    scene.list(1, 1, Kind::Raw(shine.0));
    scene.list(1, moon_at, Kind::Raw(moon.0));
    scene.list(0, 36, Kind::Raw(world));
    scene.list(0, 94, Kind::Constants(air.0));
    scene.list(1, rays_at, Kind::Constants(rays.0));
    scene.list(0, 92, Kind::Constants(haze.0));
    scene.list(1, pass_at, Kind::Constants(pass.0));
    scene.list(0, 96, Kind::Constants(pond.0));
    scene.list(1, eye_at, Kind::Constants(eye.0));
    scene.list(0, 20, Kind::Raw(grid.0));
    scene.list(
        0,
        27,
        Kind::Raw((0..2_048).map(|_| f(dice.between(0.1, 1.0))).collect()),
    );
    scene.list(0, lobe_at, Kind::Raw(lobes));
    scene.list(0, 6, Kind::Raw(things.0));
    lamps_into(&mut scene, dice);
    panes_into(&mut scene, dice);
    let puffs = kin == Kin::Haze || dice.one_in(2);
    puffs_into(&mut scene, dice, puffs);
    scene.list(0, 22, Kind::Typed(Form::R32Uint, bytes(&near)));
    scene.list(0, 31, Kind::Typed(Form::R32Uint, bytes(&cells)));
    let open: Vec<u32> = (0..probes)
        .map(|_| f(dice.pick(&[0.0, 1.0, 0.5, 0.7])))
        .collect();
    scene.list(0, 33, Kind::Typed(Form::R32Float, bytes(&open)));
    scene.list(0, kept_at, Kind::Typed(Form::R32Uint, bytes(&kept_words)));
    scene.list(1, bytes_at, Kind::Typed(Form::R8Uint, bytes_of_rays));
    scene.list(1, 0, Kind::Typed(Form::Rg32Uint, bytes(&entries)));
    scene.list(1, 3, Kind::Typed(Form::R32Uint, bytes(&levels)));
    scene.list(
        1,
        9,
        Kind::Picture(Shape::Flat, Form::R32Float, reach_size, bytes(&reach)),
    );
    // How far each probe sees, by its place in the atlas.
    for entry in [65, 62] {
        if entry == 65 || kept {
            let long = (0..atlas[0] * atlas[1])
                .map(|_| {
                    f(if dice.one_in(5) {
                        2_000.0
                    } else {
                        dice.between(1.0, 40.0)
                    })
                })
                .collect::<Vec<_>>();
            scene.list(
                0,
                entry,
                Kind::Picture(Shape::Flat, Form::R32Float, atlas, bytes(&long)),
            );
        }
    }
    let (flat, layers) = (Shape::Flat, Shape::Layers);
    for (entry, shape, size, low, high) in [
        (glow_at, flat, atlas, 0.0, 2.0),
        (52, layers, [16, 16, 7], -0.1, 0.8),
        (49, layers, [16, 16, 7], 0.1, 0.9),
        (68, flat, [64, 64, 1], 0.0, 1.5),
        (51, flat, [32, 4, 1], 0.0005, 0.004),
        (67, flat, [64, 64, 1], 0.0, 0.4),
        (83, Shape::Line, [32, 1, 1], 0.5, 1.2),
        (71, Shape::Cube, [16, 16, 6], 0.0, 1.5),
        (82, Shape::Cube, [16, 16, 6], 0.0, 1.0),
        (90, Shape::Cube, [16, 16, 6], 0.0, 1.5),
        (46, flat, [32, 32, 1], 0.0, 40.0),
        (50, flat, [32, 32, 1], 0.0, 1.0),
        (41, flat, [32, 32, 1], 0.0, 1.2),
        (44, flat, [32, 32, 1], 0.0, 1.0),
        (47, flat, [32, 32, 1], 0.0, 1.0),
        (66, flat, [32, 32, 1], 0.0, 1.0),
        (85, flat, [32, 32, 1], 0.0, 1.0),
        (38, flat, [32, 32, 1], 0.0, 1.0),
        (45, flat, [64, 256, 1], 0.3, 0.7),
        (53, flat, [64, 256, 1], 0.2, 1.0),
        (57, flat, [64, 256, 1], 0.3, 0.7),
        (59, flat, [1, 1, 1], 0.4, 1.4),
        (70, flat, [32, 32, 1], 0.0, 1.0),
        (72, flat, [32, 4, 1], 0.1, 0.9),
        (80, flat, [32, 32, 1], 0.0, 1.0),
        (60, flat, [64, 16, 1], 0.0, 1.0),
    ] {
        let of = light(dice, shape, size, low, high);
        scene.list(0, entry, of);
    }
    // (Read by how their places change from lane to lane, also where a lane beside did not come: of
    // one colour, so that nothing hangs on that.)
    for entry in [75, 54] {
        let one = dice.between(0.3, 1.0);
        let of = light(dice, flat, [32, 32, 1], one, one);
        scene.list(0, entry, of);
    }
    let masks = light(dice, layers, [16, 16, 8], 0.0, 1.0);
    scene.list(1, if which == Which::Again { 12 } else { 11 }, masks);
    let roof = light(dice, flat, [32, 32, 1], 0.0, 12.0);
    scene.views.push(View {
        place: Place::Heap(HEAP),
        kind: roof,
    });

    match which {
        Which::Near => {
            scene.list(1, 13, Kind::WrittenPicture(Form::Rgba32Float, [1_280, 20]));
            let old = vec![u32::MAX; SEATS as usize];
            scene.list(1, 12, Kind::WrittenRaw { old, typed: true });
        }
        Which::Whole => {
            let old = vec![0; SEATS as usize];
            scene.list(1, 12, Kind::WrittenRaw { old, typed: true });
            scene.list(1, 14, Kind::WrittenPicture(Form::R32Float, [2_048, 32]));
            scene.list(1, 13, Kind::WrittenPicture(Form::Rgba32Float, [2_048, 32]));
        }
        Which::Again => {
            let old = light(dice, flat, reach_size, 0.0, 1.0);
            scene.list(1, 10, old);
            let lines = groups * 32;
            let old = vec![0; lines as usize];
            scene.list(1, 13, Kind::WrittenRaw { old, typed: true });
            scene.list(
                1,
                14,
                Kind::WrittenTyped(Form::Rgba32Uint, vec![0; lines as usize * 4]),
            );
            let mut old = vec![0; 20];
            old[19] = lines - 9;
            scene.list(1, 15, Kind::WrittenRaw { old, typed: true });
        }
    }
    Shaded { scene, which }
}

/// Lamps of every kind around the eye, their shadow maps and the pictures they throw.
fn lamps_into(scene: &mut Scene, dice: &mut Dice) {
    let mut all = Vec::new();
    for n in 0..LAMPS {
        let mut of = Words(vec![0; 128]);
        let at = add(EYE, [0; 3].map(|_| dice.between(-14.0, 14.0)));
        of.set(0, &at);
        let long = dice.between(8.0, 40.0);
        of.word(12, two(1.0 / (long * long), 0.0));
        let slot = if dice.one_in(2) { 511 } else { dice.next() % 8 };
        of.word(
            16,
            dice.next() & 511
                | slot << 9
                | (dice.next() % 6) << 18
                | (0x180 + dice.next() % 0x80) << 22,
        );
        let (face, up) = (way(dice), way(dice));
        let up = unit(cross(face, up));
        of.word(20, two(face[0], face[1]));
        // Kinds: 0 a point, 1 a cone, 2 a rod, 3 a pane of light.
        let mut flags = (n & 3) << 30;
        for (bit, often) in [(17, 20), (18, 6), (20, 8), (21, 8), (24, 4), (27, 2)] {
            flags |= u32::from(dice.one_in(often)) << bit;
        }
        of.word(24, two(face[2], 0.0) & 0xffff | flags);
        of.word(28, two(dice.between(1.0, 4.0), dice.between(-0.5, 0.2)));
        of.word(32, two(up[0], up[1]));
        of.word(36, two(up[2], 0.0));
        of.word(40, two(dice.between(0.5, 2.0), dice.between(0.3, 1.5)));
        of.word(44, two(dice.between(0.05, 0.8), dice.between(0.1, 1.5)));
        let flat = n & 1 == 1;
        let picture = |dice: &mut Dice, often: u32| {
            if !dice.one_in(often) {
                0
            } else if flat {
                HEAP + 20 + dice.next() % 3
            } else {
                HEAP + 30 + dice.next() % 3
            }
        };
        of.word(48, picture(dice, 3) | (dice.next() & 127) << 24);
        of.word(52, two(0.05, 0.0));
        of.set(56, &[1.0]);
        let planes = dice.next() % 3;
        of.word(
            60,
            two(-0.002, 0.0) & 0xffff | (dice.next() & 255) << 16 | planes << 24,
        );
        let tint = if dice.one_in(2) {
            0
        } else {
            dice.next() & 0xff_ffff
        };
        of.word(64, tint | (dice.next() & 127) << 24);
        of.word(68, two(0.9, 0.1));
        of.word(76, picture(dice, 3));
        of.word(80, two(0.8, 0.6));
        of.word(84, dice.next());
        of.set(88, &[dice.between(5.0, 80.0)]);
        of.word(92, two(2.0, 0.2));
        of.word(96, (dice.next() & 255) << 24);
        of.set(100, &[0.1]);
        of.word(104, dice.pick(&[0, 0, 0, 3, 8_189, 8_190, 8_191]) << 16);
        of.word(108, if dice.one_in(6) { 1 << 25 } else { 0 });
        for byte in [112, 116] {
            of.word(byte, two(dice.between(0.3, 1.2), dice.between(0.3, 1.2)));
        }
        of.word(120, two(0.5, 0.5));
        for plane in 0..2 {
            let [x, y, z] = times(0.1, way(dice));
            of.set(160 + 32 * plane, &[x, y, z, dice.between(0.4, 1.2)]);
        }
        all.extend(of.0);
    }
    scene.list(0, 25, Kind::Raw(all));
    let mut shades = Vec::new();
    for n in 0..8u32 {
        let mut of = Words::some(dice, 136);
        // (Flat maps and cubes by turns.)
        let flat = n % 2 == 0;
        of.word(0, if flat { 3 } else { 0 } | dice.next() & 0xc0);
        of.word(4, HEAP + if flat { 10 } else { 11 } | dice.next() << 27);
        let (x, y, z) = (way(dice), way(dice), way(dice));
        of.set(16, &[x[0], x[1], x[2], y[0], y[1], y[2], z[0], z[1], z[2]]);
        let back = times(-1.0, add(EYE, times(4.0, way(dice))));
        of.set(52, &back);
        of.set(92, &[0.04, 0.0, -0.05]);
        shades.extend(of.0);
    }
    scene.list(0, 0, Kind::Raw(shades));
    let depth = |dice: &mut Dice, shape, size: [u32; 3]| {
        let texels: Vec<u32> = (0..size.iter().product::<u32>())
            .map(|_| f(dice.between(0.2, 1.1)))
            .collect();
        Kind::Picture(shape, Form::R32Float, size, bytes(&texels))
    };
    let mut put = |slot: u32, kind: Kind| {
        scene.views.push(View {
            place: Place::Heap(HEAP + slot),
            kind,
        })
    };
    put(10, depth(dice, Shape::Flat, [32, 32, 1]));
    put(11, depth(dice, Shape::Layers, [16, 16, 6]));
    for n in 0..3 {
        put(20 + n, light(dice, Shape::Flat, [32, 32, 1], 0.0, 1.0));
        put(30 + n, light(dice, Shape::Cube, [16, 16, 6], 0.0, 1.0));
    }
}

/// Lit panes, by the cells of a grid of 30 x 30 x 15 around the eye.
fn panes_into(scene: &mut Scene, dice: &mut Dice) {
    let mut panes = Vec::new();
    for _ in 0..64 {
        let mut of = Words(vec![0; 23]);
        let at = add(EYE, [0; 3].map(|_| dice.between(-12.0, 12.0)));
        of.set(0, &[at[0], at[1], at[2], dice.between(8.0, 30.0)]);
        let (face, along) = (way(dice), way(dice));
        of.set(16, &face);
        of.word(28, dice.pick(&[255, 0, 3, 7]));
        of.set(32, &unit(cross(face, along)));
        of.set(44, &[0.1, 1.2, 1.5, dice.between(0.5, 2.0)]);
        of.set(56, &[3.0]);
        if dice.one_in(3) {
            let [x, y, z] = times(0.1, way(dice));
            of.set(64, &[x, y, z, 0.8]);
        }
        of.word(80, dice.next());
        if dice.one_in(2) {
            of.set(84, &[dice.unit(), dice.unit()]);
        }
        panes.extend(of.0);
    }
    scene.list(0, 4, Kind::Raw(panes));
    let cells = (0..30 * 30 * 15)
        .flat_map(|_| {
            let ids = [0; 4].map(|_| dice.next() & 63 | (dice.next() & 63) << 16);
            [ids[0], ids[1], ids[2], ids[3], dice.next() % 6]
        })
        .collect();
    scene.list(0, 14, Kind::Raw(cells));
}

/// Puffs in the air around the origin, and which of them each cell of a grid meets.
fn puffs_into(scene: &mut Scene, dice: &mut Dice, some: bool) {
    let mut puffs = Words::some(dice, (64 * 9 + 1_443) * 16);
    puffs.set(23_072, &[16.0, 400.0]);
    for n in 0..64 {
        let at = (n * 9 + 1_443) * 16;
        puffs.set(at, &[0; 3].map(|_| dice.between(-60.0, 60.0)));
        puffs.word(at + 28, dice.next() & 0x1f07);
        puffs.word(at + 76, dice.next());
        let long = 1.0 / dice.between(20.0, 90.0);
        let (x, along) = (way(dice), way(dice));
        let y = unit(cross(x, along));
        for (k, v) in [x, y, cross(x, y)].into_iter().enumerate() {
            puffs.set(at + 80 + 16 * k as u32, &times(long, v));
        }
        puffs.set(
            at + 128,
            &[0.1, 0.15, if dice.one_in(3) { 0.0 } else { 0.2 }, 0.1],
        );
    }
    scene.list(0, 93, Kind::Raw(puffs.0));
    let size = [16, 16, 32];
    let bits: Vec<u32> = (0..size.iter().product::<u32>())
        .map(|_| {
            if some {
                dice.next() & dice.next() & dice.next()
            } else {
                0
            }
        })
        .collect();
    scene.list(
        0,
        63,
        Kind::Picture(Shape::Volume, Form::R32Uint, size, bytes(&bits)),
    );
    let murk = (0..128 * 4).flat_map(|_| half(dice.between(0.001, 0.05)).to_le_bytes());
    let murk = murk.collect();
    scene.list(0, 12, Kind::Typed(Form::Rgba16Float, murk));
}

/// A ray of the third program, with what decides whether it has light and is counted.
struct Ray {
    /// Where its light is written.
    texel: [usize; 2],
    place: usize,
    cell: [usize; 2],
    word: u32,
    room: u32,
    tag: u32,
    home: u32,
    far: f32,
    kept: V,
    alive: bool,
    bright: bool,
}

impl Shaded {
    fn data(&self, table: usize, entry: usize) -> Vec<u8> {
        let at = Place::List(table, entry);
        let view = self.scene.views.iter().find(|v| v.place == at).unwrap();
        match &view.kind {
            Kind::Raw(words) | Kind::Constants(words) => bytes(words),
            Kind::Typed(_, data) | Kind::Picture(_, _, _, data) => data.clone(),
            _ => panic!("written by the program"),
        }
    }

    /// The rays of the third program, in the order of its list.
    fn rays(&self) -> Vec<Ray> {
        let word = |of: &[u8], n: usize| u32::from_le_bytes(of[n * 4..][..4].try_into().unwrap());
        let float = |of: &[u8], n: usize| f32::from_bits(word(of, n));
        let [scene, grid, homes, dimmer] = [17, 20, 37, 59].map(|entry| self.data(0, entry));
        let [list, pass, rays, far] = [0, 17, 8, 9].map(|entry| self.data(1, entry));
        let side = word(&grid, 1_416 / 4) as usize;
        let dimmer = blurs::whole_of(u16::from_le_bytes([dimmer[0], dimmer[1]]));
        let tiles = self.scene.groups[0] as usize / (side * side / 32);
        let mut all = Vec::new();
        for (n, at) in (0..tiles * side * side).map(|ray| (ray / side / side, ray % (side * side)))
        {
            let (probe, place) = (word(&list, n * 2), word(&list, n * 2 + 1) as usize);
            let (cell, tile) = ([at % side, at / side], [place & 127, place >> 7]);
            let six = &rays[(side * side * place + at) * 6..][..6];
            let (of, [low, high]) = (word(six, 0), [six[4], six[5]].map(u32::from));
            let index = (probe >> 29) * word(&pass, 4) + (probe & 0xfff_ffff);
            let wide = 128 * (side + 2);
            let [x, y] = [0, 1].map(|k| cell[k] + (side + 2) * tile[k] + 1);
            let kept = [of >> 17, of >> 7, of << 3].map(|half| {
                let light = blurs::whole_of((half & 0x7fe0) as u16);
                float(&grid, 1_828 / 4) * (float(&scene, 2) * light)
            });
            let known = of & 1 != 0;
            let seen = if known { kept } else { [0.0; 3] };
            let [r, g, b] = seen.map(|light| light * dimmer);
            all.push(Ray {
                texel: [0, 1].map(|k| side * tile[k] + cell[k]),
                place,
                cell,
                word: of,
                room: high << 6 & 8_128 | low & 63,
                tag: high >> 7,
                home: word(&homes, index as usize) >> 17 & 0xfff,
                far: float(&far, y * wide + x),
                kept,
                // (What is no number is no light, as an RX 9070 XT has it for the title's program.)
                alive: if known {
                    kept.iter().any(|&light| light.abs() > 0.0)
                } else {
                    of >> 31 != 0
                },
                bright: 0.25 < 0.072_1 * b + (0.212_5 * r + 0.715_4 * g),
            });
        }
        all
    }

    /// What the third program counts at each place, worked out here.
    pub fn counted(&self) -> Vec<u32> {
        let mut counts = vec![0; SEATS as usize];
        for ray in self.rays().iter().filter(|ray| ray.alive) {
            counts[ray.place] += u32::from(ray.room != ray.home) + ray.tag + u32::from(ray.bright);
        }
        counts
    }

    /// For each value of the third program's that differs: where, both results and what they are made of.
    pub fn told(&self, title: &[Vec<u8>], ours: &[Vec<u8>]) -> Vec<String> {
        let mut told = Vec::new();
        if self.which != Which::Whole {
            return told;
        }
        let word = |of: &[u8], n: usize| u32::from_le_bytes(of[n * 4..][..4].try_into().unwrap());
        let rays = self.rays();
        let about = |ray: &Ray| {
            format!(
                "place {} cell {:?}, word {:08x}, kept {:?}, far {}, room {} of {}, tag {}, has light {}, bright {}",
                ray.place,
                ray.cell,
                ray.word,
                ray.kept,
                ray.far,
                ray.room,
                ray.home,
                ray.tag,
                ray.alive,
                ray.bright
            )
        };
        for ray in &rays {
            let at = ray.texel[1] * 2_048 + ray.texel[0];
            let light = |of: &[Vec<u8>]| [0, 1, 2].map(|k| word(&of[2], at * 4 + k));
            let packed = |of: &[Vec<u8>]| word(&of[1], at);
            if light(title) != light(ours) {
                let [title, ours] = [light(title), light(ours)].map(|of| of.map(f32::from_bits));
                told.push(format!(
                    "light: the title's {title:?}, ours {ours:?}: {}",
                    about(ray)
                ));
            }
            if packed(title) != packed(ours) {
                let (title, ours) = (packed(title), packed(ours));
                told.push(format!(
                    "packed: the title's {title:08x}, ours {ours:08x}: {}",
                    about(ray)
                ));
            }
        }
        let counted = self.counted();
        for place in 0..SEATS as usize {
            let (title, ours) = (word(&title[0], place), word(&ours[0], place));
            if title != ours {
                told.push(format!(
                    "count of place {place}: the title's {title}, ours {ours}, worked out {}",
                    counted[place]
                ));
                // The rays whose light from before is no usual number.
                let odd = |ray: &&Ray| {
                    let usual = ray.kept.iter().all(|light| light.is_finite());
                    ray.place == place && ray.word & 1 != 0 && !usual
                };
                told.extend(
                    rays.iter()
                        .filter(odd)
                        .map(|ray| format!("  {}", about(ray))),
                );
            }
        }
        told
    }

    /// How far two results are apart, by what they are of.
    pub fn apart(&self, a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<(&'static str, Apart)> {
        let words = |b: &[u8]| -> Vec<u32> {
            b.chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let [mut light, mut bits, mut counts] = [0; 3].map(|_| Apart::default());
        let mut floats = |a: &[u8], b: &[u8]| {
            for (a, b) in words(a).into_iter().zip(words(b)) {
                let [x, y] = [a, b].map(f32::from_bits);
                light.add(blurs::step(x), blurs::step(y));
                bits.add(0, i64::from(a != b && !(x.is_nan() && y.is_nan())));
            }
        };
        let mut whole = |a: &[u8], b: &[u8]| {
            for (a, b) in words(a).into_iter().zip(words(b)) {
                counts.add(0, if a == b { 0 } else { 2 });
            }
        };
        match self.which {
            Which::Near => {
                floats(&a[0], &b[0]);
                whole(&a[1], &b[1]);
            }
            Which::Whole => {
                whole(&a[0], &b[0]);
                floats(&a[2], &b[2]);
                let [mut packed, mut of] = [0; 2].map(|_| Apart::default());
                packed.shared(&a[1], &b[1]);
                of.join(&packed);
                light.join(&of);
            }
            Which::Again => {
                // The list has the order in which the waves came to it.
                let sorted = |of: &[u8]| {
                    let mut lines: Vec<Vec<u32>> =
                        words(of).chunks(4).map(<[u32]>::to_vec).collect();
                    lines.sort_unstable();
                    lines.concat()
                };
                whole(&a[0], &b[0]);
                whole(&a[2], &b[2]);
                for (a, b) in sorted(&a[1]).into_iter().zip(sorted(&b[1])) {
                    counts.add(0, if a == b { 0 } else { 2 });
                }
            }
        }
        vec![
            ("light", light),
            ("last bits of whole floats", bits),
            ("counts and lists", counts),
        ]
    }

    /// Points written, and for the program that looks again how many probes it lists.
    pub fn found(&self, out: &[Vec<u8>]) -> usize {
        let written = |out: &[u8], texel: usize| {
            let old = vec![0x11; texel];
            out.chunks(texel).filter(|t| **t != old).count()
        };
        match self.which {
            Which::Near => written(&out[0], 16),
            // (Packed in some scenes, in others not.)
            Which::Whole => written(&out[1], 4) + written(&out[2], 16),
            Which::Again => out[2][72] as usize | (out[2][73] as usize) << 8,
        }
    }
}
