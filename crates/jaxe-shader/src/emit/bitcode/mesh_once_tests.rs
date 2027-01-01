//! [`Module::write_mesh_outputs_once`] on made-up mesh programs, each run lane by lane before and
//! after: the same triangles at the same places, with the same vertices and values.

use super::super::{Attr, Bin, Cast, Op, Term, V, pred};
use super::*;

/// Lanes of a group here.
const LANES: u32 = 6;

struct Made {
    m: Module,
    rng: u64,
    cur: usize,
    lane: V,
    /// Numbers every way to here has made.
    known: Vec<V>,
    /// The counts, where they are past 0 lanes at all.
    counts: Option<(V, V)>,
    mesh: Mesh,
    /// Where a lane is sent that is done.
    early: bool,
    /// Corners are small, as the title's are.
    near: bool,
}

impl Made {
    fn new(seed: u64, mesh: Mesh) -> Self {
        let mut m = Module::default();
        let void = m.void();
        let main = m.func_ty(void, vec![]);
        m.ptr(main);
        m.function("main", main, None, true);
        let cur = m.new_block();
        let mut made = Self {
            m,
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            cur,
            lane: V::Const(0),
            known: Vec::new(),
            counts: None,
            mesh,
            early: true,
            near: false,
        };
        made.lane = made.op("flattenedThreadIdInGroup.i32", 96, &[], true);
        for k in 0..6 {
            let k = made.m.i32(k);
            let v = made.op("loadInput.i32", 4, &[k], true);
            made.known.push(v);
        }
        made
    }

    fn below(&mut self, n: u64) -> u64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 20) % n
    }

    fn op(&mut self, name: &str, code: u32, args: &[V], gives: bool) -> V {
        let word = self.m.int(32);
        let ret = if gives { word } else { self.m.void() };
        let params = std::iter::once(word)
            .chain(args.iter().map(|&a| self.m.type_of(a)))
            .collect();
        let ty = self.m.func_ty(ret, params);
        self.m.ptr(ty);
        let f = self
            .m
            .function(&format!("dx.op.{name}"), ty, Some(Attr::NoUnwind), false);
        let all = std::iter::once(self.m.i32(code))
            .chain(args.iter().copied())
            .collect();
        self.m.call(self.cur, f, all)
    }

    fn any(&mut self) -> V {
        let n = self.below(self.known.len() as u64) as usize;
        self.known[n]
    }

    fn number(&mut self) -> V {
        let (a, b) = (self.any(), self.any());
        let op = [Bin::Add, Bin::Xor, Bin::Mul, Bin::And][self.below(4) as usize];
        let v = self.m.bin(self.cur, op, a, b);
        self.known.push(v);
        v
    }

    fn test(&mut self) -> V {
        let (v, mask, zero) = (self.any(), 1 << self.below(5), self.m.i32(0));
        let mask = self.m.i32(mask);
        let bit = self.m.bin(self.cur, Bin::And, v, mask);
        self.m.cmp(self.cur, pred::NE, bit, zero)
    }

    /// The counts, and every triangle culled, or with `some` only for some lanes, as where the counts are the
    /// program's own. `of_group`: no constants.
    fn counts(&mut self, of_group: bool, some: bool) {
        let count = |this: &mut Self, k: u32, most: u32| {
            let limit = this.m.i32(most);
            if !of_group {
                return limit;
            }
            let k = this.m.i32(k);
            let asked = this.op("groupId.i32", 94, &[k], true);
            let below = this.m.cmp(this.cur, pred::IULT, asked, limit);
            this.m.select(this.cur, below, asked, limit)
        };
        let v = count(self, 0, self.mesh.max_vertices);
        let p = count(self, 1, self.mesh.max_primitives);
        self.op("setMeshOutputCounts", 168, &[v, p], false);
        self.counts = Some((v, p));
        let zero = self.m.i32(0);
        let wanted = some.then(|| self.test());
        for pass in 0..self.mesh.max_primitives.div_ceil(LANES) {
            let index = if pass == 0 {
                self.lane
            } else {
                let past = self.m.i32(pass * LANES);
                self.m.bin(self.cur, Bin::Add, self.lane, past)
            };
            self.guarded(index, p, |this| {
                let cull = |this: &mut Self| {
                    this.op("emitIndices", 169, &[index, zero, zero, zero], false);
                };
                match wanted {
                    Some(wanted) => this.branch(wanted, cull, |_| {}),
                    None => cull(this),
                }
            });
        }
    }

    /// `f` for the lanes below `count`: as the lowering has it, without a question where it is all of them.
    fn guarded(&mut self, index: V, count: V, f: impl FnOnce(&mut Self)) {
        if index == self.lane
            && self
                .m
                .int_value(count)
                .is_some_and(|n| n >= i64::from(LANES))
        {
            return f(self);
        }
        let below = self.m.cmp(self.cur, pred::IULT, index, count);
        self.branch(below, f, |_| {});
    }

    fn branch(&mut self, c: V, yes: impl FnOnce(&mut Self), no: impl FnOnce(&mut Self)) {
        let (a, b, next) = (self.m.new_block(), self.m.new_block(), self.m.new_block());
        self.m.terminate(self.cur, Term::CondBr(c, a, b));
        let known = self.known.len();
        let mut ways = Vec::new();
        self.cur = a;
        yes(self);
        ways.push((*self.known.last().unwrap(), self.cur));
        self.m.terminate(self.cur, Term::Br(next));
        self.known.truncate(known);
        self.cur = b;
        no(self);
        ways.push((*self.known.last().unwrap(), self.cur));
        self.m.terminate(self.cur, Term::Br(next));
        self.known.truncate(known);
        self.cur = next;
        let word = self.m.int(32);
        let join = self.m.phi(next, word);
        self.m.set_phi(join, ways);
        self.known.push(join);
    }

    fn write(&mut self) {
        let kind = self.below(4);
        let (v, p) = self.counts.unwrap();
        let (mut x, mut y, mut z) = (self.any(), self.any(), self.number());
        if self.near && kind == 0 {
            let seven = self.m.i32(7);
            [x, y, z] = [x, y, z].map(|v| self.m.bin(self.cur, Bin::And, v, seven));
        }
        let lane = self.lane;
        let (row, col) = (self.m.i32(0), self.below(2) as u8);
        let col = self.m.i8(col);
        match kind {
            0 => self.guarded(lane, p, |this| {
                this.op("emitIndices", 169, &[lane, x, y, z], false);
            }),
            1 => self.guarded(lane, p, |this| {
                let id = this.m.i32(0);
                this.op(
                    "storePrimitiveOutput.i32",
                    172,
                    &[id, row, col, x, lane],
                    false,
                );
            }),
            2 => self.guarded(lane, v, |this| {
                let id = this.m.i32(1);
                this.op(
                    "storeVertexOutput.i32",
                    171,
                    &[id, row, col, x, lane],
                    false,
                );
            }),
            _ => self.guarded(lane, v, |this| {
                let (id, float) = (this.m.i32(0), this.m.float());
                let x = this.m.cast(this.cur, Cast::Bitcast, x, float);
                this.op(
                    "storeVertexOutput.f32",
                    171,
                    &[id, row, col, x, lane],
                    false,
                );
            }),
        }
    }

    fn body(&mut self, depth: u32, writes: bool) {
        for _ in 0..1 + self.below(4) {
            match self.below(8) {
                0..=2 if writes => self.write(),
                3 | 4 if depth > 0 => {
                    let c = self.test();
                    self.branch(
                        c,
                        |s| s.body(depth - 1, writes),
                        |s| s.body(depth - 1, writes),
                    );
                }
                5 if depth > 0 => self.turns(depth, writes),
                6 if self.early && writes => {
                    let c = self.test();
                    let (out, on) = (self.m.new_block(), self.m.new_block());
                    self.m.terminate(self.cur, Term::CondBr(c, out, on));
                    self.cur = out;
                    let known = self.known.len();
                    self.write();
                    self.known.truncate(known);
                    self.m.terminate(self.cur, Term::Ret);
                    self.cur = on;
                }
                _ => {
                    self.number();
                }
            }
        }
    }

    /// A loop that ends by a test or at its limit.
    fn turns(&mut self, depth: u32, writes: bool) {
        let (head, latch, next) = (self.m.new_block(), self.m.new_block(), self.m.new_block());
        let (word, zero, one, most) = (self.m.int(32), self.m.i32(0), self.m.i32(1), self.m.i32(4));
        let (before, known) = (self.cur, self.known.len());
        self.m.terminate(before, Term::Br(head));
        let turn = self.m.phi(head, word);
        self.known.push(turn);
        self.cur = head;
        self.body(depth - 1, writes);
        let done = self.test();
        self.m.terminate(self.cur, Term::CondBr(done, next, latch));
        let more = self.m.bin(latch, Bin::Add, turn, one);
        let again = self.m.cmp(latch, pred::IULT, more, most);
        self.m.terminate(latch, Term::CondBr(again, head, next));
        self.m.set_phi(turn, vec![(zero, before), (more, latch)]);
        self.known.truncate(known);
        self.cur = next;
    }

    fn done(mut self) -> Module {
        self.m.terminate(self.cur, Term::Ret);
        self.m
    }
}

