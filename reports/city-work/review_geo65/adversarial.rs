#[cfg(test)]
mod adversarial {
    use super::*;
    use Term::*;

    // Compare ordered dynamic instruction IDs and all instruction records, not just
    // output values. Evaluate each comparison as a distinct symbolic boolean.
    fn trace(m: &Module, mask: u32) -> Vec<u32> {
        let mut b = 0;
        let mut run = Vec::new();
        for _ in 0..m.blocks.len() {
            run.extend(&m.blocks[b].body);
            b = match m.term(b).expect("reachable block missing terminator") {
                Br(to) => to,
                CondBr(V::Inst(c), t, f) => {
                    if mask & (1 << c) != 0 {
                        t
                    } else {
                        f
                    }
                }
                Ret => return run,
                _ => panic!("guard is not an instruction"),
            }
        }
        panic!("unexpected cycle")
    }

    fn program(size: usize, guards: usize, stores: usize) -> Module {
        let mut m = Module::default();
        for _ in 0..=2 * size {
            m.new_block();
        }
        let (void, i32t, i8t, f32t) = (m.void(), m.int(32), m.int(8), m.float());
        let sig = m.func_ty(void, vec![i32t, i32t, i32t, i8t, f32t, i32t]);
        let store = m.function(
            "dx.op.storeVertexOutput.f32",
            sig,
            Some(Attr::NoUnwind),
            false,
        );
        let zero = m.i32(0);
        let compare: Vec<_> = (0..size)
            .map(|k| {
                let v = m.i32(k as u32 + 1);
                m.cmp(0, pred::NE, v, zero)
            })
            .collect();
        let op = m.i32(171);
        let mut g = 0;
        for i in 0..size {
            if guards & (1 << i) != 0 {
                g += 1;
            }
            let start = 2 * i;
            m.terminate(start, CondBr(compare[g], start + 1, start + 2));
            let out = m.i32(i as u32);
            for k in 0..stores {
                let col = m.i8(k as u8);
                let value = m.f32(((4 * i + k) as f32).to_bits());
                m.call(start + 1, store, vec![op, out, zero, col, value, zero]);
            }
            m.terminate(start + 1, Br(start + 2));
        }
        m.terminate(2 * size, Ret);
        m
    }

    #[test]
    fn groups() {
        let mut traces = 0;
        let mut fixtures = 0;
        let mut grouped = 0;
        let mut skips = 0;
        for n in 2..=9 {
            for stores in 1..=4 {
                for cuts in (0..(1 << n)).step_by(2) {
                    let mut m = program(n, cuts, stores);
                    let classes = 1 + cuts.count_ones() as usize;
                    let original = format!("{:?}", m.insts);
                    let expected: Vec<_> = (0..1 << classes).map(|mask| trace(&m, mask)).collect();
                    let before = format!("{:?}", m.blocks);
                    m.group_vertex_exports();
                    assert_eq!(format!("{:?}", m.insts), original);
                    let count = m
                        .blocks
                        .iter()
                        .filter(|b| matches!(b.term, Some(CondBr(..))))
                        .count();
                    assert_eq!(count, classes);
                    let after = format!("{:?}", m.blocks);
                    if n == classes {
                        assert_eq!(before, after);
                        skips += 1;
                    } else {
                        assert_ne!(before, after);
                        grouped += 1;
                    }
                    for (mask, log) in expected.iter().enumerate() {
                        assert_eq!(&trace(&m, mask as u32), log);
                        traces += 1;
                    }
                    m.group_vertex_exports();
                    assert_eq!(format!("{:?}", m.blocks), after, "must be idempotent");
                    fixtures += 1;
                }
            }
        }
        let mut rejects = 0;
        for mutation in 0..25 {
            let mut m = program(2, 0, 2);
            let z = m.i32(0);
            let one = m.i32(1);
            let ty = m.int(32);
            match mutation {
                0 => m.terminate(2, CondBr(V::Inst(1), 3, 4)), // distinct SSA
                1 => m.terminate(2, CondBr(V::Inst(0), 4, 3)), // inverted branch
                2 => m.terminate(3, Br(1)),                    // cycle
                3 => m.terminate(1, Br(4)),                    // skip the next guard
                4 => m.terminate(1, Ret),                      // early exit
                5 => m.terminate(3, Ret),
                6 | 7 | 8 => {
                    m.bin(mutation - 5, Bin::Add, one, z);
                } // interleaved work
                9 | 10 => {
                    // join phi
                    let b = 2 * (mutation - 8);
                    let p = m.phi(b, ty);
                    m.set_phi(p, vec![(z, b - 2), (one, b - 1)]);
                }
                11..=14 => {
                    // extra predecessor to any non-head block
                    let b = m.new_block();
                    m.terminate(b, Br(mutation - 10));
                }
                15 | 16 => {
                    m.blocks[if mutation == 15 { 1 } else { 3 }].body.clear();
                }
                17 | 18 => {
                    let b = if mutation == 17 { 1 } else { 3 };
                    let id = m.blocks[b].body[0];
                    let Op::Call(_, a) = &mut m.insts[id as usize].op else {
                        unreachable!()
                    };
                    if mutation == 17 {
                        a[0] = one;
                    } else {
                        a.pop();
                    }
                }
                19 => m.funcs[0].name = "dx.op.storePrimitiveOutput.f32".into(),
                20 | 21 => {
                    let b = if mutation == 20 { 1 } else { 3 };
                    let p = m.phi(b, ty);
                    m.set_phi(p, vec![(one, b - 1)]);
                }
                22 => {
                    let x = m.bin(0, Bin::And, z, one);
                    m.terminate(0, CondBr(x, 1, 2));
                    m.terminate(2, CondBr(x, 3, 4));
                }
                23 => {
                    while m.blocks.len() < 4097 {
                        let b = m.new_block();
                        m.terminate(b, Ret);
                    }
                }
                24 => {
                    let call = m.blocks[1].body.pop().unwrap();
                    m.blocks[2].body.push(call); // real write separating conditions
                }
                _ => unreachable!(),
            }
            let snapshot = format!("{:?} {:?}", m.insts, m.blocks);
            m.group_vertex_exports();
            assert_eq!(
                snapshot,
                format!("{:?} {:?}", m.insts, m.blocks),
                "mutation {mutation}"
            );
            rejects += 1;
        }
        println!(
            "groups: {fixtures} graphs, {grouped} changed, {skips} untouched, {traces} matched traces, {rejects} rejected mutants"
        );
    }
}
