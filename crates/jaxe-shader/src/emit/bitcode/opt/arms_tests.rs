use super::*;
use crate::emit::bitcode::{Attr, Bin, Cast, Const, pred};
use crate::emit::bitcode::opt::{ALL, NEW};

thread_local! {
    /// What [`on`] says in this thread, if anything.
    pub(in crate::emit) static ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// A module with the calls the tests make.
struct Made {
    m: Module,
    /// The block that is written to.
    at: usize,
    input: V,
    load: V,
    sample: V,
    store: V,
    first: V,
    barrier: V,
    /// A buffer the program can only read and one it can write.
    views: [V; 2],
    rng: u64,
    regs: Vec<V>,
}

impl Made {
    fn new(seed: u64) -> Self {
        let mut m = Module::default();
        let (i, f, void) = (m.int(32), m.float(), m.void());
        let (byte, bool) = (m.int(8), m.int(1));
        let handle = m.ptr(byte);
        let handle = m.named_struct("dx.types.Handle", vec![handle]);
        let words = m.named_struct("dx.types.ResourceProperties", vec![i, i]);
        let two = m.func_ty(i, vec![i, i]);
        let view = m.func_ty(handle, vec![i, i, bool, bool]);
        let marked = m.func_ty(handle, vec![i, handle, words]);
        let at_place = m.func_ty(i, vec![i, handle, i, i]);
        let to_place = m.func_ty(void, vec![i, handle, i, i]);
        let float = m.func_ty(f, vec![i, f]);
        let none = m.func_ty(void, vec![i, i]);
        let at = m.new_block();
        let input = m.function("dx.op.threadId.i32", two, Some(Attr::ReadNone), false);
        let load = m.function("dx.op.bufferLoad.i32", at_place, Some(Attr::ReadOnly), false);
        let sample = m.function("dx.op.sample.f32", float, Some(Attr::ReadOnly), false);
        let store = m.function("dx.op.bufferStore.i32", to_place, Some(Attr::NoUnwind), false);
        let first = m.function("dx.op.waveReadLaneFirst.i32", two, Some(Attr::NoUnwind), false);
        let barrier = m.function("dx.op.barrier", none, Some(Attr::NoDuplicate), false);
        let create = m.function("dx.op.createHandleFromHeap", view, Some(Attr::ReadNone), false);
        let annotate = m.function("dx.op.annotateHandle", marked, Some(Attr::ReadNone), false);
        let views = [11, 11 | 0x1000].map(|kind| {
            let (op, slot, no) = (m.i32(218), m.i32(kind & 7), m.bool(false));
            let raw = m.call(at, create, vec![op, slot, no, no]);
            let (op, kind, zero) = (m.i32(216), m.i32(kind), m.i32(0));
            let kind = m.aggregate(words, &[kind, zero]);
            m.call(at, annotate, vec![op, raw, kind])
        });
        let mut made =
            Made { m, at, input, load, sample, store, first, barrier, views, rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1, regs: vec![] };
        for n in 0..5 {
            let v = made.given(n);
            made.regs.push(v);
        }
        made
    }

    /// What a lane is given, so that it varies.
    fn given(&mut self, n: u32) -> V {
        let (a, b) = (self.m.i32(93), self.m.i32(n));
        self.m.call(self.at, self.input, vec![a, b])
    }

    fn bin(&mut self, op: Bin, a: V, b: V) -> V {
        self.m.bin(self.at, op, a, b)
    }

    fn add(&mut self, a: V, k: u32) -> V {
        let k = self.m.i32(k);
        self.bin(Bin::Add, a, k)
    }

    fn read(&mut self, a: V) -> V {
        self.read_of(0, a)
    }

    /// Of the buffer that can only be read, or of the other.
    fn read_of(&mut self, view: usize, a: V) -> V {
        let (i, op) = (self.m.int(32), self.m.i32(68));
        let none = self.m.undef(i);
        self.m.call(self.at, self.load, vec![op, self.views[view], a, none])
    }

    fn write(&mut self, place: u32, v: V) {
        let (op, place) = (self.m.i32(69), self.m.i32(place));
        self.m.call(self.at, self.store, vec![op, self.views[1], place, v]);
    }

    fn less(&mut self, a: V, k: u32) -> V {
        let k = self.m.i32(k);
        self.m.cmp(self.at, pred::IULT, a, k)
    }

    fn join(&mut self, of: &[(V, usize)]) -> V {
        let ty = self.m.type_of(of[0].0);
        let p = self.m.phi(self.at, ty);
        self.m.set_phi(p, of.to_vec());
        p
    }

    /// The same twelve instructions wherever it is called: two reads, of `x` and of what the first gave.
    fn piece(&mut self, x: V) -> V {
        let mut v = x;
        for k in 0..2u32 {
            let r = self.read(v);
            let a = self.bin(Bin::Xor, r, x);
            let b = self.add(a, 7 + k);
            let c = self.bin(Bin::Mul, b, r);
            let d = self.bin(Bin::Or, c, a);
            v = self.bin(Bin::Sub, d, b);
        }
        v
    }

    fn end(mut self, v: V) -> Module {
        self.write(1, v);
        self.m.terminate(self.at, Term::Ret);
        self.m
    }

    fn next(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) % n
    }
}

