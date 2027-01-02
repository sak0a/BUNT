//! Translates small programs and runs the DXIL that comes out, its straight line of code, with
//! the root constants as given.
use super::*;
use crate::emit::lower::int_image_load_tests::emit_image_load_cs;
use std::collections::HashMap;

/// CS_RayPrePass_Opaque_SSR: in the list and without a replacement.
const LISTED: u64 = 0x7168_dd78_1ca7_efb9;
const OTHER: u64 = 0x7168_dd78_1ca7_efb8;

pub(super) const fn vgpr(n: u32) -> u32 {
    256 + n
}
pub(super) const fn vop1(op: u32, dst: u32, src: u32) -> u32 {
    0x7e00_0000 | dst << 17 | op << 9 | src
}
pub(super) const fn vop2(op: u32, dst: u32, src0: u32, vsrc1: u32) -> u32 {
    op << 25 | dst << 17 | vsrc1 << 9 | src0
}
pub(super) const V_MOV_B32: u32 = 0x01;
const V_CVT_F32_U32: u32 = 0x06;
const V_CVT_U32_F32: u32 = 0x07;
const V_ADD_F32: u32 = 0x03;
const V_MUL_LEGACY_F32: u32 = 0x07;
const V_MUL_F32: u32 = 0x08;
const V_FMAC_F32: u32 = 0x2b;
const LITERAL: u32 = 255;

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn fixed(&mut self, n: usize) -> u64 {
        let bit = |at: usize| u64::from(self.data[at / 8] >> (at % 8) & 1);
        let v = (0..n).fold(0, |v, i| v | bit(self.at + i) << i);
        self.at += n;
        v
    }

    fn vbr(&mut self, n: usize) -> u64 {
        let (mut v, mut shift) = (0, 0);
        loop {
            let x = self.fixed(n);
            v |= (x & ((1 << (n - 1)) - 1)) << shift;
            if x >> (n - 1) == 0 {
                return v;
            }
            shift += n - 1;
        }
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(32);
    }
}

/// The records of a DXIL module (the writer abbreviates none): block, code, operands.
pub(super) fn records(dxil: &[u8]) -> Vec<(u64, u64, Vec<u64>)> {
    let start = dxil.windows(4).position(|w| w == b"BC\xc0\xde").unwrap() + 4;
    let mut b = Bits { data: &dxil[start..], at: 0 };
    let (mut open, mut out) = (vec![(0, 2)], Vec::new());
    while let Some(&(block, width)) = open.last() {
        match b.fixed(width) {
            0 => {
                b.align();
                open.pop();
                if open.len() == 1 {
                    break;
                }
            }
            1 => {
                let id = b.vbr(8);
                let width = b.vbr(4) as usize;
                b.align();
                b.fixed(32);
                open.push((id, width));
            }
            3 => {
                let code = b.vbr(6);
                let n = b.vbr(6);
                out.push((block, code, (0..n).map(|_| b.vbr(6)).collect()));
            }
            other => panic!("abbreviation {other}"),
        }
    }
    out
}

/// A value of a running program. `Row` is what a constant buffer's row is loaded as.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    Int(u32),
    Float(f32),
    Row(u32),
    /// What `getDimensions` gives: width, height, nothing, levels.
    Size([u32; 4]),
    /// What a texture load gives, the same in every channel.
    Texel(f32),
    Unknown,
}
use Val::{Float, Int, Row, Size, Texel, Unknown};

/// A square texture: its side, its levels and what a texel (level, x, y) holds.
#[derive(Clone, Copy)]
pub(in crate::emit) struct Texture {
    pub side: u32,
    pub levels: u32,
    pub texel: fn(u32, u32, u32) -> f32,
}

/// What the program of `dxil` stores with its root constants as `input`. A value the store does
/// not need may stay unknown.
pub(in crate::emit) fn run(dxil: &[u8], input: [u32; 4]) -> u32 {
    run_with(dxil, input, None)
}

