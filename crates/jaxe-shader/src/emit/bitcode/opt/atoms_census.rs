//! Counts for the passes that were not in the first count (`arms_census.rs`): atomics that one lane does for its wave, masks on
//! the way to a view, and what the clean-up leaves of words side by side, negated compares and values made in two arms.
//!
//! The question of the first comes from EngineHook's `one_lane.rs` and `marks.rs` by way of Tequila's `ssa_passes.rs` (both
//! GPL-3.0-or-later): AMD's compiler makes one atomic of those the lanes of a wave do at one address and does not see where
//! the program has done so itself. No line here is theirs.

use std::collections::{HashMap, HashSet};

use super::Ground;
use crate::emit::bitcode::opt::{Effect, Module};
use crate::emit::bitcode::{Bin, Cast, Op, Term, V, pred};

/// What one program has of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Atoms {
    /// Atomics on views, and on group memory.
    pub views: usize,
    pub group: usize,
    /// Of those on views: at one place for the wave, done by one lane at most, and both: gathered twice. Of these, how many have
    /// their answer read, and how many loops deep the deepest is.
    pub one_place: usize,
    pub one_lane: usize,
    pub twice: usize,
    pub answered: usize,
    pub loops: u32,
    /// Views out of the heap, those whose number has a mask of the bits its way to bytes loses right in front of it, and those that
    /// have it ahead of a limit of ours.
    pub handles: usize,
    pub masked: usize,
    pub masked_first: usize,
    /// Loads that could be part of one beside them, compares whose opposite is asked, and values made again where neither place is
    /// above the other.
    pub beside: usize,
    pub opposite: usize,
    pub apart: usize,
}

/// What a gathering costs at the most, by Mesa for an RX 9070 XT (`InterlockedAdd` of 0 or 1 by each lane with its answer read,
/// against one by the first lane): 28 instructions.
pub(super) const GATHERED: usize = 28;

impl Module {
    pub(super) fn atoms(&self, g: &Ground, number: &[u64]) -> Atoms {
        let mut a = Atoms::default();
        let alone = self.blocks_of_one_lane(g);
        let mut made = HashMap::<u64, Vec<usize>>::new();
        for &b in &g.tree.order {
            let varies = |v: V| g.uniform.varies_at(v, b);
            for &i in &self.blocks[b].body {
                let op = &self.insts[i as usize].op;
                match op {
                    Op::AtomicRmw(..) | Op::CmpXchg(..) => a.group += 1,
                    Op::Call(f, args) if self.short(*f).starts_with("atomic") => {
                        a.views += 1;
                        // (an exchange has no sum to be gathered)
                        let sum = self.short(*f).starts_with("atomicBinOp.") && self.int_k(args[2]).map(|k| k.1) != Some(8);
                        let place = if sum { 3..6 } else { 2..5 };
                        let one = sum && !varies(args[1]) && args[place].iter().all(|&v| !varies(v));
                        a.one_place += usize::from(one);
                        a.one_lane += usize::from(alone[b]);
                        if one && alone[b] {
                            a.twice += 1;
                            a.answered += usize::from(!g.readers[i as usize].is_empty());
                            a.loops = a.loops.max(g.deep[b]);
                        }
                    }
                    Op::Call(f, args) if self.short(*f) == "createHandleFromHeap" && !matches!(args[1], V::Const(_)) => {
                        a.handles += 1;
                        let (mut from, mut limited) = (args[1], false);
                        while let Some(x) = self.behind_limit(from) {
                            (from, limited) = (x, true);
                        }
                        // (of a sampler sixteen bytes)
                        let lost = if self.int_k(args[2]).is_some_and(|k| k.1 != 0) { u32::MAX >> 4 } else { u32::MAX >> 5 };
                        let mask = matches!(from, V::Inst(x) if matches!(self.insts[x as usize].op,
                            Op::Bin(Bin::And, x, y) if [x, y].iter().any(|&k| self.int_k(k) == Some((32, u64::from(lost))))));
                        *(if limited { &mut a.masked_first } else { &mut a.masked }) += usize::from(mask);
                    }
                    Op::Bin(Bin::Xor, x, y) => {
                        let negated = |c: V, k: V| {
                            self.int_k(k) == Some((1, 1))
                                && matches!(c, V::Inst(c) if matches!(self.insts[c as usize].op, Op::Cmp(p, ..) if p >= pred::EQ || p == pred::OEQ || p == pred::UNE))
                        };
                        a.opposite += usize::from(negated(*x, *y) || negated(*y, *x));
                    }
                    _ => {}
                }
                let pure = self.class(&g.effects, i) == Effect::Pure && !matches!(op, Op::Extract(..) | Op::Gep(..) | Op::Load(_));
                if pure {
                    let blocks = made.entry(number[i as usize]).or_default();
                    a.apart += usize::from(!blocks.is_empty() && !blocks.iter().any(|&o| g.above(o, b)));
                    blocks.push(b);
                }
            }
            a.beside += self.loads_beside(b);
        }
        a
    }

