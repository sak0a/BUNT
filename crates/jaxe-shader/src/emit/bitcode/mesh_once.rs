//! `JAXE_MESH_ONCE=1`: a mesh program hands on each of its outputs in one place, at its end.
//!
//! The host draws every triangle of the count it was given, so the lowering writes a lane's triangle
//! as culled at the start and again where the console's program exports it (`lower.rs`,
//! `mesh_prologue` and `emit_indices`), and what the console exports in several places is written in
//! each. Only a lane's last write counts. By AMD a lane should write its own vertex and triangle;
//! with a second write its compiler keeps the outputs of the whole group in group memory, 11 to 31 KB
//! for 1, and copies them out when all lanes are done (measured by Heatwave on an RX 6650 XT, 4e922c2,
//! GPL-3.0-or-later, whose idea this is. LarpCity has it too, 54f3bc5. No line is theirs).
//!
//! Here the writes of one output are taken out. What the last of them on a lane's way held is carried
//! to the end as a value, and written there, below the count. Where a lane wrote none it is 0: of a
//! triangle that is the culled one of the start. A lane's outputs are read by no lane, so it does not
//! matter that other memory and barriers lie between.
//!
//! No more vertices and triangles are declared than there are lanes: a lane writes its own alone, so
//! the others were never drawn. With `counts` or `counts-first` for `1`, no more than the program has
//! are named either, where it can be shown how many that is ([`super::mesh_counts`]).
//!
//! A program of which not all of this can be shown stays as it was.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

use super::mesh_counts::{Named, Ways, Word};
use super::{Bin, Module, Op, Term, TypeDef, V, pred, successors};
use crate::emit::shader::Mesh;

const COUNTS: i64 = 168;
const TRIANGLE: i64 = 169;
const VERTEX: i64 = 171;
const PRIMITIVE: i64 = 172;

/// Whether mesh programs are to write each output once: asked for, and on an AMD card alone.
pub fn on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_ON.get() {
        return on;
    }
    crate::emit::lower::host_is_amd_vendor() && asked().is_some()
}

/// Where they are to name their own counts, if at all.
pub(in crate::emit) fn named() -> Option<Named> {
    #[cfg(test)]
    if TEST_ON.get().is_some() {
        return TEST_NAMED.get();
    }
    asked().flatten()
}

/// What `JAXE_MESH_ONCE` asks for.
fn asked() -> Option<Option<Named>> {
    static ASKED: std::sync::OnceLock<Option<Option<Named>>> = std::sync::OnceLock::new();
    *ASKED.get_or_init(|| word(&std::env::var("JAXE_MESH_ONCE").unwrap_or_default()))
}

