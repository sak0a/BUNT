//! CS_ShadowTileBalanceRTCost (7b2c3c1db2298f44) shares the rays of the sun's shadow out among
//! the tiles. It fills twelve registers, v11 to v22, from slices 1 to 12 of a volume, reads a
//! first and a last entry from slice 0 into v28 and v29, and goes round once for each entry
//! between them, reading register v11 + entry. Some lanes read a last entry far past the twelfth
//! (65,535 was seen) and went round to the limit of compute loops, 4,096, where a lane ends
//! without writing its result.
//!
//! The last entry is held to the array's own, 11, before the loop's entry test. No range of the
//! title goes past it: entry 12 would read v23, entries 17 and 18 the range itself. A range inside
//! the array goes round as before. Why some lanes read another one is not known.
//!
//! The words are Clancy's (by_hash/code.rs) and larp-more-better's (emit/tile_balance.rs), who
//! read them from the program, both GPL-3.0-or-later. The program is not in this repository.
//! BUNT_TILE_BALANCE_CLAMP=0 opts out.
use super::Code;

const PROGRAM: (usize, u64) = (11648, 0xeb7c_72a6_9ce3_49c3);

// The test moves into the place of `v_mov_b32 v42, v32`, which writes the 0 that v42 holds since
// 0x112c. VCC is first read at 0x1170, and nothing between the two reads v29.
const CLAMP: &[Code] = &[
    Code {
        len: PROGRAM.0,
        fnv: PROGRAM.1,
        from: 0x114c,
        to: 0x1150,
        words: &[0x263a_3a8b], // v_min_u32 v29, 11, v29
        every_host: true,
    },
    Code {
        len: PROGRAM.0,
        fnv: PROGRAM.1,
        from: 0x116c,
        to: 0x1170,
        words: &[0x7d88_3b1c], // v_cmp_gt_u32 vcc, v28, v29, as it was at 0x114c
        every_host: true,
    },
];

pub(super) fn rules(len: usize, fnv: u64) -> &'static [Code] {
    if (len, fnv) == PROGRAM && crate::native::tile_balance_clamp_enabled() {
        CLAMP
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use super::super::code_rules_for;
    use super::*;
    use std::collections::HashMap;

    /// The words at 0x114c and 0x116c in the title's code.
    const TITLE: [u32; 2] = [0x7d88_3b1c, 0x7e54_0320];
    const LAST: u32 = 11;
    const LIMIT: usize = 4096;

    /// Runs the two words with the range in v28 and v29; the entries the loop reads, in order.
    fn entries(words: [u32; 2], first: u32, last: u32) -> Vec<u32> {
        let bytes: Vec<u8> = words.iter().chain(&[0xbf81_0000]).flat_map(|w| w.to_le_bytes()).collect();
        let mut v = HashMap::from([("v28", first), ("v29", last), ("v32", 0), ("v42", 0)]);
        let mut vcc = None;
        for inst in &crate::gfx10::decode(&bytes).unwrap()[..2] {
            let text = inst.text(true);
            let (name, args) = text.split_once(' ').unwrap();
            let args: Vec<&str> = args.split(", ").collect();
            let get = |v: &HashMap<&str, u32>, a: &str| v.get(a).copied().unwrap_or_else(|| a.parse().unwrap());
            match name {
                "v_min_u32" => {
                    let x = get(&v, args[1]).min(get(&v, args[2]));
                    *v.get_mut(args[0]).unwrap() = x;
                }
                "v_mov_b32" => {
                    let x = get(&v, args[1]);
                    assert_eq!(v.insert("v42", x), Some(x), "{text} changes nothing");
                }
                // (none of the range left)
                "v_cmp_gt_u32" => vcc = Some(get(&v, args[1]) > get(&v, args[2])),
                _ => panic!("{text}"),
            }
        }
        if vcc.unwrap() {
            return Vec::new();
        }
        (v["v28"]..=v["v29"]).take(LIMIT).collect()
    }

    #[test]
    fn a_range_past_the_array_ends_at_its_last_entry_and_any_other_stays() {
        let words = [CLAMP[0].words[0], CLAMP[1].words[0]];
        let past = [12, 13, 17, 18, 255, 4096, 65_535, u32::MAX - 1, u32::MAX];
        let mut stopped_by_the_limit = 0;
        for first in (0..=LAST).chain(past) {
            for last in (0..=LAST).chain(past) {
                let (title, ours) = (entries(TITLE, first, last), entries(words, first, last));
                if last <= LAST {
                    assert_eq!(ours, title, "{first} to {last}");
                }
                // What is read is the title's own range as far as the array goes.
                let inside: Vec<u32> = title.iter().copied().filter(|&e| e <= LAST).collect();
                assert_eq!(ours, inside, "{first} to {last}");
                assert!(ours.len() <= 12);
                stopped_by_the_limit += u32::from(title.len() == LIMIT);
            }
        }
        assert!(stopped_by_the_limit > 0, "the title's loop goes to the limit for some of these");
    }

    #[test]
    fn two_words_of_one_program_change() {
        for (edit, title) in CLAMP.iter().zip(TITLE) {
            assert_eq!((edit.to - edit.from, edit.words.len()), (4, 1));
            assert_ne!(edit.words[0], title);
        }
        assert_eq!(CLAMP[1].words[0], TITLE[0], "the test itself is the title's");
        assert_eq!((CLAMP[0].from, CLAMP[1].from), (0x114c, 0x116c));
        assert_eq!(rules(PROGRAM.0, PROGRAM.1).len(), 2);
        assert!(rules(PROGRAM.0 + 4, PROGRAM.1).is_empty());
        // 559d9f0184e15fe3 has the same length.
        assert!(rules(PROGRAM.0, 0x8cf4_fea5_e616_778d).is_empty());
        let rules: Vec<_> = code_rules_for(PROGRAM.0, PROGRAM.1).collect();
        assert_eq!(rules.len(), 2, "both reach the code and the program's key");
    }
}
