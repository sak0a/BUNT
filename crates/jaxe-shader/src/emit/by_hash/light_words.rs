//! The walk over a cell's lights ends at the last light there can be.
//!
//! c06aa62112ffba4c (ptfx_CS_lightAtlas_Trail) lights the trails of smoke and other particles. It reads
//! the lowest and the highest light its wave may need from a table of depth slices and walks the words of
//! the light grid from the one's to the other's. It leaves when it has done the highest word, by a test for
//! equality: a number from memory alone ends it. Where the table holds bytes that are not the title's, as
//! for a moment when it gives a world back and loads the next, the walk goes on to the limit every loop
//! has, 4,096 words of up to 32 lights each for one group. Its sister 2561af9577c47289, which has a text
//! of ours with no such limit, stood on a card for that.
//!
//! A cell of the grid has 12 words of bits, so no light has a number above 383. The number of the highest
//! light is held to that where it is made, ahead of everything that is made of it: its word and the bits
//! of that word. With the title's own numbers nothing changes, and no light is lost. A walk from a foreign
//! number ends after 12 words, and one whose lowest light is past the last is not begun.
//!
//! The places are found by what the program does there ([`walks`]), not by where they stand: a loop that
//! ends when its count equals a number shifted right by 5, begins at another one so shifted, and is entered
//! by a compare of the two. A program in which that is not so, or not in one place, is left as it is. This
//! file is a part of the program's cache key.
use crate::gfx10::{Fields, Operand};
use crate::ir::{Exit, Inst, Program, Reg, Value, idoms, reverse_postorder};
use std::collections::{BTreeSet, HashMap};

pub(super) const PROGRAM: u64 = 0xc06a_a621_12ff_ba4c;
/// A cell's words of bits, and the number of its last light.
const WORDS: u32 = 12;
pub(super) const LAST: u32 = WORDS * 32 - 1;

/// Keys the program, and no other, by the rule as it is written here.
pub(super) fn feed(hash: u64, f: &mut super::Feed) -> bool {
    let selected = hash == PROGRAM;
    if selected {
        f.0.update(b"light-words-v1");
        f.0.update(include_bytes!("light_words.rs"));
    }
    selected
}

/// A loop over words that ends by equality, by the byte offsets of its parts.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Walk {
    pub head: usize,
    /// The compare that ends it.
    pub end: usize,
    /// What makes the highest word and the lowest of a light's number.
    pub highest: Vec<usize>,
    pub lowest: Vec<usize>,
    /// The compares of the two words ahead of the loop, on every way to it.
    pub entry: Vec<usize>,
    /// What makes the number of the highest light, and whether that is a scalar.
    pub light: Option<(usize, bool)>,
    /// What else reads that number.
    pub again: Vec<usize>,
    value: Option<Value>,
}

impl Walk {
    /// Whether its end can be held: each part is there once, and the number is one for the whole wave. (A
    /// register of the lanes also keeps what lanes outside the walk have there.)
    pub fn fits(&self) -> bool {
        self.highest.len() == 1
            && self.lowest.len() == 1
            && !self.entry.is_empty()
            && self.light.is_some_and(|(_, scalar)| scalar)
    }
}

/// In the program being lowered ([`super::current_hash`]): the number of the highest light, and what it is
/// held to.
pub(in crate::emit) fn last_light(p: &Program) -> Option<(Value, u32)> {
    (super::current_hash() == PROGRAM).then(|| held(p)).flatten()
}