/// What one lane does with these inputs: each write in order, and how it ended.
fn run(m: &Module, inputs: [u32; 5]) -> Vec<(String, Vec<u64>)> {
    let mut vals: Vec<Option<u64>> = vec![None; m.insts.len()];
    let (mut memory, mut trace) = ([3u64; 16], Vec::new());
    let eval = |vals: &[Option<u64>], v: V| match v {
        V::Inst(i) => vals[i as usize].expect("a value made before it is read"),
        V::Const(c) => match &m.consts[c as usize].1 {
            Const::Int(x) => *x as u64 & u64::from(u32::MAX),
            Const::Float(x) => u64::from(*x),
            Const::Aggregate(w) => match &m.consts[w[0] as usize].1 {
                Const::Int(x) => *x as u64,
                _ => 0,
            },
            _ => 0xDEAD_0000,
        },
        _ => panic!("no value"),
    };
    let (mut b, mut from) = (0, NONE);
    for _ in 0..3000 {
        let block = &m.blocks[b];
        let joined: Vec<_> = block
            .phis
            .iter()
            .map(|&p| {
                let Op::Phi(all) = &m.insts[p as usize].op else { panic!("a join") };
                assert_eq!(all.iter().filter(|w| w.1 == from).count(), 1, "one value for the way from {from} to {b}");
                (p, eval(&vals, all.iter().find(|w| w.1 == from).unwrap().0))
            })
            .collect();
        joined.into_iter().for_each(|(p, x)| vals[p as usize] = Some(x));
        for &i in &block.body {
            let inst = &m.insts[i as usize];
            let one = m.int_bits(inst.ty) == Some(1);
            let of = |v: V| eval(&vals, v);
            let r = match &inst.op {
                Op::Bin(op, x, y) => {
                    let (x, y) = (of(*x) as u32, of(*y) as u32);
                    let float = m.int_bits(inst.ty).is_none();
                    let (p, q) = (f32::from_bits(x), f32::from_bits(y));
                    u64::from(match op {
                        Bin::Add if float => (p + q).to_bits(),
                        Bin::Sub if float => (p - q).to_bits(),
                        Bin::Mul if float => (p * q).to_bits(),
                        Bin::Add => x.wrapping_add(y),
                        Bin::Sub => x.wrapping_sub(y),
                        Bin::Mul => x.wrapping_mul(y),
                        Bin::And => x & y,
                        Bin::Or => x | y,
                        Bin::Xor => x ^ y,
                        Bin::Shl => x << (y & 31),
                        Bin::LShr => x >> (y & 31),
                        _ => panic!("not made here"),
                    }) & if one { 1 } else { u64::MAX }
                }
                Op::Cmp(p, x, y) => {
                    let (x, y) = (of(*x), of(*y));
                    u64::from(match *p {
                        pred::EQ => x == y,
                        pred::NE => x != y,
                        pred::IULT => x < y,
                        pred::IUGE => x >= y,
                        pred::IUGT => x > y,
                        pred::IULE => x <= y,
                        _ => panic!("not made here"),
                    })
                }
                Op::Select(c, x, y) => of(if of(*c) & 1 != 0 { *x } else { *y }),
                Op::Cast(Cast::Bitcast | Cast::ZExt, x) => of(*x),
                Op::Call(f, args) => {
                    let a: Vec<u64> = args.iter().map(|&v| of(v)).collect();
                    match m.short(*f) {
                        "threadId.i32" => u64::from(inputs[a[1] as usize % 5]),
                        // (what is only read is not what is written)
                        "bufferLoad.i32" if a[1] == 1 => a[2].wrapping_mul(0x85EB_CA6B) >> 3 & u64::from(u32::MAX) ^ 5,
                        "bufferLoad.i32" => memory[a[2] as usize % 16] ^ (a[2] & 0xFFF),
                        "createHandleFromHeap" => a[1],
                        "annotateHandle" => 1 + (a[2] >> 12 & 1),
                        "sample.f32" => a[1].rotate_left(9) & u64::from(u32::MAX),
                        "waveReadLaneFirst.i32" => a[1],
                        "waveGetLaneIndex" => 6,
                        "waveActiveCountBits" => 1,
                        name => {
                            if name.starts_with("bufferStore") {
                                memory[a[2] as usize % 16] = a[3];
                            }
                            trace.push((name.to_owned(), a));
                            0
                        }
                    }
                }
                other => panic!("not made here: {other:?}"),
            };
            vals[i as usize] = Some(r);
        }
        from = b;
        b = match block.term.expect("an end") {
            Term::Ret => {
                trace.push(("ret".into(), vec![]));
                return trace;
            }
            Term::Br(t) => t,
            Term::CondBr(c, t, f) => {
                if eval(&vals, c) & 1 != 0 { t } else { f }
            }
        };
    }
    trace.push(("still runs".into(), vec![]));
    trace
}

