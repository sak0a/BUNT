//! `BUNT_MESH_ONCE=counts` and `counts-first`: a mesh program names the vertices and triangles it has, not the most it
//! could have.
//!
//! The console's program works its counts out in scalar registers, and its first lane sends them in one request
//! (`s_sendmsg` 9, `m0 = vertices | triangles << 12`). Direct3D wants one call by all lanes, ahead of every output, and goes
//! by the values of the group's first lane. So the lowering names the most at the start (`lower.rs`, `mesh_prologue`).
//! Here the request's word is made again where every lane comes by, from values that are there, and the call goes there.
//! That takes no group memory and no barrier. `BUNT_MESH_COUNTS=exact` needs both.
//!
//! A lane keeps to the count it has worked out itself, and the host to the first lane's. So they have to be the same
//! number in the whole group, however the host deals it into waves. That is shown, not assumed ([`Group`]): what the word
//! is made of leads back to constants, the group's number and what is read by such, over branches that all lanes take
//! alike. Otherwise the program names the most, as ever.
//!
//! The thought is others': Mandy (ba65e5519), Darner (0902278d, after GIMZZY by way of Vodka), qfv (f353171a) and Snap
//! (c76541a), all under the GPL. No line is theirs.

use std::collections::HashMap;

use super::{Bin, Const, Module, Op, Term, V, pred, successors};

/// Where the own counts are named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::emit) enum Named {
    /// At the program's end, just ahead of its outputs, as the console's program asks for them.
    Last,
    /// As soon as every lane knows them, for a card that needs time to make room.
    First,
}

/// The request's word, and the last block of those its parts come from that every lane goes through.
pub(super) struct Word {
    word: V,
    pub(super) known: usize,
    homes: Vec<usize>,
}

/// What [`Module::own_word`] has to know of the program.
pub(super) struct Ways<'a> {
    pub(super) order: &'a [usize],
    pub(super) preds: &'a [Vec<usize>],
    pub(super) idom: &'a [usize],
    /// Where the counts stand now.
    pub(super) top: usize,
    /// The blocks that end the program behind them.
    pub(super) ends: &'a [usize],
}

impl Module {
    /// The one request of this program, or why its counts are not known.
    pub(super) fn own_word(&self, ways: &Ways) -> Result<Word, &'static str> {
        let &[word] = &self.mesh_asked[..] else {
            return Err(if self.mesh_asked.is_empty() { "no request" } else { "several requests" });
        };
        let mut homes = vec![usize::MAX; self.insts.len()];
        let mut at = vec![usize::MAX; self.blocks.len()];
        for (n, &b) in ways.order.iter().enumerate() {
            at[b] = n;
            let block = &self.blocks[b];
            block.phis.iter().chain(&block.body).for_each(|&i| homes[i as usize] = b);
        }
        let mut group = Group {
            m: self,
            ways,
            homes: &homes,
            writes: self.writes_memory(ways.order),
            alike: HashMap::new(),
        };
        if !group.alike(word, DEPTH) {
            return Err("not shown to be the group's");
        }
        // Everything the word is made of is either there for every lane, or can be worked out again.
        let mut known = ways.top;
        let mut work = vec![word];
        let mut seen = std::collections::HashSet::new();
        while let Some(v) = work.pop() {
            let V::Inst(i) = v else { continue };
            if !seen.insert(i) {
                continue;
            }
            let home = homes[i as usize];
            if home == usize::MAX {
                return Err("made nowhere");
            }
            if ways.ends.iter().all(|&end| dominates(ways.idom, home, end)) {
                if at[home] > at[known] {
                    known = home;
                }
                continue;
            }
            match &self.insts[i as usize].op {
                &Op::Bin(_, a, b) | &Op::Cmp(_, a, b) => work.extend([a, b]),
                &Op::Select(c, a, b) => work.extend([c, a, b]),
                &Op::Cast(_, a) => work.push(a),
                _ => return Err("made where not every lane comes by"),
            }
        }
        // (A lane that goes round would name them again.)
        if self.comes_again(known) {
            return Err("in a loop");
        }
        Ok(Word { word, known, homes })
    }

    /// The counts of `word` as values at the end of `block`, no more than `most` of either.
    pub(super) fn own_counts(&mut self, word: &Word, ends: &[usize], idom: &[usize], block: usize, most: [u32; 2]) -> (V, V) {
        let (all, twelve, zero) = (self.i32(0xFFF), self.i32(12), self.i32(0));
        let word = self.again(word.word, &word.homes, ends, idom, block, &mut HashMap::new());
        let vertices = self.bin(block, Bin::And, word, all);
        let triangles = self.bin(block, Bin::LShr, word, twelve);
        let triangles = self.bin(block, Bin::And, triangles, all);
        let [vertices, triangles] = [(vertices, most[0]), (triangles, most[1])].map(|(count, most)| {
            let most = self.i32(most);
            let below = self.cmp(block, pred::IULT, count, most);
            self.select(block, below, count, most)
        });
        // (A culled triangle still names vertex 0.)
        let some = self.cmp(block, pred::NE, vertices, zero);
        (vertices, self.select(block, some, triangles, zero))
    }

    /// `v` for `block`: itself where every lane has it, else worked out again there.
    fn again(
        &mut self,
        v: V,
        homes: &[usize],
        ends: &[usize],
        idom: &[usize],
        block: usize,
        made: &mut HashMap<u32, V>,
    ) -> V {
        let V::Inst(i) = v else { return v };
        if ends.iter().all(|&end| dominates(idom, homes[i as usize], end)) {
            return v;
        }
        if let Some(&done) = made.get(&i) {
            return done;
        }
        let mut of = |m: &mut Self, v| m.again(v, homes, ends, idom, block, made);
        let new = match self.insts[i as usize].op {
            Op::Bin(op, a, b) => {
                let (a, b) = (of(self, a), of(self, b));
                self.bin(block, op, a, b)
            }
            Op::Cmp(p, a, b) => {
                let (a, b) = (of(self, a), of(self, b));
                self.cmp(block, p, a, b)
            }
            Op::Select(c, a, b) => {
                let (c, a, b) = (of(self, c), of(self, a), of(self, b));
                self.select(block, c, a, b)
            }
            Op::Cast(cast, a) => {
                let (a, to) = (of(self, a), self.insts[i as usize].ty);
                self.cast(block, cast, a, to)
            }
            _ => unreachable!("`own_word` has looked"),
        };
        made.insert(i, new);
        new
    }

    fn comes_again(&self, block: usize) -> bool {
        let mut seen = vec![false; self.blocks.len()];
        let mut work = successors(self.blocks[block].term).to_vec();
        while let Some(b) = work.pop() {
            if b == block {
                return true;
            }
            if !std::mem::replace(&mut seen[b], true) {
                work.extend(successors(self.blocks[b].term).iter());
            }
        }
        false
    }

    /// Whether the program writes memory that it could read by then.
    fn writes_memory(&self, order: &[usize]) -> bool {
        order.iter().flat_map(|&b| &self.blocks[b].body).any(|&i| {
            matches!(&self.insts[i as usize].op, Op::Call(f, _) if {
                let name = &self.funcs[*f as usize].name;
                ["Store.", "atomic", "textureStore", "bufferStore"].iter().any(|part| name.contains(part))
            })
        })
    }
}

