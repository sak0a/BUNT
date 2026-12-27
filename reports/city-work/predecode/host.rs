// Tiny CPU analogue only. No pointer to a title allocation or command list.
#[derive(Clone, Copy, PartialEq, Debug)]
struct DeclaredPair {
    slot: u8,
    first: usize,
    count: u8,
    total_root_cost: u8,
    signature_matches: bool,
    overlap: bool,
    indirect_or_mutable: bool,
}

fn prepare(layout: DeclaredPair, final_root: &[u32]) -> Option<Vec<u32>> {
    if layout.slot != 3
        || !matches!(layout.first, 6 | 8)
        || layout.count != 2
        || layout.total_root_cost > 64
        || !layout.signature_matches
        || layout.overlap
        || layout.indirect_or_mutable
        || final_root.len() != layout.first
    {
        return None;
    }
    let word = final_root[1];
    let mut snapshot = final_root.to_vec();
    snapshot.push(word & 1023);
    snapshot.push((word & 0x07ff_fc00) >> 6);
    Some(snapshot)
}

fn main() {
    let mut compared = 0u64;
    let mut rejected = 0;
    for first in [6, 8] {
        let l = DeclaredPair {
            slot: 3,
            first,
            count: 2,
            total_root_cost: 64,
            signature_matches: true,
            overlap: false,
            indirect_or_mutable: false,
        };
        let mut src = vec![0xdead_beef; first];
        for invalid in [
            DeclaredPair { slot: 0, ..l },
            DeclaredPair { first: 4, ..l },
            DeclaredPair { count: 1, ..l },
            DeclaredPair {
                total_root_cost: 65,
                ..l
            },
            DeclaredPair {
                signature_matches: false,
                ..l
            },
            DeclaredPair { overlap: true, ..l },
            DeclaredPair {
                indirect_or_mutable: true,
                ..l
            },
        ] {
            assert!(prepare(invalid, &src).is_none());
            rejected += 1;
        }
        let mut seed = 0x9e37_79b9u32;
        // Cover all 1024 slots, all 131072 distinct origin values,
        // upper ignored bits, and mixed words.
        for i in 0..(1 << 18) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let word = if i < 1 << 17 {
                (i << 10) | (i & 1023)
            } else {
                seed
            };
            src[1] = word;
            let v = prepare(l, &src).unwrap();
            assert_eq!(v[..first], src);
            let slot = v[first];
            let base = v[first + 1];
            assert_eq!(slot, (word & 1023) << 5 >> 5);
            assert_eq!(slot, slot & 0x07ff_ffff);
            assert_eq!(base, (word >> 6) & 0x1f_fff0);
            for group in [
                0u32,
                1,
                127,
                128,
                65535,
                0x1ff_ffff,
                0x200_0000,
                0xffff_ffff,
            ] {
                let guest = group.wrapping_mul(128) >> 7;
                let sum = base + (group & 0x1ff_ffff);
                assert_eq!(sum, guest + ((word >> 6) & 0x1f_fff0));
                assert_eq!(sum, sum.min(0x07ff_ffff));
                compared += 1;
            }
        }
    }
    println!("{compared} address comparisons and {rejected} rejected layouts");
}
