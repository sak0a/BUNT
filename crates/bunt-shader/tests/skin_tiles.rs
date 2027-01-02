//! The light scattered under skin looks into a mask with one bit for each tile of 16 x 16 pixels.
//! The rules of `by_hash/code.rs` for its five programs find the tile by the picture's size, not by
//! a whole number of tiles. Their words are run here for every pixel of a picture.
use bunt_shader::gfx10;
use std::collections::HashMap;

/// `by_hash::Code`, for the table's text.
struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    words: &'static [u32],
    every_host: bool,
}
const DEFRAG_SCAN: &[u32] = include!("../src/emit/by_hash/defrag_scan.rs");
const CODE: &[Code] = include!("../src/emit/by_hash/code.rs");

/// (code length, hash of the code, the registers that hold the picture's width and height as
/// floats, those the search of the tile takes its two factors from, across and down)
type Skin = (usize, u64, [&'static str; 2], [&'static str; 2]);
const PROGRAMS: [Skin; 5] = [
    (6848, 0x3cef_8a40_3016_1a36, ["s32", "s33"], ["v38", "v43"]), // e070816c3b889df0
    (6848, 0x3bbb_6549_5896_407a, ["s32", "s33"], ["v38", "v43"]), // 3fda18401a281695
    (6848, 0x9dd2_9952_fc07_0b5d, ["s64", "s65"], ["v43", "v44"]), // 71467c35bb721a24
    (6848, 0xe473_eb23_b40f_8710, ["s64", "s65"], ["v43", "v44"]), // 0606143b82b98517
    (6912, 0x9896_7a3b_3b7e_6eea, ["s64", "s65"], ["v43", "v44"]), // eb0509de8210a2ee
];

const SIZES: [[u32; 2]; 9] = [
    [1920, 1080],
    [1920, 1200],
    [2560, 1440],
    [3840, 2160],
    [1280, 720],
    [1366, 768],
    [2560, 1080],
    [1706, 960], // 2560 x 1440 from an upscaler's Quality
    [1477, 831], // 2560 x 1440 from its Balanced
];

fn rules(p: &Skin) -> Vec<&'static Code> {
    CODE.iter().filter(|r| (r.len, r.fnv) == (p.0, p.1)).collect()
}

/// What the title multiplies a place, 0 to 1, by: the number of tiles, a whole one.
fn title(size: [u32; 2]) -> [f32; 2] {
    size.map(|n| n.div_ceil(16) as f32)
}

/// What the rules' words make of it, run in the order they stand in the program.
fn ruled(p: &Skin, size: [u32; 2]) -> [f32; 2] {
    let mut regs: HashMap<String, f32> = HashMap::new();
    for (reg, n) in p.2.iter().zip(size) {
        regs.insert(reg.to_string(), n as f32);
    }
    let mut rules = rules(p);
    rules.sort_by_key(|r| r.from);
    for rule in rules {
        let words = rule.words.iter().chain(&[0xbf81_0000]);
        let bytes: Vec<u8> = words.flat_map(|w| w.to_le_bytes()).collect();
        let insts = gfx10::decode(&bytes).unwrap();
        assert_eq!(insts.len(), 2, "one instruction and the end");
        let text = insts[0].text(false);
        let (name, args) = text.split_once(' ').unwrap();
        let args: Vec<&str> = args.split(", ").collect();
        let value = |a: &str| match a.strip_prefix("lit(0x") {
            Some(bits) => f32::from_bits(u32::from_str_radix(bits.trim_end_matches(')'), 16).unwrap()),
            None => regs[a],
        };
        let made = match name {
            "v_mov_b32" => value(args[1]),
            "v_mul_f32" => value(args[1]) * value(args[2]),
            _ => panic!("{text}"),
        };
        regs.insert(args[0].to_owned(), made);
    }
    p.3.map(|reg| regs[reg])
}

/// The pixels of a picture that look into another tile than their own. A tile is found across and
/// down apart, so the pixels that find it are the columns times the rows that do. Four places in
/// each pixel, as the light is read beside it.
fn astray(size: [u32; 2], factor: [f32; 2]) -> u64 {
    let found = |n: u32, factor: f32| {
        let texel = 1.0 / n as f32;
        let own = |at: u32, sub: f32| ((at as f32 + sub) * texel * factor).floor() as u32 == at / 16;
        (0..n).filter(|&at| [0.125, 0.375, 0.5, 0.875].iter().all(|&s| own(at, s))).count() as u64
    };
    let [w, h] = size.map(u64::from);
    w * h - found(size[0], factor[0]) * found(size[1], factor[1])
}

/// The count of pixel centres alone, as the share of the picture it is told by.
fn centres_astray(size: [u32; 2], factor: [f32; 2]) -> u64 {
    let mut n = 0;
    let texel = size.map(|n| 1.0 / n as f32);
    let tile = |k: usize, at: u32| ((at as f32 + 0.5) * texel[k] * factor[k]).floor() as u32;
    let across: Vec<bool> = (0..size[0]).map(|x| tile(0, x) == x / 16).collect();
    for y in 0..size[1] {
        let down = tile(1, y) == y / 16;
        n += across.iter().filter(|&&x| !(x && down)).count() as u64;
    }
    n
}

#[test]
fn the_titles_whole_tiles_miss_only_where_the_picture_ends_inside_one() {
    let missed = SIZES.map(|size| centres_astray(size, title(size)));
    // 1080 rows: 268 of them, 24.8 % of the picture.
    assert_eq!(missed[0], 268 * 1920);
    assert_eq!(missed[1..5], [0; 4], "1200, 1440, 2160 and 720 rows are whole tiles");
    assert!(missed[5..].iter().all(|&n| n > 0), "{missed:?}");
}

#[test]
fn every_pixel_of_skin_finds_its_own_tile() {
    for p in &PROGRAMS {
        for size in SIZES {
            let factor = ruled(p, size);
            assert_eq!(factor, size.map(|n| n as f32 / 16.0), "{:#x} {size:?}", p.1);
            assert_eq!(centres_astray(size, factor), 0, "{:#x} {size:?}", p.1);
            assert_eq!(astray(size, factor), 0, "{:#x} {size:?}", p.1);
            // The same number as the title's, to the bit, where the picture is whole tiles.
            if size.iter().all(|n| n % 16 == 0) {
                assert_eq!(factor, title(size), "{:#x} {size:?}", p.1);
            }
        }
    }
}

#[test]
fn the_rules_replace_one_read_and_two_conversions_in_each_program() {
    for p in &PROGRAMS {
        let rules = rules(p);
        let lens: Vec<usize> = rules.iter().map(|r| r.to - r.from).collect();
        assert_eq!(lens, [8, 4, 4], "{:#x}", p.1);
        assert!(rules.iter().all(|r| r.every_host && r.words.len() * 4 == r.to - r.from && r.to < p.0));
    }
}