/// [`run`] with a texture in every view.
pub(in crate::emit) fn run_with(dxil: &[u8], input: [u32; 4], texture: Option<Texture>) -> u32 {
    walk(dxil, input, texture).0.expect("nothing is stored")
}

/// [`run_with`], or none where the lane ends without a store, and how many blocks it went through.
pub(in crate::emit) fn walk(dxil: &[u8], input: [u32; 4], texture: Option<Texture>) -> (Option<u32>, u64) {
    const MODULE: u64 = 8;
    const CONSTANTS: u64 = 11;
    const FUNCTION: u64 = 12;
    const TYPES: u64 = 17;
    let (mut types, mut float, mut void, mut returns) = (0, None, None, HashMap::new());
    let (mut bit, mut of_constants) = (None, 0);
    let all = records(dxil);
    // Per record: the number of the value it makes or would be next. Per block of the function: its first record.
    let (mut numbers, mut next, mut blocks, mut ended) = (Vec::new(), 0, Vec::new(), false);
    for (k, (block, code, ops)) in all.iter().enumerate() {
        if *block == TYPES && !matches!(code, 1 | 19) {
            match code {
                2 => void = Some(types),
                3 => float = Some(types),
                7 if ops[0] == 1 => bit = Some(types),
                21 => drop(returns.insert(types, ops[1])),
                _ => {}
            }
            types += 1;
        }
        numbers.push(next);
        next += usize::from(match (*block, *code) {
            (MODULE, 7 | 8) | (FUNCTION, 2 | 3 | 16 | 26 | 28 | 29) => true,
            (CONSTANTS, code) => code != 1,
            (FUNCTION, 34) => Some(returns[&ops[2]]) != void,
            _ => false,
        });
        if *block == FUNCTION && *code != 1 {
            if ended || blocks.is_empty() {
                blocks.push(k);
            }
            ended = matches!(code, 10 | 11);
        }
    }
    let mut vals = vec![Unknown; next];
    let function = blocks.first().copied().unwrap_or(all.len());
    // (The function's own constants come before its first instruction.)
    let (mut k, mut here, mut from, mut passed) = (0, 0, 0, 1u64);
    while let Some((block, code, ops)) = all.get(k) {
        let (block, code) = (*block, *code);
        let at = numbers[k];
        let val = |k: usize| vals[at - ops[k] as usize];
        if block == FUNCTION && code == 16 {
            // The joins of a block take what the way here brings all at once.
            let joins: Vec<(usize, Val)> = (k..all.len())
                .take_while(|&k| (all[k].0, all[k].1) == (FUNCTION, 16))
                .map(|k| {
                    let way = all[k].2[1..].chunks(2).find(|way| way[1] == from).expect("a way of the join's");
                    let back = (way[0] >> 1) as usize;
                    (numbers[k], vals[if way[0] & 1 == 1 { numbers[k] + back } else { numbers[k] - back }])
                })
                .collect();
            k += joins.len();
            joins.into_iter().for_each(|(at, v)| vals[at] = v);
            continue;
        }
        if block == FUNCTION && code == 10 {
            return (None, passed);
        }
        if block == FUNCTION && code == 11 {
            let to = match ops[..] {
                [to] => to,
                _ => match val(2) {
                    Int(c) => ops[usize::from(c == 0)],
                    v => panic!("a branch on {v:?}"),
                },
            };
            (from, here) = (here, to);
            k = blocks[to as usize];
            passed += 1;
            continue;
        }
        k += 1;
        debug_assert!(block != FUNCTION || k > function || code == 1);
        let made = match (block, code) {
            (TYPES, _) => continue,
            (CONSTANTS, 1) => {
                of_constants = ops[0];
                continue;
            }
            (CONSTANTS, 2) if Some(of_constants) == float => Float(0.0),
            (CONSTANTS, 2) => Int(0),
            // The low bit is the sign.
            (CONSTANTS, 4) => {
                let v = (ops[0] >> 1) as u32;
                let v = if ops[0] & 1 == 1 { v.wrapping_neg() } else { v };
                Int(if Some(of_constants) == bit { v & 1 } else { v })
            }
            (CONSTANTS, 6) => Float(f32::from_bits(ops[0] as u32)),
            (CONSTANTS, _) | (MODULE, 7 | 8) => Unknown,
            (FUNCTION, 1) => continue,
            (FUNCTION, 2) => match (ops[2], val(0), val(1)) {
                (0, Float(a), Float(b)) => Float(a + b),
                (1, Float(a), Float(b)) => Float(a - b),
                (2, Float(a), Float(b)) => Float(a * b),
                (1, Int(a), Int(b)) => Int(a.wrapping_sub(b)),
                (0, Int(a), Int(b)) => Int(a.wrapping_add(b)),
                (2, Int(a), Int(b)) => Int(a.wrapping_mul(b)),
                (7, Int(a), Int(b)) => Int(a << b),
                (10, Int(a), Int(b)) => Int(a & b),
                (11, Int(a), Int(b)) => Int(a | b),
                (12, Int(a), Int(b)) => Int(a ^ b),
                _ => Unknown,
            },
            (FUNCTION, 3) => match (ops[2], val(0)) {
                (3, Float(a)) => Int(a as u32), // fptoui, saturated as D3D has it
                (4, Float(a)) => Int(a as i32 as u32), // fptosi, the same
                (5, Int(a)) => Float(a as f32),
                (6, Int(a)) => Float(a as i32 as f32),
                (11, Int(a)) if Some(ops[1]) == float => Float(f32::from_bits(a)),
                (11, Float(a)) => Int(a.to_bits()),
                _ => Unknown,
            },
            (FUNCTION, 28) => match (ops[2], val(0), val(1)) {
                (1, Float(a), Float(b)) => Int(u32::from(a == b)), // fcmp oeq
                (2, Float(a), Float(b)) => Int(u32::from(a > b)),
                (4, Float(a), Float(b)) => Int(u32::from(a < b)),
                (32, Int(a), Int(b)) => Int(u32::from(a == b)), // icmp eq
                (33, Int(a), Int(b)) => Int(u32::from(a != b)),
                (38, Int(a), Int(b)) => Int(u32::from(a as i32 > b as i32)),
                (40, Int(a), Int(b)) => Int(u32::from((a as i32) < b as i32)),
                (3, Float(a), Float(b)) => Int(u32::from(a >= b)), // fcmp oge
                (5, Float(a), Float(b)) => Int(u32::from(a <= b)), // fcmp ole
                (35, Int(a), Int(b)) => Int(u32::from(a >= b)),    // icmp uge
                (36, Int(a), Int(b)) => Int(u32::from(a < b)),     // icmp ult
                _ => Unknown,
            },
            (FUNCTION, 29) => match val(2) {
                Int(c) => val(usize::from(c == 0)),
                _ => Unknown,
            },
            (FUNCTION, 26) => match val(0) {
                Row(0) => Int(input[ops[1] as usize]),
                Size(of) => Int(of[ops[1] as usize]),
                Texel(x) if ops[1] < 4 => Float(x),
                _ => Unknown,
            },
            // attributes, calling convention, the function's type, the function, its arguments
            (FUNCTION, 34) => {
                let r = match val(4) {
                    Int(46) => match (val(5), val(6), val(7)) {
                        (Float(a), Float(b), Float(c)) => Float(a.mul_add(b, c)),
                        _ => Unknown,
                    },
                    Int(59) => match val(6) {
                        Int(row) => Row(row),
                        _ => Unknown,
                    },
                    Int(op @ (35 | 36 | 39 | 40)) => match (op, val(5), val(6)) {
                        (35, Float(a), Float(b)) => Float(a.max(b)),
                        (36, Float(a), Float(b)) => Float(a.min(b)),
                        (39, Int(a), Int(b)) => Int(a.max(b)), // UMax
                        (40, Int(a), Int(b)) => Int(a.min(b)), // UMin
                        _ => Unknown,
                    },
                    Int(op @ (26 | 27)) => match val(5) {
                        Float(a) if op == 26 => Float(a.round_ties_even()),
                        Float(a) => Float(a.floor()),
                        _ => Unknown,
                    },
                    // WaveReadLaneFirst (`uniform_loads`, on by default on Windows): of the one lane there is.
                    Int(118) => val(5),
                    // Past the last level a view has no size, and a load past an edge gives 0.
                    Int(72) => match (texture, val(6)) {
                        (Some(t), Int(mip)) => {
                            let side = if mip < t.levels { (t.side >> mip).max(1) } else { 0 };
                            Size([side, side, 0, t.levels])
                        }
                        _ => Unknown,
                    },
                    Int(66) => match (texture, val(6), val(7), val(8)) {
                        (Some(t), Int(mip), Int(x), Int(y)) => {
                            let side = if mip < t.levels { (t.side >> mip).max(1) } else { 0 };
                            Texel(if x < side && y < side { (t.texel)(mip, x, y) } else { 0.0 })
                        }
                        _ => Unknown,
                    },
                    Int(140) => match val(8) {
                        Int(v) => return (Some(v), passed),
                        Float(v) => return (Some(v.to_bits()), passed),
                        v => panic!("stores {v:?}"),
                    },
                    _ => Unknown,
                };
                if Some(returns[&ops[2]]) == void {
                    continue;
                }
                r
            }
            _ => continue,
        };
        vals[at] = made;
    }
    panic!("the program has no end");
}

