//! Runs the words of the rule from the title's multiplication to the instruction behind it.
use super::*;

const PROGRAM: (usize, u64) = (7808, 0xe36f_ad00_adf6_e332);
const MULTIPLY: usize = 0xd84;
/// v_mul_legacy_f32 v35, v35, v52: the title's word there, by the rule's own copy of it.
const TITLES: u32 = 0x0e46_6923;

/// The weight in v35 where the program goes on at 0xd88, of a history of `weight` whose surfaces match by
/// `found` under `tolerance`.
fn weight(code: &[u8], tolerance: f32, weight: f32, found: f32) -> f32 {
    let (mut at, mut kept, mut scc) = (MULTIPLY, weight, false);
    for _ in 0..8 {
        if at == MULTIPLY + 4 {
            return kept;
        }
        let word = u32::from_le_bytes(code[at..at + 4].try_into().unwrap());
        let end = [word.to_le_bytes(), 0xbf81_0000u32.to_le_bytes()].concat(); // (s_endpgm: the decoder's end)
        let to = (at + 4).wrapping_add_signed(4 * isize::from(word as u16 as i16));
        at += 4;
        match word >> 16 {
            0xbf82 => at = to,
            0xbf85 => at = if scc { to } else { at },
            _ => match crate::gfx10::decode(&end).unwrap()[0].text(true).as_str() {
                "s_cmp_le_i32 s42, 0" => scc = tolerance.to_bits() as i32 <= 0,
                // (the legacy product of 0 and anything is 0)
                "v_mul_legacy_f32 v35, v35, v52" => kept = if kept == 0.0 || found == 0.0 { 0.0 } else { kept * found },
                other => panic!("{other} at {:#x}", at - 4),
            },
        }
    }
    panic!("the program does not come back");
}

#[test]
fn the_bounced_light_keeps_its_history_where_no_surface_was_compared() {
    let mut title = vec![0; PROGRAM.0];
    title[MULTIPLY..MULTIPLY + 4].copy_from_slice(&TITLES.to_le_bytes());
    let mut ours = title.clone();
    for rule in code_rules_for(PROGRAM.0, PROGRAM.1) {
        assert!(rule.every_host);
        for (at, word) in (rule.from..rule.to).step_by(4).zip(rule.words) {
            ours[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
    }
    // At Low nothing is compared, so nothing was found to match.
    for tolerance in [0.0, -0.0, -1.0] {
        assert_eq!(weight(&title, tolerance, 0.9, 0.0), 0.0, "the title's own");
        assert_eq!(weight(&ours, tolerance, 0.9, 0.0), 0.9);
    }
    // Above Low both take the match.
    for tolerance in [1e-30, 0.25, 1.0] {
        for found in [0.0, 0.5, 1.0] {
            assert_eq!(weight(&ours, tolerance, 0.9, found), weight(&title, tolerance, 0.9, found));
        }
    }
    for (len, fnv) in [(PROGRAM.0 + 4, PROGRAM.1), (PROGRAM.0, PROGRAM.1 ^ 1)] {
        assert_eq!(code_rules_for(len, fnv).count(), 0);
    }
}
