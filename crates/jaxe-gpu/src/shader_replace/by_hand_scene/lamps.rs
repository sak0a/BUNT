//! 5cf00dc3: how much of each lamp's light reaches the points of a picture.
use super::*;

/// What the scenes turn on, each with its own number, so that a fault names its cause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kin {
    /// Lamps of every kind over a floor, blocks and sky.
    Plain,
    /// The same, the light in steps of 1/15.
    Coarse,
    /// No room in the atlas: every group of points gets one number.
    NoRoom,
    /// Lamps of no size or reach, on a surface, in a point of the eye, planes and maps of nothing.
    Nothings,
    /// Not-a-number and infinity in the lamps, planes and maps.
    Wild,
    /// A picture whose last groups are cut off.
    Cut,
    /// One whose last groups miss their first point as well.
    CutFirst,
}

pub const KINS: [Kin; 7] = [
    Kin::Plain,
    Kin::Coarse,
    Kin::NoRoom,
    Kin::Nothings,
    Kin::Wild,
    Kin::Cut,
    Kin::CutFirst,
];

pub const HASH: &str = "5cf00dc39042edaf";
pub const LAMPS: usize = 48;
/// Bytes of a lamp and of a map in their buffers.
const LAMP: usize = 512;
const MAP: usize = 136;
const MAPS: usize = 24;
/// Places in the title's heap of the first map, and of the pictures of the short walk.
const FIRST_MAP: u32 = 41_000;
const WALKS: [u32; 2] = [52_001, 52_002];
/// Lamps side by side in the picture of the groups' numbers.
const ACROSS: u32 = 8;
/// Blocks side by side in the atlas, and the most it takes.
const COLUMNS: u32 = 64;
const BLOCKS: u32 = 8192;
/// The room of the two lists the program fills.
const LISTED: u32 = 16_384;

