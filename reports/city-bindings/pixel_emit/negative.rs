// Scratch harness only. Mutate the *optimized input* immediately before planning,
// then restore it. Never serialize any of the intentionally malformed variants.
impl Module {
    fn check_rejections(&mut self, ty: Ty) {
        let Some((stride, shift, slot, _)) = self.metadata_plan(ty) else {
            return;
        };
        let V::Inst(k) = slot else { unreachable!() };
        // Exclude metadata-only shaders where folding both loads could
        // otherwise orphan the raw-load intrinsic after final cleanup.
        let (block, pos) = self.blocks.iter().enumerate().find_map(|(n,b)| {
            b.body.iter().position(|&id| {
                id != stride.chain[2] && id != shift.chain[2]
                    && self.metadata_call(id, "dx.op.rawBufferLoad.f32", 139).is_some()
            }).map(|i| (n,i))
        }).unwrap();
        let payload = self.blocks[block].body.remove(pos);
        assert!(self.metadata_plan(ty).is_none());
        self.blocks[block].body.insert(pos, payload);
        let mut tamper = |id: u32, change: fn(&mut Op)| {
            let old = self.insts[id as usize].op.clone();
            change(&mut self.insts[id as usize].op);
            assert!(self.metadata_plan(ty).is_none());
            self.insts[id as usize].op = old;
        };
        // Mismatched index, explicit offset, wrong mask, opaque use, status,
        // effect, unknown range proof, wrong descriptor annotation.
        tamper(shift.chain[2], |op| {
            if let Op::Call(_, a) = op {
                a[2] = a[0]
            }
        });
        tamper(shift.chain[2], |op| {
            if let Op::Call(_, a) = op {
                a[3] = a[0]
            }
        });
        tamper(stride.chain[2], |op| {
            if let Op::Call(_, a) = op {
                a[4] = a[5]
            }
        });
        tamper(stride.cast, |op| {
            if let Op::Cast(_, v) = *op {
                *op = Op::Bin(Bin::Add, v, v)
            }
        });
        tamper(stride.chain[3], |op| {
            if let Op::Extract(_, n) = op {
                *n = 4
            }
        });
        tamper(stride.cast, |op| {
            if let Op::Cast(_, v) = *op {
                *op = Op::Store(v, v)
            }
        });
        tamper(k, |op| match op {
            Op::Bin(bin, ..) => *bin = Bin::Or,
            Op::Call(_, a) => a[0] = a[2],
            _ => unreachable!(),
        });
        tamper(shift.chain[1], |op| {
            if let Op::Call(_, a) = op {
                a[2] = a[0]
            }
        });
        // Duplicate consumers at every level, including the tuple and binding.
        for id in stride.chain {
            self.blocks[0].body.push(id);
            assert!(self.metadata_plan(ty).is_none());
            self.blocks[0].body.pop();
        }
        let cap = match &self.insts[k as usize].op {
            Op::Bin(_, _, cap) => *cap,
            Op::Call(_, a) => a[2],
            _ => unreachable!(),
        };
        let V::Const(idx) = cap else { unreachable!() };
        let old = self.consts[idx as usize].1.clone();
        self.consts[idx as usize].1 = Const::Int(1 << 21);
        assert!(self.metadata_plan(ty).is_none());
        self.consts[idx as usize].1 = old;
        if self.blocks.len() == 3 {
            let term = self.blocks[0].term;
            let Some(Term::CondBr(V::Inst(c), t, f)) = term else { panic!() };
            // Swapped destinations and an inverted stride predicate.
            self.blocks[0].term = Some(Term::CondBr(V::Inst(c), f, t));
            assert!(self.metadata_plan(ty).is_none());
            self.blocks[0].term = term;
            let Op::Bin(_, _, V::Inst(ne)) = self.insts[c as usize].op else { panic!() };
            let old = self.insts[ne as usize].op.clone();
            if let Op::Cmp(op, ..) = &mut self.insts[ne as usize].op {
                *op = pred::EQ;
            }
            assert!(self.metadata_plan(ty).is_none());
            self.insts[ne as usize].op = old;
            // Do not remove a value needed in a later block, even a phi.
            let join = self.blocks[2].phis[0] as usize;
            let old = self.insts[join].op.clone();
            for v in [stride.address, V::Inst(shift.chain[3])] {
                if let Op::Phi(ref mut incoming) = self.insts[join].op {
                    incoming[0].0 = v;
                }
                assert!(self.metadata_plan(ty).is_none());
            }
            self.insts[join].op = old;
        }
        let old = self.blocks[0].body.clone();
        let pos = old.iter().position(|&id| id == stride.chain[2]).unwrap();
        let out = *self.blocks.iter().flat_map(|b| &b.body)
            .find(|&&id| self.metadata_call(id, "dx.op.storeOutput.f32", 5).is_some())
            .unwrap();
        self.blocks[0].body.insert(pos + 1, out);
        assert!(self.metadata_plan(ty).is_none());
        self.blocks[0].body = old;
        assert!(self.metadata_plan(ty).is_some());
    }
}