pub(super) fn translated(hash: u64, body: &[u32]) -> Vec<u8> {
    let _hash = enter_hash(hash);
    emit_image_load_cs(body)
}

/// v5 = the width, v6 = the row and v7 = the column as floats, of v1 to v3.
const COORDINATES: [u32; 3] = [
    vop1(V_CVT_F32_U32, 5, vgpr(1)),
    vop1(V_CVT_F32_U32, 6, vgpr(2)),
    vop1(V_CVT_F32_U32, 7, vgpr(3)),
];
/// v0 = the place of a record as the title makes it from the index in v7.
const PLACE: [u32; 3] = [
    vop2(V_MUL_LEGACY_F32, 0, LITERAL, 7),
    3.0f32.to_bits(),
    vop1(V_CVT_U32_F32, 0, vgpr(0)),
];
/// v7 = v5 * v6 + v7.
const INDEX: u32 = vop2(V_FMAC_F32, 7, vgpr(5), 6);

/// Width, row, column.
const PIXELS: [[u32; 4]; 9] = [
    [1920, 0, 0, 0],
    [1920, 0, 1, 0],
    [2560, 1439, 2559, 0],
    [3840, 1456, 1366, 0], // index 5,592,406, the last with an exact product
    [3840, 1456, 1367, 0],
    [3840, 1456, 1369, 0],
    [3840, 2159, 3838, 0],
    [3840, 2159, 3839, 0],
    [4096, 4095, 4095, 0], // index 2^24 - 1
];

