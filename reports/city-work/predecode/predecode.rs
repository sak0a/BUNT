impl Module {
    /// Scratch compiler only. source is the exact b0[0].y user-read SSA
    /// value. Require one precise pair of integer expressions. No other
    /// masked fields, unrelated shifts or branches can be replaced.
    pub(super) fn split_one_word(&mut self, source: V, slot: V, base: V, mode: &str) {
        let find = |test: &dyn Fn(&Op) -> bool| {
            let mut ids = self
                .insts
                .iter()
                .enumerate()
                .filter_map(|(i, inst)| test(&inst.op).then_some(i));
            let one = ids.next()?;
            ids.next().is_none().then_some(one)
        };
        let constant = |v, k| self.int_value(v) == Some(k);
        let shift = |v| {
            constant(v, 6)
                || matches!(v, V::Inst(i)
            if matches!(self.insts[i as usize].op, Op::Bin(Bin::And, a, b)
                if constant(a, 6) && constant(b, 31)))
        };
        let Some(s) = find(&|op| {
            matches!(*op, Op::Bin(Bin::And, x, k)
            if x == source && constant(k, 1023))
        }) else {
            return;
        };
        let Some(six) = find(&|op| {
            matches!(*op, Op::Bin(Bin::LShr, x, k)
            if x == source && shift(k))
        }) else {
            return;
        };
        let Some(b) = find(&|op| {
            matches!(*op, Op::Bin(Bin::And, x, k)
            if x == V::Inst(six as u32) && constant(k, 0x1ffff0))
        }) else {
            return;
        };
        let (V::Inst(slot), V::Inst(base)) = (slot, base) else {
            return;
        };
        // The extra root reads dominate both expressions. Preserve the old
        // result IDs and allow the ordinary clean-up passes to remove dead work.
        let (Op::Extract(row_s, c_s), Op::Extract(row_b, c_b)) =
            (&self.insts[slot as usize].op, &self.insts[base as usize].op)
        else {
            return;
        };
        let (op_slot, op_base) = (Op::Extract(*row_s, *c_s), Op::Extract(*row_b, *c_b));
        if matches!(mode, "slot" | "both") {
            self.insts[s].op = op_slot;
        }
        if matches!(mode, "origin" | "both") {
            self.insts[b].op = op_base;
        }
    }
}
