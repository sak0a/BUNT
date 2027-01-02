// SPDX-License-Identifier: GPL-3.0-or-later
//! `JAXE_QUAD_GRADIENTS`: a texture read behind a branch that only some pixels of a quad take reads the level its
//! distance asks for, on a GeForce too.
//!
//! A read that names no level takes it from how its coordinates change across the four pixels of a quad. The console and
//! a Radeon have that from the registers of the four lanes, whoever runs the read, so a coordinate made above the branch
//! gives the right level. Direct3D leaves the level undefined there, and a GeForce takes no change at all where one of the
//! four is not at the read: the finest level, whatever the distance. Textures glitter along every edge of a layer, a
//! decal or a detail.
//!
//! Each such read becomes one by gradients: the changes of the values above the branch, taken at the end of the nearest block
//! the whole quad runs, carried through the steps that make the coordinate, each as this pixel has it. A bias multiplies them
//! by its power of two. What memory gives a pixel is taken for something that does not change. They are read pixel by pixel
//! above the branch: a derivative taken there may be worked out behind it by the driver, where it is nought.
//!
//! Where the whole quad comes to the read after all, its level stays what it was. Steps that treat its four pixels alike
//! give the card's own changes again; with any other on the way, the card's are asked for beside the read and go first.
//!
//! Not the console's level where it makes the coordinate behind the branch: a lane that did not take it holds something
//! else in that register, and the level comes out coarse by accident. This is the level the coordinate asks for.
//!
//! Left as they are: reads of which no coordinate comes from above, comparisons, questions for a level, and views whose
//! shape is not known.
//!
//! Adapted from Mandy ea03306b (`emit/bitcode/opt/quad_gradients.rs`, OreoFR, GPL-3.0-or-later), which measured both the
//! fault and its end on an RTX 4070, and that an Intel Arc needs none of it. Ours on top: an input that is one for the whole
//! triangle parts no quad; a coordinate by steps not in the list, 16-bit ones among them, is made above and read there; a
//! loop of one block is no exception; and the card is asked beside the read only where its answer could be another.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::*;
use crate::emit::bitcode::pairs::idoms;

const NONE: usize = usize::MAX;
/// `dx.op` codes: a read, one with a bias, one by gradients, a value of another pixel of the quad.
const SAMPLE: u64 = 60;
const SAMPLE_BIAS: u64 = 61;
const SAMPLE_GRAD: u32 = 63;
const QUAD_READ: u32 = 122;
/// Of one value: no sign, between 0 and 1, a power of two, the part behind the point, the change across and down.
const FABS: u64 = 6;
const SATURATE: u64 = 7;
const EXP2: u32 = 21;
const FRC: u64 = 22;
const CHANGES: [u32; 2] = [83, 84];
/// Of two: the larger, the smaller. Of three: a product and a sum.
const FMAX: u64 = 35;
const FMIN: u64 = 36;
const FMAD: u64 = 46;
/// Of a read's arguments, by place: its view, its first coordinate, and the bias behind its offsets.
const VIEW: usize = 1;
const COORDINATES: usize = 3;
const BIAS: usize = 10;
/// Instructions made for one read, at most, and made again above for one value.
const MOST_MADE: usize = 128;
const MOST_AGAIN: usize = 16;

static NVIDIA: AtomicBool = AtomicBool::new(false);

/// Tells the translator whether the card is NVIDIA's. Before that it is none.
pub fn set_host_nvidia(on: bool) {
    NVIDIA.store(on, Ordering::Relaxed);
}

/// Whether reads behind a branch get their changes from above it: on NVIDIA's cards, or as asked.
pub(in crate::emit) fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = tests::ON.get() {
        return on;
    }
    static ASKED: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
    let asked = *ASKED.get_or_init(|| word(&std::env::var("JAXE_QUAD_GRADIENTS").unwrap_or_default()));
    wanted(asked, NVIDIA.load(Ordering::Relaxed))
}

fn wanted(asked: Option<bool>, nvidia: bool) -> bool {
    asked.unwrap_or(nvidia)
}

fn word(value: &str) -> Option<bool> {
    match value.trim() {
        "1" | "on" => Some(true),
        "0" | "off" => Some(false),
        _ => None,
    }
}

