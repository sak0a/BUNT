// SPDX-License-Identifier: GPL-3.0-or-later
//! A quad of four pixels runs a program by both rules for a change across it, before and after [`super`], and each read
//! says which change its level comes from and which its coordinate asks for. The latter is worked out beside the values, by
//! the rules for the derivatives of sums and products, with no look at the other pixels.

use std::cell::Cell;
use std::collections::HashMap;

use super::*;
use crate::emit::bitcode::Bin;
use crate::emit::container::SigElement;
use crate::emit::shader::Shader;

thread_local! {
    pub(in crate::emit) static ON: Cell<Option<bool>> = const { Cell::new(None) };
}

/// How a card takes the change of a value across a quad.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Card {
    /// From the registers of the four, whoever runs the instruction: the console, a Radeon, an Intel Arc.
    Registers,
    /// Only where all four run it, else none: a GeForce.
    Whole,
}

/// A value of one pixel: its number, how it changes across and down by what it is made of, and whether that is beside the
/// point: it was had from memory or by a choice where the whole quad was, so that the quad's own difference has a jump.
#[derive(Clone, Copy, Debug)]
enum X {
    F { v: f64, d: [f64; 2], jump: bool },
    B(bool),
    None,
}

impl X {
    fn f(self) -> (f64, [f64; 2], bool) {
        match self {
            X::F { v, d, jump } => (v, d, jump),
            other => panic!("{other:?}"),
        }
    }
    fn b(self) -> bool {
        match self {
            X::B(b) => b,
            other => panic!("{other:?}"),
        }
    }
}

/// One pixel at one read.
#[derive(Clone, Debug)]
struct Look {
    read: u32,
    /// How often that pixel had been at the read, and which pixel.
    time: usize,
    lane: usize,
    at: [f64; 3],
    /// What the level comes from, and what the coordinate asks for; across and down for each coordinate.
    level: [[f64; 2]; 3],
    asked: [[f64; 2]; 3],
    whole: bool,
    jump: bool,
}

/// What a program does for a quad: its reads and its colours.
#[derive(Default)]
struct Seen {
    looks: Vec<Look>,
    colours: Vec<[f64; 4]>,
}

