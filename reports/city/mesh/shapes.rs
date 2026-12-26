//! Synthetic paths introduced in BOTH arms of the test, before the late pass.
//! The simple case comes from the unaltered GFX10 lowering. Reuse its actual
//! processed triple and masking logic for the other control-flow shapes.
use super::*;

thread_local! {
    pub(crate) static CASE: std::cell::Cell<(&'static str, bool)> =
        const { std::cell::Cell::new(("", false)) };
}

pub(crate) fn city_gate(lds: u32, exact: bool) -> Result<(), &'static str> {
    if exact {
        Err("exact mode")
    } else if lds != 0 {
        Err("shared memory")
    } else {
        Ok(())
    }
}

impl Module {
    pub(crate) fn city_probe(&mut self, lanes: u32, v: u32, p: u32, lds: u32, exact: bool) {
        let (case, enabled) = CASE.replace(("", false));
        if case.is_empty() {
            return;
        }
        let refusal = match case {
            "exact" => Some("exact mode"),
            "wide" => Some("wide join"),
            "exits" => Some("exits"),
            "cycle" => Some("cycle"),
            "other_slot" => Some("owner"),
            "no_clear" => Some("initialization"),
            "tail" | "short" => Some("capacity"),
            _ => None,
        };
        if !matches!(case, "plain" | "wave" | "tail" | "short" | "exact") {
            self.city_shape(case);
        }
        if enabled {
            let result = city_gate(lds, exact).and_then(|_| self.merge_indices(lanes, v, p));
            assert_eq!(result.err(), refusal, "{case}");
        }
    }

    fn city_shape(&mut self, case: &str) {
        assert_eq!(self.blocks.len(), 1);
        let initial = &self.blocks[0].body;
        let index = self.func_ids["dx.op.emitIndices"];
        let writes: Vec<_> = initial
            .iter()
            .copied()
            .filter(|&id| matches!(&self.insts[id as usize].op, Op::Call(f, _) if *f == index))
            .collect();
        assert_eq!(writes.len(), 2);
        assert_eq!(initial.last(), Some(&writes[1]));
        if case == "no_clear" {
            self.blocks[0].body.retain(|&i| i != writes[0]);
            return;
        }
        let word = initial
            .iter()
            .find_map(|&id| {
                matches!(self.insts[id as usize].op, Op::Extract(_, 0)).then_some(V::Inst(id))
            })
            .unwrap();
        let Op::Call(f, mut args) = self.insts[writes[1] as usize].op.clone() else {
            unreachable!()
        };
        let flat = args[1];
        let zero = self.i32(0);
        let one = self.i32(1);
        self.blocks[0].body.pop();
        if case == "other_slot" {
            args[1] = self.bin(0, Bin::Xor, flat, zero);
            self.call(0, V::Func(f), args);
            return;
        }
        let yes = self.new_block();
        let end = self.new_block();
        self.terminate(end, Term::Ret);
        if case == "cycle" {
            // A finite backedge, taken exactly once on the way to the output.
            self.terminate(0, Term::Br(yes));
            let phi = self.phi(yes, self.type_of(flat));
            let next = self.bin(yes, Bin::Add, phi, one);
            self.set_phi(phi, vec![(zero, 0), (next, yes)]);
            let repeat = self.cmp(yes, pred::EQ, phi, zero);
            self.terminate(yes, Term::CondBr(repeat, yes, end));
            self.call(end, V::Func(f), args);
            return;
        }

        // Bits 0..6 and bit 10 span 256 masks using only valid corners.
        let seven = self.i32(7);
        let bit = self.bin(0, Bin::And, flat, seven);
        let high = self.i32(128);
        let three = self.i32(3);
        let upper = self.bin(0, Bin::LShr, word, three);
        let upper = self.bin(0, Bin::And, upper, high);
        let mask = self.bin(0, Bin::Or, word, upper);
        let shifted = self.bin(0, Bin::LShr, mask, bit);
        let live = self.bin(0, Bin::And, shifted, one);
        let take = self.cmp(0, pred::NE, live, zero);
        let mut other = args.clone();
        other.swap(2, 4);
        if case == "overwrite" {
            self.call(0, V::Func(f), other.clone());
        }
        self.call(yes, V::Func(f), args);
        self.terminate(yes, Term::Br(end));
        let no = match case {
            "alternate" => {
                let no = self.new_block();
                self.call(no, V::Func(f), other);
                self.terminate(no, Term::Br(end));
                no
            }
            "wide" | "exits" => {
                let no = self.new_block();
                let extra = self.new_block();
                let is_first = self.cmp(no, pred::EQ, flat, zero);
                if case == "wide" {
                    self.terminate(extra, Term::Br(end));
                    self.terminate(no, Term::CondBr(is_first, extra, end));
                } else {
                    let last = self.new_block();
                    self.terminate(last, Term::Ret);
                    self.terminate(extra, Term::Ret);
                    self.terminate(no, Term::CondBr(is_first, extra, last));
                }
                no
            }
            "early" => {
                let no = self.new_block();
                self.terminate(no, Term::Ret);
                no
            }
            "masked" | "overwrite" => end,
            _ => panic!("unexpected case"),
        };
        self.terminate(0, Term::CondBr(take, yes, no));
    }
}