/// A write's place: the call's number, its output and the vertex or triangle.
type Place = ([u32; 4], u32);

#[derive(Debug, Default, PartialEq)]
struct Group {
    counts: Option<(u32, u32)>,
    held: BTreeMap<Place, [u32; 3]>,
    /// The most writes one lane made to one place.
    most: usize,
    /// The word of the request.
    asked: Option<u32>,
    /// Instructions the first lane ran ahead of the counts.
    ahead: usize,
}

/// Runs the lanes of one group.
fn run(m: &Module, seed: u32) -> Group {
    let mut group = Group::default();
    let input = |lane: u32, k: u32| {
        (seed ^ lane.wrapping_mul(0x0101_6B2F) ^ k << 7)
            .wrapping_mul(0x9E37_79B1)
            .rotate_left(9 + k)
    };
    for lane in 0..LANES {
        let mut vals = vec![None::<u32>; m.insts.len()];
        let mut times = BTreeMap::<Place, usize>::new();
        let mut counts = None;
        let (mut b, mut from, mut ran) = (0, usize::MAX, 0);
        for step in 0.. {
            assert!(step < 5000);
            let of = |vals: &[Option<u32>], v: V| match v {
                V::Inst(i) => vals[i as usize].expect("made before it is read"),
                V::Const(_) => match m.int_value(v) {
                    Some(n) => n as u32,
                    None => m.f32_value(v).expect("a number").to_bits(),
                },
                _ => panic!("no number"),
            };
            let joined: Vec<_> = (m.blocks[b].phis.iter())
                .map(|&p| {
                    let Op::Phi(ways) = &m.insts[p as usize].op else {
                        panic!()
                    };
                    (
                        p,
                        of(
                            &vals,
                            ways.iter().find(|w| w.1 == from).expect("this way").0,
                        ),
                    )
                })
                .collect();
            joined
                .into_iter()
                .for_each(|(p, x)| vals[p as usize] = Some(x));
            for &i in &m.blocks[b].body {
                ran += 1;
                let value = match &m.insts[i as usize].op {
                    Op::Bin(op, x, y) => {
                        let (x, y) = (of(&vals, *x), of(&vals, *y));
                        match op {
                            Bin::Add => x.wrapping_add(y),
                            Bin::Mul => x.wrapping_mul(y),
                            Bin::Xor => x ^ y,
                            Bin::And => x & y,
                            Bin::Or => x | y,
                            Bin::Shl => x << (y & 31),
                            Bin::LShr => x >> (y & 31),
                            _ => panic!("{op:?}"),
                        }
                    }
                    Op::Cmp(p, x, y) => {
                        let (x, y) = (of(&vals, *x), of(&vals, *y));
                        u32::from(match *p {
                            pred::EQ => x == y,
                            pred::NE => x != y,
                            pred::IULT => x < y,
                            pred::IUGE => x >= y,
                            pred::IUGT => x > y,
                            pred::IULE => x <= y,
                            p => panic!("{p}"),
                        })
                    }
                    Op::Select(c, x, y) => of(&vals, if of(&vals, *c) & 1 != 0 { *x } else { *y }),
                    Op::Cast(_, x) => of(&vals, *x),
                    Op::Call(_, args) => {
                        let a: Vec<u32> = args.iter().map(|&a| of(&vals, a)).collect();
                        let (key, index, held) = match a[0] {
                            96 => {
                                vals[i as usize] = Some(lane);
                                continue;
                            }
                            4 => {
                                vals[i as usize] = Some(input(lane, a[1]));
                                continue;
                            }
                            94 => {
                                vals[i as usize] = Some(input(99, a[1]) % 12);
                                continue;
                            }
                            139 => {
                                vals[i as usize] = Some((a[1] * 7 + seed) % 11);
                                continue;
                            }
                            168 => {
                                assert_eq!(counts.replace((a[1], a[2])), None, "counts twice");
                                if lane == 0 {
                                    group.ahead = ran;
                                }
                                continue;
                            }
                            169 => ([169, 0, 0, 0], a[1], [a[2], a[3], a[4]]),
                            code => ([code, a[1], a[2], a[3]], a[5], [a[4], 0, 0]),
                        };
                        let (v, p) = counts.expect("the counts first");
                        assert!(index < if key[0] == 171 { v } else { p }, "{key:?} {index}");
                        group.held.insert((key, index), held);
                        let n = times.entry((key, index)).or_default();
                        *n += 1;
                        group.most = group.most.max(*n);
                        continue;
                    }
                    op => panic!("{op:?}"),
                };
                vals[i as usize] = Some(value);
            }
            from = b;
            b = match m.blocks[b].term.expect("an end") {
                Term::Br(t) => t,
                Term::CondBr(c, t, f) => {
                    if of(&vals, c) & 1 != 0 {
                        t
                    } else {
                        f
                    }
                }
                Term::Ret => break,
            };
        }
        if let (0, &[V::Inst(asked)]) = (lane, &m.mesh_asked[..]) {
            group.asked = vals[asked as usize];
        }
        // Every lane names the same counts.
        assert!(lane == 0 || group.counts == counts);
        group.counts = counts;
    }
    group
}