/// Whether a pixel program has a read without a level, by its code. No other can change here.
pub(in crate::emit) fn may_change(code: &[u8]) -> bool {
    code.chunks_exact(4).any(|w| {
        let w = u32::from_le_bytes(w.try_into().expect("4 bytes"));
        // (MIMG `image_sample`, `_b`, with a least level, with offsets)
        w >> 26 == 0x3c && w & 1 == 0 && matches!(w >> 18 & 0x7f, 0x20 | 0x21 | 0x25 | 0x26 | 0x30 | 0x31 | 0x35 | 0x36)
    })
}

static MADE: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Programs with such reads translated so far, and the reads.
pub fn made() -> [u64; 2] {
    MADE.each_ref().map(|n| n.load(Ordering::Relaxed))
}

/// One read without a level in a block that part of a quad may run.
struct Read {
    block: usize,
    id: u32,
    code: u64,
}

/// What the reads of a program share while they are rewritten.
struct Above {
    tree: Tree,
    effects: Vec<Effect>,
    /// By instruction: its block, and whether it may differ between the pixels of a quad.
    home: Vec<usize>,
    pixels: Vec<bool>,
    /// Changes across and down the quad: taken at the end of a block above, by that block; made of those in a block
    /// below, by both; joined where a value joins, by the first.
    taken: HashMap<(usize, V), [V; 2]>,
    steps: HashMap<(usize, usize, V), Change>,
    joined: HashMap<(usize, V), Change>,
    /// A value made again at the end of a block above.
    again: HashMap<(usize, u32), V>,
    /// The block of the read at hand, and the instructions there were before it.
    read: usize,
    from: usize,
    /// Whether steps go to the end of a block, for a value that joins behind it, and not ahead of a read; and those that
    /// did so in the read's own block, which comes back to itself.
    ends: bool,
    late: HashSet<u32>,
}

/// How a value changes across and down the quad.
#[derive(Clone, Copy)]
struct Change {
    by: [V; 2],
    /// Whether any of it was taken above.
    known: bool,
    /// Whether it is the card's own, where the whole quad comes this way.
    same: bool,
}

impl Change {
    /// Whether the value is one for all pixels of a quad.
    fn is_none(&self, zero: V) -> bool {
        self.same && self.by == [zero; 2]
    }
}

/// How many numbers a gradient has for a view of this DXIL kind: one line, two for a picture, three for a volume or a cube.
fn gradient_width(kind: u64) -> Option<usize> {
    match kind {
        1 | 6 => Some(1),
        2 | 7 => Some(2),
        4 | 5 | 9 => Some(3),
        _ => None,
    }
}

/// Calls that give each pixel its own, whatever they are asked.
const OWN: [&str; 11] = [
    "evalSnapped.",
    "evalSampleIndex.",
    "evalCentroid.",
    "sampleIndex.",
    "coverage.",
    "innerCoverage.",
    "barycentrics",
    "isHelperLane.",
    "quadOp.",
    "waveGetLaneIndex",
    "renderTargetGetSamplePosition.",
];
/// Calls that give the whole wave one value.
const WAVES: [&str; 5] = ["waveReadLaneFirst.", "waveActive", "waveAnyTrue", "waveAllTrue", "waveAllEqual."];

impl Module {
    fn short_name(&self, f: u32) -> &str {
        let name = &self.funcs[f as usize].name;
        name.strip_prefix("dx.op.").unwrap_or(name)
    }

    fn of_a_call(&self, v: V) -> Option<(&str, &[V])> {
        let V::Inst(i) = v else { return None };
        let Op::Call(f, args) = &self.insts[i as usize].op else { return None };
        Some((self.short_name(*f), args))
    }

    /// Whether instruction `i` may differ between the pixels of a quad, if the marked ones do. `flat`: by input, whether it
    /// is one for the whole triangle, and so for a quad. Memory at a place that is no pixel's own is not its own either.
    fn pixels_differ(&self, effects: &[Effect], flat: &[bool], marked: &[bool], i: u32) -> bool {
        let of = |v: V| matches!(v, V::Inst(j) if marked[j as usize]);
        if self.is_of_the_quad(V::Inst(i)) {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Call(f, args) => {
                let name = self.short_name(*f);
                if name.starts_with("loadInput.") {
                    let input = self.int_k(args[1]).map(|k| k.1 as usize);
                    !input.and_then(|n| flat.get(n)).copied().unwrap_or(false)
                } else if OWN.iter().any(|n| name.starts_with(n)) || name.starts_with("atomic") {
                    true
                } else if WAVES.iter().any(|n| name.starts_with(n)) {
                    false
                } else if name.starts_with("quadReadLaneAt.") || name.starts_with("waveReadLaneAt.") {
                    args.get(2).is_none_or(|&lane| of(lane))
                } else {
                    args.iter().any(|&a| of(a))
                }
            }
            Op::Load(p) => self.class(effects, i) != Effect::Pure || of(*p),
            Op::AtomicRmw(..) | Op::CmpXchg(..) => true,
            op => {
                let mut any = false;
                for_each_operand(op, |v| any |= of(v));
                any
            }
        }
    }