fn size(m: &Module) -> usize {
    m.reached().iter().enumerate().filter(|r| *r.1).map(|(b, _)| m.blocks[b].body.len()).sum()
}

fn reads(m: &Module) -> usize {
    calls(m, "bufferLoad")
}

fn calls(m: &Module, name: &str) -> usize {
    let is = |i: &u32| matches!(&m.insts[*i as usize].op, Op::Call(f, _) if m.short(*f).starts_with(name));
    m.reached().iter().enumerate().filter(|r| *r.1).map(|(b, _)| m.blocks[b].body.iter().filter(|i| is(i)).count()).sum()
}

const PASSES: u32 = ALL | NEW;

/// Writes its pieces once and compares both forms on inputs that go every way. How many pieces there were.
fn once(m: &Module) -> (Module, usize) {
    let mut new = m.clone();
    let done = new.write_arms_once(PASSES);
    for seed in 0..64u32 {
        let x = |n: u32| seed.wrapping_mul(0x85EB_CA6B).rotate_left(n * 7) >> [0, 27, 28, 29, 26][n as usize];
        let inputs = [x(0), x(1), x(2), x(3), x(4)];
        assert_eq!(run(&new, inputs), run(m, inputs), "{inputs:?}");
    }
    new.write();
    (new, done)
}