/// The triangles drawn of a group, at their places.
fn drawn(group: &Group) -> Vec<(u32, [u32; 3])> {
    (group.held.iter())
        .filter(|((key, _), corners)| key[0] == 169 && **corners != [0; 3])
        .map(|((_, n), corners)| (*n, *corners))
        .collect()
}

fn calls(m: &Module) -> Vec<[i64; 4]> {
    let (order, ..) = m.analyze();
    let mut all = Vec::new();
    for &b in &order {
        for &i in &m.blocks[b].body {
            if let Op::Call(_, args) = &m.insts[i as usize].op
                && let Some(code @ 169..=172) = m.int_value(args[0])
            {
                let n = |k: usize| {
                    if code == 169 {
                        0
                    } else {
                        m.int_value(args[k]).unwrap()
                    }
                };
                all.push([code, n(1), n(2), n(3)]);
            }
        }
    }
    all
}

fn shape(vertices: u32, triangles: u32) -> Mesh {
    Mesh {
        max_vertices: vertices,
        max_primitives: triangles,
        topology: 2,
    }
}

/// What both give, `before` held against `after`. How much of it there was to see.
fn same(before: &Module, after: &Module, seed: u32, what: &str) -> [usize; 3] {
    let (old, new) = (run(before, seed), run(after, seed));
    assert_eq!(drawn(&old), drawn(&new), "{what}");
    let counts = |g: &Group| g.counts.map(|(v, p)| (v.min(LANES), p.min(LANES)));
    assert_eq!(counts(&old), new.counts, "{what}");
    // Whatever was written or culled is so still, but for the triangles past the lanes, all of them culled.
    for (place, held) in &old.held {
        if place.1 < LANES {
            assert_eq!(new.held.get(place), Some(held), "{what} {place:?}");
        }
    }
    assert!(new.most <= 1, "{what}: {} writes", new.most);
    [drawn(&old).len(), old.most, old.held.len()]
}

#[test]
fn outputs_written_once_draw_what_they_drew() {
    let (mut triangles, mut several, mut ends) = (0, 0, 0);
    for seed in 0..1500u64 {
        let declared = [(6, 6), (6, 16), (9, 4), (4, 6), (16, 16), (1, 1), (3, 13)];
        let (v, p) = declared[seed as usize % declared.len()];
        let build = || {
            let mut made = Made::new(seed + 1, shape(v, p));
            if seed % 3 == 0 {
                made.body(2, false);
            }
            made.counts(seed % 5 < 2, seed % 4 == 3);
            made.write();
            made.body(3, true);
            made.write();
            made.done()
        };
        let (before, mut after) = (build(), build());
        ends += usize::from(
            before
                .blocks
                .iter()
                .filter(|b| matches!(b.term, Some(Term::Ret)))
                .count()
                > 1,
        );
        let made = after
            .write_mesh_outputs_once(shape(v, p), LANES)
            .expect("nothing in the way");
        assert_eq!(
            (made.max_vertices, made.max_primitives),
            (v.min(LANES), p.min(LANES))
        );
        let mut tidy = build();
        tidy.write_mesh_outputs_once(shape(v, p), LANES).unwrap();
        tidy.optimise(super::super::opt::ALL | super::super::opt::NEW);
        for m in [&after, &tidy] {
            let mut once = calls(m);
            once.sort_unstable();
            assert!(
                once.windows(2).all(|w| w[0] != w[1]),
                "{seed}: an output with two writes"
            );
        }
        for input in 0..12 {
            let what = format!("seed {seed} input {input}");
            let [drew, most, _] = same(&before, &after, input * 77 + 5, &what);
            same(&before, &tidy, input * 77 + 5, &what);
            triangles += drew;
            several += usize::from(most > 1);
        }
        after.write();
        tidy.write();
    }
    // (Not all of them empty, and not all of them written once as they were.)
    assert!(
        triangles > 30_000 && several > 15_000 && ends > 500,
        "{triangles} {several} {ends}"
    );
}