/// Blocks run in the order of `order`, each by the pixels that have come to it, as a card runs its lanes.
fn run(m: &Module, card: Card, order: &[usize], input: [[f64; 5]; 4]) -> Seen {
    let rank: HashMap<usize, usize> = order.iter().enumerate().map(|(k, &b)| (b, k)).collect();
    let mut regs: [HashMap<u32, X>; 4] = Default::default();
    let (mut at, mut from) = ([Some(0usize); 4], [NONE; 4]);
    let mut seen = Seen::default();
    let mut times: HashMap<(u32, usize), usize> = HashMap::new();
    for turn in 0.. {
        assert!(turn < 20_000, "it ends");
        let Some(b) = at.iter().flatten().copied().min_by_key(|b| rank[b]) else { break };
        let here: Vec<usize> = (0..4).filter(|&l| at[l] == Some(b)).collect();
        let whole = here.len() == 4;
        let value = |regs: &HashMap<u32, X>, v: V| -> Option<X> {
            let number = |v: f64| Some(X::F { v, d: [0.0; 2], jump: false });
            match v {
                V::Inst(i) => regs.get(&i).copied(),
                V::Const(_) => match (m.float_bits(v), m.int_k(v)) {
                    (Some(bits), _) => number(f64::from(f32::from_bits(bits))),
                    (_, Some((1, k))) => Some(X::B(k != 0)),
                    (_, Some((_, k))) => number(k as f64),
                    _ => Some(X::None),
                },
                _ => Some(X::None),
            }
        };
        let ways: Vec<(usize, u32, X, usize)> = m.blocks[b]
            .phis
            .iter()
            .flat_map(|&p| here.iter().map(move |&l| (l, p)))
            .map(|(l, p)| {
                let Op::Phi(ways) = &m.insts[p as usize].op else { panic!() };
                let of = ways.iter().find(|w| w.1 == from[l]).expect("a way in");
                (l, p, value(&regs[l], of.0).expect("a value"), from[l])
            })
            .collect();
        let apart = whole && ways.iter().any(|w| w.3 != from[0]);
        for (l, p, x, _) in ways {
            regs[l].insert(p, match x {
                X::F { v, d, jump } => X::F { v, d, jump: jump || apart },
                x => x,
            });
        }
        for &i in &m.blocks[b].body {
            let op = &m.insts[i as usize].op;
            let get = |l: usize, v: V| value(&regs[l], v).unwrap_or_else(|| panic!("{v:?} is not there in {op:?}"));
            // The change the card takes across (0) or down (1).
            let card_change = |v: V, way: usize| -> f64 {
                let of = |l: usize| value(&regs[l], v).map_or(f64::NAN, |x| x.f().0);
                if whole || card == Card::Registers { of(way + 1) - of(0) } else { 0.0 }
            };
            let mut out: Vec<(usize, X)> = Vec::new();
            // A value of up to three with its slopes; `side` tells on which side of a kink a pixel is.
            let smooth = |l: usize, of: &[V], f: &dyn Fn(&[f64]) -> (f64, Vec<f64>, f64)| -> X {
                let at = |l: usize| of.iter().map(|&v| get(l, v).f()).collect::<Vec<_>>();
                let own = at(l);
                let (v, slopes, side) = f(&own.iter().map(|x| x.0).collect::<Vec<_>>());
                let apart = whole && (0..4).any(|n| f(&at(n).iter().map(|x| x.0).collect::<Vec<_>>()).2 != side);
                X::F {
                    v,
                    d: [0, 1].map(|way| own.iter().zip(&slopes).map(|(x, s)| x.1[way] * s).sum()),
                    jump: apart || own.iter().any(|x| x.2),
                }
            };
            for &l in &here {
                let x = match op {
                    Op::Cast(Cast::Bitcast | Cast::FpExt | Cast::FpTrunc, v) => get(l, *v),
                    Op::Bin(Bin::Or, x, y) => X::B(get(l, *x).b() | get(l, *y).b()),
                    Op::Bin(op, x, y) => smooth(l, &[*x, *y], &|x| match op {
                        Bin::Add => (x[0] + x[1], vec![1.0, 1.0], 0.0),
                        Bin::Sub => (x[0] - x[1], vec![1.0, -1.0], 0.0),
                        Bin::Mul => (x[0] * x[1], vec![x[1], x[0]], 0.0),
                        Bin::SDiv => (x[0] / x[1], vec![1.0 / x[1], -x[0] / (x[1] * x[1])], 0.0),
                        other => panic!("{other:?}"),
                    }),
                    Op::Cmp(p, x, y) => {
                        let (x, y) = (get(l, *x).f().0, get(l, *y).f().0);
                        X::B(match *p {
                            pred::OGT => x > y,
                            pred::OLT => x < y,
                            pred::OEQ => x == y,
                            pred::UNE => x != y,
                            p => panic!("{p}"),
                        })
                    }
                    Op::Select(c, x, y) => {
                        let apart = whole && (0..4).any(|n| get(n, *c).b() != get(0, *c).b());
                        match get(l, if get(l, *c).b() { *x } else { *y }) {
                            X::F { v, d, jump } => X::F { v, d, jump: jump || apart },
                            x => x,
                        }
                    }
                    // (each of a read's numbers is one of its coordinates')
                    Op::Extract(v, k) => match get(l, *v) {
                        X::F { v, d, jump } => X::F { v: (v * f64::from(k + 7)).sin(), d, jump },
                        x => x,
                    },
                    Op::Call(f, args) => {
                        let name = m.short_name(*f);
                        let k = |n: usize| m.int_k(args[n]).expect("a number").1;
                        match (name, k(0)) {
                            ("loadInput.f32", _) => {
                                let n = (4 * k(1) + k(3)) as usize;
                                // (the fourth number is each pixel's own: its change has no measure of small)
                                X::F { v: input[l][n], d: [1, 2].map(|l| input[l][n] - input[0][n]), jump: n == 3 }
                            }
                            ("unary.f32", code @ (83 | 84)) => {
                                X::F { v: card_change(args[1], code as usize - 83), d: [0.0; 2], jump: true }
                            }
                            ("unary.f32", code) => smooth(l, &args[1..2], &|x| match code {
                                FABS => (x[0].abs(), vec![x[0].signum()], x[0].signum()),
                                SATURATE => {
                                    let v = x[0].clamp(0.0, 1.0);
                                    (v, vec![f64::from(u8::from(v == x[0]))], f64::from(u8::from(v == x[0])))
                                }
                                FRC => (x[0] - x[0].floor(), vec![1.0], x[0].floor()),
                                13 => (x[0].sin(), vec![x[0].cos()], 0.0),
                                21 => (x[0].exp2(), vec![x[0].exp2() * std::f64::consts::LN_2], 0.0),
                                other => panic!("{other}"),
                            }),
                            ("binary.f32", code) => smooth(l, &args[1..3], &|x| {
                                let first = if code == FMAX { x[0] >= x[1] } else { x[0] <= x[1] };
                                let slopes = if first { vec![1.0, 0.0] } else { vec![0.0, 1.0] };
                                (if first { x[0] } else { x[1] }, slopes, f64::from(u8::from(first)))
                            }),
                            ("tertiary.f32", _) => {
                                smooth(l, &args[1..4], &|x| (x[0] * x[1] + x[2], vec![x[1], x[0], 1.0], 0.0))
                            }
                            ("quadReadLaneAt.f32", _) => {
                                assert!(whole, "a value of another pixel's where the quad is not whole");
                                get(k(2) as usize, args[1])
                            }
                            ("waveAnyTrue", _) => X::B(here.iter().any(|&l| get(l, args[1]).b())),
                            ("sampleLevel.f32" | "sample.f32" | "sampleBias.f32" | "sampleGrad.f32", code) => {
                                let of = |n: usize| match get(l, args[COORDINATES + n]) {
                                    X::None => (0.0, [0.0; 2], false),
                                    x => x.f(),
                                };
                                // (the number of an array's picture has no part in the level)
                                let width = m.kind_of_view(args[VIEW]).and_then(gradient_width).unwrap_or(3);
                                let at = [0, 1, 2].map(of);
                                let asked = [0, 1, 2].map(|n| if n < width { at[n].1 } else { [0.0; 2] });
                                if code != 62 {
                                    let twice = if code == SAMPLE_BIAS { get(l, args[BIAS]).f().0.exp2() } else { 1.0 };
                                    let level = [0, 1, 2].map(|n| {
                                        [0, 1].map(|way| {
                                            if code == u64::from(SAMPLE_GRAD) {
                                                match get(l, args[10 + 3 * way + n]) {
                                                    X::None => 0.0,
                                                    x => x.f().0,
                                                }
                                            } else if n >= width {
                                                0.0
                                            } else {
                                                card_change(args[COORDINATES + n], way) * twice
                                            }
                                        })
                                    });
                                    let time = times.entry((i, l)).or_default();
                                    *time += 1;
                                    seen.looks.push(Look {
                                        read: i,
                                        time: *time,
                                        lane: l,
                                        at: at.map(|x| x.0),
                                        level,
                                        asked,
                                        whole,
                                        jump: at.iter().any(|x| x.2),
                                    });
                                }
                                X::F { v: at[0].0 * 12.9 + at[1].0 * 78.2 + at[2].0 * 3.7, d: [0.0; 2], jump: whole }
                            }
                            ("storeOutput.f32", _) => {
                                if seen.colours.is_empty() {
                                    seen.colours.push([0.0; 4]);
                                }
                                seen.colours[0][l] = get(l, args[4]).f().0;
                                X::None
                            }
                            (name, _) if name.contains("andle") => X::None,
                            other => panic!("{other:?}"),
                        }
                    }
                    other => panic!("{other:?}"),
                };
                out.push((l, x));
            }
            for (l, x) in out {
                regs[l].insert(i, x);
            }
        }
        for &l in &here {
            from[l] = b;
            at[l] = match m.blocks[b].term {
                Some(Term::Br(t)) => Some(t),
                Some(Term::CondBr(c, t, f)) => Some(if value(&regs[l], c).expect("a test").b() { t } else { f }),
                _ => None,
            };
        }
    }
    seen
}