fn word(value: &str) -> Option<Option<Named>> {
    match value.trim() {
        "1" => Some(None),
        "counts" => Some(Some(Named::Last)),
        "counts-first" => Some(Some(Named::First)),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    pub(in crate::emit) static TEST_ON: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(in crate::emit) static TEST_NAMED: std::cell::Cell<Option<Named>> = const { std::cell::Cell::new(None) };
    /// Why the last program kept the most it could have.
    pub(super) static KEPT: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
}

static MADE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Mesh programs translated so far that write each output once, those left as they were, and how many of the first name
/// their own counts.
pub fn made() -> [u64; 3] {
    MADE.each_ref().map(|n| n.load(Ordering::Relaxed))
}

/// The values of one write: three corners, or one number and two times nothing.
type Held = [Option<V>; 3];

/// One output: its call as the first write has it, where in the call the values and the lane stand,
/// and by block what its last write there held.
struct Output {
    func: u32,
    args: Vec<V>,
    values: Range<usize>,
    lane: usize,
    last: BTreeMap<usize, Held>,
    writes: Vec<u32>,
}

impl Module {
    /// Writes each output of this mesh program of `lanes` lanes once. What it then declares, or none
    /// where the program had to stay as it was.
    pub(in crate::emit) fn write_mesh_outputs_once(
        &mut self,
        mesh: Mesh,
        lanes: u32,
    ) -> Option<Mesh> {
        let done = self.mesh_outputs_once(mesh, lanes, named());
        MADE[usize::from(done.is_none())].fetch_add(1, Ordering::Relaxed);
        done
    }

    fn mesh_outputs_once(&mut self, mesh: Mesh, lanes: u32, named: Option<Named>) -> Option<Mesh> {
        let (order, preds, idom) = self.analyze();
        let mut counts = None;
        let mut outputs = BTreeMap::<[i64; 4], Output>::new();
        // Triangles of no lane, culled at the start.
        let mut past = Vec::new();
        for &b in &order {
            for (at, &i) in self.blocks[b].body.iter().enumerate() {
                let Op::Call(func, args) = &self.insts[i as usize].op else {
                    continue;
                };
                let number = |n: usize| args.get(n).and_then(|&a| self.int_value(a));
                let (key, values, lane) = match number(0) {
                    Some(COUNTS) if counts.is_some() => return None,
                    Some(COUNTS) => {
                        counts = Some((b, at, i));
                        continue;
                    }
                    Some(TRIANGLE) => ([TRIANGLE, 0, 0, 0], 2..5, 1),
                    Some(code @ (VERTEX | PRIMITIVE)) => {
                        ([code, number(1)?, number(2)?, number(3)?], 4..5, 5)
                    }
                    _ => continue,
                };
                // (Nothing may be written ahead of the counts.)
                counts?;
                if !self.is_lane(args[lane]) {
                    let none = (2..5).all(|n| number(n) == Some(0));
                    if key[0] == TRIANGLE && none && self.is_past(args[lane], lanes) {
                        past.push(i);
                        continue;
                    }
                    return None;
                }
                let word = self.type_of(args[values.start]);
                if !matches!(
                    self.types[word.0 as usize],
                    TypeDef::Int(32) | TypeDef::Float
                ) {
                    return None;
                }
                let mut held = [None; 3];
                held.iter_mut()
                    .zip(&args[values.clone()])
                    .for_each(|(h, &v)| *h = Some(v));
                let output = outputs.entry(key).or_insert_with(|| Output {
                    func: *func,
                    args: args.clone(),
                    values,
                    lane,
                    last: BTreeMap::new(),
                    writes: Vec::new(),
                });
                if output.func != *func {
                    return None;
                }
                output.last.insert(b, held);
                output.writes.push(i);
            }
        }
        let (top, at, call) = counts?;

        // Every way to a write comes by the counts, once, and every end is ahead of them or behind.
        let from = |module: &Self, start: Vec<usize>, wall: Option<usize>| {
            let mut seen = vec![false; module.blocks.len()];
            let mut work = start;
            while let Some(b) = work.pop() {
                if Some(b) != wall && !std::mem::replace(&mut seen[b], true) {
                    work.extend(successors(module.blocks[b].term).iter());
                }
            }
            seen
        };
        let ahead = from(self, vec![0], Some(top));
        let behind = from(self, successors(self.blocks[top].term).to_vec(), None);
        if behind[top] || (0..ahead.len()).any(|b| ahead[b] && behind[b]) {
            return None;
        }
        if outputs
            .values()
            .any(|output| output.last.keys().any(|&b| ahead[b]))
        {
            return None;
        }
        let behind: Vec<usize> = order.iter().copied().filter(|&b| !ahead[b]).collect();
        let ends: Vec<usize> = behind
            .iter()
            .copied()
            .filter(|&b| matches!(self.blocks[b].term, Some(Term::Ret)))
            .collect();
        if ends.is_empty() {
            return None;
        }

        // The program's own counts, if asked for and known.
        let ways = Ways { order: &order, preds: &preds, idom: &idom, top, ends: &ends };
        let own: Option<(Word, Named)> = named.and_then(|named| {
            let word = self.own_word(&ways);
            #[cfg(test)]
            KEPT.set(word.as_ref().err().copied().unwrap_or(""));
            Some((word.ok()?, named))
        });

        // The counts, no larger than there are lanes.
        let Op::Call(_, args) = &self.insts[call as usize].op else {
            unreachable!("the counts are a call")
        };
        let (mut vertices, mut triangles) = (args[1], args[2]);
        for (count, declared) in [
            (&mut vertices, mesh.max_vertices),
            (&mut triangles, mesh.max_primitives),
        ] {
            if declared > lanes && own.is_none() {
                *count = self.at_most(top, at, *count, lanes);
            }
        }
        let Op::Call(_, args) = &mut self.insts[call as usize].op else {
            unreachable!("the counts are a call")
        };
        (args[1], args[2]) = (vertices, triangles);
        self.take_out(&past);

        // What each way through the program leaves in those with several writes, or one in a loop. Behind counts that are
        // named later than the most was, all.
        outputs.retain(|_, output| {
            own.is_some()
                || output.writes.len() > 1
                || output
                    .last
                    .keys()
                    .any(|&b| from(self, successors(self.blocks[b].term).to_vec(), None)[b])
        });
        let end = self.new_block();
        for &b in &ends {
            self.blocks[b].term = Some(Term::Br(end));
        }
        let mut finals = Vec::new();
        for output in outputs.values() {
            let out = self.held_behind(output, top, &behind, &preds);
            let ways: Vec<(Held, usize)> = ends.iter().map(|&b| (out[b], b)).collect();
            finals.push(if ways.iter().all(|w| w.0 == ways[0].0) {
                ways[0].0
            } else {
                let phis = self.phis(end, ways[0].0);
                self.fill(phis, &ways);
                phis
            });
        }
        for output in outputs.values() {
            self.take_out(&output.writes);
        }

        if let Some((word, named)) = &own {
            let Op::Call(func, args) = self.insts[call as usize].op.clone() else {
                unreachable!("the counts are a call")
            };
            self.take_out(&[call]);
            let block = match named {
                Named::Last => end,
                Named::First => word.known,
            };
            let most = [mesh.max_vertices, mesh.max_primitives].map(|most| most.min(lanes));
            (vertices, triangles) = self.own_counts(word, &ends, &idom, block, most);
            self.call(block, V::Func(func), vec![args[0], vertices, triangles]);
            // A corner past the count names a vertex that nothing has made.
            for (output, held) in outputs.values().zip(&mut finals) {
                if output.values.len() == 3 {
                    let past = held.map(|corner| self.cmp(end, pred::IUGE, corner.expect("three corners"), vertices));
                    let past = past.into_iter().reduce(|a, b| self.bin(end, Bin::Or, a, b)).expect("three corners");
                    let none = self.i32(0);
                    *held = held.map(|corner| Some(self.select(end, past, none, corner?)));
                }
            }
            MADE[2].fetch_add(1, Ordering::Relaxed);
        }

        // One write of each, by the lanes below the count.
        let mut cur = end;
        for (vertex, count) in [(true, vertices), (false, triangles)] {
            let mut own = (outputs.iter().zip(&finals))
                .filter(|((key, _), _)| (key[0] == VERTEX) == vertex)
                .map(|((_, output), held)| (output, held))
                .peekable();
            let Some(V::Inst(lane)) = own.peek().map(|(output, _)| output.args[output.lane]) else {
                continue;
            };
            let Op::Call(func, args) = self.insts[lane as usize].op.clone() else {
                unreachable!("the lane's number is a call")
            };
            let lane = self.call(cur, V::Func(func), args);
            let every = self.int_value(count).is_some_and(|n| n >= i64::from(lanes));
            let (write, next) = match every {
                true => (cur, cur),
                false => {
                    let (write, next) = (self.new_block(), self.new_block());
                    let below = self.cmp(cur, pred::IULT, lane, count);
                    self.blocks[cur].term = Some(Term::CondBr(below, write, next));
                    self.blocks[write].term = Some(Term::Br(next));
                    (write, next)
                }
            };
            for (output, held) in own {
                let mut args = output.args.clone();
                let values = &mut args[output.values.clone()];
                values
                    .iter_mut()
                    .zip(held)
                    .for_each(|(a, h)| *a = h.expect("as many as the call has"));
                args[output.lane] = lane;
                self.call(write, V::Func(output.func), args);
            }
            cur = next;
        }
        self.blocks[cur].term = Some(Term::Ret);
        Some(Mesh {
            max_vertices: mesh.max_vertices.min(lanes),
            max_primitives: mesh.max_primitives.min(lanes),
            ..mesh
        })
    }

    /// What `output` holds at the end of each block of `behind`, with a choice between the ways where
    /// those that meet hold different things. At the counts, in `top`, it holds 0.
    fn held_behind(
        &mut self,
        output: &Output,
        top: usize,
        behind: &[usize],
        preds: &[Vec<usize>],
    ) -> Vec<Held> {
        #[derive(Clone, Copy, PartialEq)]
        enum Is {
            Open,
            One(Held),
            ChosenAt(usize),
        }
        let of = &output.args[output.values.clone()];
        let mut nothing: Held = [None; 3];
        for (k, &v) in of.iter().enumerate() {
            nothing[k] = Some(match self.types[self.type_of(v).0 as usize] {
                TypeDef::Float => self.f32(0),
                _ => self.i32(0),
            });
        }
        // From nothing known up to what no further round changes. A choice once found stays one.
        let mut out = vec![Is::Open; self.blocks.len()];
        let mut chosen = vec![false; self.blocks.len()];
        loop {
            let mut still = true;
            for &b in behind {
                let mut held = if b == top { Is::One(nothing) } else { Is::Open };
                for &p in &preds[b] {
                    match out[p] {
                        Is::Open => {}
                        other if b == top || held == Is::Open => held = other,
                        other => chosen[b] |= held != other,
                    }
                }
                if chosen[b] {
                    held = Is::ChosenAt(b);
                }
                if let Some(&last) = output.last.get(&b) {
                    held = Is::One(last);
                }
                still &= out[b] == held;
                out[b] = held;
            }
            if still {
                break;
            }
        }
        let phis: BTreeMap<usize, Held> = behind
            .iter()
            .filter(|&&b| chosen[b])
            .map(|&b| (b, self.phis(b, nothing)))
            .collect();
        let held: Vec<Held> = out
            .iter()
            .map(|is| match is {
                Is::Open => nothing,
                Is::One(held) => *held,
                Is::ChosenAt(b) => phis[b],
            })
            .collect();
        for (&b, &own) in &phis {
            let ways: Vec<(Held, usize)> = preds[b].iter().map(|&p| (held[p], p)).collect();
            self.fill(own, &ways);
        }
        held
    }

    /// Phis at the top of `block`, of the types of `like`.
    fn phis(&mut self, block: usize, like: Held) -> Held {
        like.map(|v| {
            let ty = self.type_of(v?);
            Some(self.phi(block, ty))
        })
    }

    fn fill(&mut self, phis: Held, ways: &[(Held, usize)]) {
        for (k, phi) in phis.into_iter().enumerate() {
            let Some(phi) = phi else { continue };
            let of = |&(held, b): &(Held, usize)| (held[k].expect("as many as the call has"), b);
            self.set_phi(phi, ways.iter().map(of).collect());
        }
    }

    /// `count`, no larger than `most`, worked out ahead of the instruction at `at` of block `block`.
    fn at_most(&mut self, block: usize, at: usize, count: V, most: u32) -> V {
        let limit = self.i32(most);
        if let Some(known) = self.int_value(count) {
            return if known > i64::from(most) {
                limit
            } else {
                count
            };
        }
        let old = self.blocks[block].body.len();
        let below = self.cmp(block, pred::IULT, count, limit);
        let count = self.select(block, below, count, limit);
        let body = &mut self.blocks[block].body;
        let new = body.split_off(old);
        body.splice(at..at, new);
        count
    }

    fn take_out(&mut self, writes: &[u32]) {
        for block in &mut self.blocks {
            block.body.retain(|i| !writes.contains(i));
        }
    }

    /// Whether `v` is the lane's number in its group.
    fn is_lane(&self, v: V) -> bool {
        matches!(v, V::Inst(i) if matches!(&self.insts[i as usize].op, Op::Call(f, _)
            if self.funcs[*f as usize].name == "dx.op.flattenedThreadIdInGroup.i32"))
    }

    /// Whether `v` is the lane's number and `lanes` or more.
    fn is_past(&self, v: V, lanes: u32) -> bool {
        let V::Inst(i) = v else { return false };
        matches!(self.insts[i as usize].op, Op::Bin(super::Bin::Add, a, b)
            if self.is_lane(a) && self.int_value(b).is_some_and(|k| k >= i64::from(lanes)))
    }
}

#[cfg(test)]
#[path = "mesh_once_tests.rs"]
mod tests;
