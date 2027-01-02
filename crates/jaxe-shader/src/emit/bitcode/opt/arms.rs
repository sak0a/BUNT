//! `JAXE_ARMS_ONCE`: code that stands in both arms of a branch, once behind them.
//!
//! The console's compiler writes what follows `a || b` again for each way to it. Where the lanes of
//! a wave part at the branch, the card runs both arms one after the other, and such a piece twice.
//! Here the two are found in the finished module, as what they are: a piece is a block with all it
//! dominates, and its twin one that goes the same ways by the same instructions ([`Module::twins`]).
//! Values the two are not given alike come in by a join, if they are numbers.
//!
//! Before that each test that is asked again right behind its answer goes where the answer is known
//! ([`Module::nest_arms`]): the console's code runs the lanes of an `else` after those of its `if`,
//! past the place where the two meet, so that the translation has two ifs one after the other.
//!
//! The idea is EngineHook's (`improve/twins.rs` and `again.rs`, GPL-3.0-or-later, 3.2). It works on a program of
//! nested ifs before it is written, this on blocks and joins. No line is theirs.
//!
//! What may stand in a piece, so that the same operations run on the same values in the same order
//! on each lane's way:
//! - Arithmetic, reads, and stores to views and outputs. Nothing is moved past a store.
//! - No barrier, atomic, group memory, discard, ray query or read of a buffer the program can write: what
//!   other lanes do there is not a lane's own matter. The console ran the lanes of an `else` after those of its `if`, so
//!   neither is an `else` put beside an `if` where one reads what the other may write.
//! - No operation over the wave but the first lane's value of what is the same in all lanes of it:
//!   other lanes run with a lane behind the arms than did in one.
//! - No read that takes its level from the quad but one of a place known above the branch: a lane
//!   whose neighbour went the other way would get another level.
//! - A view is one made from the same slot in both, and that slot the same for the whole wave.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use std::hash::Hasher;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Effect, Module, NEW, Tree, signed};
use crate::emit::bitcode::pairs::idoms;
use crate::emit::bitcode::uniform::Uniformity;
use crate::emit::bitcode::FxHasher;
use crate::emit::bitcode::{Bin, Const, Op, Term, TypeDef, V, for_each_operand, map_operands, pred, successors};

const NONE: usize = usize::MAX;
/// Pairs of blocks looked at in one program, at most.
const LOOKS: usize = 40_000;
/// Pieces written once in one program, at most.
const MOST: usize = 64;
/// Instructions made again ahead of a join for one value, at most.
const RISE: usize = 8;
/// A piece has to win more than this ([`Twins::gain`]).
const LEAST: isize = 12;

/// The programs `JAXE_ARMS_ONCE` names.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Every,
    /// By the first digits of their hash: these, and how many bits stand behind them.
    Some(Vec<(u64, u32)>),
}

impl Asked {
    /// `1`: every program. Hashes, of eight digits or more, with commas between: those. Anything else: none.
    fn of(word: &str) -> Option<Self> {
        if word.trim() == "1" {
            return Some(Self::Every);
        }
        let hash = |w: &str| {
            let w = w.trim();
            let digits = (8..=16).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_hexdigit());
            digits.then(|| (u64::from_str_radix(w, 16).expect("digits"), 64 - 4 * w.len() as u32))
        };
        word.split(',').map(hash).collect::<Option<_>>().map(Self::Some)
    }

    fn names(&self, hash: u64) -> bool {
        match self {
            Self::Every => true,
            Self::Some(all) => all.iter().any(|&(first, rest)| hash >> rest == first),
        }
    }
}

/// Whether the program is to have its pieces in two arms written once.
pub(in crate::emit) fn on(hash: u64) -> bool {
    #[cfg(test)]
    if let Some(on) = tests::ON.get() {
        return on;
    }
    static ASKED: std::sync::OnceLock<Option<Asked>> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| Asked::of(&std::env::var("JAXE_ARMS_ONCE").unwrap_or_default())).as_ref().is_some_and(|a| a.names(hash))
}

static MADE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Programs looked through so far, those that had such pieces, and the pieces.
pub fn made() -> [u64; 3] {
    MADE.each_ref().map(|n| n.load(Ordering::Relaxed))
}

/// The module as the search needs it: who dominates whom, the loops, where each value is made and
/// read, what each call does and what is alike in a wave.
struct Ground {
    tree: Tree,
    /// Preorder number of a block in the dominator tree and the last one below it.
    span: Vec<[usize; 2]>,
    /// The header of the innermost loop a block is in.
    header: Vec<usize>,
    /// How many loops it is in.
    deep: Vec<u32>,
    /// The block of each instruction and its place there (joins stand ahead of all).
    home: Vec<[usize; 2]>,
    /// The instructions that read each instruction.
    readers: Vec<Vec<u32>>,
    effects: Vec<Effect>,
    uniform: Uniformity,
    /// What a piece that begins in a block can win at most ([`Twins::gain`]).
    most: Vec<isize>,
    /// By instruction: what it does, whatever it is given, then that with those it is made of, one, two and three deep.
    shape: Vec<[u64; 4]>,
}

impl Ground {
    fn of(m: &Module) -> Self {
        let tree = m.dominator_tree();
        let n = m.blocks.len();
        let mut span = vec![[NONE, 0]; n];
        let (mut stack, mut next) = (vec![(0usize, false)], 0);
        while let Some((b, done)) = stack.pop() {
            if done {
                span[b][1] = next - 1;
                continue;
            }
            span[b][0] = next;
            next += 1;
            stack.push((b, true));
            stack.extend(tree.children[b].iter().map(|&c| (c, false)));
        }
        let (mut header, mut deep) = (vec![NONE; n], vec![0; n]);
        for &h in &tree.order {
            let mut work: Vec<usize> = tree.preds[h]
                .iter()
                .copied()
                .filter(|&p| span[h][0] <= span[p][0] && span[p][0] <= span[h][1])
                .collect();
            if work.is_empty() {
                continue;
            }
            let mut body = HashSet::from([h]);
            while let Some(b) = work.pop() {
                if body.insert(b) {
                    work.extend(&tree.preds[b]);
                }
            }
            // (an inner loop's header comes later in this order, and its blocks with it)
            for b in body {
                header[b] = h;
                deep[b] += 1;
            }
        }
        let mut home = vec![[NONE, 0]; m.insts.len()];
        let mut readers = vec![Vec::new(); m.insts.len()];
        for &b in &tree.order {
            let block = &m.blocks[b];
            for &i in &block.phis {
                home[i as usize] = [b, 0];
            }
            for (at, &i) in block.body.iter().enumerate() {
                home[i as usize] = [b, at + 1];
            }
            for &i in block.phis.iter().chain(&block.body) {
                for_each_operand(&m.insts[i as usize].op, |v| {
                    if let V::Inst(v) = v {
                        readers[v as usize].push(i);
                    }
                });
            }
        }
        let mut shape: Vec<[u64; 4]> = (0..m.insts.len() as u32).map(|i| [m.form(i); 4]).collect();
        for deep in 1..4 {
            let of = |v: V| match v {
                V::Inst(i) => shape[i as usize][deep - 1],
                _ => 0,
            };
            let next: Vec<u64> = (0..m.insts.len())
                .map(|i| {
                    let op = &m.insts[i].op;
                    let mut all = Vec::new();
                    for_each_operand(op, |v| all.push(of(v)));
                    if m.commutes(i as u32) {
                        all.sort_unstable();
                    }
                    let mut h = FxHasher::default();
                    h.add(m.form(i as u32));
                    // (what a join is given says little: its ways may stand in another order)
                    all.iter().filter(|_| !matches!(op, Op::Phi(_))).for_each(|&x| h.add(x));
                    h.finish()
                })
                .collect();
            shape.iter_mut().zip(next).for_each(|(s, x)| s[deep] = x);
        }
        let effects = m.effects();
        let mut most = vec![0; n];
        for &b in tree.order.iter().rev() {
            let block = &m.blocks[b];
            let reads = block.body.iter().filter(|&&i| m.class(&effects, i) == Effect::Reads).count();
            most[b] = (block.phis.len() + block.body.len() + 3 * reads + 1) as isize + tree.children[b].iter().map(|&c| most[c]).sum::<isize>();
        }
        Ground {
            tree,
            span,
            header,
            deep,
            home,
            readers,
            effects,
            uniform: m.uniformity(),
            most,
            shape,
        }
    }