/// Every value is made before it is read, and every join has a value for each way in.
fn sound(m: &Module) {
    let tree = m.dominator_tree();
    let mut place = HashMap::new();
    for &b in &tree.order {
        for (k, &i) in m.blocks[b].phis.iter().chain(&m.blocks[b].body).enumerate() {
            assert!(place.insert(i, (b, k)).is_none(), "{i} stands twice");
        }
    }
    let there = |v: V, b: usize, k: usize| match v {
        V::Inst(i) => place.get(&i).is_some_and(|&(at, n)| if at == b { n < k } else { Module::dominates(&tree.idom, at, b) }),
        _ => true,
    };
    for (&i, &(b, k)) in &place {
        match &m.insts[i as usize].op {
            Op::Phi(ways) => {
                let mut from: Vec<_> = ways.iter().map(|w| w.1).collect();
                let mut preds = tree.preds[b].clone();
                (from.sort_unstable(), preds.sort_unstable());
                assert_eq!(from, preds, "{i}");
                assert!(ways.iter().all(|w| there(w.0, w.1, usize::MAX)), "{i}");
            }
            op => for_each_operand(op, |v| assert!(there(v, b, k), "{i} reads {v:?}: {op:?}")),
        }
    }
    for &b in &tree.order {
        if let Some(Term::CondBr(c, ..)) = m.blocks[b].term {
            assert!(there(c, b, usize::MAX));
        }
    }
}

/// A pixel program of two inputs: four numbers of a pixel's own and one for its triangle.
struct Made {
    s: Shader,
    input: [V; 5],
    views: Vec<(u32, V)>,
    sampler: V,
    order: Vec<usize>,
    sum: V,
    reads: usize,
    /// Whether it may have 16-bit numbers.
    halves: bool,
    /// What a loop counted for all of its pixels alike, which leave it apart.
    counted: Option<V>,
}

const KINDS: [u32; 6] = [2, 1, 7, 4, 5, 9];
const FLAT: [bool; 2] = [false, true];

impl Made {
    fn new() -> Self {
        let mut s = Shader::new(true);
        let (float, entry) = (s.t.f32, s.entry);
        let (zero, undef) = (s.m.i32(0), s.m.undef(s.t.i32));
        let input = [(0, 0), (0, 1), (0, 2), (0, 3), (1, 0)].map(|(id, column)| {
            let (id, column) = (s.m.i32(id), s.m.i8(column));
            s.op(entry, "loadInput.f32", Attr::ReadNone, float, 4, &[id, zero, column, undef])
        });
        let element = |name: &str, row, cols: u8, kind, interp| SigElement {
            name: name.into(),
            index: row,
            kind,
            comp: 9,
            interp,
            row: Some(row),
            col: 0,
            cols,
            usage: (1 << cols) - 1,
            half: false,
        };
        s.inputs = vec![element("TEXCOORD", 0, 4, 0, 2), element("TEXCOORD", 1, 1, 0, 1)];
        s.outputs = vec![element("SV_Target", 0, 1, 16, 0)];
        let views = KINDS
            .iter()
            .enumerate()
            .map(|(n, &kind)| {
                let slot = s.m.i32(n as u32);
                (kind, s.heap_handle(entry, slot, false, false, (kind, 1033)))
            })
            .collect();
        s.samplers = 1;
        let sampler = s.sampler_handle(entry, 0);
        let sum = s.m.f32(0);
        Self { s, input, views, sampler, order: vec![entry], sum, reads: 0, halves: true, counted: None }
    }

    fn k(&mut self, v: f32) -> V {
        self.s.m.f32(v.to_bits())
    }

    fn bin(&mut self, b: usize, op: Bin, x: V, y: V) -> V {
        self.s.m.bin(b, op, x, y)
    }

    fn of(&mut self, b: usize, name: &str, code: u32, x: &[V]) -> V {
        let float = self.s.t.f32;
        self.s.op(b, name, Attr::ReadNone, float, code, x)
    }

    fn over(&mut self, b: usize, v: V, limit: f32) -> V {
        let limit = self.k(limit);
        self.s.m.cmp(b, pred::OGT, v, limit)
    }

    fn block(&mut self) -> usize {
        self.s.m.new_block()
    }

    fn start(&mut self, b: usize) -> usize {
        self.order.push(b);
        b
    }