/// What `f` makes of a plain program, or none where it is left.
fn with(f: impl Fn(&mut Made)) -> Option<Mesh> {
    let mut made = Made::new(7, shape(6, 6));
    f(&mut made);
    let mut m = made.done();
    let was = format!(
        "{:?}",
        m.blocks
            .iter()
            .map(|b| (&b.phis, &b.body))
            .collect::<Vec<_>>()
    );
    let insts = m.insts.len();
    let done = m.write_mesh_outputs_once(shape(6, 6), LANES);
    if done.is_none() {
        let is = format!(
            "{:?}",
            m.blocks
                .iter()
                .map(|b| (&b.phis, &b.body))
                .collect::<Vec<_>>()
        );
        assert_eq!((was, insts), (is, m.insts.len()), "left, but not as it was");
    }
    done
}

#[test]
fn a_program_of_which_it_cannot_be_shown_stays() {
    let triangle = |made: &mut Made, index: V| {
        let x = made.any();
        made.op("emitIndices", 169, &[index, x, x, x], false);
    };
    let plain = |made: &mut Made| {
        made.counts(false, false);
        let lane = made.lane;
        triangle(made, lane);
    };
    assert!(with(plain).is_some());
    // Another lane's triangle.
    let other = with(|made| {
        plain(made);
        let x = made.any();
        triangle(made, x);
    });
    assert!(other.is_none());
    // A real triangle past the lanes, and a culled one among them.
    for (past, culled) in [(LANES, false), (LANES - 1, true)] {
        let far = with(|made| {
            plain(made);
            let past = made.m.i32(past);
            let index = made.m.bin(made.cur, Bin::Add, made.lane, past);
            let x = if culled { made.m.i32(0) } else { made.any() };
            made.op("emitIndices", 169, &[index, x, x, x], false);
        });
        assert!(far.is_none(), "{past}");
    }
    // The counts twice, in a loop, after a write, on one way alone to a write, or nowhere.
    assert!(
        with(|made| {
            plain(made);
            plain(made)
        })
        .is_none()
    );
    let round = with(|made| {
        let (head, next) = (made.m.new_block(), made.m.new_block());
        made.m.terminate(made.cur, Term::Br(head));
        made.cur = head;
        plain(made);
        let c = made.test();
        made.m.terminate(made.cur, Term::CondBr(c, head, next));
        made.cur = next;
    });
    assert!(round.is_none());
    let late = with(|made| {
        let lane = made.lane;
        triangle(made, lane);
        plain(made);
    });
    assert!(late.is_none());
    for otherwise in [false, true] {
        let one_way = with(|made| {
            let c = made.test();
            let set = |made: &mut Made| made.counts(false, false);
            if otherwise {
                made.branch(c, set, |_| {});
            } else {
                made.branch(c, |_| {}, set);
            }
            let lane = made.lane;
            triangle(made, lane);
        });
        assert!(one_way.is_none(), "{otherwise}");
    }
    assert!(
        with(|made| {
            let lane = made.lane;
            triangle(made, lane)
        })
        .is_none()
    );
    // One output as a float and as an integer.
    let mixed = with(|made| {
        plain(made);
        let (id, row, col, lane) = (made.m.i32(0), made.m.i32(0), made.m.i8(0), made.lane);
        let (x, float) = (made.any(), made.m.float());
        made.op(
            "storeVertexOutput.i32",
            171,
            &[id, row, col, x, lane],
            false,
        );
        let x = made.m.cast(made.cur, Cast::Bitcast, x, float);
        made.op(
            "storeVertexOutput.f32",
            171,
            &[id, row, col, x, lane],
            false,
        );
    });
    assert!(mixed.is_none());
}

/// A lane that ends ahead of the counts is no group of ours: its way stays as it is.
#[test]
fn a_way_that_ends_ahead_of_the_counts_keeps_its_end() {
    let build = || {
        let mut made = Made::new(3, shape(6, 6));
        let zero = made.m.i32(0);
        let group = made.op("groupId.i32", 94, &[zero], true);
        let four = made.m.i32(4);
        let c = made.m.cmp(made.cur, pred::IULT, group, four);
        let (out, on) = (made.m.new_block(), made.m.new_block());
        made.m.terminate(made.cur, Term::CondBr(c, out, on));
        made.m.terminate(out, Term::Ret);
        made.cur = on;
        made.counts(false, false);
        made.write();
        made.body(2, true);
        made.done()
    };
    let (before, mut after) = (build(), build());
    after.write_mesh_outputs_once(shape(6, 6), LANES).unwrap();
    let mut empty = 0;
    for input in 0..40 {
        same(&before, &after, input, &format!("{input}"));
        empty += usize::from(run(&after, input).counts.is_none());
    }
    assert!((5..35).contains(&empty), "{empty}");
}

// ---- the program's own counts ----

/// Where a made-up program has its counts from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Group,
    /// Chosen by a branch that all lanes take alike.
    Branch,
    /// Read from a buffer at a place all lanes have alike.
    Buffer,
    Lane,
    /// The group's, but by a branch each lane takes as it likes.
    LaneBranch,
    Loop,
    /// The group's, but asked for anew in each round.
    EachRound,
    /// The group's own memory.
    Shared,
}