/// `if (c) { a } else { b }`, each arm from what it is given to what it gives.
fn arms(k: &mut Made, c: V, a: impl FnOnce(&mut Made) -> V, b: impl FnOnce(&mut Made) -> V) -> V {
    let (yes, no, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
    k.m.terminate(k.at, Term::CondBr(c, yes, no));
    let mut of = Vec::new();
    for (at, arm) in [(yes, Box::new(a) as Box<dyn FnOnce(&mut Made) -> V>), (no, Box::new(b))] {
        k.at = at;
        let v = arm(k);
        of.push((v, k.at));
        k.m.terminate(k.at, Term::Br(join));
    }
    k.at = join;
    k.join(&of)
}

#[test]
fn a_piece_in_both_arms_is_written_once() {
    let mut k = Made::new(1);
    let (x, y) = (k.given(0), k.given(1));
    let c = k.less(y, 9);
    let v = arms(
        &mut k,
        c,
        |k| {
            let x = k.add(x, 3);
            k.piece(x)
        },
        |k| {
            let y = k.add(y, 100);
            k.piece(y)
        },
    );
    let (new, done) = once(&k.end(v));
    assert_eq!((done, reads(&new)), (1, 2));
}

/// The console's code runs the lanes of the `else` past the place where the two meet.
#[test]
fn an_else_behind_the_join_of_its_if_is_found_too() {
    let mut k = Made::new(1);
    let (x, y) = (k.given(0), k.given(1));
    let c = k.less(y, 9);
    let yes = k.m.bool(true);
    let not = k.bin(Bin::Xor, c, yes);
    let v = arms(&mut k, c, |k| k.piece(x), |_| x);
    let v = arms(
        &mut k,
        not,
        |k| {
            let y = k.add(y, 100);
            k.piece(y)
        },
        |_| v,
    );
    let (new, done) = once(&k.end(v));
    assert_eq!((done, reads(&new)), (1, 2));
}

/// `a || b`: a piece for each way to it, and one way past both.
#[test]
fn a_piece_for_each_way_to_it_goes_behind_them_with_a_way_past() {
    let mut k = Made::new(1);
    let (x, y, z) = (k.given(0), k.given(1), k.given(2));
    let (a, b) = (k.less(y, 9), k.less(z, 5));
    let v = arms(
        &mut k,
        a,
        |k| k.piece(x),
        |k| {
            arms(
                k,
                b,
                |k| {
                    let y = k.add(y, 1);
                    k.piece(y)
                },
                |k| k.add(z, 77),
            )
        },
    );
    let (new, done) = once(&k.end(v));
    assert_eq!((done, reads(&new)), (1, 2));
}

#[test]
fn a_piece_with_a_loop_of_two_exits_and_an_early_return_is_written_once() {
    let mut k = Made::new(1);
    let (x, y) = (k.given(0), k.given(1));
    let c = k.less(y, 9);
    let piece = |k: &mut Made, x: V| {
        let (head, more, leave, out) = (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
        let before = k.at;
        k.m.terminate(before, Term::Br(head));
        k.at = head;
        let zero = k.m.i32(0);
        let (n, v) = (k.join(&[(zero, before)]), k.join(&[(x, before)]));
        let r = k.piece(v);
        let stop = k.less(r, 1 << 28);
        k.m.terminate(head, Term::CondBr(stop, out, more));
        k.at = more;
        let (next, far) = (k.add(n, 1), k.less(r, 1 << 30));
        let w = k.bin(Bin::Xor, r, next);
        k.m.terminate(more, Term::CondBr(far, leave, head));
        k.m.set_phi(n, vec![(zero, before), (next, more)]);
        k.m.set_phi(v, vec![(x, before), (w, more)]);
        k.at = leave;
        k.write(3, w);
        k.m.terminate(leave, Term::Ret);
        k.at = out;
        k.join(&[(r, head)])
    };
    let v = arms(
        &mut k,
        c,
        |k| piece(k, x),
        |k| {
            let y = k.add(y, 100);
            piece(k, y)
        },
    );
    let (new, done) = once(&k.end(v));
    assert_eq!((done, reads(&new)), (1, 2));
}

#[test]
fn pieces_in_pieces_and_in_a_loop_are_each_written_once() {
    let mut k = Made::new(1);
    let (x, y, z) = (k.given(0), k.given(1), k.given(2));
    let (head, out) = (k.m.new_block(), k.m.new_block());
    let before = k.at;
    k.m.terminate(before, Term::Br(head));
    k.at = head;
    let zero = k.m.i32(0);
    let (n, v) = (k.join(&[(zero, before)]), k.join(&[(x, before)]));
    let c = k.less(y, 9);
    let inner = |k: &mut Made, v: V| {
        let b = k.less(z, 5);
        arms(
            k,
            b,
            |k| k.piece(v),
            |k| {
                let v = k.add(v, 5);
                k.piece(v)
            },
        )
    };
    let w = arms(
        &mut k,
        c,
        |k| inner(k, v),
        |k| {
            let v = k.bin(Bin::Xor, v, z);
            inner(k, v)
        },
    );
    let next = k.add(n, 1);
    let more = k.less(next, 3);
    let latch = k.at;
    k.m.terminate(latch, Term::CondBr(more, head, out));
    k.m.set_phi(n, vec![(zero, before), (next, latch)]);
    k.m.set_phi(v, vec![(x, before), (w, latch)]);
    k.at = out;
    let (new, done) = once(&k.end(w));
    assert_eq!((done, reads(&new)), (2, 2));
}

/// The loops of a translation end by a number that says so and a count of the turns, both asked at the loop's end.
#[test]
fn a_way_out_that_is_asked_again_at_the_loops_end_goes_out_at_once() {
    let mut k = Made::new(1);
    let (x, y) = (k.given(0), k.given(1));
    let (head, more, latch, out) = (k.m.new_block(), k.m.new_block(), k.m.new_block(), k.m.new_block());
    let before = k.at;
    let (zero, one) = (k.m.i32(0), k.m.i32(1));
    k.m.terminate(before, Term::Br(head));
    k.at = head;
    let (n, v) = (k.join(&[(zero, before)]), k.join(&[(x, before)]));
    let found = k.less(v, 1 << 29);
    k.m.terminate(head, Term::CondBr(found, latch, more));
    k.at = more;
    let w = k.add(v, 0x3000_0000);
    k.m.terminate(more, Term::Br(latch));
    k.at = latch;
    // (what the lanes that found it hand on is nothing anybody reads)
    let (next, over) = (k.join(&[(w, more), (y, head)]), k.join(&[(zero, more), (one, head)]));
    let turns = k.add(n, 1);
    let over = k.m.cmp(latch, pred::NE, zero, over);
    let many = k.m.i32(9);
    let many = k.m.cmp(latch, pred::IUGE, turns, many);
    let end = k.bin(Bin::Or, over, many);
    k.m.terminate(latch, Term::CondBr(end, out, head));
    k.m.set_phi(n, vec![(zero, before), (turns, latch)]);
    k.m.set_phi(v, vec![(x, before), (next, latch)]);
    k.at = out;
    let m = k.end(v);
    let mut new = m.clone();
    assert_eq!(new.plain_arms(PASSES)[0], 1);
    assert_eq!(new.dominator_tree().preds[out].len(), 2);
    for x in [0, 1 << 28, 1 << 29, 1 << 30, 3 << 30, u32::MAX] {
        assert_eq!(run(&new, [x, 77, 0, 0, 0]), run(&m, [x, 77, 0, 0, 0]), "{x:x}");
    }
}

/// Which way a lane came can be joined as the answer itself.
#[test]
fn an_answer_that_is_joined_is_known_on_each_way_to_it() {
    for turned in [false, true] {
        let mut k = Made::new(1);
        let (x, y) = (k.given(0), k.given(1));
        let c = k.less(y, 9);
        let (yes, no, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        let w = k.add(y, 50);
        k.m.terminate(k.at, Term::CondBr(c, yes, no));
        k.m.terminate(no, Term::Br(join));
        k.at = yes;
        let v = k.piece(x);
        k.m.terminate(yes, Term::Br(join));
        k.at = join;
        let v = k.join(&[(v, yes), (x, no)]);
        let (a, b) = (k.m.bool(turned), k.m.bool(!turned));
        let second = k.join(&[(a, yes), (b, no)]);
        let (one, other) = (|k: &mut Made| k.piece(w), |_: &mut Made| v);
        let v = if turned { arms(&mut k, second, other, one) } else { arms(&mut k, second, one, other) };
        let (new, done) = once(&k.end(v));
        assert_eq!((done, reads(&new)), (1, 2), "{turned}");
    }
}

/// What one arm has at hand the other may make further down, where it is read.
#[test]
fn a_value_made_further_down_in_one_arm_is_made_ahead_of_the_join() {
    let mut k = Made::new(1);
    let (x, y, z) = (k.given(0), k.given(1), k.given(2));
    let (c, d) = (k.less(y, 9), k.less(z, 1 << 27));
    let sum = k.add(z, 21);
    let piece = |k: &mut Made, x: V, down: bool| {
        let r = k.read(x);
        arms(
            k,
            d,
            |k| {
                let s = if down {
                    let s = k.bin(Bin::Xor, y, z);
                    k.add(s, 4)
                } else {
                    sum
                };
                let v = k.bin(Bin::Xor, r, s);
                k.piece(v)
            },
            |_| r,
        )
    };
    let v = arms(&mut k, c, |k| piece(k, x, false), |k| piece(k, y, true));
    let (new, done) = once(&k.end(v));
    assert_eq!((done, reads(&new)), (1, 3));
}

/// The same work written another way: whole numbers the other way round, the lane's own number asked for again, and the
/// first lane's value of what all lanes have.
#[test]
fn a_piece_is_the_same_with_its_operands_exchanged_and_a_first_lane_asked_for_nothing() {
    for (second, done, left) in [("as the first", 1, 3), ("exchanged", 1, 3), ("the first lane's", 1, 3), ("a difference the other way round", 0, 6)] {
        let mut k = Made::new(1);
        let (x, y) = (k.given(0), k.given(1));
        let c = k.less(y, 9);
        let i = k.m.int(32);
        let of = k.m.func_ty(i, vec![i]);
        let lane = k.m.function("dx.op.waveGetLaneIndex", of, Some(Attr::ReadOnly), false);
        let place = k.m.i32(40);
        let all = k.read(place);
        let piece = |k: &mut Made, x: V, how: &str| {
            let op = k.m.i32(111);
            let n = k.m.call(k.at, lane, vec![op]);
            let all = if how == "the first lane's" {
                let op = k.m.i32(118);
                k.m.call(k.at, k.first, vec![op, all])
            } else {
                all
            };
            let r = k.read(x);
            let (r, n) = if how == "exchanged" { (n, r) } else { (r, n) };
            let v = k.bin(Bin::Add, r, n);
            let v = k.bin(Bin::Mul, v, all);
            let v = k.add(v, 3);
            let w = if how == "a difference the other way round" { k.bin(Bin::Sub, x, v) } else { k.bin(Bin::Sub, v, x) };
            let r = k.read(w);
            let v = k.bin(Bin::Xor, r, w);
            k.add(v, 11)
        };
        let v = arms(&mut k, c, |k| piece(k, x, "as the first"), |k| piece(k, y, second));
        let (new, found) = once(&k.end(v));
        if left == 6 {
            // (what comes ahead of the difference may still be made once, not what comes of it)
            assert!(reads(&new) >= 4, "{second}: {found} {}", reads(&new));
        } else {
            assert_eq!((found, reads(&new)), (done, left), "{second}");
        }
    }
}

/// Each of these stays in its arm: the piece with one thing beside it that other lanes see, or that sees them.
#[test]
fn what_other_lanes_see_keeps_a_piece_in_its_arm() {
    for what in [
        "nothing",
        "barrier",
        "a store behind the read in one arm",
        "a read of what can be written",
        "a store, and a read of it ahead of the other",
        "first lane of what varies",
        "how many lanes run with it",
        "level of the quad",
        "a branch all lanes take alike",
    ] {
        let mut k = Made::new(1);
        let (x, y) = (k.given(0), k.given(1));
        let c = if what == "a branch all lanes take alike" {
            let place = k.m.i32(5);
            let v = k.read(place);
            k.less(v, 9)
        } else {
            k.less(y, 9)
        };
        let piece = |k: &mut Made, x: V, second: bool| {
            if what == "a store, and a read of it ahead of the other" {
                let x = if second { k.read_of(1, x) } else { k.add(x, 1) };
                let v = k.piece(x);
                k.write(4, v);
                return v;
            }
            let v = k.piece(x);
            match what {
                "barrier" => {
                    let (op, mode) = (k.m.i32(80), k.m.i32(9));
                    k.m.call(k.at, k.barrier, vec![op, mode]);
                    v
                }
                "a store behind the read in one arm" => {
                    if second {
                        k.write(4, x);
                    }
                    v
                }
                "a read of what can be written" => {
                    let w = k.read_of(1, v);
                    k.bin(Bin::Xor, w, v)
                }
                "first lane of what varies" => {
                    let op = k.m.i32(118);
                    k.m.call(k.at, k.first, vec![op, v])
                }
                "how many lanes run with it" => {
                    let (i, bit) = (k.m.int(32), k.m.int(1));
                    let of = k.m.func_ty(i, vec![i, bit]);
                    let count = k.m.function("dx.op.waveActiveCountBits", of, Some(Attr::NoUnwind), false);
                    let (op, all) = (k.m.i32(135), k.m.bool(true));
                    let n = k.m.call(k.at, count, vec![op, all]);
                    k.bin(Bin::Add, v, n)
                }
                "level of the quad" => {
                    let (op, f, i) = (k.m.i32(60), k.m.float(), k.m.int(32));
                    let v = k.m.cast(k.at, Cast::Bitcast, v, f);
                    let w = k.m.call(k.at, k.sample, vec![op, v]);
                    k.m.cast(k.at, Cast::Bitcast, w, i)
                }
                _ => v,
            }
        };
        let v = arms(&mut k, c, |k| piece(k, x, false), |k| piece(k, y, true));
        let (new, done) = once(&k.end(v));
        let buffer = reads(&new);
        match what {
            "nothing" => assert_eq!((done, buffer), (1, 2), "{what}"),
            // (the count stays in the arms, where it counts who runs there, and comes in by a join)
            "how many lanes run with it" => assert_eq!((done, buffer, calls(&new, "waveActive")), (1, 2, 2), "{what}"),
            // (what it is made of may be made in one place, were it not for the join each part then needs)
            "a read of what can be written" => assert_eq!((done, buffer), (0, 6), "{what}"),
            "a store, and a read of it ahead of the other" => assert_eq!((done, buffer), (0, 5), "{what}"),
            // (one more asks for the branch)
            "a branch all lanes take alike" => assert_eq!((done, buffer), (0, 5), "{what}"),
            _ => assert_eq!((done, buffer), (0, 4), "{what}"),
        }
    }
}

/// An `else` is not put beside its `if` where the lanes of one read what those of the other write: the console ran the
/// `if` first.
#[test]
fn an_else_that_reads_what_its_if_writes_stays_behind_it() {
    for (reads, writes, nested) in [(false, true, true), (true, false, true), (true, true, false)] {
        let mut k = Made::new(1);
        let (x, y) = (k.given(0), k.given(1));
        let c = k.less(y, 9);
        let yes = k.m.bool(true);
        let not = k.bin(Bin::Xor, c, yes);
        let first = |k: &mut Made| {
            if writes {
                k.write(3, x);
            }
            k.add(x, 1)
        };
        let v = arms(&mut k, c, first, |_| x);
        let v = arms(&mut k, not, |k| k.read_of(usize::from(reads), y), |_| v);
        let mut m = k.end(v);
        assert_eq!(m.nest_arms()[0], usize::from(nested), "{reads} {writes}");
    }
}

#[test]
fn the_switch_takes_one_or_hashes() {
    for word in ["", "0", "on", "776d83", "776d835d,", "776d835dxx"] {
        assert_eq!(Asked::of(word), None, "{word}");
    }
    let of = |w| Asked::of(w).unwrap();
    assert!(of(" 1 ").names(0));
    let two = of("776d835d, 8bbcbda6008eaa37");
    assert!(two.names(0x776d_835d_a5ff_a646) && two.names(0x8bbc_bda6_008e_aa37));
    assert!(!two.names(0x776d_835c_ffff_ffff) && !two.names(0x8bbc_bda6_008e_aa38));
}

/// Programs whose arms hold the same code by chance and by design, ifs behind ifs, loops and returns, before and after.
#[test]
fn random_programs_do_the_same_before_and_after() {
    fn code(k: &mut Made, deep: u32) {
        for _ in 0..1 + k.next(3) {
            let n = k.next(5) as usize;
            let a = k.regs[k.rng as usize % 5];
            match k.next(if deep == 0 { 6 } else { 10 }) {
                0 => k.regs[n] = k.piece(a),
                1 => k.regs[n] = k.read(a),
                2 => {
                    let b = k.regs[n];
                    k.regs[n] = k.bin(Bin::Xor, a, b)
                }
                3 => {
                    let by = k.next(50) as u32;
                    k.regs[n] = k.add(a, by)
                }
                4 => k.write(n as u32, a),
                5 => {
                    let c = k.less(a, 1 << 20);
                    let b = k.regs[n];
                    k.regs[n] = k.m.select(k.at, c, a, b)
                }
                6 => turn(k, deep - 1),
                7 => stop(k, a),
                _ => part(k, a, deep - 1),
            }
        }
    }
    /// Two arms; half the time the second ends with the code of the first.
    fn part(k: &mut Made, a: V, deep: u32) {
        let c = k.less(a, [9, 1 << 12, 1 << 31][k.rng as usize % 3]);
        let (apart, same) = (k.next(3) == 0, k.next(2) == 0);
        let (regs, mut of) = (k.regs.clone(), Vec::new());
        // (as the console does it: the `else` behind the join)
        let (yes, no, join) = (k.m.new_block(), k.m.new_block(), k.m.new_block());
        k.m.terminate(k.at, Term::CondBr(c, yes, if apart { join } else { no }));
        let from = k.at;
        k.at = yes;
        code(k, 0);
        let seed = k.rng;
        code(k, deep);
        of.push((std::mem::replace(&mut k.regs, regs.clone()), k.at));
        k.m.terminate(k.at, Term::Br(join));
        if apart {
            of.push((regs.clone(), from));
            meet(k, join, &of);
            let (no, end) = (k.m.new_block(), k.m.new_block());
            let yes = k.m.bool(true);
            let not = k.bin(Bin::Xor, c, yes);
            let (from, before) = (k.at, k.regs.clone());
            k.m.terminate(from, Term::CondBr(not, no, end));
            k.at = no;
            k.regs = regs;
            second(k, same, seed, deep);
            let of = [(k.regs.clone(), k.at), (before, from)];
            k.m.terminate(k.at, Term::Br(end));
            meet(k, end, &of);
        } else {
            k.at = no;
            second(k, same, seed, deep);
            of.push((k.regs.clone(), k.at));
            k.m.terminate(k.at, Term::Br(join));
            meet(k, join, &of);
        }
    }
    fn second(k: &mut Made, same: bool, seed: u64, deep: u32) {
        code(k, 0);
        let after = k.rng;
        if same {
            k.rng = seed;
            code(k, deep);
            k.rng = after;
        } else {
            code(k, deep);
        }
    }
    fn meet(k: &mut Made, at: usize, of: &[(Vec<V>, usize)]) {
        k.at = at;
        for n in 0..5 {
            let all: Vec<_> = of.iter().map(|w| (w.0[n], w.1)).collect();
            k.regs[n] = k.join(&all);
        }
    }
    fn stop(k: &mut Made, a: V) {
        let c = k.less(a, 1 << 29);
        let (end, on) = (k.m.new_block(), k.m.new_block());
        k.m.terminate(k.at, Term::CondBr(c, end, on));
        k.at = end;
        k.write(7, a);
        k.m.terminate(end, Term::Ret);
        k.at = on;
    }
    fn turn(k: &mut Made, deep: u32) {
        let (head, out, before) = (k.m.new_block(), k.m.new_block(), k.at);
        k.m.terminate(before, Term::Br(head));
        k.at = head;
        let zero = k.m.i32(0);
        let count = k.join(&[(zero, before)]);
        let given = k.regs.clone();
        let joins: Vec<V> = given.iter().map(|&v| k.join(&[(v, before)])).collect();
        k.regs = joins.clone();
        code(k, deep);
        let next = k.add(count, 1);
        let limit = 1 + k.next(3) as u32;
        let more = k.less(next, limit);
        let latch = k.at;
        k.m.terminate(latch, Term::CondBr(more, head, out));
        k.m.set_phi(count, vec![(zero, before), (next, latch)]);
        for (n, &p) in joins.iter().enumerate() {
            k.m.set_phi(p, vec![(given[n], before), (k.regs[n], latch)]);
        }
        k.at = out;
    }
    let (mut pieces, mut programs, mut left) = (0, 0, 0isize);
    for seed in 1..400 {
        let mut k = Made::new(seed);
        code(&mut k, 3);
        code(&mut k, 3);
        for n in 0..4 {
            let v = k.regs[n];
            k.write(n as u32, v);
        }
        let v = k.regs[4];
        let m = k.end(v);
        let (new, done) = once(&m);
        pieces += done;
        programs += usize::from(done > 0);
        if done > 0 {
            let mut old = m.clone();
            old.tidy_joins(PASSES);
            left += size(&old) as isize - size(&new) as isize;
        }
    }
    println!("{pieces} pieces in {programs} programs, {left} instructions less");
    assert!(pieces > 90 && programs > 60, "{pieces} pieces in {programs} programs");
}
