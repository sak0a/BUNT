//! Test-only late pass. Run after the emitter has formed all exits and latches.
//! Refusals must not mutate the module, including its constant pool.
use super::*;

impl Module {
    pub(super) fn merge_indices(
        &mut self,
        lanes: u32,
        vertices: u32,
        primitives: u32,
    ) -> Result<(), &'static str> {
        if lanes == 0 || lanes > 128 || primitives != lanes || !(1..=256).contains(&vertices) {
            return Err("capacity");
        }
        if self.blocks.is_empty() || !self.globals.is_empty() || self.fast.flags != 0 {
            return Err("shape");
        }
        // Acyclic, entirely reachable, with one incoming edge per predecessor.
        // Do not assume the guest CFG describes late exits or all guard blocks.
        let (order, preds, _) = self.analyze();
        if order.len() != self.blocks.len() {
            return Err("unreachable");
        }
        let mut seen = vec![false; order.len()];
        let mut last = vec![None; order.len()];
        let mut counts = false;
        let mut flat = None;
        let mut emit = None;
        let mut sites = 0;
        let mut returns = 0;
        for &b in &order {
            if preds[b].iter().any(|&p| !seen[p]) {
                return Err("cycle");
            }
            if preds[b].len() > 2 {
                return Err("wide join");
            }
            seen[b] = true;
            match self.term(b) {
                None => return Err("unfinished"),
                Some(Term::Ret) => returns += 1,
                Some(Term::CondBr(_, a, c)) if a == c => return Err("duplicate edge"),
                _ => {}
            }
            for &id in &self.blocks[b].body {
                let op = &self.insts[id as usize].op;
                let Op::Call(f, args) = op else {
                    if matches!(op, Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..)) {
                        return Err("side effect");
                    }
                    continue;
                };
                match (self.funcs[*f as usize].name.as_str(), args.as_slice()) {
                    ("dx.op.setMeshOutputCounts", [op, v, p])
                        if !counts
                            && b == 0
                            && self.int_value(*op) == Some(168)
                            && self.int_value(*v) == Some(i64::from(vertices))
                            && self.int_value(*p) == Some(i64::from(primitives)) =>
                    {
                        counts = true;
                    }
                    ("dx.op.flattenedThreadIdInGroup.i32", [op])
                        if flat.is_none() && b == 0 && self.int_value(*op) == Some(96) =>
                    {
                        flat = Some(V::Inst(id));
                    }
                    ("dx.op.emitIndices", [op, slot, a, c, d]) => {
                        if !counts
                            || self.int_value(*op) != Some(169)
                            || flat != Some(*slot)
                            || emit.is_some_and(|old| old != *f)
                        {
                            return Err("owner");
                        }
                        let triple = [*a, *c, *d];
                        if sites == 0
                            && (b != 0 || triple.iter().any(|&v| self.int_value(v) != Some(0)))
                        {
                            return Err("initialization");
                        }
                        emit = Some(*f);
                        sites += 1;
                        last[b] = Some(triple);
                    }
                    // Intentionally narrow. No unknown, barrier, diagnostic or UAV calls.
                    (
                        "dx.op.createHandleFromBinding"
                        | "dx.op.annotateHandle"
                        | "dx.op.cbufferLoadLegacy.i32"
                        | "dx.op.storeVertexOutput.f32",
                        _,
                    ) => {}
                    _ => return Err("outside subset"),
                }
            }
        }
        if sites < 2 {
            return Err("no overwrite");
        }

        if returns == 0 || returns > sites {
            return Err("exits");
        }

        // The entry initializes every lane. At each join the incoming triple
        // is the last actual write on that lane's path, including skipped writes
        // on the other edge of a guard. A local write always wins.
        let emit = emit.unwrap();
        let flat = flat.unwrap();
        let opcode = self.i32(169);
        let ty = self.type_of(flat);
        for &b in &order {
            let values = match last[b] {
                Some(local) => local,
                None => std::array::from_fn(|k| {
                    let first = last[preds[b][0]].unwrap()[k];
                    if preds[b].iter().all(|&p| last[p].unwrap()[k] == first) {
                        return first;
                    }
                    let phi = self.phi(b, ty);
                    let incoming = preds[b].iter().map(|&p| (last[p].unwrap()[k], p)).collect();
                    self.set_phi(phi, incoming);
                    phi
                }),
            };
            last[b] = Some(values);
            self.blocks[b]
                .body
                .retain(|&i| !matches!(&self.insts[i as usize].op, Op::Call(f, _) if *f == emit));
            if matches!(self.term(b), Some(Term::Ret)) {
                let [a, c, d] = values;
                self.call(b, V::Func(emit), vec![opcode, flat, a, c, d]);
            }
        }
        Ok(())
    }
}
