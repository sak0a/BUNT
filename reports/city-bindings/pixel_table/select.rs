// Offline model. A real queue must retain both immutable resources through its fence.
const ABI: &[u8] = b"BUNT_PIXEL_TABLE_V3 t252 space1 aligned-only\n";
const INLINE: u32 = 1 << 31;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Binding<'a> {
    // Include every submitted root word, including table bases and dynamic indices.
    packet: &'a [u32],
    pso: u64,
    heap: u64,
    list: u64,
    generation: u64,
}

struct Frozen<'a> {
    binding: Binding<'a>,
    // Absolute chunk from dword zero, with final words after stage-specific fixups, null padding and list copying.
    words: &'a [u32],
    // None includes pending writes, unavailable descriptors and stale mirrors.
    shifts: &'a [Option<u32>],
    // Proven exclusive upper bound on every reachable list index, including
    // nonuniform paths. Unknown or out-of-range access must fail closed.
    end: Option<usize>,
}

fn choose(abi: &[u8], bound: Binding, frozen: &Frozen<'_>) -> bool {
    if bound.packet.is_empty() || abi != ABI || bound != frozen.binding || bound.pso == 0 || bound.heap == 0
        || bound.list == 0 || bound.generation == 0
    {
        return false;
    }
    let Some(end) = frozen.end else { return false };
    let Some(words) = frozen.words.get(..end) else { return false };
    !words.is_empty() && words.iter().all(|&word| {
        if word & INLINE != 0 {
            word & 0x7000_0000 == 0
        } else {
            word < 1 << 21 && frozen.shifts.get(word as usize) == Some(&Some(0))
        }
    })
}

#[test]
fn rejects_stale_partial_or_unaligned_inputs() {
    let b = Binding { packet: &[0, 0, 32, 0], pso: 1, heap: 2, list: 3, generation: 4 };
    let mut f = Frozen { binding: b, words: &[0, INLINE | 55, 1, 2],
                         shifts: &[Some(0), Some(0), Some(4), None], end: Some(3) };
    assert!(choose(ABI, b, &f));
    for wrong in [Binding { packet: &[0, 0, 96, 0], ..b }, Binding { pso: 8, ..b }, Binding { heap: 8, ..b },
                  Binding { list: 8, ..b }, Binding { generation: 8, ..b }] {
        assert!(!choose(ABI, wrong, &f));
    }
    assert!(!choose(b"V2", b, &f));
    for end in [None, Some(0), Some(4), Some(5), Some(usize::MAX)] {
        f.end = end;
        assert!(!choose(ABI, b, &f));
    }
    for word in [2, 3, 4, 1 << 21, 0x9000_0001, u32::MAX] {
        let w = [word];
        let f = Frozen { words: &w, end: Some(1), ..f };
        assert!(!choose(ABI, b, &f));
    }
}

#[test]
fn preserves_inline_offsets_and_wrap_with_aligned_slots() {
    let b = Binding { packet: &[0, 0, 0, 0], pso: 1, heap: 2, list: 3, generation: 4 };
    let offset = |raw: u32, bias: u32| raw.checked_add(bias).unwrap_or(raw);
    for word in [0, INLINE, INLINE | 1, INLINE | 0x0fff_ffff] {
        for shift in [0, 4, 8, 12] {
            let f = Frozen { binding: b, words: &[word], shifts: &[Some(shift)], end: Some(1) };
            let baseline = if word & INLINE != 0 { word << 4 } else { shift };
            let variant = if word & INLINE != 0 { word << 4 } else { 0 };
            assert_eq!(choose(ABI, b, &f), baseline == variant);
            for raw in [0, 1, 4, 0x7fff_fffc, u32::MAX - baseline, u32::MAX - 3, u32::MAX] {
                if choose(ABI, b, &f) {
                    assert_eq!(offset(raw, baseline), offset(raw, variant));
                }
            }
        }
    }
}