impl Made {
    /// A program as the lowering has it: the most at the start, every triangle culled. Then the counts from `from`, of
    /// which the first lane makes the request's word for itself, and everything below them.
    fn asks(&mut self, from: From, twice: bool) {
        let most = [self.mesh.max_vertices, self.mesh.max_primitives].map(|n| self.m.i32(n));
        self.counts = Some((most[0], most[1]));
        self.op("setMeshOutputCounts", 168, &most, false);
        let zero = self.m.i32(0);
        for pass in 0..self.mesh.max_primitives.div_ceil(LANES) {
            let past = self.m.i32(pass * LANES);
            let index = if pass == 0 { self.lane } else { self.m.bin(self.cur, Bin::Add, self.lane, past) };
            self.guarded(index, most[1], |this| {
                this.op("emitIndices", 169, &[index, zero, zero, zero], false);
            });
        }
        let known = self.known.len();
        let counts = [0, 1].map(|k| {
            let place = self.m.i32(k);
            let group = self.op("groupId.i32", 94, &[place], true);
            let seven = self.m.i32(7);
            let ways = |this: &mut Self, c: V| {
                this.known.push(group);
                this.branch(c, |_| {}, |this| {
                    let v = this.m.bin(this.cur, Bin::And, group, seven);
                    this.known.push(v);
                });
                *this.known.last().unwrap()
            };
            match from {
                From::Group => group,
                From::Branch => {
                    let four = self.m.i32(4);
                    let c = self.m.cmp(self.cur, pred::IULT, group, four);
                    ways(self, c)
                }
                From::LaneBranch => {
                    let c = self.test();
                    ways(self, c)
                }
                From::Buffer => self.op("rawBufferLoad.i32", 139, &[group], true),
                From::Lane => self.known[k as usize],
                From::Loop | From::EachRound => {
                    let (head, next) = (self.m.new_block(), self.m.new_block());
                    let (word, one) = (self.m.int(32), self.m.i32(1));
                    let rounds = self.m.bin(self.cur, Bin::And, self.known[0], seven);
                    self.m.terminate(self.cur, Term::Br(head));
                    let turn = self.m.phi(head, word);
                    let more = self.m.bin(head, Bin::Add, turn, one);
                    let again = self.m.cmp(head, pred::IULT, more, rounds);
                    self.m.terminate(head, Term::CondBr(again, head, next));
                    self.m.set_phi(turn, vec![(zero, self.cur), (more, head)]);
                    self.cur = head;
                    let each = self.op("groupId.i32", 94, &[place], true);
                    self.cur = next;
                    if from == From::Loop { turn } else { each }
                }
                From::Shared => {
                    let word = self.m.int(32);
                    let pointer = self.m.undef(word);
                    let load = Op::Load(pointer);
                    self.m.push(self.cur, word, load)
                }
            }
        });
        self.known.truncate(known);
        let all = self.m.i32(0xFFF);
        let counts = counts.map(|v| match from {
            // (The word takes it straight from the loop.)
            From::EachRound => v,
            _ => self.m.bin(self.cur, Bin::And, v, all),
        });
        for _ in 0..1 + u32::from(twice) {
            let first = self.m.cmp(self.cur, pred::EQ, self.lane, zero);
            self.branch(
                first,
                |this| {
                    let twelve = this.m.i32(12);
                    let high = this.m.bin(this.cur, Bin::Shl, counts[1], twelve);
                    let word = this.m.bin(this.cur, Bin::Or, high, counts[0]);
                    this.m.mesh_asked.push(word);
                },
                |_| {},
            );
        }
        self.known.truncate(known);
        // (The lowering keeps every write below what is declared.)
        let [v, p] = [0, 1].map(|k| {
            let below = self.m.cmp(self.cur, pred::IULT, counts[k], most[k]);
            self.m.select(self.cur, below, counts[k], most[k])
        });
        self.counts = Some((v, p));
        self.near = true;
    }
}

/// `after` names what the request of `before` asks for, and draws what it drew below that.
fn own(before: &Module, after: &Module, mesh: Mesh, seed: u32, what: &str) -> [usize; 3] {
    let (old, new) = (run(before, seed), run(after, seed));
    let asked = old.asked.expect("the first lane asks");
    let most = |n: u32, declared: u32| n.min(declared).min(LANES);
    let vertices = most(asked & 0xFFF, mesh.max_vertices);
    let triangles = if vertices == 0 { 0 } else { most(asked >> 12 & 0xFFF, mesh.max_primitives) };
    assert_eq!(new.counts, Some((vertices, triangles)), "{what}");
    let kept = |t: &(u32, [u32; 3])| t.0 < triangles && t.1.iter().all(|&c| c < vertices);
    let seen: Vec<_> = drawn(&old).into_iter().filter(kept).collect();
    assert_eq!(drawn(&new), seen, "{what}");
    for t in 0..triangles {
        assert!(new.held.contains_key(&([169, 0, 0, 0], t)), "{what}: triangle {t} is anything");
    }
    for (place, held) in &old.held {
        let count = if place.0[0] == 171 { vertices } else { triangles };
        if place.0[0] != 169 && place.1 < count {
            assert_eq!(new.held.get(place), Some(held), "{what} {place:?}");
        }
    }
    assert!(new.most <= 1, "{what}: {} writes", new.most);
    [seen.len(), usize::from(triangles == 0), new.ahead]
}

