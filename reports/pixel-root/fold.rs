// Test-only intervention on precisely two reviewed DXIL graphs. Never
// selected from shader shape alone. No runtime or cache entry point.
#[cfg(test)]
std::thread_local! {
    pub(super) static DIRECT_FIXTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
impl Module {
    pub(super) fn direct_fixture(&mut self) {
        if !DIRECT_FIXTURE.get() {
            return;
        }
        // The entire unmodified container is pinned before the second
        // translation. Validate the SSA edges we replace once again.
        let [entry, fetch, end] = self.blocks.as_slice() else {
            panic!("unexpected blocks")
        };
        assert!(entry.phis.is_empty() && fetch.phis.is_empty() && end.phis.len() == 1);
        assert!(matches!(fetch.term, Some(Term::Br(2))) && matches!(end.term, Some(Term::Ret)));
        let body = &entry.body;
        assert!(matches!(body.len(), 27 | 37) && fetch.body.len() == 5);
        let cb = body[5];
        let last = body.len() - 1;
        let slot = body[last - 19];
        let base = body[last - 18];
        let select = body[last - 3];
        let guarded = body[last];
        let limit = fetch.body[2];
        let load = fetch.body[3];
        let op = |i: u32| &self.insts[i as usize].op;
        assert!(matches!(op(base),Op::Extract(V::Inst(k),0) if *k==cb));
        assert!(matches!(op(slot),Op::Bin(Bin::And,_,cap) if self.int_value(*cap)==Some(1023)));
        assert!(matches!(op(fetch.body[0]),Op::Call(f,args)
            if self.funcs[*f as usize].name=="dx.op.createHandleFromHeap" && args[1]==V::Inst(slot)));
        assert!(matches!(entry.term,Some(Term::CondBr(V::Inst(c),1,2)) if c==guarded));
        assert!(matches!(op(guarded), Op::Bin(Bin::And, ..)));
        assert!(matches!(op(select), Op::Select(..)));
        assert!(matches!(op(limit),Op::Call(f,args)
            if self.funcs[*f as usize].name=="dx.op.binary.i32"
            && self.int_value(args[0])==Some(40) && args[1]==V::Inst(select)
            && self.int_value(args[2])==Some(2147483584)));
        assert!(matches!(op(load), Op::Call(f,args)
            if self.funcs[*f as usize].name=="dx.op.rawBufferLoad.f32" && args[2]==V::Inst(limit)));
        let removed = &body[last - 17..last];
        assert_eq!(removed.len(), 17);
        // Reject escaping references including updated root users.
        let check = |v: V| {
            assert!(v != V::Inst(base) && !matches!(v,V::Inst(i) if removed.contains(&i)));
        };
        for b in &self.blocks {
            for &id in b.phis.iter().chain(&b.body) {
                if removed.contains(&id) || id == guarded || id == limit {
                    continue;
                }
                for_each_operand(op(id), check);
            }
            if let Some(Term::CondBr(v, _, _)) = b.term {
                check(v);
            }
        }
        let sentinel = self.i32(u32::MAX);
        self.insts[guarded as usize].op = Op::Cmp(pred::NE, V::Inst(base), sentinel);
        let Op::Call(_, args) = &mut self.insts[limit as usize].op else {
            unreachable!()
        };
        args[1] = V::Inst(base);
        self.blocks[0].body.drain(last - 17..last);
    }
}