    /// What a limit of ours on a view's number (`Shader::heap_handle`, a least of two) limits.
    fn behind_limit(&self, v: V) -> Option<V> {
        let args = self.call_args(v, "dx.op.binary.i32")?;
        let [code, x, y] = args else { return None };
        if self.int_k(*code) != Some((32, 40)) {
            return None;
        }
        match (self.int_k(*x), self.int_k(*y)) {
            (None, Some(_)) => Some(*x),
            (Some(_), None) => Some(*y),
            _ => None,
        }
    }

    /// Loads of block `b` through one view for reading, at constant distances within four words of an earlier one.
    fn loads_beside(&self, b: usize) -> usize {
        let mut groups = HashMap::<(V, V), Vec<u32>>::new();
        for &i in &self.blocks[b].body {
            if self.raw_srv_load(i).is_none() {
                continue;
            }
            let Op::Call(_, args) = &self.insts[i as usize].op else { continue };
            let Some((_, mask)) = self.int_k(args[4]) else { continue };
            let (mut from, mut by) = (args[2], 0u32);
            while let V::Inst(x) = from
                && let Op::Bin(Bin::Add, x, y) = self.insts[x as usize].op
            {
                match (self.int_k(x), self.int_k(y)) {
                    (None, Some((_, k))) => (from, by) = (x, by.wrapping_add(k as u32)),
                    (Some((_, k)), None) => (from, by) = (y, by.wrapping_add(k as u32)),
                    _ => break,
                }
            }
            if let Some((_, k)) = self.int_k(from) {
                (from, by) = (args[0], by.wrapping_add(k as u32));
            }
            groups.entry((args[1], from)).or_default().extend((0..mask.count_ones()).map(|n| by.wrapping_add(4 * n) | u32::from(n > 0) << 31));
        }
        let mut less = 0;
        for words in groups.values_mut() {
            // (each load by its first word; the others fill the four)
            let mut loads: Vec<u32> = words.iter().filter(|w| *w >> 31 == 0).copied().collect();
            loads.sort_unstable();
            let all: HashSet<u32> = words.iter().map(|w| w & 0x7fff_ffff).collect();
            let mut start: Option<u32> = None;
            for at in loads {
                match start {
                    Some(s) if at - s < 16 && (s..at).step_by(4).all(|w| all.contains(&w)) => less += 1,
                    _ => start = Some(at),
                }
            }
        }
        less
    }

    /// By block: whether one lane of a wave at the most runs it at a time.
    fn blocks_of_one_lane(&self, g: &Ground) -> Vec<bool> {
        let mut alone = vec![false; self.blocks.len()];
        for &b in &g.tree.order {
            let Some(Term::CondBr(c, yes, no)) = self.blocks[b].term else { continue };
            for (to, holds) in [(yes, true), (no, false)] {
                if yes != no && g.tree.preds[to].len() == 1 && self.for_one_lane(g, c, b, holds, 8) {
                    g.tree.order.iter().filter(|&&x| g.above(to, x)).for_each(|&x| alone[x] = true);
                }
            }
        }
        alone
    }