#[test]
fn a_program_names_its_own_counts_and_draws_what_it_drew() {
    let (mut triangles, mut empty, mut sooner) = (0, 0, 0);
    for seed in 0..900u64 {
        let declared = [(6, 6), (6, 16), (9, 4), (4, 6), (16, 16), (1, 1), (3, 13)];
        let (v, p) = declared[seed as usize % declared.len()];
        let from = [From::Group, From::Branch, From::Buffer][seed as usize % 3];
        let build = || {
            let mut made = Made::new(seed + 1, shape(v, p));
            made.asks(from, false);
            made.write();
            made.body(3, true);
            made.write();
            made.done()
        };
        let before = build();
        let all = [Named::Last, Named::First].map(|named| {
            let [mut plain, mut tidy] = [build(), build()];
            for m in [&mut plain, &mut tidy] {
                let made = m.mesh_outputs_once(shape(v, p), LANES, Some(named)).expect("nothing in the way");
                assert_eq!(KEPT.get(), "", "{seed} {from:?}");
                assert_eq!((made.max_vertices, made.max_primitives), (v.min(LANES), p.min(LANES)));
            }
            tidy.mesh_asked.clear();
            tidy.optimise(super::super::opt::ALL | super::super::opt::NEW);
            [plain, tidy]
        });
        for input in 0..12 {
            let mut ahead = [0; 2];
            for (n, [plain, tidy]) in all.iter().enumerate() {
                let what = format!("seed {seed} input {input} {n}");
                let [drew, none, ran] = own(&before, plain, shape(v, p), input * 77 + 5, &what);
                own(&before, tidy, shape(v, p), input * 77 + 5, &what);
                triangles += drew;
                empty += none;
                ahead[n] = ran;
            }
            assert!(ahead[1] < ahead[0], "{seed}: no sooner");
            sooner += ahead[0] - ahead[1];
        }
    }
    assert!(triangles > 5_000 && empty > 1_000 && sooner > 100_000, "{triangles} {empty} {sooner}");
}

#[test]
fn counts_that_are_not_shown_to_be_the_groups_stay_the_most() {
    let kept = |from: From, twice: bool, change: fn(&mut Made)| {
        let mut made = Made::new(11, shape(6, 6));
        made.asks(from, twice);
        change(&mut made);
        made.write();
        let asked = made.m.mesh_asked.clone();
        let mut m = made.done();
        m.mesh_asked = asked;
        m.mesh_outputs_once(shape(6, 6), LANES, Some(Named::Last)).expect("nothing in the way");
        let counts: Vec<_> = m.blocks.iter().flat_map(|b| &b.body).filter_map(|&i| match &m.insts[i as usize].op {
            Op::Call(_, args) if m.int_value(args[0]) == Some(168) => Some([m.int_value(args[1]), m.int_value(args[2])]),
            _ => None,
        }).collect();
        let why = KEPT.get();
        assert_eq!(counts.len(), 1);
        assert_eq!(counts[0] == [Some(6), Some(6)], !why.is_empty(), "{from:?} {why}");
        why
    };
    for from in [From::Group, From::Branch, From::Buffer] {
        assert_eq!(kept(from, false, |_| {}), "");
    }
    for from in [From::Lane, From::LaneBranch, From::Loop, From::Shared] {
        assert_eq!(kept(from, false, |_| {}), "not shown to be the group's", "{from:?}");
    }
    assert_eq!(kept(From::EachRound, false, |_| {}), "in a loop");
    assert_eq!(kept(From::Group, true, |_| {}), "several requests");
    assert_eq!(kept(From::Group, false, |made| made.m.mesh_asked.clear()), "no request");
    // A buffer that the program itself writes to holds another number for each reader.
    let write = |made: &mut Made| {
        let (x, y) = (made.any(), made.any());
        made.op("rawBufferStore.i32", 140, &[x, y], false);
    };
    assert_eq!(kept(From::Buffer, false, write), "not shown to be the group's");
    assert_eq!(kept(From::Group, false, write), "");
}

#[test]
fn the_switch_names_three_ways_and_no_other_word_is_one() {
    assert_eq!(word(" 1 "), Some(None));
    assert_eq!(word("counts"), Some(Some(Named::Last)));
    assert_eq!(word("counts-first"), Some(Some(Named::First)));
    assert!(["", "0", "2", "count", "off"].iter().all(|w| word(w).is_none()));
}

// ---- a whole program, from the console's code ----

use crate::emit::container::SigElement;
use crate::emit::lower;
use crate::native::{
    HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo, Usage, VsOutput,
};
use crate::{Container, FourCC, io, ir, resource, structure};

/// 64 lanes in waves of 32. The first asks for `s8` vertices and `s9` triangles. A vertex stands on a
/// grid of 8 by `s10`, its two rows of values are exported in one of two places each. A triangle is
/// one half of a field of that grid, exported in one of two places, culled by bit 31 past the edge,
/// with its number as a value of its own.
const CODE: [u32; 86] = [
    0x9384ff03, 0x00040018, 0xd7650000, 0x000100c1, 0x8f048504, 0x38000004, 0x7e0a0505, 0xbf068004,
    0xbf840003, 0x8f068c09, 0x887c0806, 0xbf900009, 0x7d880008, 0xbe873c6a, 0xbf880023, 0x36020087,
    0x2c040083, 0x7e020d01, 0x7e040d02, 0x7e060d00, 0x7e080c05, 0xd5410006, 0x03cc1501, 0xd5410007,
    0x03cc1502, 0x101006ff, 0x3c000000, 0x101208ff, 0x3b800000, 0x060c1306, 0x36140081, 0x7d841481,
    0xbe863c6a, 0x8906067e, 0x081610f2, 0xf800020f, 0x02010b08, 0xf8000213, 0x00000a00, 0xbe863d06,
    0x897e067e, 0xf800020f, 0x03090802, 0xf8000213, 0x00000000, 0x887e067e, 0x7e1802f2, 0x7e1a02f0,
    0xf80008cf, 0x0c0d0706, 0xbefe0307, 0x7d880009, 0xbe873c6a, 0xbf88001f, 0x2c020081, 0x36040287,
    0x4a060281, 0x4a080288, 0x4a0c0289, 0x7d840487, 0xd5010007, 0x01a90280, 0x340e0e9f, 0xf8000221,
    0x00000000, 0x36100081, 0x7d841081, 0xbe863c6a, 0xbf880007, 0xd76f0009, 0x040d1506, 0xd76f0009,
    0x04252904, 0x38121307, 0xf8000941, 0x00000009, 0x8a7e7e06, 0xbf880007, 0xd76f0009, 0x04051503,
    0xd76f0009, 0x04252904, 0x38121307, 0xf8000941, 0x00000009, 0xbf810000,
];