    /// A value read from the quad: of which value, and from the pixel of that number, or across (0), down (1) or both (2).
    fn from_the_quad(&self, v: V) -> Option<(V, Result<u64, u64>)> {
        let (name, args) = self.of_a_call(v)?;
        let k = |n: usize| args.get(n).and_then(|&a| self.int_k(a)).map(|k| k.1);
        if name.starts_with("quadReadLaneAt.") {
            Some((*args.get(1)?, Ok(k(2)?)))
        } else if name.starts_with("quadOp.") {
            Some((*args.get(1)?, Err(k(2)?)))
        } else {
            None
        }
    }

    /// Whether `v` puts one value of all four pixels together, so that each has the same: by one of `or`, `and`, `xor`, a
    /// sum or a product, of the four pixels' values, of a pixel's own and its three neighbours', or across and then down.
    /// The lowering asks so whether any pixel of a quad still lives.
    fn is_of_the_quad(&self, v: V) -> bool {
        let V::Inst(i) = v else { return false };
        let Op::Bin(op, a, b) = self.insts[i as usize].op else { return false };
        if !matches!(op, Bin::Or | Bin::And | Bin::Xor | Bin::Add | Bin::Mul) {
            return false;
        }
        // Of one way and then the other.
        let way = |l: V, r: V| match self.from_the_quad(r) {
            Some((x, Err(d))) if x == l && d < 2 => Some(d),
            _ => None,
        };
        let outer = way(a, b).map(|d| (a, d)).or(way(b, a).map(|d| (b, d)));
        if let Some((V::Inst(y), d)) = outer
            && let Op::Bin(o, p, q) = self.insts[y as usize].op
            && o == op
            && way(p, q).or(way(q, p)).is_some_and(|e| e != d)
        {
            return true;
        }
        // Of up to eight at once.
        let (mut leaves, mut work) = (Vec::new(), vec![v]);
        while let Some(x) = work.pop() {
            let V::Inst(j) = x else { return false };
            match self.insts[j as usize].op {
                Op::Bin(o, a, b) if o == op && leaves.len() + work.len() < 8 => work.extend([a, b]),
                _ => leaves.push(x),
            }
        }
        let (mut of, mut lanes, mut ways, mut own) = (None, 0u8, 0u8, false);
        for leaf in leaves {
            let (x, from) = self.from_the_quad(leaf).map_or((leaf, None), |(x, from)| (x, Some(from)));
            if *of.get_or_insert(x) != x {
                return false;
            }
            match from {
                Some(Ok(lane @ 0..=3)) => lanes |= 1 << lane,
                Some(Err(way @ 0..=2)) => ways |= 1 << way,
                None => own = true,
                _ => return false,
            }
        }
        lanes == 15 || own && ways == 7
    }