    /// Whether `c` is `holds` for one lane at the most: the lane whose own number is one that all have, the one with no other lane
    /// below it, or the one whose bit is the only one of a word.
    fn for_one_lane(&self, g: &Ground, c: V, at: usize, holds: bool, deep: u32) -> bool {
        let V::Inst(i) = c else { return false };
        if deep == 0 {
            return false;
        }
        let varies = |v: V| g.uniform.varies_at(v, at);
        let one = |v: V, holds| self.for_one_lane(g, v, at, holds, deep - 1);
        match self.insts[i as usize].op {
            Op::Bin(Bin::Xor, x, y) if self.int_k(y) == Some((1, 1)) => one(x, !holds),
            Op::Bin(Bin::Xor, x, y) if self.int_k(x) == Some((1, 1)) => one(y, !holds),
            Op::Bin(Bin::And, x, y) if holds => one(x, true) || one(y, true),
            Op::Bin(Bin::Or, x, y) if !holds => one(x, false) || one(y, false),
            Op::Cmp(p, x, y) if p == pred::EQ && holds || p == pred::NE && !holds => {
                let by = |v: V, all: V| self.is_lanes_own(g, v, at, 8) && !varies(all) || self.int_k(all).is_some_and(|k| k.1 == 0) && self.counts_below(g, v, at);
                by(x, y) || by(y, x)
            }
            Op::Cmp(p, x, y) if p == pred::NE && holds || p == pred::EQ && !holds => {
                let bit = |v: V, none: V| self.int_k(none).is_some_and(|k| k.1 == 0) && self.is_bit_of_one(g, v, at);
                bit(x, y) || bit(y, x)
            }
            Op::Call(f, _) => holds && self.short(f) == "waveIsFirstLane",
            _ => false,
        }
    }

    /// Whether no two lanes of a wave have the same `v`: their number, or one that differs from it by what all have.
    fn is_lanes_own(&self, g: &Ground, v: V, at: usize, deep: u32) -> bool {
        let V::Inst(i) = v else { return false };
        if deep == 0 {
            return false;
        }
        let own = |v: V| self.is_lanes_own(g, v, at, deep - 1);
        let same = |v: V| !g.uniform.varies_at(v, at);
        if self.is_count_of_lanes(v) {
            return true;
        }
        match self.insts[i as usize].op {
            Op::Call(f, _) => matches!(self.short(f), "waveGetLaneIndex" | "flattenedThreadIdInGroup.i32"),
            // (a wave has no more lanes than that)
            Op::Bin(Bin::And, x, y) => [(x, y), (y, x)].iter().any(|&(v, k)| matches!(self.int_k(k), Some((_, 31 | 63 | 127))) && own(v)),
            Op::Bin(Bin::Add | Bin::Xor, x, y) => own(x) && same(y) || own(y) && same(x),
            Op::Bin(Bin::Sub, x, y) => own(x) && same(y) || same(x) && own(y),
            Op::Cast(Cast::ZExt | Cast::Bitcast, x) => own(x),
            _ => false,
        }
    }

    /// Whether `v` is made of the lane's number and constants alone and differs in each of 32 lanes: the lowering and the clean-up have
    /// more than one form for the count of all lanes below (`v_mbcnt`).
    fn is_count_of_lanes(&self, v: V) -> bool {
        let mut seen = HashSet::new();
        (0..32).all(|lane| self.in_lane(v, lane, 12).is_some_and(|x| seen.insert(x)))
    }