    /// A read through a view of this kind, at a level of its own or with a bias; its first number joins the colour.
    fn read(&mut self, b: usize, kind: u32, at: &[V], bias: Option<V>, level: Option<V>) -> V {
        let view = self.views.iter().find(|v| v.0 == kind).expect("a view").1;
        let (zero, none, undef) = (self.s.m.i32(0), self.s.m.undef(self.s.t.i32), self.s.m.undef(self.s.t.f32));
        // (coordinates the kind has, and of its offsets)
        let (numbers, offsets) = match kind {
            1 => (1, 1),
            2 => (2, 2),
            7 => (3, 2),
            4 => (3, 3),
            5 => (3, 0),
            _ => (4, 0),
        };
        let mut args = vec![view, self.sampler];
        let none_of = self.k(0.0);
        args.extend((0..4).map(|k| if k < numbers { at.get(k).copied().unwrap_or(none_of) } else { undef }));
        args.extend((0..3).map(|k| if k < offsets { zero } else { none }));
        let (name, code) = match (bias, level) {
            (Some(bias), _) => {
                args.extend([bias, undef]);
                ("sampleBias.f32", 61)
            }
            (_, Some(level)) => {
                args.push(level);
                ("sampleLevel.f32", 62)
            }
            _ => {
                args.push(undef);
                ("sample.f32", 60)
            }
        };
        let ret = self.s.t.res_ret;
        let read = self.s.op(b, name, Attr::ReadOnly, ret, code, &args);
        if code != 62 {
            self.reads += 1;
            let texel = self.s.m.extract(b, read, 0);
            self.sum = self.bin(b, Bin::Add, self.sum, texel);
        }
        read
    }

    /// Joins the colour where the ways of a branch meet.
    fn meet(&mut self, next: usize, ways: Vec<(V, usize)>) {
        let float = self.s.t.f32;
        self.sum = self.s.m.phi(next, float);
        self.s.m.set_phi(self.sum, ways);
    }

    fn end(&mut self, b: usize) {
        let (row, column, void) = (self.s.m.i32(0), self.s.m.i8(0), self.s.t.void);
        let sum = self.sum;
        self.s.op(b, "storeOutput.f32", Attr::NoUnwind, void, 5, &[row, row, column, sum]);
        self.s.m.terminate(b, Term::Ret);
        sound(&self.s.m);
    }

    fn name_of(&self, v: V) -> &str {
        self.s.m.of_a_call(v).map_or("", |c| c.0)
    }
}

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 16
    }
    fn of(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn part(&mut self) -> f64 {
        self.of(1 << 20) as f64 / f64::from(1 << 20)
    }
}

/// A quad: three numbers that change little and evenly across it, one that is each pixel's own, one for all.
fn quad(d: &mut Dice) -> [[f64; 5]; 4] {
    let (at, by) = ([0; 3].map(|_| d.part() * 2.0 - 1.0), [0; 6].map(|_| (d.part() - 0.5) * 2e-8));
    let flat = d.part();
    std::array::from_fn(|lane| {
        let (x, y) = ((lane & 1) as f64, (lane >> 1) as f64);
        let smooth = |k: usize| at[k] + x * by[2 * k] + y * by[2 * k + 1];
        [smooth(0), smooth(1), smooth(2), d.part(), flat]
    })
}