/// The program for a card of AMD's, its outputs written once or as they were.
fn console(once: bool, vertices: u32, triangles: u32) -> Vec<u8> {
    let element = |name: &str, index, kind, comp, interp, row, usage| SigElement {
        name: name.into(),
        index,
        kind,
        comp,
        interp,
        row: Some(row),
        col: 0,
        cols: usage,
        usage: 0,
        half: false,
    };
    let output = |row, param| VsOutput {
        usage: Usage::Generic,
        row,
        param,
        fp16: false,
        pack2: false,
    };
    let native = NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 64,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 4,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ms(MeshIo {
            outputs: vec![output(1, 0), output(2, 1), output(0, 2 | 0x80)],
            clip_cntl: 0,
            threads: 64,
            max_vertices: vertices,
            max_primitives: triangles,
            topology: 2,
            lds_bytes: 0,
        }),
        code: CODE.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resources");
    let raised = io::raise(&p, &native).expect("io");
    let was = (
        TEST_ON.replace(Some(once)),
        lower::TEST_HOST_AMD.replace(Some(true)),
    );
    let made = lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &raised,
        res: &res,
        inputs: Vec::new(),
        outputs: vec![
            element("SV_Position", 0, 3, 9, 4, 0, 4),
            element("COLOR", 0, 0, 9, 2, 1, 4),
            element("TEXCOORD", 0, 0, 5, 1, 2, 2),
        ],
        prims: vec![element("TEXCOORD", 1, 0, 5, 1, 0, 1)],
        mesh_stride: 1,
        unused_texcoords: &[],
    });
    TEST_ON.set(was.0);
    lower::TEST_HOST_AMD.set(was.1);
    made.expect("lowered").dxil
}

/// [`console`] with its own counts named.
fn counted(named: Named, vertices: u32, triangles: u32) -> Vec<u8> {
    let was = TEST_NAMED.replace(Some(named));
    let made = console(true, vertices, triangles);
    TEST_NAMED.set(was);
    made
}

/// The most vertices and triangles the container names.
fn declared(dxil: &[u8]) -> [u16; 2] {
    let c = Container::parse(dxil).unwrap();
    let d = c.part(FourCC::PSV0).unwrap().data;
    [16, 18].map(|at| u16::from_le_bytes([d[at], d[at + 1]]))
}

#[test]
fn a_console_program_is_written_once_if_asked_and_else_as_ever() {
    let before = made();
    for (v, p, now) in [(64, 96, [64, 64]), (64, 64, [64, 64]), (40, 30, [40, 30])] {
        let plain = console(false, v, p);
        assert_eq!(declared(&plain), [v as u16, p as u16]);
        let once = console(true, v, p);
        assert_eq!(declared(&once), now);
        assert_ne!(plain, once);
        let own = [Named::Last, Named::First].map(|named| {
            let own = counted(named, v, p);
            assert_eq!((KEPT.get(), declared(&own)), ("", now), "{named:?}");
            own
        });
        assert!(own[0] != once && own[1] != once && own[0] != own[1]);
        if let Some(dir) = std::env::var_os("JAXE_TEST_MESH_ONCE_OUT") {
            let dir = std::path::Path::new(&dir);
            std::fs::write(dir.join(format!("made{v}-{p}.ps.dxil")), reader(&plain)).unwrap();
            std::fs::write(dir.join(format!("made{v}-{p}-twice.dxil")), plain).unwrap();
            std::fs::write(dir.join(format!("made{v}-{p}-once.dxil")), once).unwrap();
            for (own, name) in own.iter().zip(["counts", "counts-first"]) {
                std::fs::write(dir.join(format!("made{v}-{p}-{name}.dxil")), own).unwrap();
            }
        }
    }
    let after = made();
    assert!(after[0] >= before[0] + 3, "{before:?} {after:?}");
}

// ---- the title's own programs ----

/// A pixel program that reads all the mesh program `dxil` hands on, so that no compiler leaves any of it out.
fn reader(dxil: &[u8]) -> Vec<u8> {
    let of = Container::parse(dxil).unwrap();
    let handed = [FourCC::OSG1, FourCC::PSG1].map(|part| {
        let part = of
            .part(part)
            .map(|p| crate::emit::signature(p.data).unwrap());
        part.unwrap_or_default()
    });
    let mut s = crate::emit::shader::Shader::new(true);
    let b = s.entry;
    let mut sum = s.m.f32(0);
    // (The rows of triangles follow those of vertices.)
    let rows = handed[0]
        .iter()
        .filter_map(|e| e.row)
        .max()
        .map_or(0, |last| last + 1);
    let of_triangles = handed[1].iter().cloned().map(|e| SigElement {
        row: e.row.map(|row| row + rows),
        interp: 1,
        ..e
    });
    for mut element in handed[0].iter().cloned().chain(of_triangles) {
        element.interp = match (element.kind, element.comp) {
            (3, _) => 4,
            (_, 9) if element.interp != 1 => 2,
            _ => 1,
        };
        let id = s.m.i32(s.inputs.len() as u32);
        for col in 0..element.cols {
            let (float, zero) = (element.comp == 9, s.m.i32(0));
            let args = [id, zero, s.m.i8(col), s.m.undef(s.t.i32)];
            let (name, ty) = if float {
                ("loadInput.f32", s.t.f32)
            } else {
                ("loadInput.i32", s.t.i32)
            };
            let mut x = s.op(b, name, Attr::ReadNone, ty, 4, &args);
            if !float {
                x = s.m.cast(b, Cast::UiToFp, x, s.t.f32);
            }
            sum = s.m.bin(b, Bin::Add, sum, x);
        }
        element.usage = (1 << element.cols) - 1;
        s.inputs.push(element);
    }
    for col in 0..4 {
        let args = [s.m.i32(0), s.m.i32(0), s.m.i8(col), sum];
        s.op(b, "storeOutput.f32", Attr::NoUnwind, s.t.void, 5, &args);
    }
    s.outputs.push(SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp: 9,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 15,
        half: false,
    });
    s.m.terminate(b, Term::Ret);
    s.finish()
}

