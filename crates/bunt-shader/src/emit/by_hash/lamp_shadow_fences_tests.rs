//! Translates a small program that hands a value over in group memory and runs its DXIL as a wave
//! of 32, with all the values a host's compiler may let a lane read.
use super::lamp_shadow_fences::{PROGRAMS, TEST_PROGRAM, feed, fenced};
use super::whole_places_tests::records;
use super::*;
use crate::emit::lower::int_image_load_tests::{emit_group_memory_cs, group_memory_cs};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const VCC_LO: u32 = 106;
const EXEC_LO: u32 = 126;
/// What an earlier group left in group memory.
const STALE: u32 = 0xdead_0000;
/// The place lane 0 takes (the first root constant).
const PLACE: u32 = 1234;

/// Lane 0 leaves v1 at byte 16 of group memory behind a branch of its own; every lane reads it
/// where the branch ends.
const HANDOFF: [u32; 10] = [
    0x7e00_0000 | 7 << 17 | 1 << 9 | 128,        // v_mov_b32 v7, 0
    0x7c00_0000 | 0xc2 << 17 | 6 << 9 | 128,     // v_cmp_eq_u32 vcc_lo, 0, v6
    0xbe80_0000 | 24 << 16 | 0x3c << 8 | VCC_LO, // s_and_saveexec_b32 s24, vcc_lo
    0xbf80_0000 | 8 << 16 | 2,                   // s_cbranch_execz +2
    0x36 << 26 | 0x0d << 18 | 16,                // ds_write_b32 v7, v1 offset:16
    1 << 8 | 7,
    0x8000_0000 | 0x10 << 23 | EXEC_LO << 16 | 24 << 8 | EXEC_LO, // s_or_b32 exec_lo, exec_lo, s24
    0x36 << 26 | 0x36 << 18 | 16,                // ds_read_b32 v0, v7 offset:16
    7,
    0xbf80_0000, // s_nop 0
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Val {
    Int(u32),
    /// A word of group memory.
    Word(u32),
    /// A row of the root constants.
    Row(u32),
    Unknown,
}
use Val::{Int, Row, Unknown, Word};

struct Lane {
    /// The block it runs next.
    at: Option<usize>,
    vals: HashMap<usize, Val>,
    /// By word: what it held since this lane's last fence and holds no more. A compiler may take
    /// the lane's read then, as nothing in the lane's own code forbids it.
    before: BTreeMap<u32, BTreeSet<u32>>,
}

/// For each lane the values its read of group memory may give. The lanes run in step, a block
/// at a time in the order the module has them, as a wave does.
fn reads(dxil: &[u8]) -> Vec<BTreeSet<u32>> {
    const MODULE: u64 = 8;
    const CONSTANTS: u64 = 11;
    const FUNCTION: u64 = 12;
    const TYPES: u64 = 17;
    let (mut types, mut void, mut returns) = (0, None, HashMap::new());
    let mut fixed = HashMap::new();
    let mut n = 0;
    let mut blocks: Vec<Vec<(u64, Vec<u64>, usize)>> = vec![Vec::new()];
    for (block, code, ops) in records(dxil) {
        match (block, code) {
            (TYPES, 1 | 19) => {}
            (TYPES, _) => {
                match code {
                    2 => void = Some(types),
                    21 => drop(returns.insert(types, ops[1])),
                    _ => {}
                }
                types += 1;
            }
            (MODULE, 7) => {
                fixed.insert(n, Word(0));
                n += 1;
            }
            (MODULE, 8) => n += 1,
            (CONSTANTS, 1) => {}
            (CONSTANTS, _) => {
                if code == 4 {
                    let v = (ops[0] >> 1) as u32;
                    fixed.insert(n, Int(if ops[0] & 1 == 1 { v.wrapping_neg() } else { v }));
                }
                n += 1;
            }
            (FUNCTION, 1) => {}
            (FUNCTION, _) => {
                let nothing = matches!(code, 10 | 11 | 44)
                    || code == 34 && Some(returns[&ops[2]]) == void;
                let ends = matches!(code, 10 | 11);
                blocks.last_mut().unwrap().push((code, ops, n));
                n += usize::from(!nothing);
                if ends {
                    blocks.push(Vec::new());
                }
            }
            _ => {}
        }
    }
    let mut lanes: Vec<Lane> = (0..32)
        .map(|_| Lane { at: Some(0), vals: HashMap::new(), before: BTreeMap::new() })
        .collect();
    let mut memory: BTreeMap<u32, u32> = BTreeMap::new();
    let mut out = vec![BTreeSet::new(); 32];
    for (b, block) in blocks.iter().enumerate() {
        let here: Vec<usize> = (0..32).filter(|&l| lanes[l].at == Some(b)).collect();
        for (code, ops, n) in block {
            for &l in &here {
                let get = |lanes: &[Lane], k: usize| {
                    let v = n - ops[k] as usize;
                    fixed.get(&v).or_else(|| lanes[l].vals.get(&v)).copied().unwrap_or(Unknown)
                };
                let v = |k: usize| get(&lanes, k);
                let made = match code {
                    2 => match (ops[2], v(0), v(1)) {
                        (0, Int(a), Int(b)) => Int(a.wrapping_add(b)),
                        (1, Int(a), Int(b)) => Int(a.wrapping_sub(b)),
                        (7, Int(a), Int(b)) => Int(a << (b & 31)),
                        (8, Int(a), Int(b)) => Int(a >> (b & 31)),
                        (10, Int(a), Int(b)) => Int(a & b),
                        (11, Int(a), Int(b)) => Int(a | b),
                        _ => Unknown,
                    },
                    26 => match v(0) {
                        Row(0) if ops[1] == 0 => Int(PLACE),
                        _ => Unknown,
                    },
                    28 => match (ops[2], v(0), v(1)) {
                        (32, Int(a), Int(b)) => Int(u32::from(a == b)),
                        (33, Int(a), Int(b)) => Int(u32::from(a != b)),
                        (35, Int(a), Int(b)) => Int(u32::from(a >= b)),
                        _ => Unknown,
                    },
                    3 => Unknown,
                    29 => match v(2) {
                        Int(c) => v(usize::from(c == 0)),
                        _ => Unknown,
                    },
                    43 => match (v(2), v(ops.len() - 1)) {
                        (Word(_), Int(i)) => Word(i),
                        _ => Unknown,
                    },
                    34 => match (v(4), ops.len()) {
                        (Int(111), _) => Int(l as u32),
                        (Int(31), 6) => match v(5) {
                            Int(a) => Int(a.count_ones()),
                            _ => Unknown,
                        },
                        (Int(59), _) => match v(6) {
                            Int(row) => Row(row),
                            _ => Unknown,
                        },
                        (Int(80), _) => {
                            // Group memory is among what the fence orders; no wait is asked for.
                            assert_eq!(v(5), Int(8));
                            lanes[l].before.clear();
                            Unknown
                        }
                        _ => Unknown,
                    },
                    20 => match v(0) {
                        Word(w) => {
                            let now = *memory.entry(w).or_insert(STALE);
                            out[l].insert(now);
                            out[l].extend(lanes[l].before.get(&w).into_iter().flatten());
                            Int(now)
                        }
                        v => panic!("a read at {v:?}"),
                    },
                    44 => {
                        let (Word(w), Int(x)) = (v(0), v(1)) else { panic!("a write") };
                        let old = memory.insert(w, x).unwrap_or(STALE);
                        for (m, lane) in lanes.iter_mut().enumerate() {
                            if m == l {
                                lane.before.remove(&w);
                            } else {
                                lane.before.entry(w).or_default().insert(old);
                            }
                        }
                        continue;
                    }
                    10 => {
                        lanes[l].at = None;
                        continue;
                    }
                    11 => {
                        let to = match ops.len() {
                            1 => ops[0],
                            _ => match get(&lanes, 2) {
                                Int(c) => ops[usize::from(c == 0)],
                                v => panic!("a branch on {v:?}"),
                            },
                        };
                        assert!(to as usize > b, "a loop");
                        lanes[l].at = Some(to as usize);
                        continue;
                    }
                    other => panic!("instruction {other}"),
                };
                lanes[l].vals.insert(*n, made);
            }
        }
    }
    out
}

/// `body` translated where the list holds the program of `entry`, or as the switch off has it.
fn translated(code: &[u8], on: bool, entry: (usize, u64)) -> (Vec<u8>, bool) {
    TEST_PROGRAM.set(Some((on, entry.0, entry.1)));
    let dxil = emit_group_memory_cs(code);
    let mut f = Feed(crate::key_sources::Hasher::new());
    let keyed = feed(code, &mut f);
    assert_eq!(keyed, f.0.finalize() != blake3::Hasher::new().finalize());
    TEST_PROGRAM.set(None);
    (dxil, keyed)
}

fn key(code: &[u8]) -> (usize, u64) {
    (code.len(), code_key(code))
}

#[test]
fn every_lane_reads_the_place_one_lane_left_in_group_memory() {
    let code = group_memory_cs(&HANDOFF);
    let place = BTreeSet::from([PLACE]);

    let (dxil, keyed) = translated(&code, true, key(&code));
    assert!(keyed);
    let got = reads(&dxil);
    for (lane, values) in got.iter().enumerate() {
        assert_eq!(values, &place, "lane {lane}");
    }

    // As every other program is translated: the lane that wrote reads its own write, the others
    // may read what was there before.
    let (dxil, keyed) = translated(&code, true, (0, 0));
    assert!(!keyed);
    let got = reads(&dxil);
    assert_eq!(got[0], place);
    for values in &got[1..] {
        assert_eq!(values, &BTreeSet::from([STALE, PLACE]));
    }
}

#[test]
fn the_switch_and_a_near_miss_leave_translation_and_key_as_they_were() {
    let code = group_memory_cs(&HANDOFF);
    let plain = translated(&code, true, (0, 0));
    let listed = translated(&code, true, key(&code));
    assert!(plain.0 != listed.0 && !plain.1 && listed.1);
    // The switch off.
    assert!(translated(&code, false, key(&code)) == plain);

    // One bit of an instruction that does nothing.
    let mut other = HANDOFF;
    other[9] |= 1;
    let near = group_memory_cs(&other);
    assert_eq!(near.len(), code.len());
    assert!(translated(&near, true, key(&code)) == translated(&near, true, (0, 0)));
    // The same length with another hash, and the same hash with another length.
    let (len, fnv) = key(&code);
    assert!(translated(&code, true, (len, fnv ^ 1)) == plain);
    assert!(translated(&code, true, (len + 4, fnv)) == plain);
}

#[test]
fn a_listed_program_without_group_memory_accesses_changes_in_its_key_alone() {
    // v_mov_b32 v0, v6
    let code = group_memory_cs(&[0x7e00_0000 | 1 << 9 | (256 + 6)]);
    let listed = translated(&code, true, key(&code));
    let plain = translated(&code, true, (0, 0));
    assert!(listed.0 == plain.0 && listed.1 && !plain.1);
}

#[test]
fn the_list_takes_a_program_by_length_and_hash_together() {
    assert_eq!(PROGRAMS.len(), 5);
    for (n, &(len, fnv)) in PROGRAMS.iter().enumerate() {
        assert!(len % 4 == 0 && !PROGRAMS[..n].contains(&(len, fnv)));
        // Another program of that length.
        let code = vec![0; len];
        assert!(!fenced(&code) && !feed(&code, &mut Feed(crate::key_sources::Hasher::new())));
    }
}