/// A program of random steps, branches, loops and reads.
fn random(d: &mut Dice, halves: bool) -> Made {
    fn step(p: &mut Made, d: &mut Dice, b: usize, env: &[V]) -> V {
        let pick = |d: &mut Dice| env[d.of(env.len())];
        let (x, y, z) = (pick(d), pick(d), pick(d));
        let c = p.k([0.5f32, 2.0, 3.0, -1.5][d.of(4)]);
        match d.of(17) {
            0 => p.bin(b, Bin::Add, x, y),
            1 => p.bin(b, Bin::Sub, x, y),
            2 => p.bin(b, Bin::Mul, x, y),
            3 => p.bin(b, Bin::Mul, x, c),
            4 => p.bin(b, Bin::Add, x, c),
            5 => {
                let size = p.of(b, "unary.f32", FABS as u32, &[y]);
                let by = p.bin(b, Bin::Add, size, c);
                let by = p.bin(b, Bin::Mul, by, by);
                let one = p.k(1.0);
                let by = p.bin(b, Bin::Add, by, one);
                p.bin(b, Bin::SDiv, x, by)
            }
            6 => {
                let own = p.over(b, p.input[3], 0.5);
                p.s.m.select(b, own, x, y)
            }
            7 => p.of(b, "unary.f32", FABS as u32, &[x]),
            8 => p.of(b, "unary.f32", SATURATE as u32, &[x]),
            9 => p.of(b, "unary.f32", FRC as u32, &[x]),
            10 => p.of(b, "binary.f32", FMAX as u32, &[x, y]),
            11 => p.of(b, "binary.f32", FMIN as u32, &[x, y]),
            12 => p.of(b, "tertiary.f32", FMAD as u32, &[x, y, z]),
            13 => {
                let (whole, float) = (p.s.t.i32, p.s.t.f32);
                let bits = p.s.m.cast(b, Cast::Bitcast, x, whole);
                p.s.m.cast(b, Cast::Bitcast, bits, float)
            }
            14 if p.halves => {
                let (half, float) = (p.s.m.half(), p.s.t.f32);
                let [x, y] = [x, y].map(|v| p.s.m.cast(b, Cast::FpTrunc, v, half));
                let sum = p.bin(b, Bin::Mul, x, y);
                p.s.flags |= crate::emit::shader::flags::NATIVE_16BIT;
                p.s.m.cast(b, Cast::FpExt, sum, float)
            }
            15 => {
                // (by a step that is not followed, of what has no kink of its own)
                let of = p.input[d.of(3)];
                let of = p.bin(b, Bin::Mul, of, c);
                p.of(b, "unary.f32", 13, &[of])
            }
            _ => {
                let zero = p.k(0.0);
                let read = p.read(b, 2, &[x, y], None, Some(zero));
                p.s.m.extract(b, read, 1)
            }
        }
    }
    fn part(p: &mut Made, d: &mut Dice, mut b: usize, env: &mut Vec<V>, depth: usize) -> usize {
        for _ in 0..3 + d.of(4) {
            for _ in 0..d.of(4) {
                let v = step(p, d, b, env);
                env.push(v);
            }
            // (late ones are of more interest)
            let late = |d: &mut Dice| env[env.len() - 1 - d.of(env.len().min(7))];
            match d.of(if depth < 3 { 7 } else { 3 }) {
                0 | 1 => {
                    let at = [late(d), late(d), late(d)];
                    let bias = (d.of(3) == 0).then(|| match d.of(3) {
                        0 => p.k(0.0),
                        1 => p.k(-1.5),
                        _ => p.input[3],
                    });
                    let kind = KINDS[if d.of(2) == 0 { 0 } else { d.of(KINDS.len()) }];
                    p.read(b, kind, &at, bias, None);
                }
                2 => {}
                3..=5 => {
                    let test = match d.of(8) {
                        0 => p.over(b, p.input[4], 0.5),
                        1 => {
                            let own = p.over(b, p.input[3], 0.75);
                            let bit = p.s.t.i1;
                            p.s.op(b, "waveAnyTrue", Attr::NoUnwind, bit, 113, &[own])
                        }
                        2 | 3 if p.counted.is_some() => {
                            let counted = p.counted.take().unwrap();
                            p.over(b, counted, 1.5)
                        }
                        _ => p.over(b, p.input[3], [0.2, 0.4, 0.6, 0.8][d.of(4)]),
                    };
                    let (before, above) = (p.sum, b);
                    let other = d.of(2) == 0;
                    let (left, next) = (p.block(), p.block());
                    let right = if other { p.block() } else { next };
                    p.s.m.terminate(b, Term::CondBr(test, left, right));
                    p.start(left);
                    let mut mine = env.clone();
                    let left = part(p, d, left, &mut mine, depth + 1);
                    p.s.m.terminate(left, Term::Br(next));
                    let left = (p.sum, mine, left);
                    p.sum = before;
                    let mut theirs = env.clone();
                    let mut from = above;
                    if other {
                        p.start(right);
                        from = part(p, d, right, &mut theirs, depth + 1);
                        p.s.m.terminate(from, Term::Br(next));
                    }
                    p.start(next);
                    let ways = vec![(left.0, left.2), (p.sum, from)];
                    p.meet(next, ways);
                    for _ in 0..d.of(3) {
                        let float = p.s.t.f32;
                        let joined = p.s.m.phi(next, float);
                        let (x, y) = (left.1[left.1.len() - 1 - d.of(3)], theirs[theirs.len() - 1 - d.of(3)]);
                        p.s.m.set_phi(joined, vec![(x, left.2), (y, from)]);
                        env.push(joined);
                    }
                    b = next;
                }
                _ => {
                    // A walk of a few steps, as many as the pixel asks for.
                    let (first, next) = (p.block(), p.block());
                    p.s.m.terminate(b, Term::Br(first));
                    p.start(first);
                    let float = p.s.t.f32;
                    let [walk, count, sum] = [0; 3].map(|_| p.s.m.phi(first, float));
                    let (from, zero, before, above) = (late(d), p.k(0.0), p.sum, b);
                    p.sum = sum;
                    let mut mine = env.clone();
                    mine.push(walk);
                    let last = part(p, d, first, &mut mine, depth + 2);
                    let one = p.k(1.0);
                    // (by what the round made last, behind its reads)
                    let by = p.of(last, "unary.f32", SATURATE as u32, &[mine[mine.len() - 1]]);
                    let on = p.bin(last, Bin::Mul, walk, by);
                    let on = p.bin(last, Bin::Add, on, p.input[d.of(3)]);
                    let more = p.bin(last, Bin::Add, count, one);
                    let three = p.k(3.0);
                    let limit = p.bin(last, Bin::Mul, p.input[3], three);
                    let again = p.s.m.cmp(last, pred::OLT, more, limit);
                    p.s.m.terminate(last, Term::CondBr(again, first, next));
                    p.s.m.set_phi(walk, vec![(from, above), (on, last)]);
                    p.s.m.set_phi(count, vec![(zero, above), (more, last)]);
                    p.s.m.set_phi(sum, vec![(before, above), (p.sum, last)]);
                    b = p.start(next);
                    p.counted = (depth == 0).then_some(more);
                }
            }
        }
        b
    }
    let mut p = Made::new();
    p.halves = halves;
    let mut env = p.input.to_vec();
    let entry = p.s.entry;
    let last = part(&mut p, d, entry, &mut env, 0);
    p.end(last);
    p
}

/// Whether two changes give the same level: each within a fiftieth of the larger of the read's.
fn alike(a: &[[f64; 2]; 3], b: &[[f64; 2]; 3]) -> bool {
    let most = a.iter().chain(b).flatten().fold(0.0f64, |m, x| m.max(x.abs()));
    a.iter().flatten().zip(b.iter().flatten()).all(|(x, y)| (x - y).abs() <= most / 50.0 + 1e-12)
}

/// What a program's reads show before and after: of the pixels of split quads that a GeForce gives the wrong level, how many.
#[derive(Default, Debug)]
struct Count {
    programs: usize,
    reads: usize,
    whole: usize,
    split: usize,
    wrong_before: usize,
    wrong_after: usize,
    console_wrong_before: usize,
    left: usize,
    jumps: usize,
}

