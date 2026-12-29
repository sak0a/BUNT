//! Runs the arithmetic of the words the light grid's rule puts in, for every tile of a picture.
use super::*;
use std::collections::HashMap;

const LIGHT_GRID_PROGRAM: (usize, u64) = (47232, 0xe7e7_54db_dba2_9163); // 5ad3a82b1c3cc63a

fn rule() -> &'static Code {
    let (len, fnv) = LIGHT_GRID_PROGRAM;
    let [rule] = code_rules_for(len, fnv).collect::<Vec<_>>()[..] else { panic!("one rule") };
    rule
}

fn lines() -> Vec<String> {
    const S_ENDPGM: u32 = 0xbf81_0000;
    let code: Vec<u8> = rule().words.iter().chain([&S_ENDPGM]).flat_map(|w| w.to_le_bytes()).collect();
    crate::gfx10::decode(&code).unwrap().iter().map(|i| i.text(true)).collect()
}

/// The left, right, upper and lower edge of the tile (`x`, `y`), by the words' own instructions, with `size` as the
/// two dwords they load for the picture's.
fn edges(lines: &[String], [x, y]: [u32; 2], size: [f32; 2]) -> [f32; 4] {
    let mut held: HashMap<&str, f32> = HashMap::new();
    let value = |held: &HashMap<&str, f32>, of: &str| match of.strip_prefix("lit(0x") {
        Some(hex) => f32::from_bits(u32::from_str_radix(hex.trim_end_matches(')'), 16).unwrap()),
        None => of.parse().unwrap_or_else(|_| held.get(of).copied().unwrap_or(f32::NAN)),
    };
    for line in lines {
        let words: Vec<&str> = line.split([' ', ',']).filter(|w| !w.is_empty()).collect();
        let made = match words[..] {
            ["s_buffer_load_dwordx2", "s[44:45]", ..] => {
                held.insert("s44", size[0]);
                ("s45", size[1])
            }
            // The pixel's place, turned to whole numbers and back.
            ["v_cvt_u32_f32", to @ "v0", "v2"] => (to, x as f32),
            ["v_cvt_u32_f32", to @ "v1", "v3"] => (to, y as f32),
            ["v_cvt_f32_u32", to, from @ ("v0" | "v1")] => (to, value(&held, from)),
            ["v_add_f32", to, a, b] => (to, value(&held, a) + value(&held, b)),
            ["v_rcp_iflag_f32", to, a] => (to, 1.0 / value(&held, a)),
            ["v_mul_legacy_f32", to, a, b] => (to, value(&held, a) * value(&held, b)),
            ["v_mul_legacy_f32", to, a, b, "clamp"] => (to, (value(&held, a) * value(&held, b)).clamp(0.0, 1.0)),
            // Anything else that writes one of the registers leaves no number in it.
            [_, to, ..] => (to, f32::NAN),
            _ => continue,
        };
        held.insert(made.0, made.1);
    }
    ["v44", "v42", "v43", "v41"].map(|r| held[r])
}

#[test]
fn a_tile_of_the_light_grid_ends_where_its_pixels_do() {
    let lines = lines();
    for (size, title_off) in [
        // The most the title's edges are off, in pixels across and down.
        ([1920u32, 1080u32], [0.0, 8.0]),
        ([2560, 1440], [0.0, 0.0]),
        ([3840, 2160], [0.0, 16.0]),
        ([1706, 960], [22.0, 0.0]),
        ([1280, 720], [0.0, 15.3]),
    ] {
        let real = size.map(|s| s as f32);
        let tiles = size.map(|s| s.div_ceil(32));
        // Of a picture as large as its tiles the size gives the title's edges, one over their count.
        let whole = tiles.map(|t| (32 * t) as f32);
        let mut off = [0.0f32; 2];
        for y in 0..tiles[1] {
            for x in 0..tiles[0] {
                let [left, right, up, down] = edges(&lines, [x, y], real);
                let title = edges(&lines, [x, y], whole);
                for (axis, at, from, to) in [(0, x, left, right), (1, y, up, down)] {
                    let pixels = |edge: f32| edge * real[axis];
                    let (first, end) = ((32 * at) as f32, (32 * (at + 1)).min(size[axis]) as f32);
                    assert!((pixels(from) - first).abs() < 0.01, "{size:?}: tile {at} begins at {}", pixels(from));
                    assert!((pixels(to) - end).abs() < 0.01, "{size:?}: tile {at} ends at {}", pixels(to));
                    assert!((title[2 * axis] - at as f32 / tiles[axis] as f32).abs() < 1e-6);
                    off[axis] = off[axis].max(first - pixels(title[2 * axis]));
                }
            }
        }
        for axis in 0..2 {
            let want = title_off[axis];
            assert!((off[axis] - want).abs() < 0.5, "{size:?}: the title's edges are {off:?} pixels off");
        }
    }
}

#[test]
fn the_light_grids_words_fill_their_place_and_load_the_size_in_time() {
    let rule = rule();
    assert_eq!((rule.from, rule.to), (0, 4 * rule.words.len()));
    let lines = lines();
    let at = |what: &str| lines.iter().position(|l| l.starts_with(what)).unwrap_or_else(|| panic!("no {what}"));
    // Out of the constants while the program still has their view, and used once it is there.
    assert!(at("s_buffer_load_dwordx2 s[44:45], s[16:19]") < at("s_buffer_load_dwordx4 s[16:19], s[16:19]"));
    let loaded = lines.iter().rposition(|l| l.starts_with("s_waitcnt")).unwrap();
    assert!(at("s_buffer_load_dwordx2 s[44:45]") < loaded && loaded < at("v_rcp_iflag_f32 v7, s44"));
    let (len, fnv) = LIGHT_GRID_PROGRAM;
    for (len, fnv) in [(len + 4, fnv), (len, fnv ^ 1)] {
        assert_eq!(code_rules_for(len, fnv).count(), 0);
    }
}