/// Values followed one behind the other before the answer is no.
const DEPTH: u32 = 400;

/// Which values are one number in the whole group: each lane works them out for itself, from the same.
struct Group<'a> {
    m: &'a Module,
    ways: &'a Ways<'a>,
    homes: &'a [usize],
    writes: bool,
    alike: HashMap<u32, bool>,
}

impl Group<'_> {
    fn alike(&mut self, v: V, depth: u32) -> bool {
        let i = match v {
            V::Inst(i) => i,
            V::Const(c) => return !matches!(self.m.consts[c as usize].1, Const::Undef),
            _ => return false,
        };
        if let Some(&known) = self.alike.get(&i) {
            return known;
        }
        // (Until it is shown. A value made of itself goes round a loop, and differs by how often a lane did.)
        self.alike.insert(i, false);
        let alike = depth > 0 && self.made_alike(i, depth - 1);
        self.alike.insert(i, alike);
        alike
    }

    fn made_alike(&mut self, i: u32, depth: u32) -> bool {
        let m = self.m;
        let home = self.homes[i as usize];
        if home == usize::MAX {
            return false;
        }
        match &m.insts[i as usize].op {
            &Op::Bin(_, a, b) | &Op::Cmp(_, a, b) => self.alike(a, depth) && self.alike(b, depth),
            &Op::Select(c, a, b) => [c, a, b].into_iter().all(|v| self.alike(v, depth)),
            &Op::Cast(_, a) | &Op::Extract(a, _) => self.alike(a, depth),
            Op::Phi(ways) => self.arrive_together(home, depth) && ways.iter().all(|w| self.alike(w.0, depth)),
            Op::Call(_, args) => {
                let reads = match m.int_value(args[0]) {
                    // Arithmetic, a half out of and into a float, constants, handles, the group's number, the first
                    // lane's.
                    Some(6..=56 | 58 | 59 | 130 | 131 | 57 | 216..=218 | 94 | 118) => false,
                    // Textures and buffers.
                    Some(66 | 68 | 72 | 139) => true,
                    _ => return false,
                };
                !(reads && self.writes) && args[1..].iter().all(|&a| matches!(a, V::Const(_)) || self.alike(a, depth))
            }
            _ => false,
        }
    }

    /// Whether all lanes in `block` came to it by one way: every branch since its immediate dominator is alike.
    fn arrive_together(&mut self, block: usize, depth: u32) -> bool {
        let top = self.ways.idom[block];
        let mut seen = std::collections::HashSet::new();
        let mut work = self.ways.preds[block].clone();
        while let Some(b) = work.pop() {
            if !seen.insert(b) {
                continue;
            }
            match self.m.blocks[b].term {
                Some(Term::Br(_)) => {}
                Some(Term::CondBr(c, ..)) if self.alike(c, depth) => {}
                _ => return false,
            }
            if b != top {
                work.extend(&self.ways.preds[b]);
            }
        }
        true
    }
}

fn dominates(idom: &[usize], a: usize, mut b: usize) -> bool {
    loop {
        if a == b {
            return true;
        }
        if b == 0 || b == usize::MAX || idom[b] == usize::MAX {
            return false;
        }
        b = idom[b];
    }
}
