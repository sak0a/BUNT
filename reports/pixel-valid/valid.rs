// Only called by the two digest-pinned test emissions after the #69 rewrite.
#[cfg(test)]
impl Module {
    pub(super) fn verified_payload_fixture(&mut self, host_slot: bool) {
        if !DIRECT_FIXTURE.get() {
            return;
        }
        let [entry, fetch, end] = self.blocks.as_slice() else { panic!() };
        let [.., input, slot, offset, check] = *entry.body.as_slice() else { panic!() };
        let [handle, annotate, limit, load, decoded] = *fetch.body.as_slice() else { panic!() };
        let [result] = *end.phis.as_slice() else { panic!() };
        let op = |id: u32| &self.insts[id as usize].op;
        assert!(matches!(entry.term, Some(Term::CondBr(V::Inst(k), 1, 2)) if k == check));
        assert!(matches!(op(check), Op::Cmp(pred::NE, V::Inst(k), v)
            if *k == offset && self.int_value(*v) == Some(-1)));
        assert!(matches!(op(slot), Op::Bin(Bin::And, V::Inst(k), v)
            if *k == input && self.int_value(*v) == Some(1023)));
        assert!(matches!(op(input), Op::Extract(V::Inst(k), 1) if *k == entry.body[5]));
        assert!(matches!(op(limit), Op::Call(_, args) if args[1] == V::Inst(offset)));
        assert!(matches!(op(decoded), Op::Extract(V::Inst(k), 0) if *k == load));
        assert!(matches!(op(result), Op::Phi(p) if p.len() == 2 &&
            p.contains(&(V::Inst(decoded), 1)) && p.iter().any(|v| v.1 == 0)));
        let mut body = entry.body[..entry.body.len() - 3].to_vec();
        if !host_slot {
            body.push(slot);
        }
        body.extend([offset, handle, annotate, load, decoded]);
        body.extend_from_slice(&end.body);
        for &id in &body {
            map_operands(&mut self.insts[id as usize].op, |v| {
                *v = match *v {
                    V::Inst(k) if k == limit => V::Inst(offset),
                    V::Inst(k) if k == slot && host_slot => V::Inst(input),
                    V::Inst(k) if k == result => V::Inst(decoded),
                    _ => *v,
                };
            });
        }
        self.blocks = vec![Block { phis: vec![], body, term: Some(Term::Ret) }];
        self.optimise(super::shader_opt() & opt::MODULE);
    }
}