/// Runs `p` for `quads` by both rules, makes its reads anew, and runs it again.
fn compare(p: &mut Made, d: &mut Dice, quads: usize, count: &mut Count) {
    let input: Vec<_> = (0..quads).map(|_| quad(d)).collect();
    let biases: HashMap<u32, V> = (p.s.m.blocks.iter().flat_map(|b| b.body.iter().copied()))
        .filter(|&i| p.name_of(V::Inst(i)) == "sampleBias.f32")
        .map(|i| (i, p.s.m.of_a_call(V::Inst(i)).unwrap().1[BIAS]))
        .collect();
    let times = |m: &Module, look: &Look, quad: &[[f64; 5]; 4]| -> f64 {
        biases.get(&look.read).map_or(1.0, |&b| match m.float_bits(b) {
            Some(bits) => f64::from(f32::from_bits(bits)).exp2(),
            None => quad[look.lane][3].exp2(),
        })
    };
    let before: Vec<_> = input
        .iter()
        .map(|q| [Card::Whole, Card::Registers].map(|card| run(&p.s.m, card, &p.order, *q)))
        .collect();
    let done = p.s.m.read_by_gradients(&FLAT);
    sound(&p.s.m);
    (count.programs, count.reads) = (count.programs + 1, count.reads + done);
    for (q, [was, console]) in input.iter().zip(&before) {
        for (card, was) in [(Card::Whole, was), (Card::Registers, console)] {
            let now = run(&p.s.m, card, &p.order, *q);
            assert_eq!(was.colours, now.colours, "no value but a level changes");
            assert_eq!(was.looks.len(), now.looks.len());
            for (a, b) in was.looks.iter().zip(&now.looks) {
                assert_eq!((a.read, a.time, a.lane, a.at, a.whole), (b.read, b.time, b.lane, b.at, b.whole));
                let same = a.level.iter().flatten().zip(b.level.iter().flatten()).all(|(x, y)| x == y);
                let none = a.level.iter().flatten().all(|&x| x == 0.0);
                if a.whole {
                    // The card's own, but for the rounding of a factor, unless it has none at all.
                    let near = |x: f64, y: f64| (x - y).abs() <= 1e-4 * x.abs() + 1e-13;
                    let same = a.level.iter().flatten().zip(b.level.iter().flatten()).all(|(&x, &y)| near(x, y));
                    assert!(same || none, "{a:?} {b:?}");
                    count.whole += 1;
                    continue;
                }
                let by = times(&p.s.m, a, q);
                let asked = a.asked.map(|x| x.map(|x| x * by));
                if a.jump {
                    count.jumps += 1;
                    continue;
                }
                match card {
                    Card::Whole => {
                        count.split += 1;
                        let kept = p.name_of(V::Inst(a.read)) != "sampleGrad.f32";
                        if kept {
                            assert!(same);
                            count.left += usize::from(!alike(&a.level, &asked));
                            continue;
                        }
                        count.wrong_before += usize::from(!alike(&a.level, &asked));
                        count.wrong_after += usize::from(!alike(&b.level, &asked));
                        assert!(alike(&b.level, &asked), "{a:?}\n{b:?}\nasked {asked:?}");
                    }
                    Card::Registers => {
                        // (a coordinate made behind the branch: some lanes' registers hold nothing of it)
                        if a.level.iter().flatten().all(|x| x.is_finite()) {
                            count.console_wrong_before += usize::from(!alike(&a.level, &asked));
                            let same = same || alike(&a.level, &b.level);
                            assert!(same || none, "a card that reads the registers keeps its own: {a:?} {b:?}");
                        }
                    }
                }
            }
        }
    }
}

/// A road's layers as the title has them: coordinates from above, each layer behind a test of the pixel's own weight.
fn layers(kind: u32) -> Made {
    let mut p = Made::new();
    let entry = p.s.entry;
    let [x, y, z, own, _] = p.input;
    let three = p.k(3.0);
    let mut b = entry;
    for limit in [0.3, 0.6] {
        let test = p.over(b, own, limit);
        let (arm, next) = (p.block(), p.block());
        p.s.m.terminate(b, Term::CondBr(test, arm, next));
        p.start(arm);
        let (above, before) = (b, p.sum);
        p.read(arm, kind, &[x, y, z], None, None);
        let tiled = [x, y, z].map(|v| p.bin(arm, Bin::Mul, v, three));
        p.read(arm, kind, &tiled, None, None);
        p.s.m.terminate(arm, Term::Br(next));
        p.start(next);
        let ways = vec![(before, above), (p.sum, arm)];
        p.meet(next, ways);
        b = next;
    }
    p.end(b);
    p
}

/// The fault and its end. A card that goes by the registers has every level right before, and keeps it; one that needs the
/// whole quad has every one wrong where the quad is split, and none after. Where the quad is whole nothing changes.
#[test]
fn a_read_behind_a_branch_takes_the_level_its_coordinate_asks_for_on_both_cards() {
    let mut d = Dice(0x9e37_79b9_7f4a_7c15);
    for kind in KINDS {
        let mut count = Count::default();
        let mut p = layers(kind);
        compare(&mut p, &mut d, 400, &mut count);
        assert_eq!((count.reads, count.left, count.jumps), (4, 0, 0), "{kind}: {count:?}");
        assert!(count.split > 1000 && count.whole > 400, "{kind}: {count:?}");
        assert_eq!((count.wrong_before, count.wrong_after), (count.split, 0), "{kind}: {count:?}");
        assert_eq!(count.console_wrong_before, 0, "{kind}: {count:?}");
        assert_eq!(p.s.m.read_by_gradients(&FLAT), 0, "a second time");
    }
}