type V = [f32; 3];
fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn times(k: f32, a: V) -> V {
    [k * a[0], k * a[1], k * a[2]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V) -> V {
    times(1.0 / dot(a, a).sqrt(), a)
}

/// A direction folded onto a square, each side 0 to 1.
fn folded(n: V) -> [f32; 2] {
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
fn packed(n: V) -> [u8; 3] {
    let [x, y] = folded(n).map(|c| (c * 4095.0 + 0.5) as u32);
    let bits = x | y << 12;
    [bits as u8, (bits >> 8) as u8, (bits >> 16) as u8]
}

pub struct Lit {
    pub scene: Scene,
    /// Points of the picture, groups of them and lamps.
    pub size: [u32; 2],
    pub groups: [u32; 2],
    coarse: bool,
}

pub fn scene(seed: u64, kin: Kin) -> Lit {
    let size = match kin {
        Kin::Cut => [124, 93],
        Kin::CutFirst => [121, 88],
        _ => [128, 96],
    };
    sized(seed, kin, size)
}

/// A picture as large as one of a frame, to take times with. (Its atlas is too small for it.)
pub fn large(seed: u64) -> Lit {
    sized(seed, Kin::Plain, [1280, 720])
}

fn sized(seed: u64, kin: Kin, size: [u32; 2]) -> Lit {
    let mut dice = Dice::new(seed * 97 + kin as u64 + 1);
    let f = f32::to_bits;
    let groups = [size[0].div_ceil(8), size[1].div_ceil(8)];
    let coarse = kin == Kin::Coarse || seed % 4 == 1 && kin != Kin::Plain;
    // (With an even count each group's first point is the left one, which no cut takes away.)
    let tick = 2 * (dice.next() & 0x1ff) + u32::from(kin == Kin::CutFirst || seed % 2 == 1);
    // The eye looks along y. A sight's length is lens.x / (lens.y + 1 - depth): 1 is without end.
    let ray = |x: u32, y: u32| -> V {
        let at = [
            (x as f32 + 0.5) * 2.0 / size[0] as f32 - 1.0,
            1.0 - (y as f32 + 0.5) * 2.0 / size[1] as f32,
        ];
        [1.1 * at[0], 1.0, 0.8 * at[1]]
    };
    let near = 0.1;
    let mut far = vec![0.0f32; (size[0] * size[1]) as usize];
    let mut side = vec![[0.0f32; 3]; far.len()];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let r = ray(x, y);
            let i = (y * size[0] + x) as usize;
            // A floor 1.6 below, a wall at 14, a block, and sky above the wall.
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
    let count = far.len();
    let mut depth = Vec::with_capacity(count);
    let mut other = Vec::with_capacity(count);
    let mut four = vec![Vec::with_capacity(4 * count); 6];
    let mut marks = Vec::with_capacity(2 * count);
    let bend = |dice: &mut Dice, n: V, much: f32| {
        let [a, b, c] = [0; 3].map(|_| much * (dice.unit() - 0.5));
        unit(add(n, [a, b, c]))
    };
    // What a surface is of, in patches of 4 x 4 points and here and there a single one.
    let across = size[0].div_ceil(4);
    let patches: Vec<[u32; 4]> = (0..across * size[1].div_ceil(4))
        .map(|_| [0; 4].map(|_| dice.next()))
        .collect();
    let lone = |dice: &mut Dice, patch: u32| if dice.one_in(9) { dice.next() } else { patch };
    for y in 0..size[1] {
        for x in 0..size[0] {
            let i = (y * size[0] + x) as usize;
            let patch = patches[(y / 4 * across + x / 4) as usize];
            let d = 1.0 - near / far[i];
            depth.push(match f(if dice.one_in(3) { -d } else { d }) {
                _ if kin == Kin::Wild && dice.one_in(30) => 0x7fc0_0000,
                d => d,
            });
            other.push(f(if dice.one_in(40) { 0.98 } else { d }));
            let n = bend(&mut dice, side[i], 0.35);
            let kind = lone(&mut dice, patch[0]) >> 7 & 31;
            let thin = [dice.next(), dice.next(), dice.next(), dice.next()].map(|b| b as u8);
            let strands = folded(bend(&mut dice, side[i], 0.6)).map(|c| (c * 255.0 + 0.5) as u8);
            let [a, b, c] = packed(n);
            let [o, p, q] = packed(bend(&mut dice, side[i], 1.5));
            let piece = lone(&mut dice, patch[1]).to_le_bytes();
            four[0].extend([0, 0, 0, kind as u8 | (dice.next() as u8 & 0xe0)]);
            four[1].extend(if dice.one_in(3) {
                [thin[0], thin[1], thin[2], 0]
            } else {
                thin
            });
            four[2].extend([o, p, q, thin[3]]);
            // (A piece without a name is 65,535.)
            four[3].extend(if dice.one_in(6) {
                [piece[0], piece[1], 255, 255]
            } else {
                [piece[0], piece[1], piece[2], 0]
            });
            four[4].extend([0, a, b, c]);
            let strand = lone(&mut dice, patch[2]).to_le_bytes();
            four[5].extend(match kind {
                6 => [strand[0], strand[1], strands[0], strands[1]],
                _ if dice.one_in(8) => [255, 7, strand[2], strand[3]],
                _ => strand,
            });
            marks.extend([0, (lone(&mut dice, patch[3]) >> 9) as u8]);
        }
    }

    // The lamps.
    let mut lamps = vec![0u32; LAMPS * LAMP / 4];
    let mut maps = vec![0u32; MAPS * MAP / 4];
    let mut views = Vec::new();
    let two = |low: f32, high: f32| u32::from(half(low)) | u32::from(half(high)) << 16;
    let eye: V = [0.25, -0.5, 0.125];
    let mut kinds = Vec::new();
    for map in 0..MAPS {
        // Half of them flat, the others round about their lamp.
        let flat = map % 2 == 0;
        let wild = kin == Kin::Wild && dice.one_in(3);
        let none = kin == Kin::Nothings && dice.one_in(3);
        kinds.push(flat);
        let at = &mut maps[map * MAP / 4..][..MAP / 4];
        let fold = !flat && dice.one_in(3);
        let edge = if flat { 256 } else { 128 };
        let slices = match (flat, fold) {
            (true, _) => 1,
            (_, true) => 3,
            _ => 6,
        };
        let res = if none { 0 } else { edge / 128 };
        at[0] = if flat { 3 } else { dice.pick(&[0, 1, 2]) }
            | if dice.one_in(2) { 16 } else { 0 }
            | if dice.one_in(3) { 32 } else { 0 }
            | u32::from(fold) << 6
            | res << 8
            | (if none && dice.one_in(2) {
                0
            } else {
                edge / 128
            }) << 16;
        // (Its first 27 bits name the picture.)
        at[1] = FIRST_MAP + map as u32 | dice.next() << 27;
        let most = [dice.between(0.02, 0.25), dice.between(0.02, 0.25)];
        at[19] = f(if dice.one_in(8) { 0.0 } else { most[0] });
        at[20] = f(if dice.one_in(8) { 0.0 } else { most[1] });
        at[23] = f(1.0 / 12.0);
        at[24] = f(dice.between(0.004, 0.02) * if dice.one_in(2) { -1.0 } else { 1.0 });
        at[25] = f(dice.between(0.0005, 0.004));
        at[28] = f(if none { 0.0 } else { dice.between(0.005, 0.12) }) | dice.next() << 31;
        at[29] = f(dice.between(0.1, 0.3));
        at[30] = f(dice.between(-0.1, 0.1));
        at[31] = f(dice.between(-0.5, 0.2));
        at[32] = f(dice.between(0.02, 0.12));
        at[33] = f(dice.between(-0.6, -0.1));
        if wild {
            let word = dice.pick(&[19, 20, 23, 25, 29, 32, 33]);
            at[word] = dice.pick(&[0x7fc0_0000, 0x7f80_0000, 0xff80_0000]);
        }
        // Things in the way: patches at some share of the light's length, and the open.
        let mut data = Vec::with_capacity((edge * edge * slices) as usize);
        for _ in 0..slices {
            let patch: Vec<f32> = (0..256)
                .map(|_| match dice.next() % 4 {
                    0 => 1.0,
                    1 => dice.between(0.05, 0.3),
                    _ => dice.between(0.2, 0.9),
                })
                .collect();
            for y in 0..edge {
                for x in 0..edge {
                    let p = patch[((y * 16 / edge) * 16 + x * 16 / edge) as usize];
                    data.push(f(if dice.one_in(20) { 1.0 } else { p }));
                }
            }
        }
        let shape = if flat { Shape::Flat } else { Shape::Layers };
        views.push(View {
            place: Place::Heap(FIRST_MAP + map as u32),
            kind: Kind::Picture(shape, Form::R32Float, [edge, edge, slices], bytes(&data)),
        });
    }
    for lamp in 0..LAMPS {
        let none = kin == Kin::Nothings && lamp % 3 != 0;
        let at = &mut lamps[lamp * LAMP / 4..][..LAMP / 4];
        // Near some point of the picture, off its surface.
        let i = loop {
            let i = dice.next() as usize % count;
            if far[i] < 60.0 {
                break i;
            }
        };
        let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
        let point = times(far[i], ray(x, y));
        let off = if none {
            dice.pick(&[0.0, 0.3])
        } else {
            dice.between(0.3, 4.0)
        };
        let mut pos = add(point, times(off, bend(&mut dice, side[i], 1.2)));
        if none && dice.one_in(6) {
            pos = [0.0; 3];
        }
        let kind = (lamp as u32 + dice.next() % 2) % 4;
        let reach = dice.between(3.0, 11.0);
        let axis = if none && dice.one_in(4) {
            [0.0; 3]
        } else {
            unit(add(
                times(-1.0, side[i]),
                times(
                    0.8,
                    [dice.unit() - 0.5, dice.unit() - 0.5, dice.unit() - 0.5],
                ),
            ))
        };
        at[..3].copy_from_slice(&pos.map(f));
        at[3] = two(
            if none && dice.one_in(5) {
                0.0
            } else {
                1.0 / (reach * reach)
            },
            dice.unit(),
        );
        let map = match dice.next() % 6 {
            0 => 511,
            _ => dice.next() as usize % MAPS,
        };
        at[4] = (map as u32) << 9 | dice.next() & 0xfffc_01ff;
        at[5] = two(axis[0], axis[1]);
        let planes = if none {
            dice.pick(&[0, 1, 2])
        } else {
            dice.pick(&[0, 0, 1, 3])
        };
        at[6] = u32::from(half(axis[2]))
            | u32::from(!dice.one_in(3)) << 16
            | u32::from(dice.one_in(5)) << 27
            | u32::from(dice.one_in(2)) << 28
            | kind << 30;
        at[7] = two(dice.between(2.0, 5.0), dice.between(-1.5, 0.2));
        let tube = if none {
            dice.pick(&[0.0, 1.0])
        } else {
            dice.between(0.2, 2.0)
        };
        at[11] = two(if none { 0.0 } else { dice.between(0.02, 0.3) }, tube);
        at[14] = f(dice.between(0.8, 2.0));
        at[15] = u32::from(half(-0.6 / (reach * reach))) | planes << 24;
        at[17] = two(dice.between(0.1, 0.9), dice.between(0.0, 0.3));
        // (A place of 511 is a lamp that casts none.)
        let place = if dice.one_in(16) { 511 } else { lamp as u32 };
        at[21] = place
            | u32::from(half(if dice.one_in(3) {
                0.0
            } else {
                dice.between(0.05, 0.4)
            })) << 17;
        at[23] = two(dice.between(0.5, 3.0), dice.between(0.0, 0.6));
        at[24] = dice.next();
        at[34] = two(0.0, if dice.one_in(6) { 0.0 } else { reach });
        at[35] = dice.next() & 5;
        for plane in 0..planes as usize {
            let n = bend(&mut dice, times(-1.0, axis), 1.4);
            let n = if none && dice.one_in(3) || dot(axis, axis) == 0.0 {
                [0.0; 3]
            } else {
                n
            };
            let w = -dot(n, add(pos, times(-0.3 * dice.unit(), n)));
            at[36 + 8 * plane..][..4].copy_from_slice(&[f(n[0]), f(n[1]), f(n[2]), f(w)]);
            let m = bend(&mut dice, axis, 1.4);
            let w = dice.between(0.2, 1.2);
            at[40 + 8 * plane..][..4].copy_from_slice(&[f(m[0]), f(m[1]), f(m[2]), f(w)]);
        }
        at[127] = dice.next() % 20;
        if kin == Kin::Wild && lamp % 3 != 0 {
            let odd = dice.pick(&[0x7fc0_0000, 0x7f80_0000, 0xff80_0000]);
            match dice.next() % 6 {
                0 => at[dice.next() as usize % 3] = odd,
                1 => at[14] = odd,
                2 => at[3] = odd >> 16,
                3 => at[11] = odd | odd >> 16,
                4 => at[5] = odd,
                _ => at[36 + dice.next() as usize % 8] = odd,
            }
        }
        // The map looks from the lamp along its axis, or the turns of no axis at all.
        if map == 511 {
            continue;
        }
        let z = if dot(axis, axis) == 0.0 {
            [0.0, 1.0, 0.0]
        } else {
            axis
        };
        let x = unit(cross(
            z,
            if z[0].abs() < 0.9 {
                [1.0, 0.0, 0.0]
            } else {
                [0.0, 1.0, 0.0]
            },
        ));
        let y = cross(x, z);
        let at = &mut maps[map * MAP / 4..][..MAP / 4];
        if at[4..7] == [0; 3] {
            let open = if kinds[map] { 0.8 } else { 1.0 };
            let rows = [times(open, x), times(open, y), z];
            for (row, words) in rows.iter().zip([4, 7, 10]) {
                at[words..words + 3].copy_from_slice(&row.map(f));
            }
            // (Half a turn in 13: two lamps share a map, and one of them looks from beside it.)
            let from = add(times(-1.0, pos), times(-1.0, eye));
            at[13..16].copy_from_slice(&from.map(f));
            at[16..19].copy_from_slice(&unit(add(x, times(0.3, y))).map(f));
        }
    }

    // Which lamps a group of points looks at: a first and last word, then the words.
    let words = LAMPS.div_ceil(32) as u32;
    let slice = (groups[0] * groups[1]) as usize;
    let mut lists = vec![0u32; slice * (words as usize + 1)];
    for g in 0..slice {
        lists[g] = match dice.next() % 24 {
            0 => u32::MAX,
            1 => 1 | (words - 1) << 16,
            2 => 1,
            _ => (words - 1) << 16,
        };
        for w in 0..words as usize {
            lists[(w + 1) * slice + g] = match dice.next() % 8 {
                0 => 0,
                1 => u32::MAX,
                _ => dice.next() & dice.next(),
            } & if w as u32 + 1 == words && LAMPS % 32 != 0 {
                (1 << (LAMPS % 32)) - 1
            } else {
                u32::MAX
            };
        }
    }
    let tiles = [groups[0].div_ceil(2), groups[1].div_ceil(2)];
    let mut tile = Vec::new();
    for _ in 0..tiles[0] * tiles[1] {
        tile.push(dice.next() & 0xbf | if dice.one_in(20) { 64 } else { 0 });
    }

    // The rows of constants.
    let mut list = vec![0u32; 40 * 4];
    let mut row = |n: usize, words: [u32; 4]| list[4 * n..4 * n + 4].copy_from_slice(&words);
    row(
        5,
        [COLUMNS, if kin == Kin::NoRoom { 0 } else { BLOCKS }, 8, 0],
    );
    let boxes = 40;
    row(6, [boxes, 0, 0, 0]);
    let fades = if kin == Kin::Nothings {
        [0.1, 0.1]
    } else {
        [0.05, 0.6]
    };
    row(7, [0, 0, f(fades[0]), f(fades[1])]);
    row(
        8,
        [
            0,
            0,
            u32::from(coarse) | if dice.one_in(2) { 8 } else { 0 },
            0,
        ],
    );
    let share = |dice: &mut Dice| f(dice.between(0.5, 3.0));
    row(9, [2, 4, share(&mut dice), 0]);
    row(10, [5, 7, share(&mut dice), 0]);
    row(33, [0, 0, WALKS[0] | 3 << 27, WALKS[1]]);
    let mut view = vec![0u32; 80];
    let mut set = |byte: usize, values: &[f32]| {
        for (n, v) in values.iter().enumerate() {
            view[byte / 4 + n] = f(*v);
        }
    };
    set(8, &[near, 0.0, 1.1, 0.0]);
    set(24, &[0.0, 0.0, 0.0, 1.0]);
    set(40, &[0.0, 0.8, 0.0]);
    let whole = size.map(|s| s as f32);
    set(68, &[whole[0], whole[1], 1.0 / whole[0], 1.0 / whole[1]]);
    set(240, &[0.06, 1.2]);
    set(252, &[0.3, 0.05]);
    set(260, &[0.01]);
    set(272, &[0.8, 1.5, 0.4]);
    let mut frame = vec![0u32; 400];
    frame[308 / 4] = f(0.02);
    frame[1520 / 4] = tick;
    let mut eyes = vec![0u32; 60];
    eyes[55..58].copy_from_slice(&eye.map(f));
    // To the screen: the inverse of the rays above.
    let mut scenery = vec![0u32; 30 * 4];
    let mut row = |n: usize, v: [f32; 4]| scenery[4 * n..4 * n + 4].copy_from_slice(&v.map(f));
    row(12, [0.5, 0.5, -0.5, 0.0]);
    row(22, [1.0 / 1.1, 0.0, 0.0, 0.0]);
    row(23, [0.0, 0.0, 1.0, 1.0]);
    row(24, [0.0, 1.0 / 0.8, 0.0, 0.0]);
    row(25, [0.0, 0.0, -near, 0.0]);
    let mut slack = vec![0u32; 30 * 4];
    slack[26 * 4 + 1] = f(-0.003);
    let mut skin = vec![0u32; 8 * 4];
    skin[12..16].copy_from_slice(&[0, 0, f(0.5), f(3.0)]);
    skin[20..23].copy_from_slice(&[f(1.4), f(0.8), f(1.5)]);
    let mut around = |n: u32, low: f32, high: f32| -> Vec<u32> {
        (0..n).map(|_| f(dice.between(low, high))).collect()
    };
    let axes = around(2048 * 8, -1.0, 1.0);
    let noise: Vec<u8> = (0..64 * 64 * 2).map(|_| dice.next() as u8).collect();
    let grain: Vec<u8> = (0..32 * 32 * 4).map(|_| dice.next() as u8).collect();
    let wet: Vec<u32> = (0..(size[0] * size[1]).div_ceil(32) + 1)
        .map(|_| dice.next() | dice.next())
        .collect();
    let looks: Vec<u32> = (0..64 * 8).map(|_| dice.next()).collect();
    let pieces: Vec<u32> = (0..256 * 12)
        .map(|_| (dice.next() % 64) << 16 | dice.next() & 0xffff)
        .collect();
    let mut block = Vec::new();
    for _ in 0..boxes {
        let low: V = [
            dice.between(-6.0, 5.0),
            dice.between(0.0, 12.0),
            dice.between(-2.0, 3.0),
        ];
        let high = add(
            low,
            [
                dice.between(0.1, 2.0),
                dice.between(0.1, 2.0),
                dice.between(0.1, 2.0),
            ],
        );
        block.extend(low.map(f));
        block.extend(high.map(f));
    }
    // A lamp's part of the picture of numbers begins at its place, in points.
    let places: Vec<u32> = (0..LAMPS as u32)
        .flat_map(|l| [l % ACROSS * groups[0] * 8, l / ACROSS * groups[1] * 8])
        .collect();
    // The walk goes over the depths, those of thin things below 0.
    let mut walks = |shift: f32| {
        let data: Vec<u32> = far
            .iter()
            .map(|&z| {
                let d = 1.0 - near / z
                    + if dice.one_in(6) {
                        shift * dice.unit()
                    } else {
                        0.0
                    };
                f(if dice.one_in(3) { -d } else { d })
            })
            .collect();
        Kind::Picture(
            Shape::Flat,
            Form::R32Float,
            [size[0], size[1], 1],
            bytes(&data),
        )
    };
    for (heap, shift) in WALKS.into_iter().zip([-0.02, -0.06]) {
        let kind = walks(shift);
        views.push(View {
            place: Place::Heap(heap),
            kind,
        });
    }

    let mut scene = Scene {
        views,
        groups: [groups[0], groups[1], 1],
    };
    let flat = |form, data| Kind::Picture(Shape::Flat, form, [size[0], size[1], 1], data);
    scene.list(0, 0, Kind::Raw(maps));
    scene.list(0, 27, Kind::Raw(lamps));
    scene.list(1, 1, Kind::Raw(block));
    scene.list(0, 7, Kind::Raw(looks));
    scene.list(0, 42, Kind::Raw(pieces));
    scene.list(1, 3, Kind::Raw(places));
    scene.list(0, 31, Kind::Raw(axes));
    scene.list(1, 4, Kind::Raw(view));
    scene.list(0, 24, Kind::Raw(frame));
    scene.list(0, 22, Kind::Raw(eyes));
    scene.list(0, 178, Kind::Constants(list));
    scene.list(1, 17, Kind::Constants(scenery));
    scene.list(1, 16, Kind::Constants(slack));
    scene.list(0, 174, Kind::Constants(skin));
    scene.list(0, 13, Kind::Typed(Form::R32Uint, bytes(&wet)));
    scene.list(
        0,
        137,
        Kind::Picture(Shape::Layers, Form::R8, [64, 64, 2], noise),
    );
    scene.list(
        0,
        46,
        Kind::Picture(Shape::Flat, Form::Rgba8, [32, 32, 1], grain),
    );
    scene.list(
        1,
        5,
        Kind::Picture(
            Shape::Flat,
            Form::R32Uint,
            [tiles[0], tiles[1], 1],
            bytes(&tile),
        ),
    );
    scene.list(
        1,
        6,
        Kind::Picture(
            Shape::Volume,
            Form::R32Uint,
            [groups[0], groups[1], words + 1],
            bytes(&lists),
        ),
    );
    scene.list(0, 124, flat(Form::R32Float, bytes(&depth)));
    scene.list(0, 110, flat(Form::R32Float, bytes(&other)));
    for (entry, data) in [73, 94, 109, 125, 146, 158].into_iter().zip(four) {
        scene.list(0, entry, flat(Form::Rgba8, data));
    }
    scene.list(0, 54, flat(Form::Rg8Uint, marks));
    // (Below this spread of its points a group gets one number.)
    let mut counts = vec![0u32; 8];
    counts[3] = f(0.0005);
    scene.list(
        1,
        7,
        Kind::WrittenRaw {
            old: counts,
            typed: true,
        },
    );
    scene.list(
        1,
        8,
        Kind::WrittenRaw {
            old: vec![0x5a5a_5a5a; 3 * LISTED as usize],
            typed: false,
        },
    );
    scene.list(
        1,
        9,
        Kind::WrittenRaw {
            old: vec![0x5a5a_5a5a; 2 * LISTED as usize],
            typed: false,
        },
    );
    let atlas = [COLUMNS * 8, BLOCKS / COLUMNS * 8];
    scene.list(1, 12, Kind::WrittenPicture(Form::R32Uint, atlas));
    scene.list(1, 13, Kind::WrittenPicture(Form::R32Uint, atlas));
    let numbers = [
        groups[0] * ACROSS,
        groups[1] * (LAMPS as u32).div_ceil(ACROSS),
    ];
    scene.list(1, 14, Kind::WrittenPicture(Form::R32Uint, numbers));
    Lit {
        scene,
        size,
        groups,
        coarse,
    }
}

/// What the program wrote of one group of points for one lamp.
#[derive(Clone, Debug, PartialEq)]
enum Tile {
    Untouched,
    One(u32),
    /// Its block in the atlas, both copies.
    Block(Vec<u32>),
}

/// The results in an order of their own: which block a group gets and where it stands in the lists
/// hangs on which group came first.
struct Told {
    counts: Vec<u32>,
    tiles: Vec<Tile>,
    spread: Vec<[u32; 3]>,
    lit: Vec<(u32, Tile)>,
}

impl Lit {
    /// The outputs in the order of their views: counts, two lists, two copies of the atlas, numbers.
    fn told(&self, out: &[Vec<u8>]) -> Told {
        let words = |n: usize| -> Vec<u32> {
            out[n]
                .chunks(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        };
        let [counts, spread, lit, one, two, numbers] = [0, 1, 2, 3, 4, 5].map(words);
        let wide = if self.coarse { 4 } else { 8 };
        let tile = |value: u32| match value {
            0x1111_1111 => Tile::Untouched,
            0..256 => Tile::One(value),
            _ => {
                let index = value - 256;
                let (x, y) = (index % COLUMNS * wide, index / COLUMNS * 8);
                let block = [&one, &two].into_iter().flat_map(|of| {
                    (0..8 * wide).map(move |k| {
                        let at = (y + k / wide) * COLUMNS * 8 + x + k % wide;
                        of.get(at as usize).copied().unwrap_or(u32::MAX)
                    })
                });
                Tile::Block(block.collect())
            }
        };
        let mut spread: Vec<_> = spread
            .chunks(3)
            .take(counts[4].min(LISTED) as usize)
            .map(|c| [c[0], c[1], c[2]])
            .collect();
        spread.sort_unstable();
        let mut lit: Vec<_> = lit
            .chunks(2)
            .take(counts[5].min(LISTED) as usize)
            .map(|c| (c[1], tile(c[0])))
            .collect();
        lit.sort_by_key(|l| l.0);
        Told {
            tiles: numbers.iter().map(|&n| tile(n)).collect(),
            counts,
            spread,
            lit,
        }
    }

    /// Whether the picture cuts points off the group of tile `n` of the numbers.
    fn cut(&self, n: usize) -> bool {
        let wide = (self.groups[0] * ACROSS) as usize;
        let (x, y) = (
            (n % wide) as u32 % self.groups[0],
            (n / wide) as u32 % self.groups[1],
        );
        (x + 1) * 8 > self.size[0] || (y + 1) * 8 > self.size[1]
    }

    /// How far two results are apart, by what they are of. The points of groups the picture cuts stand
    /// by themselves: their neighbours' values are read where no neighbour ran.
    pub fn apart(&self, a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<(&'static str, Apart)> {
        let (a, b) = (self.told(a), self.told(b));
        let mut points = Apart::default();
        let mut cut = Apart::default();
        let mut kinds = Apart::default();
        let mut lists = Apart::default();
        let mut tile = |a: &Tile, b: &Tile, of: &mut Apart| {
            let same = std::mem::discriminant(a) == std::mem::discriminant(b);
            kinds.add(0, if same { 0 } else { 2 });
            match (a, b) {
                (Tile::One(a), Tile::One(b)) => of.add((*a).into(), (*b).into()),
                (Tile::Block(a), Tile::Block(b)) => {
                    for (&a, &b) in a.iter().zip(b) {
                        if self.coarse {
                            of.add((a & 15).into(), (b & 15).into());
                            of.add((a >> 4).into(), (b >> 4).into());
                        } else {
                            of.add(a.into(), b.into());
                        }
                    }
                }
                _ => {}
            }
        };
        for (n, (a, b)) in a.tiles.iter().zip(&b.tiles).enumerate() {
            tile(a, b, if self.cut(n) { &mut cut } else { &mut points });
        }
        for (a, b) in a.counts.iter().zip(&b.counts) {
            lists.add((*a).into(), (*b).into());
        }
        lists.add(a.spread.len() as i64, b.spread.len() as i64);
        lists.add(a.lit.len() as i64, b.lit.len() as i64);
        let names = |l: &[(u32, Tile)]| l.iter().map(|l| l.0).collect::<Vec<_>>();
        lists.add(0, if a.spread == b.spread { 0 } else { 2 });
        lists.add(0, if names(&a.lit) == names(&b.lit) { 0 } else { 2 });
        vec![
            ("points", points),
            ("points of cut groups", cut),
            ("one number or a block", kinds),
            ("lists and counts", lists),
        ]
    }

    /// Tiles with one number, with a block, and entries of the two lists: that a scene has some.
    pub fn found(&self, out: &[Vec<u8>]) -> [usize; 4] {
        let told = self.told(out);
        let ones = told
            .tiles
            .iter()
            .filter(|t| matches!(t, Tile::One(_)))
            .count();
        let blocks = told
            .tiles
            .iter()
            .filter(|t| matches!(t, Tile::Block(_)))
            .count();
        [ones, blocks, told.spread.len(), told.lit.len()]
    }
}