    /// Whether `a` dominates `b`.
    fn above(&self, a: usize, b: usize) -> bool {
        b != NONE && self.span[a][0] != NONE && (self.span[a][0]..=self.span[a][1]).contains(&self.span[b][0])
    }

    /// The blocks `b` dominates, itself too.
    fn blocks(&self, b: usize) -> usize {
        self.span[b][1] + 1 - self.span[b][0]
    }
}

/// The ways into a block that asks what is known on them.
struct Again {
    block: usize,
    /// The block before it, and the answer if it is known there.
    ways: Vec<(usize, Option<bool>)>,
}

/// How a reader takes two values that stand at the same place in the twins.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    /// By a join, if it must.
    Any,
    /// They must be one value.
    Equal,
    /// And made above the branch.
    Above,
}

/// What two values that stand at the same place in the twins become.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// They are one.
    Same,
    /// They are made alike: once, behind the arms.
    Once,
    /// A join brings them.
    Join,
    /// As the node they are handed on from ([`Node::through`]).
    Through,
    /// The pieces are no twins.
    Apart,
}

struct Node {
    pair: (V, V),
    state: State,
    /// One value, whichever way a lane came.
    equal: bool,
    /// A join may bring it.
    joins: bool,
    /// First lanes of two values that are each the same in all lanes that run there: the node of those two.
    through: Option<usize>,
    /// By the place of an operand: the node of the two that stand there.
    needs: Vec<(usize, usize, Need)>,
}

/// A piece that stands twice.
pub(super) struct Twins {
    /// The two blocks they begin in. What of these is no twin stays there.
    pub a: usize,
    pub b: usize,
    /// The block the two ways part in.
    pub split: usize,
    /// The blocks of the first and their twins.
    pub to: BTreeMap<usize, usize>,
    /// Where both go on.
    pub exits: BTreeSet<usize>,
    nodes: Vec<Node>,
    /// The nodes the pieces are made of.
    used: Vec<bool>,
    /// By block: the node of its branch's condition.
    asked: BTreeMap<usize, usize>,
    /// By exit and its join, and by block the exit is left to from: the node of the value.
    left: BTreeMap<(u32, usize), usize>,
    /// What would have kept them apart, had it been asked for.
    pub why: BTreeSet<&'static str>,
    /// Instructions, reads of memory among them, and joins that bring values.
    pub once: usize,
    pub reads: usize,
    pub joins: usize,
    /// Instructions made again ahead of the joins.
    pub again: usize,
}

impl Twins {
    /// The node that stands for this one.
    fn at(&self, mut n: usize) -> usize {
        while self.nodes[n].state == State::Through {
            n = self.nodes[n].through.expect("handed on from one");
        }
        n
    }

    /// Instructions less, with a read for four and two for each join.
    fn gain(&self) -> isize {
        self.once as isize + 3 * self.reads as isize - 2 * self.joins as isize - self.again as isize
    }
}

/// How a lane can come from the branch to behind the twins.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Ways {
    /// By one of the two only.
    Both,
    /// Or past them, to where both go on.
    Past,
    /// Or elsewhere.
    Apart,
}

/// Calls that look at the quad.
const QUAD: [&str; 8] =
    ["sample.", "sampleBias.", "sampleCmp.", "sampleCmpBias.", "calculateLOD.", "derivCoarse", "derivFine", "quad"];
/// Stores that are a lane's own matter.
const STORES: [&str; 6] =
    ["textureStore.", "bufferStore.", "rawBufferStore.", "storeOutput.", "storeVertexOutput.", "storePrimitiveOutput."];

/// What a comparison of two whole numbers of one width says.
fn compare(p: u8, (bits, a): (u32, u64), (_, b): (u32, u64)) -> Option<bool> {
    let (x, y) = (signed(bits, a), signed(bits, b));
    Some(match p {
        pred::EQ => a == b,
        pred::NE => a != b,
        pred::IUGT => a > b,
        pred::IUGE => a >= b,
        pred::IULT => a < b,
        pred::IULE => a <= b,
        pred::SGT => x > y,
        pred::SGE => x >= y,
        pred::SLT => x < y,
        pred::SLE => x <= y,
        _ => return None,
    })
}

impl Module {
    /// Sends each way into a block that only joins values and asks straight to where its answer leads, where the answer is
    /// known on that way. Only where the ifs then stand in each other: it is known on all ways, or the ways on which it is
    /// go where both answers meet. How many such blocks there were, and the values they joined.
    pub(super) fn nest_arms(&mut self) -> [usize; 2] {
        let mut done = [0; 2];
        for _ in 0..64 {
            let found = self.asked_again();
            if found.is_empty() {
                break;
            }
            let mut touched = HashSet::new();
            for asked in found {
                let Some(Term::CondBr(_, yes, no)) = self.blocks[asked.block].term else { continue };
                let near: Vec<usize> = asked.ways.iter().map(|w| w.0).chain([asked.block, yes, no]).collect();
                // (what the rest was found by is out of date there until the next round)
                if near.iter().any(|b| touched.contains(b)) {
                    continue;
                }
                done[0] += 1;
                done[1] += self.blocks[asked.block].phis.len();
                touched.extend(near);
                self.send_on(&asked, yes, no);
            }
        }
        done
    }

    /// The arms as the search takes them: each `else` beside its `if`, and where several ways end in one place, they end
    /// there, not each pair of them in a block of its own ahead of it. What [`Self::nest_arms`] says.
    pub(super) fn plain_arms(&mut self, passes: u32) -> [usize; 2] {
        let asked = self.nest_arms();
        self.tidy_joins(passes);
        self.end_together();
        self.merge_linear_blocks();
        asked
    }

    /// Takes out the blocks that do nothing but hand on what they join to the joins of the next.
    fn end_together(&mut self) {
        loop {
            let tree = self.dominator_tree();
            let readers = self.readers(&tree);
            let found = tree.order.iter().copied().find(|&b| {
                let Some(Term::Br(to)) = self.blocks[b].term else { return false };
                let ways = &tree.preds[b];
                // (no loop's head, nor what goes ahead of one: a loop has one way in)
                let plain = b != 0 && self.blocks[b].body.is_empty() && !ways.is_empty()
                    && [b, to].iter().all(|&h| tree.preds[h].iter().all(|&p| !Self::dominates(&tree.idom, h, p)));
                let handed = |p: u32| {
                    let n = self.blocks[to].phis.iter().filter(|&&q| {
                        matches!(&self.insts[q as usize].op, Op::Phi(all) if all.contains(&(V::Inst(p), b)))
                    });
                    n.count() as u32 == readers[p as usize]
                };
                plain
                    && ways.iter().all(|p| !tree.preds[to].contains(p) && ways.iter().filter(|q| *q == p).count() == 1)
                    && self.blocks[b].phis.iter().all(|&p| handed(p))
            });
            let Some(b) = found else { break };
            let Some(Term::Br(to)) = self.blocks[b].term else { break };
            let joined = std::mem::take(&mut self.blocks[b].phis);
            for n in 0..self.blocks[to].phis.len() {
                let q = self.blocks[to].phis[n] as usize;
                let Op::Phi(mut all) = self.insts[q].op.clone() else { continue };
                let Some(at) = all.iter().position(|w| w.1 == b) else { continue };
                let (v, _) = all.remove(at);
                let of = |p: usize| match v {
                    V::Inst(i) if joined.contains(&i) => match &self.insts[i as usize].op {
                        Op::Phi(ways) => ways.iter().find(|w| w.1 == p).expect("a value for each way").0,
                        _ => v,
                    },
                    _ => v,
                };
                all.extend(tree.preds[b].iter().map(|&p| (of(p), p)));
                self.insts[q].op = Op::Phi(all);
            }
            for &p in &tree.preds[b] {
                match &mut self.blocks[p].term {
                    Some(Term::Br(s)) => *s = to,
                    Some(Term::CondBr(_, s, r)) => {
                        for s in [s, r] {
                            if *s == b {
                                *s = to;
                            }
                        }
                    }
                    _ => {}
                }
            }
            self.blocks[b].term = None;
        }
    }