/// What it costs: for coordinates from above, each once the four pixels' three values and two differences, and a product for
/// each multiple. The card is asked beside the read only where pixels of a whole quad could differ in a step.
#[test]
fn a_coordinate_from_above_is_taken_once_for_all_its_reads() {
    let count = |p: &Made| p.s.m.blocks.iter().map(|b| b.body.len()).sum::<usize>();
    let asks = |p: &Made| {
        let of = |i: &u32| p.s.m.of_a_call(V::Inst(*i)).is_some_and(|c| p.s.m.int_k(c.1[0]).is_some_and(|k| CHANGES.contains(&(k.1 as u32))));
        p.s.m.blocks.iter().flat_map(|b| &b.body).filter(|i| of(i)).count()
    };
    let mut p = layers(2);
    let before = count(&p);
    assert_eq!(p.s.m.read_by_gradients(&FLAT), 4);
    // Two layers, each two coordinates at the end of its own block above, and two reads of which one has a multiple.
    assert_eq!((count(&p) - before, asks(&p)), (2 * (2 * 5 + 4), 0));
    // By a pixel's own choice of two.
    let mut p = Made::new();
    let (entry, [x, y, z, own, _]) = (p.s.entry, p.input);
    let test = p.over(entry, own, 0.5);
    let (arm, next) = (p.block(), p.block());
    p.s.m.terminate(entry, Term::CondBr(test, arm, next));
    let first = p.over(arm, own, 0.75);
    let at = p.s.m.select(arm, first, x, z);
    let before = p.sum;
    p.read(arm, 2, &[at, y], None, None);
    p.s.m.terminate(arm, Term::Br(next));
    let ways = vec![(before, entry), (p.sum, arm)];
    p.meet(next, ways);
    p.end(next);
    let before = count(&p);
    assert_eq!(p.s.m.read_by_gradients(&FLAT), 1);
    assert_eq!((count(&p) - before, asks(&p)), (3 * 5 + 2 + 4 + 4 + 3 + 4, 4));
}

#[test]
fn random_programs_ask_for_their_levels_and_change_nothing_else() {
    let mut count = Count::default();
    for seed in 1..=200u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let mut p = random(&mut d, true);
        if seed % 2 == 0 {
            p.s.m.optimise(crate::emit::shader_opt() & MODULE);
        }
        compare(&mut p, &mut d, 8, &mut count);
    }
    println!("{count:?}");
    assert!(count.reads > 1000 && count.split > 5000, "{count:?}");
    // (the rest had no change to be had)
    assert!(count.wrong_before * 2 > count.split, "{count:?}");
    assert_eq!(count.left, 0, "{count:?}");
}

/// What is not a read behind a pixel's own branch stays, to the letter.
#[test]
fn every_other_read_keeps_the_level_it_takes_itself() {
    for what in ["every pixel", "the wave", "the triangle", "the quad", "memory", "no known shape", "alike"] {
        let mut p = Made::new();
        let entry = p.s.entry;
        let [x, y, _, own, flat] = p.input;
        let (arm, next) = (p.block(), p.block());
        let mut test = p.over(entry, own, 0.5);
        match what {
            "the wave" => {
                let bit = p.s.t.i1;
                test = p.s.op(entry, "waveAnyTrue", Attr::NoUnwind, bit, 113, &[test]);
            }
            "the triangle" => test = p.over(entry, flat, 0.5),
            "the quad" => {
                let float = p.s.t.f32;
                let mut all = None;
                for lane in 0..4 {
                    let lane = p.s.m.i32(lane);
                    let one = p.s.op(entry, "quadReadLaneAt.f32", Attr::NoUnwind, float, 122, &[own, lane]);
                    all = Some(all.map_or(one, |all| p.bin(entry, Bin::Add, all, one)));
                }
                test = p.over(entry, all.unwrap(), 2.0);
            }
            _ => {}
        }
        let before = p.sum;
        if what == "every pixel" {
            p.read(entry, 2, &[x, y], None, None);
            p.s.m.terminate(entry, Term::Br(arm));
            p.s.m.terminate(arm, Term::Br(next));
        } else {
            p.s.m.terminate(entry, Term::CondBr(test, arm, next));
            match what {
                _ => {
                    match what {
                        "memory" => {
                            let zero = p.k(0.0);
                            let read = p.read(arm, 2, &[x, y], None, Some(zero));
                            let place = [0, 1].map(|k| p.s.m.extract(arm, read, k));
                            p.read(arm, 2, &place, None, None);
                        }
                        "no known shape" => {
                            let handle = p.s.t.handle;
                            p.views[0].1 = p.s.m.undef(handle);
                            p.read(arm, 2, &[x, y], None, None);
                        }
                        "alike" => {
                            p.read(arm, 2, &[flat, flat], None, None);
                        }
                        _ => {
                            p.read(arm, 2, &[x, y], None, None);
                        }
                    }
                    p.s.m.terminate(arm, Term::Br(next));
                    let ways = vec![(before, entry), (p.sum, arm)];
                    p.meet(next, ways);
                }
            }
        }
        p.end(next);
        let text = |m: &Module| {
            let of = |i: &u32| format!("{i} {:?}", m.insts[*i as usize]);
            m.blocks.iter().map(|b| (b.phis.iter().map(of).collect(), b.body.iter().map(of).collect())).collect::<Vec<(Vec<_>, Vec<_>)>>()
        };
        let before = text(&p.s.m);
        assert_eq!(p.s.m.read_by_gradients(&FLAT), 0, "{what}");
        assert!(text(&p.s.m) == before, "{what}");
    }
}

