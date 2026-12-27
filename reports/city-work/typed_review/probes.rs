
impl Module {
    pub(super) fn check_bad_inputs(&mut self, x: V) {
        let inst = |v| if let V::Inst(i) = v { i as usize } else { panic!("wanted SSA") };
        let Op::Cast(_, w) = self.insts[inst(x)].op else { panic!("no bitcast") };
        let Op::Extract(y, _) = self.insts[inst(w)].op else { panic!("no extract") };
        let Op::Call(_, ref a) = self.insts[inst(y)].op else { panic!("no load") };
        let h = a[1];
        let Op::Call(_, ref a) = self.insts[inst(h)].op else { panic!("no annotate") };
        let heap = a[1];
        let thread = self.insts.iter().enumerate().find_map(|(i,inst)| {
            if let Op::Call(f,_) = inst.op && self.funcs[f as usize].name == "dx.op.flattenedThreadIdInGroup.i32" {
                Some(V::Inst(i as u32))
            } else { None }
        }).expect("need flat ID");
        let bad = self.bool(true);
        let nil = self.i32(0);
        for (v, arg, poison) in [(heap,1,thread), (heap,2,bad), (heap,3,bad), (y,2,thread), (y,3,nil)] {
            let Op::Call(_, ref mut a) = self.insts[inst(v)].op else { panic!("wanted call") };
            let old = std::mem::replace(&mut a[arg], poison);
            assert!(!self.group_srv_word(x), "proof accepted {:?} argument {} = {:?}",v,arg,poison);
            let Op::Call(_, ref mut a) = self.insts[inst(v)].op else { unreachable!() };
            a[arg]=old;
            assert!(self.group_srv_word(x));
        }
        let old = std::mem::replace(&mut self.insts[inst(w)].op, Op::Extract(y,1));
        assert!(!self.group_srv_word(x), "wrong channel accepted");
        self.insts[inst(w)].op=old;
        assert!(self.group_srv_word(x));
        eprintln!("six mutants rejected and restored");
    }
}