fn held(p: &Program) -> Option<(Value, u32)> {
    let walks = walks(p);
    let mut fit = walks.iter().filter(|w| w.fits());
    match (fit.next(), fit.next()) {
        (Some(walk), None) => walk.value.map(|v| (v, LAST)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Def {
    Inst(usize, usize),
    Phi(usize, usize),
}

struct Code<'a> {
    p: &'a Program,
    defs: HashMap<Value, Def>,
}

/// The sources of an instruction whose result is no more than its name says.
fn plain(inst: &Inst) -> Option<&[Operand]> {
    match &inst.fields {
        Fields::Sop { src, .. } => Some(src),
        Fields::Valu(v) => {
            let bare = v.sdwa.is_none() && v.dpp.is_none() && !v.clamp;
            (bare && (v.omod, v.neg, v.abs, v.opsel) == (0, 0, 0, 0)).then_some(&v.src[..])
        }
        _ => None,
    }
}

fn number(o: &Operand) -> Option<u32> {
    match *o {
        Operand::Const(c @ 128..=192) => Some(u32::from(c) - 128),
        Operand::Const(c @ 193..=208) => Some((192 - i32::from(c)) as u32),
        Operand::Literal(n) => Some(n),
        _ => None,
    }
}

fn value(inst: &Inst, o: &Operand) -> Option<Value> {
    match *o {
        Operand::Scalar { code, .. } => inst.read(Reg::S(code)),
        Operand::Vector { reg, .. } => inst.read(Reg::V(reg)),
        _ => None,
    }
}

/// What it copies: a move, or the value of one lane.
fn copied(inst: &Inst) -> Option<Value> {
    let moves = matches!(
        inst.name(),
        "s_mov_b32" | "v_mov_b32" | "v_readfirstlane_b32" | "v_readlane_b32"
    );
    plain(inst).filter(|_| moves)?.first().and_then(|o| value(inst, o))
}

/// The value it adds a number to, and the number.
fn added(inst: &Inst) -> Option<(Value, u32)> {
    let adds = matches!(inst.name(), "s_add_u32" | "s_add_i32" | "v_add_nc_u32");
    match plain(inst).filter(|_| adds)? {
        [a, b] => match (value(inst, a), number(b), number(a), value(inst, b)) {
            (Some(v), Some(n), ..) | (_, _, Some(n), Some(v)) => Some((v, n)),
            _ => None,
        },
        _ => None,
    }
}

/// The number whose word of 32 it makes: shifted right by 5.
fn word_of(inst: &Inst) -> Option<Value> {
    let (of, by) = match (inst.name(), plain(inst)?) {
        ("s_lshr_b32", [of, by]) | ("v_lshrrev_b32", [by, of]) => (of, number(by)?),
        // (Offset and width in one number; the width is all there is above.)
        ("s_bfe_u32", [of, by]) if number(by)? == 27 << 16 | 5 => (of, 5),
        ("v_bfe_u32", [of, by, width]) if number(width)? >= 27 => (of, number(by)?),
        _ => return None,
    };
    (by == 5).then(|| value(inst, of)).flatten()
}

/// The two values a compare of whole numbers holds against each other, if `kinds` has what it asks.
fn compared(inst: &Inst, kinds: &[&str]) -> Option<[Value; 2]> {
    let (_, kind) = inst.name().split_once("_cmp_").or_else(|| inst.name().split_once("_cmpx_"))?;
    let (kind, of) = kind.split_once('_')?;
    let asked = kinds.contains(&kind) && matches!(of, "u32" | "i32");
    match plain(inst).filter(|_| asked)? {
        [a, b] => Some([value(inst, a)?, value(inst, b)?]),
        _ => None,
    }
}

impl<'a> Code<'a> {
    fn new(p: &'a Program) -> Self {
        let mut defs = HashMap::new();
        for (b, block) in p.blocks.iter().enumerate() {
            defs.extend(block.phis.iter().enumerate().map(|(k, phi)| (phi.value, Def::Phi(b, k))));
            for (i, inst) in block.insts.iter().enumerate() {
                defs.extend(inst.writes.iter().map(|w| (w.1, Def::Inst(b, i))));
            }
        }
        Code { p, defs }
    }

    fn inst(&self, v: Value) -> Option<&'a Inst> {
        match self.defs.get(&v)? {
            &Def::Inst(b, i) => Some(&self.p.blocks[b].insts[i]),
            Def::Phi(..) => None,
        }
    }

    fn home(&self, v: Value) -> Option<usize> {
        self.defs.get(&v).map(|d| match *d {
            Def::Inst(b, _) | Def::Phi(b, _) => b,
        })
    }

    /// `v` or what it is a copy of.
    fn whole(&self, mut v: Value) -> Value {
        // (A copy is made of something before it, so this ends.)
        while let Some(from) = self.inst(v).and_then(copied) {
            v = from;
        }
        v
    }

    /// The words `v` may be, over copies and the joins of ways, and with `counted` over numbers added.
    fn words(&self, v: Value, counted: bool) -> BTreeSet<Value> {
        let (mut next, mut seen, mut found) = (vec![v], BTreeSet::new(), BTreeSet::new());
        while let Some(v) = next.pop() {
            if !seen.insert(v) || seen.len() > 256 {
                continue;
            }
            match self.defs.get(&v) {
                Some(&Def::Phi(b, k)) => next.extend(&self.p.blocks[b].phis[k].args),
                Some(&Def::Inst(b, i)) => {
                    let inst = &self.p.blocks[b].insts[i];
                    if word_of(inst).is_some() {
                        found.insert(v);
                    }
                    next.extend(copied(inst));
                    next.extend(added(inst).filter(|_| counted).map(|a| a.0));
                }
                None => {}
            }
        }
        found
    }

    /// Where the count `v` of the loop `head` of these blocks begins: a join at its head of that and of the
    /// count and one more.
    fn begins(&self, v: Value, head: usize, blocks: &BTreeSet<usize>) -> Option<Vec<Value>> {
        let phi = |v: Value| match self.defs.get(&self.whole(v)) {
            Some(&Def::Phi(b, k)) if b == head => Some(&self.p.blocks[b].phis[k]),
            _ => None,
        };
        let more = |v: Value| self.inst(self.whole(v)).and_then(added).filter(|a| a.1 == 1).map(|a| a.0);
        // Tested with one more already, or as it came.
        let phi = more(v).and_then(phi).or_else(|| phi(v))?;
        let (inside, outside): (Vec<_>, Vec<_>) =
            phi.args.iter().zip(&self.p.blocks[head].preds).partition(|(_, pred)| blocks.contains(pred));
        let counts = |arg: Value| more(arg).is_some_and(|of| self.whole(of) == phi.value);
        (!inside.is_empty() && inside.iter().all(|&(&arg, _)| counts(arg)))
            .then(|| outside.into_iter().map(|(&arg, _)| arg).collect())
    }

    fn offset(&self, v: Value) -> Option<usize> {
        self.inst(v).map(|i| i.machine.offset)
    }
}

/// Every loop of the program that ends when its count equals a word of something.
pub(super) fn walks(p: &Program) -> Vec<Walk> {
    let code = Code::new(p);
    let order = reverse_postorder(&p.blocks);
    let mut index = vec![usize::MAX; p.blocks.len()];
    order.iter().enumerate().for_each(|(i, &b)| index[b] = i);
    let idom = idoms(&p.blocks, &order, &index);
    let over = |a: usize, mut b: usize| {
        while b != a && index[idom[b]] < index[b] {
            b = idom[b];
        }
        b == a
    };
    let mut out = Vec::new();
    for &head in &order {
        let back = |&&from: &&usize| index[from] != usize::MAX && over(head, from);
        let mut next: Vec<usize> = p.blocks[head].preds.iter().filter(back).copied().collect();
        if next.is_empty() {
            continue;
        }
        let mut blocks = BTreeSet::from([head]);
        while let Some(b) = next.pop() {
            if blocks.insert(b) {
                next.extend(&p.blocks[b].preds);
            }
        }
        for &b in &blocks {
            let leaves = |to: usize| !blocks.contains(&to);
            let Exit::Branch { taken, not_taken } = p.blocks[b].exit else { continue };
            if leaves(taken) == leaves(not_taken) {
                continue;
            }
            let Some((end, two)) = p.blocks[b].insts.iter().rev().find_map(|i| Some((i, compared(i, &["eq", "ne", "lg"])?)))
            else {
                continue;
            };
            for [count, last] in [two, [two[1], two[0]]] {
                let outside = code.home(code.whole(last)).is_none_or(|b| !blocks.contains(&b));
                let highest = code.words(last, false);
                let Some(begins) = code.begins(count, head, &blocks).filter(|_| outside && !highest.is_empty()) else {
                    continue;
                };
                let lowest: BTreeSet<Value> = begins.iter().flat_map(|&v| code.words(v, true)).collect();
                out.push(walk(&code, p.blocks[head].offset, end, &highest, &lowest, &|b| b != head && over(b, head)));
            }
        }
    }
    out
}

fn walk(
    code: &Code,
    head: usize,
    end: &Inst,
    highest: &BTreeSet<Value>,
    lowest: &BTreeSet<Value>,
    ahead: &dyn Fn(usize) -> bool,
) -> Walk {
    let insts = || code.p.blocks.iter().enumerate().flat_map(|(b, block)| block.insts.iter().map(move |i| (b, i)));
    let of = |v: Value, words: &BTreeSet<Value>| code.words(v, false).iter().any(|w| words.contains(w));
    let entry = insts()
        .filter(|&(b, _)| ahead(b))
        .filter_map(|(_, i)| Some((i, compared(i, &["lt", "le", "gt", "ge"])?)))
        .filter(|&(_, [a, b])| of(a, highest) && of(b, lowest) || of(b, highest) && of(a, lowest))
        .map(|(i, _)| i.machine.offset)
        .collect();
    let word = highest.first().and_then(|&w| code.inst(w));
    let value = word.and_then(word_of);
    let light = value.and_then(|v| {
        let by = code.inst(v)?;
        Some((by.machine.offset, by.writes.iter().any(|w| w.1 == v && matches!(w.0, Reg::S(..=105)))))
    });
    let reads = |i: &Inst| value.is_some_and(|v| i.reads.iter().any(|r| r.1 == v));
    let again = insts()
        .filter(|&(_, i)| reads(i) && word.is_none_or(|w| w.machine.offset != i.machine.offset))
        .map(|(_, i)| i.machine.offset)
        .collect();
    let offsets = |of: &BTreeSet<Value>| of.iter().filter_map(|&v| code.offset(v)).collect();
    Walk { head, end: end.machine.offset, highest: offsets(highest), lowest: offsets(lowest), entry, light, again, value }
}
