impl Module {
    /// Apply only after normal masking, bounds and clamping decisions.
    /// Require the exact final source ID AND original b0[0].y load, the two
    /// integer expressions, and an explicitly reserved row/channel pair.
    pub(super) fn split_late(&mut self, entry: usize) {
        let Some((V::Inst(id), first)) = self.prepared else {
            return;
        };
        let source = V::Inst(id);
        let mode = std::env::var("JAXE_TEST_MODE").unwrap();
        if !matches!(mode.as_str(), "late-slot" | "late-origin" | "late-both") {
            return;
        }
        let Op::Extract(V::Inst(root), 1) = self.insts[id as usize].op else {
            return;
        };
        let Op::Call(f, args) = &self.insts[root as usize].op else {
            return;
        };
        let &[opcode, h, row] = args.as_slice() else {
            return;
        };
        if self.funcs[*f as usize].name != "dx.op.cbufferLoadLegacy.i32"
            || self.int_value(row) != Some(0)
        {
            return;
        }
        let f = *f;
        let body = &self.blocks[entry].body;
        let Some(head) = body.iter().position(|&i| i == root) else {
            return;
        };
        if !body.contains(&id) {
            return;
        }
        let find = |test: &dyn Fn(&Op) -> bool| {
            let mut ids = body
                .iter()
                .copied()
                .filter(|&i| test(&self.insts[i as usize].op));
            let one = ids.next()?;
            ids.next().is_none().then_some(one)
        };
        let constant = |v, k| self.int_value(v) == Some(k);
        let Some(s) = find(&|op| {
            matches!(*op,Op::Bin(Bin::And,x,k)
            if x==source&&constant(k,1023))
        }) else {
            return;
        };
        let Some(six) = find(&|op| {
            matches!(*op,Op::Bin(Bin::LShr,x,k)
            if x==source&&constant(k,6))
        }) else {
            return;
        };
        let Some(b) = find(&|op| {
            matches!(*op,Op::Bin(Bin::And,x,k)
            if x==V::Inst(six)&&constant(k,0x1ffff0))
        }) else {
            return;
        };
        let row = first / 4;
        let r = find(&|op| {
            matches!(&op,Op::Call(g,a)
            if *g==f&&a.len()==3&&a[0]==opcode&&a[1]==h&&constant(a[2],i64::from(row)))
        });
        let r = if let Some(r) = r {
            if !body[..head].contains(&r)
                && !body[head + 1..]
                    .iter()
                    .take_while(|&&i| i != s && i != b)
                    .any(|&i| i == r)
            {
                return;
            }
            V::Inst(r)
        } else {
            let k = self.i32(row);
            let added = self.call(entry, V::Func(f), vec![opcode, h, k]);
            let ids = &mut self.blocks[entry].body;
            let load = ids.pop().unwrap();
            ids.insert(head + 1, load);
            added
        };
        if mode != "late-origin" {
            self.insts[s as usize].op = Op::Extract(r, first % 4);
        }
        if mode != "late-slot" {
            self.insts[b as usize].op = Op::Extract(r, first % 4 + 1);
        }
        self.cleanup_split_trial();
    }
}