    /// By block, whether only some pixels of a quad may run it: it lies between a branch on what may differ in the quad
    /// (and in the wave) and where its ways meet again. By instruction, whether it may so differ. A value that joins behind
    /// such a branch does, and one made behind it and read past the meeting, as the count of a loop that pixels leave apart.
    fn parted_quads(&self, tree: &Tree, effects: &[Effect], flat: &[bool]) -> (Vec<bool>, Vec<bool>) {
        let n = self.blocks.len();
        let uniform = self.uniformity();
        // (the end of all is block `n`)
        let mut back = vec![Vec::new(); n + 1];
        let mut home = vec![NONE; self.insts.len()];
        let mut readers = vec![Vec::new(); self.insts.len()];
        let mut order = Vec::new();
        for &b in &tree.order {
            let next = successors(self.blocks[b].term);
            if next.is_empty() {
                back[n].push(b);
            }
            next.iter().for_each(|&s| back[s].push(b));
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
                order.push(i);
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(j) = v {
                        readers[j as usize].push(i);
                    }
                });
            }
        }
        let meets = idoms(&back, n);
        let mut parted = vec![false; n];
        let mut differs = vec![false; self.insts.len()];
        let mut seen = vec![false; n];
        // The branch a block was last found behind.
        let mut behind = vec![NONE; n];
        loop {
            let mut more = true;
            while std::mem::take(&mut more) {
                for &i in &order {
                    if !differs[i as usize] && self.pixels_differ(effects, flat, &differs, i) {
                        differs[i as usize] = true;
                        more = true;
                    }
                }
            }
            let mut grew = false;
            for &d in &tree.order {
                let Some(Term::CondBr(c, t, f)) = self.blocks[d].term else { continue };
                let own = matches!(c, V::Inst(j) if differs[j as usize]);
                if seen[d] || t == f || !own || !uniform.varies_at(c, d) {
                    continue;
                }
                (seen[d], grew) = (true, true);
                let stop = meets[d];
                let (mut region, mut work) = (Vec::new(), vec![t, f]);
                while let Some(b) = work.pop() {
                    if b != stop && behind[b] != d {
                        behind[b] = d;
                        parted[b] = true;
                        region.push(b);
                        work.extend(successors(self.blocks[b].term).iter());
                    }
                }
                if stop < n {
                    for &p in &self.blocks[stop].phis {
                        if let Op::Phi(ways) = &self.insts[p as usize].op
                            && ways.iter().any(|w| w.0 != ways[0].0)
                        {
                            differs[p as usize] = true;
                        }
                    }
                }
                for &b in &region {
                    for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                        for &r in &readers[i as usize] {
                            if behind[home[r as usize]] != d {
                                let join = matches!(self.insts[r as usize].op, Op::Phi(_));
                                differs[if join { r } else { i } as usize] = true;
                            }
                        }
                    }
                }
                for &e in tree.order.iter().filter(|&&e| behind[e] != d) {
                    if let Some(Term::CondBr(V::Inst(j), ..)) = self.blocks[e].term
                        && home[j as usize] != NONE
                        && behind[home[j as usize]] == d
                    {
                        differs[j as usize] = true;
                    }
                }
            }
            if !grew {
                return (parted, differs);
            }
        }
    }

    /// What kind of view a handle is of, where it says so.
    fn kind_of_view(&self, view: V) -> Option<u64> {
        let [_, _, V::Const(p)] = self.call_args(view, "dx.op.annotateHandle")? else { return None };
        let Const::Aggregate(words) = &self.consts[*p as usize].1 else { return None };
        self.int_k(V::Const(*words.first()?)).map(|k| k.1 & 0xff)
    }

    /// Whether `v` is to be had at the end of block `at`.
    fn is_there(a: &Above, at: usize, v: V) -> bool {
        match v {
            V::Inst(i) => a.home.get(i as usize).is_some_and(|&b| b != NONE && Self::dominates(&a.tree.idom, b, at)),
            _ => true,
        }
    }

    fn is_float(&self, v: V) -> bool {
        matches!(self.types[self.type_of(v).0 as usize], TypeDef::Float | TypeDef::Half)
    }

    /// Whether `v` is a number, or the bits of one.
    fn has_change(&self, v: V) -> bool {
        self.is_float(v) || matches!(self.types[self.type_of(v).0 as usize], TypeDef::Int(32))
    }

    fn as_f32(&mut self, block: usize, v: V) -> V {
        let float = self.float();
        match self.types[self.type_of(v).0 as usize] {
            TypeDef::Half => self.cast(block, Cast::FpExt, v, float),
            TypeDef::Int(32) => self.cast(block, Cast::Bitcast, v, float),
            _ => v,
        }
    }

    /// The changes of `x` at the end of block `at`, which the whole quad runs: its second and its third pixel's less its
    /// first's, as a read without a level has them.
    fn taken_at(&mut self, a: &mut Above, at: usize, x: V) -> [V; 2] {
        if let Some(&taken) = a.taken.get(&(at, x)) {
            return taken;
        }
        let (float, value) = (self.float(), self.as_f32(at, x));
        let [first, across, down] = [0, 1, 2].map(|lane| {
            let lane = self.i32(lane);
            self.emit_dx_op(at, "quadReadLaneAt.f32", Attr::NoUnwind, float, QUAD_READ, &[value, lane])
        });
        let taken = [across, down].map(|x| self.bin(at, Bin::Sub, x, first));
        a.taken.insert((at, x), taken);
        taken
    }

    /// The changes of `v` at the end of block `here`, from changes taken at the end of block `at`. None once the read has
    /// cost too much.
    fn change_of(&mut self, a: &mut Above, at: usize, here: usize, v: V) -> Option<Change> {
        let none = Change { by: [self.f32(0); 2], known: false, same: true };
        let V::Inst(i) = v else { return Some(none) };
        // (what was made here for a read is the changes' own)
        if !a.pixels.get(i as usize).copied().unwrap_or(false) {
            return Some(none);
        }
        // (steps at a block's end are none of a read's in it)
        let place = here + if a.ends { self.blocks.len() } else { 0 };
        if let Some(&made) = a.steps.get(&(place, at, v)).or_else(|| a.joined.get(&(at, v))) {
            return Some(made);
        }
        if self.insts.len() > a.from + MOST_MADE {
            return None;
        }
        let made = if Self::is_there(a, at, v) && !self.goes_on(a, i) {
            Change { by: self.taken_at(a, at, v), known: true, same: true }
        } else {
            self.by_steps(a, at, here, i, none)?
        };
        a.steps.insert((place, at, v), made);
        Some(made)
    }

    /// Whether the changes of a value that is there are asked of what it is made of: a step by a term or a factor alike in
    /// the quad, from a value other coordinates may come from too, so that less is kept from above.
    fn goes_on(&self, a: &Above, i: u32) -> bool {
        let differ = |of: &[V]| of.iter().filter(|v| matches!(v, V::Inst(i) if a.pixels[*i as usize])).count();
        match &self.insts[i as usize].op {
            Op::Cast(Cast::Bitcast | Cast::FpExt | Cast::FpTrunc, x) => self.has_change(*x),
            &Op::Bin(Bin::Add | Bin::Sub | Bin::Mul, x, y) => self.is_float(x) && differ(&[x, y]) == 1,
            &Op::Bin(Bin::SDiv, x, y) => self.is_float(x) && differ(&[y]) == 0,
            Op::Call(f, args) => self.is_mad(*f, args) && differ(&args[1..4]) == 1,
            _ => false,
        }
    }

    fn is_mad(&self, f: u32, args: &[V]) -> bool {
        self.short_name(f) == "tertiary.f32" && self.int_k(args[0]).map(|k| k.1) == Some(FMAD)
    }

    /// The changes of the value `i` from those of what it is made of.
    fn by_steps(&mut self, a: &mut Above, at: usize, here: usize, i: u32, none: Change) -> Option<Change> {
        let v = V::Inst(i);
        // (a step with a kink or a jump, or from memory: the quad's own difference may be another)
        let bent = |x: Change| Change { same: false, ..x };
        Some(match self.insts[i as usize].op.clone() {
            Op::Cast(Cast::Bitcast | Cast::FpExt, x) if self.has_change(x) => self.change_of(a, at, here, x)?,
            Op::Cast(Cast::FpTrunc, x) => bent(self.change_of(a, at, here, x)?),
            Op::Bin(op @ (Bin::Add | Bin::Sub), x, y) if self.is_float(x) => {
                let (x, y) = (self.change_of(a, at, here, x)?, self.change_of(a, at, here, y)?);
                self.both(x, y, |m, x, y| m.step(here, op, x, y))
            }
            Op::Bin(Bin::Mul, x, y) if self.is_float(x) => self.product(a, at, here, x, y)?,
            Op::Bin(Bin::SDiv, x, y) if self.is_float(x) => {
                // (x' - v y') / y
                let (x, by) = (self.change_of(a, at, here, x)?, self.change_of(a, at, here, y)?);
                let [v, y] = [v, y].map(|v| self.as_f32(here, v));
                let alike = by.is_none(none.by[0]);
                let made = self.both(x, by, |m, x, by| {
                    let by = m.step(here, Bin::Mul, by, v);
                    let less = m.step(here, Bin::Sub, x, by);
                    m.step(here, Bin::SDiv, less, y)
                });
                Change { same: made.same && alike, ..made }
            }
            Op::Select(c, x, y) => self.picked(a, at, here, c, x, y)?,
            Op::Phi(ways) => self.where_ways_meet(a, at, i, ways)?,
            Op::Call(f, args) if self.is_mad(f, &args) => {
                let product = self.product(a, at, here, args[1], args[2])?;
                let term = self.change_of(a, at, here, args[3])?;
                self.both(product, term, |m, x, y| m.step(here, Bin::Add, x, y))
            }
            Op::Call(f, args) => {
                let code = self.int_k(args[0]).map(|k| k.1);
                match (self.short_name(f), code) {
                    ("unary.f32", Some(FRC)) => bent(self.change_of(a, at, here, args[1])?),
                    ("unary.f32", Some(FABS)) => {
                        let x = self.change_of(a, at, here, args[1])?;
                        let zero = self.f32(0);
                        let below = self.cmp(here, pred::OLT, args[1], zero);
                        bent(self.both(x, none, |m, x, _| {
                            let less = m.step(here, Bin::Sub, zero, x);
                            m.pick(here, below, less, x)
                        }))
                    }
                    ("unary.f32", Some(SATURATE)) => {
                        // (between the limits its value is the one it had)
                        let x = self.change_of(a, at, here, args[1])?;
                        let within = self.cmp(here, pred::OEQ, v, args[1]);
                        bent(self.both(x, none, |m, x, zero| m.pick(here, within, x, zero)))
                    }
                    ("binary.f32", Some(FMAX | FMIN)) => {
                        let first = self.cmp(here, pred::OEQ, v, args[1]);
                        self.picked(a, at, here, first, args[1], args[2])?
                    }
                    _ => self.made_above(a, at, i).unwrap_or(bent(none)),
                }
            }
            _ => self.made_above(a, at, i).unwrap_or(bent(none)),
        })
    }

    /// The changes of a value made by other steps, all of them arithmetic on what is there above: it is made above too,
    /// by every pixel, and read there.
    fn made_above(&mut self, a: &mut Above, at: usize, i: u32) -> Option<Change> {
        fn needs(m: &Module, a: &Above, at: usize, v: V, out: &mut Vec<u32>) -> Option<()> {
            let V::Inst(i) = v else { return Some(()) };
            if Module::is_there(a, at, v) || out.contains(&i) {
                return Some(());
            }
            let op = &m.insts[i as usize].op;
            // (no whole number is divided where it was not: by none it has no result)
            let whole = matches!(op, Op::Bin(Bin::UDiv | Bin::URem | Bin::SDiv, x, _) if !m.is_float(*x));
            let plain = m.class(&a.effects, i) == Effect::Pure && !matches!(op, Op::Gep(..) | Op::Load(_)) && !whole;
            if !plain || out.len() >= MOST_AGAIN {
                return None;
            }
            let mut of = Vec::new();
            for_each_operand(op, |v| of.push(v));
            of.into_iter().try_for_each(|v| needs(m, a, at, v, out))?;
            out.push(i);
            Some(())
        }
        if !self.has_change(V::Inst(i)) || !self.is_float(V::Inst(i)) {
            return None;
        }
        let mut list = Vec::new();
        needs(self, a, at, V::Inst(i), &mut list)?;
        for &i in &list {
            if a.again.contains_key(&(at, i)) {
                continue;
            }
            let mut inst = self.insts[i as usize].clone();
            map_operands(&mut inst.op, |v| match v {
                V::Inst(j) => a.again.get(&(at, j)).copied().unwrap_or(v),
                v => v,
            });
            self.insts.push(inst);
            let new = self.insts.len() as u32 - 1;
            self.blocks[at].body.push(new);
            a.again.insert((at, i), V::Inst(new));
        }
        let made = a.again[&(at, i)];
        Some(Change { by: self.taken_at(a, at, made), known: true, same: true })
    }

    /// The changes of a value that joins: joins of the changes of each way's.
    fn where_ways_meet(&mut self, a: &mut Above, at: usize, i: u32, ways: Vec<(V, usize)>) -> Option<Change> {
        let (v, block, float) = (V::Inst(i), a.home[i as usize], self.float());
        let by = [0, 1].map(|_| self.phi(block, float));
        // (the value of a loop comes from itself: its changes are there before they are known)
        // (and pixels that come different ways have a jump between them)
        a.joined.insert((at, v), Change { by, known: false, same: false });
        let (mut made, mut known) = ([Vec::new(), Vec::new()], false);
        let within = std::mem::replace(&mut a.ends, true);
        for (x, from) in ways {
            let before = self.blocks[from].body.len();
            let x = self.change_of(a, at, from, x)?;
            if from == a.read {
                a.late.extend(&self.blocks[from].body[before..]);
            }
            known |= x.known;
            made.iter_mut().zip(x.by).for_each(|(ways, by)| ways.push((by, from)));
        }
        a.ends = within;
        by.into_iter().zip(made).for_each(|(by, ways)| self.set_phi(by, ways));
        let made = Change { by, known, same: false };
        a.joined.insert((at, v), made);
        Some(made)
    }

    /// `op` across and down on two changes.
    fn both(&mut self, x: Change, y: Change, mut op: impl FnMut(&mut Self, V, V) -> V) -> Change {
        Change { by: [0, 1].map(|way| op(self, x.by[way], y.by[way])), known: x.known || y.known, same: x.same && y.same }
    }

    /// The change of `x y`: `x' y + y' x`.
    fn product(&mut self, a: &mut Above, at: usize, here: usize, x: V, y: V) -> Option<Change> {
        let changes = [self.change_of(a, at, here, x)?, self.change_of(a, at, here, y)?];
        let [x, y] = [x, y].map(|v| self.as_f32(here, v));
        let zero = self.f32(0);
        let alike = changes.iter().any(|x| x.is_none(zero));
        let made = self.both(changes[0], changes[1], |m, dx, dy| {
            let (dx, dy) = (m.step(here, Bin::Mul, dx, y), m.step(here, Bin::Mul, dy, x));
            m.step(here, Bin::Add, dx, dy)
        });
        Some(Change { same: made.same && alike, ..made })
    }

    /// The change of what `c` picks: `x` where it holds.
    fn picked(&mut self, a: &mut Above, at: usize, here: usize, c: V, x: V, y: V) -> Option<Change> {
        let (x, y) = (self.change_of(a, at, here, x)?, self.change_of(a, at, here, y)?);
        let alike = !matches!(c, V::Inst(i) if a.pixels.get(i as usize).copied().unwrap_or(true));
        let made = self.both(x, y, |m, x, y| m.pick(here, c, x, y));
        Some(Change { same: made.same && alike, ..made })
    }

    fn pick(&mut self, block: usize, c: V, x: V, y: V) -> V {
        if x == y { x } else { self.select(block, c, x, y) }
    }

    /// `op` of two changes, or of one and a factor: nothing to do for a change that is none.
    fn step(&mut self, block: usize, op: Bin, x: V, y: V) -> V {
        let none = self.f32(0);
        match op {
            Bin::Add if x == none => y,
            Bin::Add | Bin::Sub if y == none => x,
            Bin::Mul | Bin::SDiv if x == none => none,
            _ => self.bin(block, op, x, y),
        }
    }

    /// `changes` of `coordinates` at the end of block `here`, but the card's own wherever it has any: the whole quad is
    /// there then, and nothing is to change.
    fn card_first(&mut self, here: usize, coordinates: &[V], changes: &mut [Change]) {
        let (float, zero) = (self.float(), self.f32(0));
        let card: Vec<[V; 2]> = coordinates
            .iter()
            .map(|&v| CHANGES.map(|code| self.emit_dx_op(here, "unary.f32", Attr::ReadNone, float, code, &[v])))
            .collect();
        let mut any = None;
        for &x in card.iter().flatten() {
            let some = self.cmp(here, pred::UNE, x, zero);
            any = Some(match any {
                Some(any) => self.bin(here, Bin::Or, any, some),
                None => some,
            });
        }
        let any = any.expect("a read has a coordinate");
        for (change, card) in changes.iter_mut().zip(card) {
            change.by = [0, 1].map(|way| self.select(here, any, card[way], change.by[way]));
        }
    }

    /// Gives each read without a level that part of a quad may make the level its coordinates ask for. How many there
    /// were. `flat`: by input, whether it is one for the whole triangle.
    pub(in crate::emit) fn read_by_gradients(&mut self, flat: &[bool]) -> usize {
        if self.blocks.is_empty() || !self.funcs.iter().any(|f| f.name.starts_with("dx.op.sample.") || f.name.starts_with("dx.op.sampleBias.")) {
            return 0;
        }
        let (tree, effects) = (self.dominator_tree(), self.effects());
        let (parted, pixels) = self.parted_quads(&tree, &effects, flat);
        let mut reads = Vec::new();
        for &block in tree.order.iter().filter(|&&b| parted[b]) {
            for &id in &self.blocks[block].body {
                let Some((name, args)) = self.of_a_call(V::Inst(id)) else { continue };
                let code = self.int_k(args[0]).map(|k| k.1);
                match (name, code) {
                    ("sample.f32", Some(code @ SAMPLE)) | ("sampleBias.f32", Some(code @ SAMPLE_BIAS)) => {
                        reads.push(Read { block, id, code });
                    }
                    _ => {}
                }
            }
        }
        let mut home = vec![NONE; self.insts.len()];
        for &b in &tree.order {
            self.blocks[b].phis.iter().chain(&self.blocks[b].body).for_each(|&i| home[i as usize] = b);
        }
        let mut a = Above {
            tree,
            effects,
            home,
            pixels,
            taken: HashMap::new(),
            steps: HashMap::new(),
            joined: HashMap::new(),
            again: HashMap::new(),
            read: 0,
            from: 0,
            ends: false,
            late: HashSet::new(),
        };
        let mut done = 0;
        for read in &reads {
            // The nearest block above that every pixel of the quad runs.
            let mut at = read.block;
            while parted[at] && at != 0 {
                at = a.tree.idom[at];
            }
            if parted[at] {
                continue;
            }
            (a.read, a.from, a.ends) = (read.block, self.insts.len(), false);
            a.late.clear();
            let marks: Vec<_> = self.blocks.iter().map(|b| (b.phis.len(), b.body.len())).collect();
            if self.one_by_gradients(&mut a, read, at) {
                done += 1;
                continue;
            }
            // (what was made for it goes)
            for (block, (phis, body)) in self.blocks.iter_mut().zip(marks) {
                block.phis.truncate(phis);
                block.body.truncate(body);
            }
            self.insts.truncate(a.from);
            let from = a.from;
            let before = |v: &V| !matches!(v, V::Inst(i) if *i as usize >= from);
            a.taken.retain(|k, v| before(&k.1) && v.iter().all(before));
            a.steps.retain(|_, v| v.by.iter().all(before));
            a.joined.retain(|_, v| v.by.iter().all(before));
            a.again.retain(|_, v| before(v));
        }
        // (a function that is declared and not called is refused: a read's of before, or one of a read that stayed)
        self.drop_unused_functions();
        if done > 0 {
            MADE[0].fetch_add(1, Ordering::Relaxed);
            MADE[1].fetch_add(done as u64, Ordering::Relaxed);
        }
        done
    }

    /// Makes the read one by gradients, its changes from the end of block `at`. Whether it could.
    fn one_by_gradients(&mut self, a: &mut Above, read: &Read, at: usize) -> bool {
        let Op::Call(_, args) = &self.insts[read.id as usize].op else { return false };
        let args = args.clone();
        let Some(width) = self.kind_of_view(args[VIEW]).and_then(gradient_width) else { return false };
        let here = read.block;
        let coordinates = &args[COORDINATES..COORDINATES + width];
        // (made at the end of the read's block, then put right ahead of it, but for what the block hands itself)
        let start = self.blocks[here].body.len();
        let mut changes = Vec::with_capacity(3);
        for &v in coordinates {
            let Some(change) = self.change_of(a, at, here, v) else { return false };
            changes.push(change);
        }
        if !changes.iter().any(|x| x.known) {
            return false;
        }
        if !changes.iter().all(|x| x.same) {
            self.card_first(here, coordinates, &mut changes);
        }
        let float = self.float();
        let mut by: Vec<[V; 2]> = changes.iter().map(|x| x.by).collect();
        if read.code == SAMPLE_BIAS && args[BIAS] != self.f32(0) {
            let twice = self.emit_dx_op(here, "unary.f32", Attr::ReadNone, float, EXP2, &[args[BIAS]]);
            by.iter_mut().flatten().for_each(|v| *v = self.step(here, Bin::Mul, *v, twice));
        }
        let none = self.undef(float);
        by.resize(3, [none; 2]);
        let mut with = args[VIEW..BIAS].to_vec();
        with.extend([0, 1].into_iter().flat_map(|way| by.iter().map(move |v| v[way])));
        with.push(args[args.len() - 1]);
        let texel = self.insts[read.id as usize].ty;
        let V::Inst(made) = self.emit_dx_op(here, "sampleGrad.f32", Attr::ReadOnly, texel, SAMPLE_GRAD, &with) else {
            return false;
        };
        // The read keeps its place and its number, by which the uses of its channels name it.
        let body = &mut self.blocks[here].body;
        let mut steps = body.split_off(start);
        steps.pop();
        let (late, steps): (Vec<u32>, Vec<u32>) = steps.into_iter().partition(|i| a.late.contains(i));
        let place = body.iter().position(|&i| i == read.id).expect("the read is in its block");
        body.splice(place..place, steps);
        body.extend(late);
        self.insts[read.id as usize].op = self.insts[made as usize].op.clone();
        true
    }
}

#[cfg(test)]
#[path = "quad_gradients_tests.rs"]
pub(in crate::emit) mod tests;
