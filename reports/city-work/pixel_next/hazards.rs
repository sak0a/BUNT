#[test]
fn pixel_host_overlap_limits() {
    for h in 0..18 {
        let mut s = Shader::new(true);
        let b = s.entry;
        let zero = s.m.i32(0);
        let four = s.m.i32(4);
        let h0 = match h {
            10 => s.heap_handle(b, zero, false, false, (11, 0)),
            11 => s.heap_handle(b, zero, false, true, (11, 0)),
            12 => s.heap_handle(b, zero, false, true, (11 | 0x1000, 0)),
            13 => s.root_srv_handle(SLOT_TABLES),
            _ => s.root_srv_handle(SLOT_SHIFTS),
        };
        let h1 = if h == 7 {
            s.root_srv_handle(SLOT_STRIDES)
        } else {
            h0
        };
        let off = match h {
            8 => 2,
            9 => 4 * SLOT_STRIDES_COUNT - 8,
            16 => 4 * SLOT_STRIDES_COUNT - 12,
            17 => 0xfffffff8,
            _ => 0,
        };
        let begin = s.m.i32(off);
        let end = s.m.i32(off + 4);
        let three = s.m.i8(3);
        let first = raw(&mut s, b, h0, begin, true);
        let patch = |s: &mut Shader, v: V| {
            let V::Inst(i) = v else { unreachable!() };
            let Op::Call(_, ref mut args) = s.m.insts[i as usize].op else {
                unreachable!()
            };
            args[4] = three;
        };
        patch(&mut s, first);
        s.m.extract(b, first, 1);
        let ptr = s.m.global("may_alias", s.t.i32, 3);
        match h {
            1 => s.m.store(b, ptr, four),
            2 => {
                s.m.atomic(b, super::super::Rmw::Add, ptr, four);
            }
            3 => {
                s.op(b, "barrier", Attr::NoDuplicate, s.t.void, 80, &[four]);
            }
            4 => {
                s.m.extract(b, first, 4);
            }
            5 => {
                s.m.extract(b, first, 2);
            }
            _ => {}
        }
        let last = raw(&mut s, b, h1, end, true);
        patch(&mut s, last);
        let new_align = s.m.i32(8);
        if h == 14 || h == 15 {
            let V::Inst(i) = last else { unreachable!() };
            let Op::Call(_, ref mut args) = s.m.insts[i as usize].op else {
                unreachable!()
            };
            if h == 14 {
                args[3] = zero;
            } else {
                args[5] = new_align;
            }
        }
        if h == 6 {
            s.m.extract(b, last, 4);
        }
        s.m.extract(b, last, 1);
        s.m.terminate(b, Term::Ret);
        s.m.optimise(NEW | FOLD);
        s.m.overlap_host_words();
        let hits = calls(&s.m, b, "dx.op.rawBufferLoad.f32");
        if h == 0 || h == 16 {
            assert_eq!(hits, [first], "{h}");
        } else {
            assert_eq!(hits, [first, last], "{h}");
        }
    }
}