#[test]
fn a_ray_records_place_is_whole_in_the_listed_programs() {
    let forms: [&[u32]; 4] = [
        &[&COORDINATES[..], &[INDEX], &PLACE].concat(),
        // The product and the sum apart, and the factor on the other side.
        &[
            &COORDINATES[..],
            &[
                vop2(V_MUL_F32, 5, vgpr(6), 5),
                vop2(V_ADD_F32, 7, vgpr(7), 5),
                vop1(V_MOV_B32, 4, LITERAL),
                3.0f32.to_bits(),
                vop2(V_MUL_F32, 0, vgpr(7), 4),
                PLACE[2],
            ],
        ]
        .concat(),
        // The width a float already, as a constant buffer gives it: v4 = 3840.0.
        &[
            &COORDINATES[1..],
            &[vop1(V_MOV_B32, 5, LITERAL), 3840.0f32.to_bits(), INDEX],
            &PLACE,
        ]
        .concat(),
        // An index that is read again as it is.
        &[&COORDINATES[..], &[INDEX], &PLACE, &[vop1(V_CVT_U32_F32, 3, vgpr(7))]].concat(),
    ];
    let mut rounded = 0;
    for (n, form) in forms.iter().enumerate() {
        let (listed, other) = (translated(LISTED, form), translated(OTHER, form));
        for pixel in PIXELS {
            let [width, row, column, _] = pixel;
            if n == 2 && width != 3840 {
                continue;
            }
            let index = width * row + column;
            assert_eq!(run(&listed, pixel), 3 * index, "form {n}, {pixel:?}");
            // Any other program computes what the title's instructions do.
            let title = (3.0 * index as f32) as u32;
            assert_eq!(run(&other, pixel), title, "form {n}, {pixel:?}");
            assert_eq!(title == 3 * index, index <= 5_592_406 || index % 2 == 0, "{pixel:?}");
            rounded += u32::from(title != 3 * index);
        }
    }
    assert_eq!(rounded, 4 * 3 + 3);
}