    /// The value of `v` in this lane, where nothing but that decides it.
    fn in_lane(&self, v: V, lane: u32, deep: u32) -> Option<u32> {
        let V::Inst(i) = v else { return self.int_k(v).map(|k| k.1 as u32) };
        let of = |v: V| self.in_lane(v, lane, deep.checked_sub(1)?);
        Some(match &self.insts[i as usize].op {
            Op::Call(f, args) => match (self.short(*f), args.first().and_then(|&k| self.int_k(k)).map(|k| k.1)) {
                ("waveGetLaneIndex", _) => lane,
                ("unaryBits.i32", Some(31)) => of(args[1])?.count_ones(),
                ("binary.i32", Some(39)) => of(args[1])?.max(of(args[2])?),
                ("binary.i32", Some(40)) => of(args[1])?.min(of(args[2])?),
                _ => return None,
            },
            &Op::Bin(how, x, y) => {
                let (x, y) = (of(x)?, of(y)?);
                match how {
                    Bin::Add => x.wrapping_add(y),
                    Bin::Sub => x.wrapping_sub(y),
                    Bin::Mul => x.wrapping_mul(y),
                    Bin::And => x & y,
                    Bin::Or => x | y,
                    Bin::Xor => x ^ y,
                    Bin::Shl => x.checked_shl(y)?,
                    Bin::LShr => x.checked_shr(y)?,
                    _ => return None,
                }
            }
            &Op::Cmp(how, x, y) => {
                let (x, y) = (of(x)?, of(y)?);
                u32::from(match how {
                    pred::EQ => x == y,
                    pred::NE => x != y,
                    pred::IUGT => x > y,
                    pred::IUGE => x >= y,
                    pred::IULT => x < y,
                    pred::IULE => x <= y,
                    _ => return None,
                })
            }
            &Op::Select(c, x, y) => if of(c)? & 1 != 0 { of(x)? } else { of(y)? },
            _ => return None,
        })
    }

    /// Whether `v` is nothing for the first lane alone of those in a word all lanes have: the word's bits below the lane's own, or
    /// their count (`v_mbcnt`).
    fn counts_below(&self, g: &Ground, v: V, at: usize) -> bool {
        let V::Inst(i) = v else { return false };
        let nothing = |v: V| self.int_k(v).is_some_and(|k| k.1 == 0);
        match &self.insts[i as usize].op {
            Op::Bin(Bin::Add | Bin::Or, x, y) => {
                let part = |v: V| nothing(v) || self.counts_below(g, v, at);
                part(*x) && part(*y) && !(nothing(*x) && nothing(*y))
            }
            Op::Bin(Bin::And, x, y) => {
                let of = |word: V, mask: V| !g.uniform.varies_at(word, at) && self.is_mask_below(mask);
                of(*x, *y) || of(*y, *x)
            }
            Op::Call(f, args) => self.short(*f) == "unaryBits.i32" && self.int_k(args[0]) == Some((32, 31)) && self.counts_below(g, args[1], at),
            _ => false,
        }
    }

    /// Whether `v` has the bits below the lane's own, of the first or the second 32 lanes.
    fn is_mask_below(&self, v: V) -> bool {
        let below = |n: u32| if n >= 32 { u32::MAX } else { (1 << n) - 1 };
        let is = |of: fn(u32) -> u32| (0..64).all(|lane| self.in_lane(v, lane, 12) == Some(below(of(lane))));
        is(|lane| lane) || is(|lane| lane.saturating_sub(32))
    }