/// The validator takes what is finished with such reads in it.
#[test]
#[cfg(windows)]
fn what_is_made_is_valid() {
    use crate::emit::validator::Validator;
    let Some(path) = Validator::default_path() else { return };
    let Ok(mut validator) = Validator::load(Some(&path)) else { return };
    let was = ON.replace(Some(true));
    let mut done = 0;
    for seed in 1..=150u64 {
        let mut d = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let before = MADE[1].load(Ordering::Relaxed);
        // (16-bit numbers in none: the flag for them is the lowering's to take back when the clean-up drops the last)
        let mut dxil = random(&mut d, false).s.finish();
        done += MADE[1].load(Ordering::Relaxed) - before;
        if let Err(e) = validator.validate(&mut dxil) {
            panic!("{seed}: {e:?}");
        }
    }
    // A coordinate of 16 bits.
    let mut p = Made::new();
    let (entry, x, own) = (p.s.entry, p.input[0], p.input[3]);
    let (half, float) = (p.s.m.half(), p.s.t.f32);
    let test = p.over(entry, own, 0.5);
    let (arm, next) = (p.block(), p.block());
    p.s.m.terminate(entry, Term::CondBr(test, arm, next));
    let [x, y] = [x, own].map(|v| p.s.m.cast(arm, Cast::FpTrunc, v, half));
    let at = p.bin(arm, Bin::Mul, x, y);
    let at = p.s.m.cast(arm, Cast::FpExt, at, float);
    let before = p.sum;
    p.read(arm, 2, &[at, own], None, None);
    p.s.m.terminate(arm, Term::Br(next));
    let ways = vec![(before, entry), (p.sum, arm)];
    p.meet(next, ways);
    p.end(next);
    p.s.flags |= crate::emit::shader::flags::NATIVE_16BIT;
    let before = made()[1];
    validator.validate(&mut p.s.finish()).unwrap();
    assert!(made()[1] > before);
    for kind in KINDS {
        validator.validate(&mut layers(kind).s.finish()).unwrap();
    }
    ON.set(was);
    assert!(done > 100, "{done}");
}

#[test]
fn the_switch_and_the_code_say_which_programs_change() {
    for (text, asks) in [("1", Some(true)), (" on ", Some(true)), ("0", Some(false)), ("off", Some(false)), ("", None), ("2", None)] {
        assert_eq!(word(text), asks, "{text:?}");
    }
    assert!(wanted(None, true) && !wanted(None, false) && wanted(Some(true), false) && !wanted(Some(false), true));
    let image = |op: u32| [0x3c << 26 | op << 18 | 1 << 8, 0].iter().flat_map(|w: &u32| w.to_le_bytes()).collect::<Vec<_>>();
    // image_sample, _b, each with a least level, and the four with offsets
    for op in [0x20, 0x21, 0x25, 0x26, 0x30, 0x31, 0x35, 0x36] {
        assert!(may_change(&image(op)), "{op:#x}");
    }
    // a load, a level of its own or the first, gradients, a comparison, a gather, a question for the level
    for op in [0x00, 0x24, 0x27, 0x22, 0x28, 0x40, 0x60] {
        assert!(!may_change(&image(op)), "{op:#x}");
    }
}

/// A pixel program's container in the console's code: a picture read by the instruction that starts with `sample` at an
/// interpolated place, `behind` a test of the pixel's own or by all.
fn program(sample: u32, behind: bool) -> Vec<u8> {
    use crate::emit::cubes::tests::{first_words, pixel_container};
    let mut code = first_words();
    code.extend([0x7E0C_0280, 0x7E0A_4105]); // v_mov_b32 v6, 0; v_fract_f32 v5, v5
    if behind {
        // v_cmp_lt_f32 vcc_lo, 0.5, v5; s_and_saveexec_b32 s12, vcc_lo; s_cbranch_execz past the sample
        code.extend([0x7C00_0000 | 1 << 17 | 5 << 9 | 0xF0, 0xBE80_0000 | 12 << 16 | 0x3C << 8 | 106, 0xBF88_0002]);
    }
    code.extend([sample, 0x0040_0602]); // v6, v[2:3], s[0:7], s[8:11]
    if behind {
        code.push(0xBE80_0300 | 126 << 16 | 12); // s_mov_b32 exec_lo, s12
    }
    code.extend([0xF800_180F, 0x0606_0606, 0xBF81_0000]); // exp mrt0 v6, v6, v6, v6 done vm; s_endpgm
    pixel_container(&code, &[])
}

/// The same with a read that names no level, behind the test.
pub(in crate::emit) fn behind_a_branch() -> Vec<u8> {
    program(SAMPLE, true)
}

const SAMPLE: u32 = 0xF080_0108;
const SAMPLE_L: u32 = 0xF090_0108;

/// From the console's code to what is kept: a texture sampled where EXEC holds some pixels only. Other programs, and every one
/// where the switch is off, as on a Radeon, keep their bytes and their keys.
#[test]
fn only_programs_with_such_a_read_change_and_only_where_it_is_on() {
    use crate::emit::{by_hash::NO_RULES, rules_for, translate};
    let on = |on: bool, container: &[u8]| {
        let was = ON.replace(Some(on));
        let made = (translate(container).unwrap().dxil, rules_for(container));
        ON.set(was);
        made
    };
    for (sample, behind, changes, keyed) in
        [(SAMPLE, true, true, true), (SAMPLE, false, false, true), (SAMPLE_L, true, false, false)]
    {
        let container = program(sample, behind);
        let [without, with] = [false, true].map(|x| on(x, &container));
        assert_eq!(without.0 != with.0, changes, "{sample:#x} {behind}");
        assert_eq!(without.1, NO_RULES);
        assert_eq!(with.1 != NO_RULES, keyed, "{sample:#x} {behind}");
        #[cfg(windows)]
        if let Some(mut v) =
            crate::emit::validator::Validator::default_path().and_then(|p| crate::emit::validator::Validator::load(Some(&p)).ok())
        {
            [without.0, with.0].iter_mut().for_each(|dxil| v.validate(dxil).unwrap());
        }
    }
}