#[test]
fn a_listed_programs_other_products_keep_the_titles_arithmetic() {
    let column = |x: f32| [vop1(V_MOV_B32, 7, LITERAL), x.to_bits()];
    for (what, body) in [
        // 3.0 * 1.5 converts to 4; three times the whole 1 is 3.
        ("a number that is no index", [&column(1.5)[..], &PLACE].concat()),
        (
            "a column that is not whole",
            [&COORDINATES[..2], &column(0.5), &[INDEX], &PLACE].concat(),
        ),
        ("another factor", {
            let place = [PLACE[0], 2.5f32.to_bits(), PLACE[2]];
            [&COORDINATES[..], &[INDEX], &place].concat()
        }),
        (
            "a sum without a width",
            [&COORDINATES[1..], &[vop2(V_ADD_F32, 7, vgpr(6), 7)], &PLACE].concat(),
        ),
        ("a product turned to a signed integer", {
            let place = [PLACE[0], PLACE[1], vop1(0x08, 0, vgpr(0))];
            [&COORDINATES[..], &[INDEX], &place].concat()
        }),
    ] {
        assert!(translated(LISTED, &body) == translated(OTHER, &body), "{what}");
    }
}

#[test]
fn only_the_listed_programs_are_keyed_apart() {
    let key = |hash: u64| {
        let mut f = Feed(blake3::Hasher::new());
        (whole_places::feed(hash, &mut f), f.0.finalize())
    };
    let nothing = blake3::Hasher::new().finalize();
    assert_eq!(key(OTHER), (false, nothing));
    assert_eq!(key(0), (false, nothing));
    let list = whole_places::PROGRAMS;
    assert_eq!(list.len(), 25);
    assert!(list.is_sorted_by(|a, b| a < b));
    for &hash in list {
        let (any, digest) = key(hash);
        assert!(any && digest != nothing, "{hash:016x}");
    }
}

/// Writers and readers of one record are translated programs and replacements: `shaders/replace`
/// has to count as the rule does.
#[test]
fn the_replacements_of_listed_programs_number_records_in_whole_numbers() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../shaders/replace");
    let mut replaced = 0;
    for hash in whole_places::PROGRAMS {
        let Ok(text) = std::fs::read_to_string(format!("{dir}/{hash:016x}.compute.hlsl")) else {
            continue;
        };
        replaced += 1;
        assert!(text.contains("3u * uint(_"), "{hash:016x}: the shader half of this change is missing");
    }
    assert_eq!(replaced, 12);
}