    /// Whether `v` is the lane's own bit of a word with one bit.
    fn is_bit_of_one(&self, g: &Ground, v: V, at: usize) -> bool {
        let op = |v: V| matches!(v, V::Inst(_)).then(|| match v {
            V::Inst(i) => self.insts[i as usize].op.clone(),
            _ => unreachable!(),
        });
        let Some(Op::Bin(Bin::And, x, y)) = op(v) else { return false };
        let Some(Op::Bin(Bin::LShr, word, by)) = (if self.int_k(y).is_some_and(|k| k.1 == 1) { op(x) } else { None }) else { return false };
        fn one_bit(m: &Module, v: V, deep: u32) -> bool {
            let zero = |v: V| m.int_k(v).is_some_and(|k| k.1 == 0);
            let V::Inst(i) = v else { return m.int_k(v).is_some_and(|k| k.1.is_power_of_two()) };
            deep > 0
                && match m.insts[i as usize].op {
                    Op::Bin(Bin::Shl, one, _) => m.int_k(one).is_some_and(|k| k.1 == 1),
                    Op::Bin(Bin::And, x, y) => one_bit(m, x, deep - 1) || one_bit(m, y, deep - 1),
                    Op::Select(_, x, y) => [x, y].iter().all(|&v| zero(v) || one_bit(m, v, deep - 1)) && !(zero(x) && zero(y)),
                    _ => false,
                }
        }
        !g.uniform.varies_at(word, at) && self.is_lanes_own(g, by, at, 8) && one_bit(self, word, 4)
    }
}

/// The title's ways to let one lane do it, in the console's own words, through the translator: found, and neither an atomic all lanes do
/// nor one at a place of each lane's own.
#[test]
fn an_atomic_of_one_lane_at_one_place_is_found_as_the_translator_writes_it() {
    use crate::emit::direct_views::tests::{container, load};
    const NULL: u32 = 125;
    const EXEC: u32 = 126;
    let mbcnt = |to: u32, mask: u32| [0xD765_0000 | to, 128 << 9 | mask]; // v_mbcnt_lo_u32_b32 to, mask, 0
    let cmpx = |src: u32, v: u32| 0x7C00_0000 | 0xD2 << 17 | v << 9 | src; // v_cmpx_eq_u32 src, v
    let first = [mbcnt(6, 193).to_vec(), vec![0xBE80_0000 | 20 << 16 | 0x13 << 8 | EXEC, cmpx(20, 6)]].concat(); // s_ff1_i32_b32 s20, exec
    let none_below = [mbcnt(6, EXEC).to_vec(), vec![cmpx(128, 6)]].concat();
    // (place: none of its own, or v6 times four)
    let count = |question: &[u32], answered: bool, own_place: bool| {
        let mut code = vec![0xBE81_0380];
        code.extend(load(2, 12, 0x60, NULL)); // s_load_dwordx4 s[12:15], s[0:1], 96
        code.extend([0xBE88_0300 | 2, 0x7E06_0281]); // s_mov_b32 s8, s2; v_mov_b32 v3, 1
        code.extend(mbcnt(7, 193));
        code.push(0x3400_0082 | 8 << 17 | 7 << 9); // v_lshlrev_b32 v8, 2, v7
        let glc = u32::from(answered) << 14;
        let offen = u32::from(own_place) << 12;
        let atomic = [0x38 << 26 | 0x32 << 18 | glc | offen | 8, 0x80 << 24 | 3 << 16 | 3 << 8 | 8]; // buffer_atomic_add v3
        code.extend(question);
        if !question.is_empty() {
            code.push(0xBF88_0002); // s_cbranch_execz past it
        }
        code.extend(atomic);
        code.push(0xBE80_0300 | EXEC << 16 | 193); // s_mov_b32 exec_lo, -1
        code.extend([0x38 << 26 | 0x1C << 18, 0x80 << 24 | 3 << 16 | 3 << 8, 0xBF81_0000]); // buffer_store_dword v3; s_endpgm
        let made = container(&code);
        super::census::atoms_of(&made).expect("counted")
    };
    for question in [&first, &none_below] {
        let found = count(question, true, false);
        assert_eq!((found.views, found.one_place, found.one_lane, found.twice, found.answered), (1, 1, 1, 1, 1), "{found:?}");
        assert_eq!(count(question, false, false).twice, 1);
        let own = count(question, false, true);
        assert_eq!((own.views, own.one_place, own.one_lane, own.twice), (1, 0, 1, 0), "{own:?}");
    }
    let all = count(&[], false, false);
    assert_eq!((all.views, all.one_place, all.one_lane, all.twice), (1, 1, 0, 0), "{all:?}");
}
