#[test]
fn every_rebased_view_preserves_the_final_structured_element() {
    fn layout(i: usize) -> (usize, usize, usize, usize) {
        if i == 1023 {
            return (3, 4, 509, 1);
        }
        if i == 0 {
            return (0, 0, 1, 1);
        }
        let offset = i % 13;
        let first = i % 7;
        let step = (i * 37 % 127) + 1;
        let pad = (offset + first * step) % 4;
        (offset, first, 1 + (i * 83) % ((512 - pad) / step), step)
    }
    let h = Source::new();
    let mut at = [0; 1024];
    let mut top = 0;
    let mut edits = Vec::new();
    for i in 0..1024 {
        let (offset, first, count, step) = layout(i);
        let width = (offset + first * step) % 4 + count * step;
        at[i] = (top + 3) / 4 * 4;
        top = at[i] + width;
        let data = (0..offset + (first + count) * step)
            .map(|p| 0x3f800000u32 + (i * 4096 + p) as u32)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        let v = View::from_structured(
            data,
            (offset * 4) as u64,
            first as u64,
            count as u32,
            (step * 4) as u32,
        )
        .unwrap();
        edits.push((i, Some(v)));
    }
    assert!(h.publish(edits).is_some());
    assert!(h.publish(vec![(1024, None)]).is_none());
    let f = h.freeze().unwrap();
    let cap = if cfg!(compact_arena) { 1024 } else { 2097152 };
    let mut image = vec![std::mem::MaybeUninit::new(u32::MAX); 2 * cap + top];
    let mut words = Vec::new();
    for i in 0..1024 {
        let (offset, first, count, step) = layout(i);
        let first_abs = offset + first * step;
        let pad = first_abs % 4;
        let width = pad + count * step;
        let root = [(count - 1) as u32, 0xffff_fc00 + i as u32, 0, 15];
        let abs = first_abs + (count - 1) * step;
        let expected = 0x3f800000u32 + (i * 4096 + abs) as u32;
        for projected in [false, true] {
            let scene = f.materialize(root, projected).unwrap();
            let shift = if projected { 0 } else { at[i] };
            let nwords = 2 * cap + if projected { width } else { top };
            assert_eq!(scene.bytes(), nwords * 4);
            let area = &mut image[..nwords];
            scene.populate(area);
            // SAFETY: all entries were initialized before populate.
            let view = unsafe { area.assume_init_ref() };
            let index = (scene.root()[1] % 1024) as usize;
            assert_eq!(index, i);
            let (base, n) = scene.views()[index];
            assert_eq!((base as usize, n as usize), (2 * cap + shift, width));
            assert_eq!(base % 4, 0);
            let x = view[index];
            let y = view[cap + index];
            assert_eq!([x as usize, y as usize], [4 * step, 4 * pad]);
            let rel = (x * root[0] + y) / 4;
            assert!(rel < n);
            let word = view[(base + rel) as usize];
            assert_eq!(word, expected);
            words.push(format!(
                "{i} {projected} {} {n} {x} {y} {rel} {word}",
                base as usize - 2 * cap
            ));
            for bad in [count as u32, u32::MAX] {
                assert!(f.materialize([bad, root[1], 0, 15], projected).is_none());
            }
        }
    }
    std::fs::write("audit.out", words.join("\n") + "\n").unwrap();
}