/// Each mesh program of the title, its outputs written as they were and once: how many of each, how many name their own
/// counts and why others do not, and with `JAXE_TEST_MESH_ONCE_OUT` four of them as files, for AMD's compiler.
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, and asks the DXIL validator where it finds one"]
fn the_titles_mesh_programs_write_each_output_once() {
    use crate::emit;
    const FOUR: [&str; 4] = ["b7a81f5b", "3a087a87", "0a2ea81c", "792314ea"];
    let data = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = data.strip_prefix(b"VICPSHD1").expect("created-shaders.bin");
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
    let out = std::env::var_os("JAXE_TEST_MESH_ONCE_OUT").map(std::path::PathBuf::from);
    let mut validator =
        emit::validator::Validator::load(emit::validator::Validator::default_path().as_deref())
            .ok();
    println!("validated: {}", validator.is_some());
    let (mut once, mut left, mut without) = (0, Vec::new(), 0);
    let (mut own, mut most) = (0, BTreeMap::<&str, Vec<String>>::new());
    let mut seen = std::collections::HashSet::new();
    while let Some((size, rest)) = records.split_first_chunk::<4>() {
        let (input, next) = rest.split_at(u32::from_le_bytes(*size) as usize);
        records = next;
        let name = blake3::hash(input).to_hex()[..16].to_owned();
        let stage = Container::parse(input)
            .ok()
            .and_then(|c| emit::translated_program(&c).ok());
        // Only a mesh program gets another key for this.
        let mesh = stage.is_some_and(|p| p.stage == HwStage::Ms);
        let key = |on: bool, named: Option<Named>| {
            let was = (TEST_ON.replace(Some(on)), TEST_NAMED.replace(named));
            let key = emit::rules_for(input);
            TEST_ON.set(was.0);
            TEST_NAMED.set(was.1);
            key
        };
        let keys = [key(false, None), key(true, None), key(true, Some(Named::Last)), key(true, Some(Named::First))];
        let different: std::collections::HashSet<_> = keys.into_iter().collect();
        assert_eq!(different.len(), if mesh { 4 } else { 1 }, "{name}");
        if !mesh || !seen.insert(name.clone()) {
            continue;
        }
        let made = |on: bool| {
            let was = TEST_ON.replace(Some(on));
            let before = super::made();
            let shader = emit::translate(input);
            TEST_ON.set(was);
            (shader, super::made()[1] - before[1])
        };
        let ((plain, _), (new, kept)) = (made(false), made(true));
        let (Ok(plain), Ok(mut new)) = (plain, new) else {
            without += 1;
            continue;
        };
        if new.stage != HwStage::Ms || kept > 0 || plain.dxil == new.dxil {
            left.push(name);
            continue;
        }
        once += 1;
        let counts = [Named::Last, Named::First].map(|named| {
            let was = TEST_NAMED.replace(Some(named));
            KEPT.set("");
            let (shader, _) = made(true);
            TEST_NAMED.set(was);
            shader.expect("as once").dxil
        });
        match KEPT.get() {
            "" => own += 1,
            why => most.entry(why).or_default().push(name.clone()),
        }
        let lanes = declared(&plain.dxil);
        let now = declared(&new.dxil);
        assert!(now[0] <= lanes[0] && now[1] <= lanes[1], "{name}");
        // (With `JAXE_MESH_WAVE32` it takes neither: it knows no width of waves for mesh programs.)
        if let Some(validator) = &mut validator
            && validator.validate(&mut plain.dxil.clone()).is_ok()
        {
            for dxil in [&mut new.dxil].into_iter().chain(&mut counts.clone()) {
                validator
                    .validate(dxil)
                    .unwrap_or_else(|e| panic!("{name}: {e}"));
            }
        }
        let Some(short) = FOUR.iter().find(|short| name.starts_with(**short)) else {
            continue;
        };
        println!("{name}: {lanes:?} vertices and triangles declared, now {now:?}");
        let Some(out) = &out else { continue };
        let write = |kind: &str, bytes: &[u8]| {
            std::fs::write(out.join(format!("{short}{kind}")), bytes).unwrap()
        };
        write("-twice.dxil", &plain.dxil);
        write("-once.dxil", &new.dxil);
        write("-counts.dxil", &counts[0]);
        write("-counts-first.dxil", &counts[1]);
        write(".ps.dxil", &reader(&plain.dxil));
        let mut root = format!(
            "RootFlags(CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED | SAMPLER_HEAP_DIRECTLY_INDEXED), \
             RootConstants(num32BitConstants={}, b0, space={})",
            plain.user_data_dwords().max(1),
            crate::emit::shader::USER_DATA_SPACE
        );
        for (kind, slots) in [
            ("CBV(b", &plain.root_cbvs),
            ("SRV(t", &plain.root_srvs),
            ("UAV(u", &plain.root_uavs),
        ] {
            for slot in slots {
                root += &format!(
                    ", {kind}{slot}, space={})",
                    crate::emit::shader::ROOT_CBV_SPACE
                );
            }
        }
        for n in 0..plain.static_samplers.len() {
            root += &format!(
                ", StaticSampler(s{n}, space={})",
                crate::emit::shader::SAMPLER_SPACE
            );
        }
        write(".rs.hlsl", format!("#define RS \"{root}\"\n").as_bytes());
    }
    println!(
        "once {once}, as they were {}: {left:?}, not translated {without}",
        left.len()
    );
    println!("own counts {own}");
    for (why, names) in &most {
        println!("the most, {why}: {} {:?}", names.len(), &names[..names.len().min(12)]);
    }
    assert!(once > 0);
}