    /// Whether one of these instructions reads a buffer the program can write, and whether one writes one. Group memory and
    /// atomics do both. (A texture that is written is read at the lane's own pixel, for the channels that stay: what
    /// another lane wrote there is not to be had without a wait, on the console as here.)
    fn shares<'a>(&self, effects: &[Effect], all: impl IntoIterator<Item = &'a u32>) -> [bool; 2] {
        let mut does = [false; 2];
        for &i in all {
            let [reads, writes] = match &self.insts[i as usize].op {
                Op::Load(_) => [self.class(effects, i) != Effect::Pure, false],
                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => [true; 2],
                Op::Call(f, args) => {
                    let name = self.short(*f);
                    if name.starts_with("atomic") || name == "barrier" {
                        [true; 2]
                    } else if name.starts_with("bufferLoad.") || name.starts_with("rawBufferLoad.") {
                        [!self.only_read(args[1]), false]
                    } else {
                        [false, name.starts_with("bufferStore.") || name.starts_with("rawBufferStore.")]
                    }
                }
                _ => continue,
            };
            does = [does[0] | reads, does[1] | writes];
        }
        does
    }

    /// Whether the view is one the program can only read.
    fn only_read(&self, handle: V) -> bool {
        let Some([_, _, V::Const(k)]) = self.call_args(handle, "dx.op.annotateHandle") else { return false };
        // (ResourceProperties: bit 12 of the first word is a view that can be written)
        matches!(&self.consts[*k as usize].1, Const::Aggregate(w) if matches!(self.int_k(V::Const(w[0])), Some((_, k)) if k & 0x1000 == 0))
    }

    /// Whether what stands between the block above `b` and it reads what the sides of `b` may write, or the other way round.
    fn mixes(&self, tree: &Tree, effects: &[Effect], b: usize) -> bool {
        let (top, mut ahead, mut behind) = (tree.idom[b], HashSet::new(), HashSet::new());
        let mut work = tree.preds[b].clone();
        while let Some(x) = work.pop() {
            if x != top && ahead.insert(x) {
                work.extend(&tree.preds[x]);
            }
        }
        work.extend(successors(self.blocks[b].term).iter());
        while let Some(x) = work.pop() {
            if x != b && Self::dominates(&tree.idom, b, x) && behind.insert(x) {
                work.extend(successors(self.blocks[x].term).iter());
            }
        }
        let of = |blocks: &HashSet<usize>| self.shares(effects, blocks.iter().flat_map(|&x| &self.blocks[x].body));
        let ([r, w], [s, v]) = (of(&ahead), of(&behind));
        w && s || r && v
    }

    /// How often each instruction is read.
    fn readers(&self, tree: &Tree) -> Vec<u32> {
        let mut readers = vec![0u32; self.insts.len()];
        let mut read = |v: V| {
            if let V::Inst(v) = v {
                readers[v as usize] += 1;
            }
        };
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                for_each_operand(&self.insts[i as usize].op, &mut read);
            }
            if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
                read(c);
            }
        }
        readers
    }

    /// What the block makes for others but the branch it ends in, if it makes anything by more than arithmetic: none, or
    /// whether only the joins of `to`, straight behind it, read of it.
    fn asks_alone(&self, effects: &[Effect], readers: &[u32], b: usize, to: Option<usize>) -> bool {
        let mut here = HashMap::new();
        let mut read = |v: V| *here.entry(v).or_insert(0u32) += 1;
        for &i in &self.blocks[b].body {
            if self.class(effects, i) != Effect::Pure {
                return false;
            }
            for_each_operand(&self.insts[i as usize].op, &mut read);
        }
        if let Some(Term::CondBr(c, ..)) = self.blocks[b].term {
            read(c);
        }
        for &p in to.iter().flat_map(|&to| &self.blocks[to].phis) {
            if let Op::Phi(all) = &self.insts[p as usize].op {
                all.iter().filter(|w| w.1 == b).for_each(|w| read(w.0));
            }
        }
        self.blocks[b].body.iter().all(|&i| here.get(&V::Inst(i)).copied().unwrap_or(0) == readers[i as usize])
    }

    fn asked_again(&self) -> Vec<Again> {
        let effects = self.effects();
        let tree = self.dominator_tree();
        let readers = self.readers(&tree);
        let meets = self.meeting(&tree);
        let mut at = vec![NONE; self.blocks.len()];
        for (n, &b) in tree.order.iter().enumerate() {
            at[b] = n;
        }
        let mut found = Vec::new();
        for &b in &tree.order {
            let Some(Term::CondBr(c, yes, no)) = self.blocks[b].term else { continue };
            let ways = &tree.preds[b];
            // (a loop's header is asked again on each turn)
            if b == 0 || yes == no || yes == b || no == b || ways.len() < 2
                || ways.iter().any(|&p| at[p] >= at[b])
                || (1..ways.len()).any(|n| ways[..n].contains(&ways[n]))
            {
                continue;
            }
            let ways: Vec<_> = ways.iter().map(|&p| (p, self.answer(&tree, p, b, c))).collect();
            let has = |x: Option<bool>| ways.iter().any(|w| w.1 == x);
            // (those who still come to the block go on from it as they did, so what it makes may be read there)
            let (nested, rest) = match (has(Some(true)), has(Some(false)), has(None)) {
                (true, true, false) => (true, None),
                (true, false, true) => (meets[b] == yes || self.is_end(yes), Some(no)),
                (false, true, true) => (meets[b] == no || self.is_end(no), Some(yes)),
                _ => (false, None),
            };
            if nested && self.asks_alone(&effects, &readers, b, rest) && !self.mixes(&tree, &effects, b) {
                found.push(Again { block: b, ways });
            }
        }
        found
    }

    /// The block behind each that every way from it to an end goes through, or none.
    fn meeting(&self, tree: &Tree) -> Vec<usize> {
        let end = self.blocks.len();
        let mut back = vec![Vec::new(); end + 1];
        for &b in &tree.order {
            let next = successors(self.blocks[b].term);
            if next.is_empty() {
                back[end].push(b);
            }
            for &s in next.iter() {
                back[s].push(b);
            }
        }
        idoms(&back, end)
    }

    /// What `c` is on the way from `from` to `to`, if the branches above say so.
    fn answer(&self, tree: &Tree, from: usize, to: usize, c: V) -> Option<bool> {
        if let Some((_, k)) = self.int_k(c) {
            return Some(k != 0);
        }
        let mut known = HashMap::new();
        let mut learn = |b: usize, to: usize| {
            if let Some(Term::CondBr(c, yes, no)) = self.blocks[b].term
                && yes != no
            {
                let mut work = vec![(c, to == yes)];
                while let Some((c, holds)) = work.pop() {
                    let V::Inst(i) = c else { continue };
                    if known.insert(i, holds).is_some() {
                        continue;
                    }
                    match self.insts[i as usize].op {
                        Op::Bin(Bin::And, a, b) if holds => work.extend([(a, true), (b, true)]),
                        Op::Bin(Bin::Or, a, b) if !holds => work.extend([(a, false), (b, false)]),
                        _ => work.extend(self.bool_not(c).map(|x| (x, !holds))),
                    }
                }
            }
        };
        learn(from, to);
        let mut b = from;
        while b != 0 {
            if let [p] = tree.preds[b][..] {
                learn(p, b);
            }
            b = tree.idom[b];
        }
        self.holds(&known, c, [from, to], 8)
    }

    /// The bits of a whole number that `v` is on the way from `from` to `to`, which may join it.
    fn number_from(&self, v: V, from: usize, to: usize) -> Option<(u32, u64)> {
        if let V::Inst(i) = v
            && self.blocks[to].phis.contains(&i)
            && let Op::Phi(all) = &self.insts[i as usize].op
        {
            return self.int_k(all.iter().find(|w| w.1 == from)?.0);
        }
        self.int_k(v)
    }

    fn holds(&self, known: &HashMap<u32, bool>, c: V, [from, to]: [usize; 2], deep: u32) -> Option<bool> {
        let V::Inst(i) = c else { return self.int_k(c).map(|k| k.1 != 0) };
        if let Some(&x) = known.get(&i) {
            return Some(x);
        }
        if deep == 0 {
            return None;
        }
        let of = |v| self.holds(known, v, [from, to], deep - 1);
        // (the block may join the answers themselves, or numbers that stand for them)
        if self.blocks[to].phis.contains(&i)
            && let Op::Phi(all) = &self.insts[i as usize].op
        {
            return of(all.iter().find(|w| w.1 == from)?.0);
        }
        if let Op::Cmp(p, a, b) = self.insts[i as usize].op
            && let (Some(a), Some(b)) = (self.number_from(a, from, to), self.number_from(b, from, to))
        {
            return compare(p, a, b);
        }
        if let Some(x) = self.bool_not(c) {
            return of(x).map(|x| !x);
        }
        match self.insts[i as usize].op {
            Op::Bin(Bin::And, a, b) if self.int_bits(self.insts[i as usize].ty) == Some(1) => match (of(a), of(b)) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), x) | (x, Some(true)) => x,
                _ => None,
            },
            Op::Bin(Bin::Or, a, b) if self.int_bits(self.insts[i as usize].ty) == Some(1) => match (of(a), of(b)) {
                (Some(true), _) | (_, Some(true)) => Some(true),
                (Some(false), x) | (x, Some(false)) => x,
                _ => None,
            },
            _ => None,
        }
    }

    fn send_on(&mut self, asked: &Again, yes: usize, no: usize) {
        let b = asked.block;
        let joined = std::mem::take(&mut self.blocks[b].phis);
        let mut made = Vec::new();
        for (answer, to) in [(Some(true), yes), (Some(false), no), (None, NONE)] {
            let ways: Vec<usize> = asked.ways.iter().filter(|w| w.1 == answer).map(|w| w.0).collect();
            if ways.is_empty() {
                continue;
            }
            // A block for those who go there: its joins, and straight on.
            let at = if answer.is_none() { b } else { self.new_block() };
            let values: Vec<V> = joined
                .iter()
                .map(|&p| {
                    let Op::Phi(all) = &self.insts[p as usize].op else { unreachable!("a join") };
                    let some = all.iter().copied().filter(|w| ways.contains(&w.1)).collect();
                    let new = self.phi(at, self.insts[p as usize].ty);
                    self.set_phi(new, some);
                    new
                })
                .collect();
            if answer.is_some() {
                self.blocks[at].term = Some(Term::Br(to));
                for &p in &ways {
                    if let Some(Term::Br(t) | Term::CondBr(_, t, _)) = &mut self.blocks[p].term
                        && *t == b
                    {
                        *t = at;
                    }
                    if let Some(Term::CondBr(_, _, t)) = &mut self.blocks[p].term
                        && *t == b
                    {
                        *t = at;
                    }
                }
            }
            made.push((at, to, values));
        }
        let stays = made.iter().any(|m| m.0 == b);
        // What the block handed on to the two comes from the new ones too.
        for (at, to, values) in &made {
            if *to == NONE {
                continue;
            }
            for n in 0..self.blocks[*to].phis.len() {
                let p = self.blocks[*to].phis[n];
                if let Op::Phi(all) = &mut self.insts[p as usize].op
                    && let Some(&(v, _)) = all.iter().find(|w| w.1 == b)
                {
                    let v = joined.iter().position(|&j| V::Inst(j) == v).map_or(v, |n| values[n]);
                    all.push((v, *at));
                }
            }
        }
        if !stays {
            self.blocks[b].body.clear();
            for to in [yes, no] {
                for n in 0..self.blocks[to].phis.len() {
                    let p = self.blocks[to].phis[n];
                    if let Op::Phi(all) = &mut self.insts[p as usize].op {
                        all.retain(|w| w.1 != b);
                    }
                }
            }
            self.blocks[b].term = None;
        }
        self.read_again(&joined, &made);
    }

    /// Everything that read one of `joined` reads what of `made` reaches it, with joins where ways meet.
    fn read_again(&mut self, joined: &[u32], made: &[(usize, usize, Vec<V>)]) {
        let reached = self.reached();
        let mut ways = vec![Vec::new(); self.blocks.len()];
        for (b, _) in reached.iter().enumerate().filter(|r| *r.1) {
            for &s in successors(self.blocks[b].term).iter() {
                if !ways[s].contains(&b) {
                    ways[s].push(b);
                }
            }
        }
        for (n, &old) in joined.iter().enumerate() {
            let old = V::Inst(old);
            let mut at: HashMap<usize, V> = made.iter().map(|m| (m.0, m.2[n])).collect();
            let mut open = Vec::new();
            for b in 0..self.blocks.len() {
                if !reached[b] {
                    continue;
                }
                let block = self.blocks[b].clone();
                for &i in &block.phis {
                    let Op::Phi(all) = &self.insts[i as usize].op else { continue };
                    for (k, (_, from)) in all.clone().into_iter().enumerate().filter(|w| w.1.0 == old) {
                        let v = self.reaching(old, from, &ways, &mut at, &mut open);
                        let Op::Phi(all) = &mut self.insts[i as usize].op else { continue };
                        all[k].0 = v;
                    }
                }
                let mut reads = matches!(block.term, Some(Term::CondBr(c, ..)) if c == old);
                for &i in &block.body {
                    for_each_operand(&self.insts[i as usize].op, |v| reads |= v == old);
                }
                if !reads {
                    continue;
                }
                let v = self.reaching(old, b, &ways, &mut at, &mut open);
                for &i in &block.body {
                    map_operands(&mut self.insts[i as usize].op, |x| {
                        if *x == old {
                            *x = v;
                        }
                    });
                }
                if let Some(Term::CondBr(c, ..)) = &mut self.blocks[b].term
                    && *c == old
                {
                    *c = v;
                }
            }
            while let Some((b, phi)) = open.pop() {
                let all = ways[b].iter().map(|&p| (self.reaching(old, p, &ways, &mut at, &mut open), p)).collect();
                self.set_phi(phi, all);
            }
        }
    }

    /// The value at the end of block `b`. A join made for it is in `open` until its ways are filled in.
    fn reaching(
        &mut self,
        old: V,
        mut b: usize,
        ways: &[Vec<usize>],
        at: &mut HashMap<usize, V>,
        open: &mut Vec<(usize, V)>,
    ) -> V {
        let mut passed = Vec::new();
        let v = loop {
            if let Some(&v) = at.get(&b) {
                break v;
            }
            passed.push(b);
            match ways[b][..] {
                [p] => b = p,
                // (nothing comes from above the block it was made in)
                [] => break self.undef(self.type_of(old)),
                _ => {
                    let phi = self.phi(b, self.type_of(old));
                    open.push((b, phi));
                    break phi;
                }
            }
        };
        at.extend(passed.into_iter().map(|b| (b, v)));
        v
    }

    /// An instruction without the values it takes.
    fn form(&self, i: u32) -> u64 {
        let inst = &self.insts[i as usize];
        let mut h = FxHasher::default();
        let (kind, more) = match &inst.op {
            Op::Bin(o, ..) => (1, *o as u64),
            Op::Cast(c, _) => (2, *c as u64),
            Op::Cmp(p, ..) => (3, u64::from(*p)),
            Op::Select(..) => (4, 0),
            Op::Extract(_, n) => (5, u64::from(*n)),
            Op::Call(f, _) => (6, u64::from(*f)),
            Op::Phi(all) => (7, all.len() as u64),
            Op::Gep(..) => (8, 0),
            Op::Load(_) => (9, 0),
            Op::Store(..) => (10, 0),
            Op::AtomicRmw(o, ..) => (11, *o as u64),
            Op::CmpXchg(..) => (12, 0),
        };
        for x in [u64::from(inst.ty.0), kind, more] {
            h.add(x);
        }
        let commutes = self.commutes(i);
        let mut constants = 0u64;
        for_each_operand(&inst.op, |v| {
            let x = match v {
                V::Const(c) => 2 + u64::from(c),
                V::Global(g) => 1 << 40 | u64::from(g),
                V::Func(f) => 1 << 41 | u64::from(f),
                V::Inst(_) => 1,
            };
            if commutes { constants = constants.wrapping_add(x.wrapping_mul(x)) } else { h.add(x) }
        });
        h.add(constants);
        h.finish()
    }

    /// Whether it gives the same bits with its two operands exchanged: whole numbers alone (of two values that are no
    /// numbers a card hands on one or the other).
    fn commutes(&self, i: u32) -> bool {
        let whole = |v: V| matches!(self.types[self.type_of(v).0 as usize], TypeDef::Int(_));
        match &self.insts[i as usize].op {
            Op::Bin(Bin::Add | Bin::Mul | Bin::And | Bin::Or | Bin::Xor, a, _) => whole(*a),
            Op::Cmp(pred::EQ | pred::NE, ..) => true,
            _ => false,
        }
    }

    /// The value itself where `v` is the first lane's of one that is the same in all lanes that run there.
    fn first_lane_of(&self, g: &Ground, v: V) -> Option<V> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else { return None };
        let same = self.short(*f).starts_with("waveReadLaneFirst.") && !g.uniform.varies_at(args[1], g.home[i as usize][0]);
        same.then(|| args[1])
    }

    fn short(&self, f: u32) -> &str {
        let name = &self.funcs[f as usize].name;
        name.strip_prefix("dx.op.").unwrap_or(name)
    }

    /// Whether a join may bring values of this type.
    fn is_number(&self, v: V) -> bool {
        matches!(
            self.types[self.type_of(v).0 as usize],
            TypeDef::Int(_) | TypeDef::Float | TypeDef::Double | TypeDef::Half
        )
    }

    /// Whether the call may take a value there that is no constant.
    fn takes_values(&self, name: &str, at: usize, arg: V) -> bool {
        let float = matches!(
            self.types[self.type_of(arg).0 as usize],
            TypeDef::Float | TypeDef::Half | TypeDef::Double
        );
        let places = match name.split('.').next().unwrap_or(name) {
            _ if at == 0 => return false,
            "unary" | "unaryBits" | "binary" | "tertiary" | "quaternary" | "binaryWithTwoOuts" | "makeDouble"
            | "isSpecialFloat" | "legacyF16ToF32" | "legacyF32ToF16" | "dot2" | "dot3" | "dot4" => return true,
            "bufferLoad" | "rawBufferLoad" => 2..4,
            "bufferStore" | "rawBufferStore" => 2..8,
            "cbufferLoadLegacy" => 2..3,
            "textureLoad" => 2..6,
            "textureStore" => 2..9,
            "storeOutput" => 4..5,
            "storeVertexOutput" | "storePrimitiveOutput" => 4..6,
            _ => return float,
        };
        places.contains(&at)
    }

    /// What keeps the call at `u` from standing in a piece, and how it takes its arguments.
    fn call_needs(&self, g: &Ground, u: u32, name: &str, args: &[V]) -> (Option<&'static str>, Need) {
        if QUAD.iter().any(|q| name.starts_with(q)) {
            return (None, Need::Above);
        }
        match self.class(&g.effects, u) {
            // (the lane's own number, whoever runs with it)
            _ if name == "waveGetLaneIndex" || name == "waveGetLaneCount" => (None, Need::Any),
            Effect::Writes if !STORES.iter().any(|s| name.starts_with(s)) => {
                let why = match name.split('.').next().unwrap_or(name) {
                    "discard" => "discard",
                    "barrier" => "barrier",
                    n if n.starts_with("atomic") => "atomic",
                    _ => "other calls",
                };
                (Some(why), Need::Any)
            }
            Effect::Lanes => {
                let at = g.home[u as usize][0];
                let same = name.starts_with("waveReadLaneFirst") && !g.uniform.varies_at(args[1], at);
                ((!same).then_some("wave"), Need::Equal)
            }
            Effect::Reads if self.shares(&g.effects, [&u])[0] => (Some("written memory"), Need::Any),
            _ if name == "createHandleFromHeap" => {
                let marked = self.int_value(args[3]).is_some_and(|x| x != 0);
                let varies = g.uniform.varies_at(args[1], g.home[u as usize][0]);
                ((varies && !marked).then_some("view"), Need::Equal)
            }
            _ if name == "createHandleFromBinding" => (None, Need::Equal),
            _ => (None, Need::Any),
        }
    }

    /// The pairs of operands of two instructions that are alike but for these, or none. `why` gets
    /// what keeps them from being moved though alike; without it they are then not alike.
    fn alike(
        &self,
        g: &Ground,
        to: &BTreeMap<usize, usize>,
        (u, v): (u32, u32),
        mut why: Option<&mut BTreeSet<&'static str>>,
    ) -> Option<Vec<(usize, (V, V), Need)>> {
        let (x, y) = (&self.insts[u as usize], &self.insts[v as usize]);
        if x.ty != y.ty || x.flags != y.flags || self.fast.scoped(u) != self.fast.scoped(v) {
            return None;
        }
        let any = |of: &[(V, V)]| Some(of.iter().enumerate().map(|(n, &p)| (n, p, Need::Any)).collect());
        // Two operands that may be exchanged: as they go together.
        let two = |a: V, b: V, c: V, d: V| {
            let like = |x: V, y: V| match (x, y) {
                _ if x == y => 5,
                (V::Inst(x), V::Inst(y)) => {
                    let (x, y) = (g.shape[x as usize], g.shape[y as usize]);
                    (0..4).take_while(|&k| x[k] == y[k]).count()
                }
                _ => 0,
            };
            if self.commutes(u) && like(a, d) + like(b, c) > like(a, c) + like(b, d) {
                any(&[(a, d), (b, c)])
            } else {
                any(&[(a, c), (b, d)])
            }
        };
        let mut stop = |what: &'static str| match &mut why {
            Some(why) => {
                why.insert(what);
                false
            }
            None => true,
        };
        match (&x.op, &y.op) {
            (Op::Bin(o, a, b), Op::Bin(q, c, d)) if o == q => two(*a, *b, *c, *d),
            (Op::Cmp(o, a, b), Op::Cmp(q, c, d)) if o == q && self.type_of(*a) == self.type_of(*c) => two(*a, *b, *c, *d),
            (Op::Cast(o, a), Op::Cast(q, c)) if o == q && self.type_of(*a) == self.type_of(*c) => any(&[(*a, *c)]),
            (Op::Select(a, b, c), Op::Select(d, e, f)) => any(&[(*a, *d), (*b, *e), (*c, *f)]),
            (Op::Extract(a, n), Op::Extract(c, k)) if n == k => any(&[(*a, *c)]),
            (Op::Phi(a), Op::Phi(c)) if a.len() == c.len() => a
                .iter()
                .enumerate()
                .map(|(n, &(p, from))| {
                    let from = to.get(&from)?;
                    let q = c.iter().find(|q| q.1 == *from)?;
                    Some((n, (p, q.0), Need::Any))
                })
                .collect(),
            (Op::Gep(t, a, i), Op::Gep(s, c, k)) if t == s && i.len() == k.len() => {
                let all = [(*a, *c)].into_iter().chain(i.iter().copied().zip(k.iter().copied()));
                Some(all.enumerate().map(|(n, p)| (n, p, if n == 0 { Need::Equal } else { Need::Any })).collect())
            }
            (Op::Load(a), Op::Load(c)) => {
                let constant = self.class(&g.effects, u) == Effect::Pure;
                (constant || !stop("group memory")).then(|| vec![(0, (*a, *c), Need::Any)])
            }
            (Op::Store(a, b), Op::Store(c, d)) => {
                (!stop("group memory")).then(|| vec![(0, (*a, *c), Need::Any), (1, (*b, *d), Need::Any)])
            }
            (Op::AtomicRmw(o, a, b), Op::AtomicRmw(q, c, d)) if o == q => {
                (!stop("group memory")).then(|| vec![(0, (*a, *c), Need::Any), (1, (*b, *d), Need::Any)])
            }
            (Op::Call(f, a), Op::Call(h, c)) if f == h && a.len() == c.len() => {
                let name = self.short(*f);
                let (what, need) = self.call_needs(g, u, name, a);
                if what.is_some_and(&mut stop) {
                    return None;
                }
                let mut out = Vec::with_capacity(a.len());
                for (at, (&p, &q)) in a.iter().zip(c).enumerate() {
                    if p == q && matches!(p, V::Const(_) | V::Func(_) | V::Global(_)) {
                        continue;
                    }
                    let fixed = matches!(p, V::Const(_)) || matches!(q, V::Const(_));
                    if fixed && !self.takes_values(name, at, p) {
                        return None;
                    }
                    let need = if need == Need::Above && p != q && !stop("quad") {
                        Need::Any
                    } else if self.is_number(p) || need != Need::Any {
                        need
                    } else {
                        Need::Equal
                    };
                    out.push((at, (p, q), need));
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// Whether the blocks begin twins. With `lenient` also such as may not be moved: what keeps them
    /// is then in `why`.
    fn twins(&self, g: &Ground, a: usize, b: usize, lenient: bool) -> Option<Twins> {
        // The same ways through both.
        let mut to = BTreeMap::from([(a, b)]);
        let mut back = HashMap::from([(b, a)]);
        let mut exits = BTreeSet::new();
        let mut work = vec![(a, b)];
        while let Some((x, y)) = work.pop() {
            // (to go to an end of the program is to end it)
            let [p, q] = [x, y].map(|b| match self.blocks[b].term {
                Some(Term::Br(s)) if self.is_end(s) => Some(Term::Ret),
                term => term,
            });
            let ways = match (p, q) {
                (Some(Term::Br(s)), Some(Term::Br(t))) => vec![(s, t)],
                (Some(Term::CondBr(_, s, r)), Some(Term::CondBr(_, t, q))) => vec![(s, t), (r, q)],
                (Some(Term::Ret), Some(Term::Ret)) => vec![],
                _ => return None,
            };
            for (s, t) in ways {
                match (g.above(a, s), g.above(b, t)) {
                    _ if s == a || t == b => return None,
                    (true, true) => match (to.get(&s), back.get(&t)) {
                        (Some(&t2), Some(&s2)) if t2 == t && s2 == s => {}
                        (None, None) => {
                            to.insert(s, t);
                            back.insert(t, s);
                            work.push((s, t));
                        }
                        _ => return None,
                    },
                    (false, false) if s == t => {
                        exits.insert(s);
                    }
                    // (an end of the program is as good as another)
                    (false, false) if self.is_end(s) && self.is_end(t) => {}
                    _ => return None,
                }
            }
        }
        if to.len() != g.blocks(a) || to.len() != g.blocks(b) {
            return None;
        }

        // What they have in common, from what they leave behind up to where they differ.
        let mut out = Twins {
            a,
            b,
            split: g.tree.common(a, b),
            to,
            exits,
            nodes: Vec::new(),
            used: Vec::new(),
            asked: BTreeMap::new(),
            left: BTreeMap::new(),
            why: BTreeSet::new(),
            once: 0,
            reads: 0,
            joins: 0,
            again: 0,
        };
        let mut known = HashMap::<(V, V), usize>::new();
        let mut twin = HashMap::<u32, u32>::new();
        let mut todo = Vec::new();
        let mut node = |out: &mut Twins, todo: &mut Vec<usize>, u: V, v: V| {
            *known.entry((u, v)).or_insert_with(|| {
                let joins = u != v && self.type_of(u) == self.type_of(v) && self.is_number(u) && self.risen(g, a, u).is_some() && self.risen(g, b, v).is_some();
                let state = if u == v { State::Same } else { State::Once };
                out.nodes.push(Node { pair: (u, v), state, equal: true, joins, through: None, needs: Vec::new() });
                todo.push(out.nodes.len() - 1);
                out.nodes.len() - 1
            })
        };
        // (the last writes of the first blocks; of the others all)
        let mut writes = Vec::new();
        let acts = |x: usize| {
            self.blocks[x].body.iter().copied().filter(|&i| self.class(&g.effects, i) == Effect::Writes).collect::<Vec<_>>()
        };
        for (&x, &y) in &out.to.clone() {
            let (p, q) = (acts(x), acts(y));
            if x != a && p.len() != q.len() {
                return None;
            }
            for (&u, &v) in p.iter().rev().zip(q.iter().rev()) {
                writes.push((x, node(&mut out, &mut todo, V::Inst(u), V::Inst(v))));
            }
            if let (Some(Term::CondBr(c, ..)), Some(Term::CondBr(d, ..))) = (self.blocks[x].term, self.blocks[y].term) {
                let n = node(&mut out, &mut todo, c, d);
                out.asked.insert(x, n);
            }
        }
        for s in out.exits.clone() {
            for &p in &self.blocks[s].phis {
                let Op::Phi(ways) = &self.insts[p as usize].op else { return None };
                for &(u, x) in ways {
                    let Some(y) = out.to.get(&x) else { continue };
                    let v = ways.iter().find(|w| w.1 == *y)?.0;
                    let n = node(&mut out, &mut todo, u, v);
                    out.left.insert((p, x), n);
                }
            }
        }
        let ways = std::mem::take(&mut out.to);
        while let Some(n) = todo.pop() {
            let Node { pair: (u, v), state: State::Once, .. } = out.nodes[n] else { continue };
            // What the first lane is asked for though all have it is what they have.
            let (p, q) = (self.first_lane_of(g, u), self.first_lane_of(g, v));
            if p.is_some() || q.is_some() {
                let of = node(&mut out, &mut todo, p.unwrap_or(u), q.unwrap_or(v));
                out.nodes[n].through = Some(of);
                if p.is_none() || q.is_none() {
                    self.apart(&mut out.nodes[n]);
                    continue;
                }
            }
            let pairs = match (u, v) {
                (V::Inst(u), V::Inst(v)) => {
                    let ([x, at], [y, to]) = (g.home[u as usize], g.home[v as usize]);
                    let placed = ways.get(&x) == Some(&y) && (x != a || at > 0 && to > 0);
                    // (one twin each: what is made once cannot be two things)
                    let free = placed && *twin.entry(u).or_insert(v) == v;
                    free.then(|| self.alike(g, &ways, (u, v), lenient.then_some(&mut out.why))).flatten()
                }
                _ => None,
            };
            match pairs {
                Some(pairs) => {
                    let needs = pairs.into_iter().map(|(at, (u, v), need)| (at, node(&mut out, &mut todo, u, v), need)).collect();
                    out.nodes[n].needs = needs;
                }
                None => self.apart(&mut out.nodes[n]),
            }
        }

        out.to = ways;

        // Until nothing more falls.
        loop {
            self.fall(&mut out);
            let bad = |n: usize| out.nodes[out.at(n)].state == State::Apart;
            if out.asked.values().chain(out.left.values()).any(|&n| bad(n))
                || writes.iter().any(|&(x, n)| x != a && out.nodes[n].state != State::Once)
            {
                return None;
            }
            out.used = vec![false; out.nodes.len()];
            let mut work: Vec<usize> = out.asked.values().chain(out.left.values()).copied().collect();
            work.extend(writes.iter().filter(|&&(_, n)| out.nodes[n].state == State::Once).map(|w| w.1));
            while let Some(n) = work.pop() {
                let n = out.at(n);
                if !std::mem::replace(&mut out.used[n], true) && out.nodes[n].state == State::Once {
                    work.extend(out.nodes[n].needs.iter().map(|k| k.1));
                }
            }
            let stuck = self.stuck(g, &out);
            if stuck.is_empty() {
                break;
            }
            stuck.into_iter().for_each(|n| self.apart(&mut out.nodes[n]));
        }

        // A store that now waits for the lanes of both arms, where one of them reads what may be written ahead of it.
        let kept = |side: usize| {
            let of = out.nodes.iter().enumerate().filter(|&(n, node)| out.used[n] && node.state == State::Once);
            of.filter_map(move |(_, node)| match [node.pair.0, node.pair.1][side] {
                V::Inst(i) => Some(i),
                _ => None,
            })
            .collect::<HashSet<u32>>()
        };
        let (first, second) = (kept(0), kept(1));
        if self.shares(&g.effects, &first)[1] {
            let arms = g.tree.order.iter().filter(|&&x| g.above(out.split, x) && x != out.split);
            let stays = arms.flat_map(|&x| &self.blocks[x].body).filter(|i| !first.contains(i) && !second.contains(i));
            if self.shares(&g.effects, stays)[0] {
                if !lenient {
                    return None;
                }
                out.why.insert("written memory");
            }
        }

        let (mut firsts, mut again) = (HashSet::new(), HashSet::new());
        for (_, node) in out.nodes.iter().enumerate().filter(|&(n, _)| out.used[n]) {
            match (node.state, node.pair.0) {
                (State::Once, V::Inst(u)) if firsts.insert(u) => {
                    out.once += 1;
                    out.reads += usize::from(self.class(&g.effects, u) == Effect::Reads);
                }
                (State::Join, _) => {
                    out.joins += 1;
                    for (root, v) in [(a, node.pair.0), (b, node.pair.1)] {
                        again.extend(self.risen(g, root, v).into_iter().flatten().map(|i| (root, i)));
                    }
                }
                _ => {}
            }
        }
        out.once += out.to.len() - 1;
        out.again = again.len();
        Some(out)
    }

    /// What has to be made again at the end of block `root` to have the value there, in order: nothing for one that is made
    /// in it or above. None where it cannot be had: it may only be arithmetic on such values, and little of it.
    fn risen(&self, g: &Ground, root: usize, v: V) -> Option<Vec<u32>> {
        fn rise(m: &Module, g: &Ground, root: usize, v: V, out: &mut Vec<u32>) -> Option<()> {
            let V::Inst(i) = v else { return Some(()) };
            let at = g.home[i as usize][0];
            if at == root || !g.above(root, at) || out.contains(&i) {
                return Some(());
            }
            let op = &m.insts[i as usize].op;
            let plain = match op {
                // (a division by zero is not to be made where it was not)
                Op::Bin(o, a, _) => !matches!(o, Bin::UDiv | Bin::URem | Bin::SDiv) || m.int_bits(m.type_of(*a)).is_none(),
                Op::Cast(..) | Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
                Op::Call(f, _) => ["unary", "binary", "tertiary", "dot", "legacyF", "isSpecialFloat"].iter().any(|n| m.short(*f).starts_with(n)),
                _ => false,
            };
            if !plain || out.len() >= RISE {
                return None;
            }
            let mut all = Vec::new();
            for_each_operand(op, |v| all.push(v));
            all.into_iter().try_for_each(|v| rise(m, g, root, v, out))?;
            out.push(i);
            (out.len() <= RISE).then_some(())
        }
        let mut out = Vec::new();
        rise(self, g, root, v, &mut out)?;
        Some(out)
    }

    /// Whether the block only ends the program.
    fn is_end(&self, b: usize) -> bool {
        let block = &self.blocks[b];
        block.phis.is_empty() && block.body.is_empty() && matches!(block.term, Some(Term::Ret))
    }

    fn apart(&self, n: &mut Node) {
        n.state = match n.through {
            Some(_) => State::Through,
            None if n.joins => State::Join,
            None => State::Apart,
        };
        n.equal = false;
    }

    /// What needs something that cannot be had falls too.
    fn fall(&self, out: &mut Twins) {
        loop {
            let mut changed = false;
            for n in 0..out.nodes.len() {
                if out.nodes[n].state != State::Once {
                    continue;
                }
                let kid = |k: usize| &out.nodes[out.at(k)];
                let has = out.nodes[n].needs.iter().all(|&(_, k, need)| match need {
                    Need::Any => kid(k).state != State::Apart,
                    Need::Equal => kid(k).equal,
                    Need::Above => kid(k).state == State::Same,
                });
                if !has {
                    self.apart(&mut out.nodes[n]);
                    changed = true;
                } else if out.nodes[n].equal && !out.nodes[n].needs.iter().all(|&(_, k, _)| kid(k).equal) {
                    out.nodes[n].equal = false;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// The nodes that cannot leave the two first blocks: something that stays there reads them, or
    /// they would go past a store, or a store past what stays.
    fn stuck(&self, g: &Ground, out: &Twins) -> Vec<usize> {
        let mut stuck = BTreeSet::new();
        for (root, side) in [(out.a, 0), (out.b, 1)] {
            let of = |n: &Node| match if side == 0 { n.pair.0 } else { n.pair.1 } {
                V::Inst(i) => Some(i),
                _ => None,
            };
            let mut moved = HashMap::<u32, Vec<usize>>::new();
            let mut held = HashSet::new();
            for (n, node) in out.nodes.iter().enumerate().filter(|&(n, _)| out.used[n]) {
                match (node.state, of(node)) {
                    (State::Once, Some(i)) if g.home[i as usize][0] == root => moved.entry(i).or_default().push(n),
                    (State::Join, Some(i)) => {
                        held.insert(i);
                        for i in self.risen(g, root, V::Inst(i)).into_iter().flatten() {
                            for_each_operand(&self.insts[i as usize].op, |v| {
                                if let V::Inst(v) = v {
                                    held.insert(v);
                                }
                            });
                        }
                    }
                    _ => {}
                }
            }
            // From the end: what stands behind and stays.
            let (mut store, mut read) = (false, false);
            for &i in self.blocks[root].body.iter().rev() {
                let class = self.class(&g.effects, i);
                let Some(nodes) = moved.get(&i) else {
                    store |= class == Effect::Writes;
                    read |= class != Effect::Pure;
                    continue;
                };
                let here = |r: u32| g.home[r as usize][0] == root && g.home[r as usize][1] > 0 && !moved.contains_key(&r);
                // (a first lane's value nothing here reads goes: behind the arms its reader takes the value itself)
                let stays = |&r: &u32| here(r) && !(self.first_lane_of(g, V::Inst(r)).is_some() && !g.readers[r as usize].iter().any(|&q| here(q)));
                let past = match class {
                    Effect::Writes => read || store,
                    Effect::Pure => false,
                    _ => store,
                };
                if past || held.contains(&i) || g.readers[i as usize].iter().any(stays) {
                    stuck.extend(nodes);
                }
            }
        }
        stuck.into_iter().collect()
    }

    /// Writes each piece that stands in both arms of a branch once. How many there were.
    pub(in crate::emit) fn write_arms_once(&mut self, passes: u32) -> usize {
        MADE[0].fetch_add(1, Ordering::Relaxed);
        // (neither of these two kinds of marks goes with an instruction that moves)
        if passes & NEW == 0 || self.blocks.is_empty() || self.fast_fp || !self.whole_quad.is_empty() {
            return 0;
        }
        let mut new = self.clone();
        new.plain_arms(passes);
        let mut done = 0;
        while done < MOST
            && let Some(t) = new.next_twins()
        {
            new.join_twins(t);
            done += 1;
        }
        // (a program without any stays as it was)
        if done > 0 {
            new.tidy_joins(passes);
            *self = new;
            MADE[1].fetch_add(1, Ordering::Relaxed);
            MADE[2].fetch_add(done as u64, Ordering::Relaxed);
        }
        done
    }

    /// The largest piece that is worth it.
    fn next_twins(&self) -> Option<Twins> {
        let g = Ground::of(self);
        let mut looks = 0;
        for blocks in self.may_be_twins(&g).values() {
            let mut best: Option<Twins> = None;
            for (n, &a) in blocks.iter().enumerate() {
                for &b in &blocks[n + 1..] {
                    looks += 1;
                    if looks > LOOKS {
                        return best;
                    }
                    if let Some(t) = self.twins(&g, a, b, false)
                        && t.gain() > best.as_ref().map_or(LEAST, Twins::gain)
                        && self.lanes_part(&g, t.split)
                        && self.ways_past(&g, &t) != Ways::Apart
                    {
                        best = Some(t);
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        None
    }

    /// Blocks that could begin twins, by what they dominate, those with the most first.
    fn may_be_twins(&self, g: &Ground) -> BTreeMap<(std::cmp::Reverse<usize>, usize, Vec<usize>), Vec<usize>> {
        let mut alike = BTreeMap::<_, Vec<usize>>::new();
        for &b in &g.tree.order {
            let ends = if g.blocks(b) == 1 { successors(self.blocks[b].term).to_vec() } else { Vec::new() };
            if b != 0 && g.most[b] > LEAST {
                alike.entry((std::cmp::Reverse(g.blocks(b)), g.header[b], ends)).or_default().push(b);
            }
        }
        alike
    }

    /// Whether lanes of a wave can go both ways from there.
    fn lanes_part(&self, g: &Ground, split: usize) -> bool {
        matches!(self.blocks[split].term, Some(Term::CondBr(c, ..)) if g.uniform.varies_at(c, split))
    }

    fn join_twins(&mut self, t: Twins) {
        let g = Ground::of(self);
        let past = self.ways_past(&g, &t) == Ways::Past;
        let region = |b: usize| g.above(t.a, b) || g.above(t.b, b);
        // The block all come to. Past the piece goes who did not come from one of the two.
        let meet = self.new_block();
        let begin = if past { self.new_block() } else { meet };
        let mut others = Vec::new();
        if past {
            let exit = *t.exits.first().expect("one exit");
            others = g.tree.preds[exit].iter().copied().filter(|&p| g.above(t.split, p) && !region(p)).collect();
            others.sort_unstable();
            others.dedup();
            for n in 0..self.blocks[exit].phis.len() {
                let p = self.blocks[exit].phis[n];
                let Op::Phi(all) = self.insts[p as usize].op.clone() else { continue };
                let (some, mut rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|w| others.contains(&w.1));
                let first = some[0].0;
                let above = match first {
                    V::Inst(i) => g.above(g.home[i as usize][0], t.split),
                    _ => true,
                };
                let v = if above && some.iter().all(|w| w.0 == first) {
                    first
                } else {
                    let ty = self.type_of(first);
                    let (new, none) = (self.phi(meet, ty), self.undef(ty));
                    self.set_phi(new, some.into_iter().chain([(none, t.a), (none, t.b)]).collect());
                    new
                };
                rest.push((v, meet));
                self.insts[p as usize].op = Op::Phi(rest);
            }
            let ty = self.int(1);
            let (came, yes, no) = (self.phi(meet, ty), self.bool(true), self.bool(false));
            self.set_phi(came, [(yes, t.a), (yes, t.b)].into_iter().chain(others.iter().map(|&p| (no, p))).collect());
            self.blocks[meet].term = Some(Term::CondBr(came, begin, exit));
            for &p in &others {
                match &mut self.blocks[p].term {
                    Some(Term::Br(s)) => *s = meet,
                    Some(Term::CondBr(_, s, r)) => {
                        for s in [s, r] {
                            if *s == exit {
                                *s = meet;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // What the two are not given alike.
        let mut values: Vec<V> = Vec::with_capacity(t.nodes.len());
        let mut risen = HashMap::<(usize, u32), V>::new();
        for (n, node) in t.nodes.iter().enumerate() {
            let (mut u, mut v) = node.pair;
            if t.used[n] && node.state == State::Join {
                u = self.raise(&g, t.a, u, &mut risen);
                v = self.raise(&g, t.b, v, &mut risen);
            }
            // (of one that is handed on, what it is handed on from is looked up below)
            values.push(if t.used[n] && node.state == State::Join {
                let ty = self.type_of(u);
                let (new, none) = (self.phi(meet, ty), self.undef(ty));
                self.set_phi(new, [(u, t.a), (v, t.b)].into_iter().chain(others.iter().map(|&p| (none, p))).collect());
                new
            } else {
                u
            });
        }

        let values: Vec<V> = (0..t.nodes.len()).map(|n| values[t.at(n)]).collect();

        // The first piece is kept, from `begin` on.
        let inst = |v: V| match v {
            V::Inst(i) => i,
            _ => unreachable!("made once"),
        };
        let mut kept = HashMap::new();
        let mut gone = HashSet::new();
        for (n, node) in t.nodes.iter().enumerate().filter(|&(n, node)| t.used[n] && node.state == State::Once) {
            kept.insert(inst(node.pair.0), n);
            gone.insert(inst(node.pair.1));
        }
        for (&u, &n) in &kept {
            let mut at = 0;
            let needs = &t.nodes[n].needs;
            map_operands(&mut self.insts[u as usize].op, |v| {
                if let Some(k) = needs.iter().find(|k| k.0 == at) {
                    *v = values[k.1];
                }
                at += 1;
            });
            if let Op::Phi(all) = &mut self.insts[u as usize].op {
                all.iter_mut().filter(|w| w.1 == t.a).for_each(|w| w.1 = begin);
            }
        }
        let first = std::mem::take(&mut self.blocks[t.a].body);
        let (moved, mut stays): (Vec<u32>, Vec<u32>) = first.into_iter().partition(|i| kept.contains_key(i));
        let of = |m: &Self, i: u32, out: &dyn Fn(u32) -> bool| matches!(m.first_lane_of(&g, V::Inst(i)), Some(V::Inst(v)) if out(v));
        stays.retain(|&i| !of(self, i, &|v| kept.contains_key(&v)));
        self.blocks[t.a].body = stays;
        self.blocks[begin].body = moved;
        self.blocks[begin].term = self.blocks[t.a].term;
        let mut second = std::mem::take(&mut self.blocks[t.b].body);
        second.retain(|&i| !gone.contains(&i) && !of(self, i, &|v| gone.contains(&v)));
        self.blocks[t.b].body = second;
        for (&x, &y) in &t.to {
            let at = if x == t.a { begin } else { x };
            if let (Some(&n), Some(Term::CondBr(c, ..))) = (t.asked.get(&x), &mut self.blocks[at].term) {
                *c = values[n];
            }
            if x != t.a {
                self.blocks[x].phis.retain(|i| kept.contains_key(i));
                self.blocks[x].body.retain(|i| kept.contains_key(i));
                self.blocks[y] = Default::default();
            }
        }
        self.blocks[t.a].term = Some(Term::Br(meet));
        self.blocks[t.b].term = Some(Term::Br(meet));
        for &s in &t.exits {
            for n in 0..self.blocks[s].phis.len() {
                let p = self.blocks[s].phis[n];
                let Op::Phi(all) = &mut self.insts[p as usize].op else { continue };
                all.retain(|w| !t.to.values().any(|&y| y == w.1));
                for w in all.iter_mut() {
                    if let Some(&n) = t.left.get(&(p, w.1)) {
                        w.0 = values[n];
                    }
                    if w.1 == t.a {
                        w.1 = begin;
                    }
                }
            }
        }
    }

    /// The value at the end of block `root`, made again there if it is made further down ([`Self::risen`]).
    fn raise(&mut self, g: &Ground, root: usize, v: V, risen: &mut HashMap<(usize, u32), V>) -> V {
        let mut value = v;
        for i in self.risen(g, root, v).expect("found to rise") {
            value = match risen.get(&(root, i)) {
                Some(&v) => v,
                None => {
                    let mut inst = self.insts[i as usize].clone();
                    map_operands(&mut inst.op, |v| {
                        if let V::Inst(x) = *v
                            && let Some(&new) = risen.get(&(root, x))
                        {
                            *v = new;
                        }
                    });
                    self.insts.push(inst);
                    let new = self.insts.len() as u32 - 1;
                    self.blocks[root].body.push(new);
                    risen.insert((root, i), V::Inst(new));
                    V::Inst(new)
                }
            };
        }
        value
    }

    /// How a lane can come from the branch to behind the twins.
    fn ways_past(&self, g: &Ground, t: &Twins) -> Ways {
        let mut seen = HashSet::from([t.split]);
        let mut work = vec![t.split];
        let mut ways = Ways::Both;
        while let Some(b) = work.pop() {
            // (a lane that ends there comes to nothing behind it either way)
            for &s in successors(self.blocks[b].term).iter() {
                if s == t.a || s == t.b {
                    continue;
                }
                if t.exits.len() == 1 && t.exits.contains(&s) {
                    ways = Ways::Past;
                } else if s == t.split || !g.above(t.split, s) {
                    return Ways::Apart;
                } else if seen.insert(s) {
                    work.push(s);
                }
            }
        }
        ways
    }
}

#[cfg(test)]
#[path = "arms_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "arms_census.rs"]
pub(in crate::emit) mod census;

#[cfg(test)]
#[path = "atoms_census.rs"]
mod atoms;
