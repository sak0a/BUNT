//! For the PC, over the title's own programs: which of them meet two things AMD's driver gets wrong or a program of
//! the title's compiler never does. It reads the containers of a `created-shaders.bin`, translates nothing and prints
//! hashes and numbers alone.
//!
//! - A program that reads the fields of a ray's hit where the ray hit nothing lost an RX 9070 XT (VODKA PR #3699). Our
//!   translation makes ray queries for the programs of `emit/sites/table.rs` alone. Any other program with
//!   `image_bvh*` walks the title's structures as the console does, unless a text of `shaders/replace` stands for it.
//! - The driver makes +1 of a boolean turned to a float with its sign, `sitofp i1`, where -1 is right (Tequila #684).
//!   The translation never writes that: what it turns is 32 bits wide. But a driver may make it of 0 or -1 picked by a
//!   condition and then turned. This counts where the title does that.
use jaxe_shader::gfx10::{Fields, Operand};
use jaxe_shader::ir::{self, Inst, Reg, Value};
use jaxe_shader::{Container, FourCC, native_programs};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Whether `inst` gives one of two of these numbers by a condition.
fn picks(inst: &Inst, of: [u8; 2]) -> bool {
    let src = match &inst.fields {
        Fields::Valu(v) if inst.name() == "v_cndmask_b32" => &v.src,
        Fields::Sop { src, .. } if inst.name() == "s_cselect_b32" => src,
        _ => return false,
    };
    let number = |k: usize| matches!(src.get(k), Some(Operand::Const(c)) if of.contains(c));
    number(0) && number(1) && src[0] != src[1]
}

/// The conversions of a boolean with its sign: 0 or -1 picked by a condition, or 0 less a picked 0 or 1.
fn signed_booleans(p: &ir::Program) -> usize {
    const ZERO: u8 = 128;
    const ONE: u8 = 129;
    const LESS_ONE: u8 = 193;
    let insts = || p.blocks.iter().flat_map(|b| &b.insts);
    let made: HashMap<Value, &Inst> = insts().flat_map(|i| i.writes.iter().map(move |w| (w.1, i))).collect();
    let of = |i: &Inst| i.reads.iter().filter(|r| !is_mask(r.0)).filter_map(|r| made.get(&r.1).copied()).collect::<Vec<_>>();
    insts()
        .filter(|i| matches!(i.name(), "v_cvt_f32_i32" | "v_cvt_f16_i16" | "v_cvt_f64_i32"))
        .filter(|i| {
            of(i).iter().any(|from| {
                let taken_off = matches!(from.name(), "v_sub_nc_u32" | "v_subrev_nc_u32" | "s_sub_i32" | "s_sub_u32");
                picks(from, [ZERO, LESS_ONE]) || taken_off && of(from).iter().any(|x| picks(x, [ZERO, ONE]))
            })
        })
        .count()
}

/// EXEC, which every vector instruction reads.
fn is_mask(reg: Reg) -> bool {
    matches!(reg, Reg::S(126 | 127))
}

/// A program of these words: v0 from the two picks, then turned to a float.
#[cfg(test)]
fn build(words: &[u32]) -> ir::Program {
    let code: Vec<u8> = words.iter().chain(&[0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
    ir::build(&code, false, 8).unwrap()
}

#[test]
fn a_picked_zero_or_less_one_turned_to_a_float_is_counted() {
    // v_cndmask_b32 v0, v[1], v[2], vcc; VOP3 with two numbers; v_cvt_f32_i32 v0, v0
    let pick = |a: u32, b: u32| [0xD501_0000, a | b << 9 | 106 << 18];
    let turn = 0x7E00_0000 | 0x05 << 9 | 256;
    let unsigned = 0x7E00_0000 | 0x06 << 9 | 256;
    let less = 0x4C00_0000 | 128; // v_sub_nc_u32 v0, 0, v0
    let count = |words: &[u32]| signed_booleans(&build(words));
    for (a, b) in [(193, 128), (128, 193)] {
        let [x, y] = pick(a, b);
        assert_eq!(count(&[x, y, turn]), 1);
        assert_eq!(count(&[x, y, unsigned]), 0);
    }
    let [x, y] = pick(128, 129);
    assert_eq!((count(&[x, y, turn]), count(&[x, y, less, turn])), (0, 1));
    let [x, y] = pick(193, 129);
    assert_eq!(count(&[x, y, turn]), 0);
}

/// `cargo test --locked --release -p jaxe-shader --test driver_traps -- --ignored --nocapture`
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, a created-shaders.bin"]
fn which_programs_walk_rays_or_turn_signed_booleans() {
    let replace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    let mut texts: BTreeMap<String, String> = BTreeMap::new();
    let mut dirs = vec![replace];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if path.is_dir() {
                dirs.push(path);
            } else if name.ends_with(".hlsl") && name.as_bytes().get(16) == Some(&b'.') {
                texts.entry(name[..16].to_owned()).or_default().push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }
    let data = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = data.strip_prefix(b"VICPSHD1").expect("a created-shaders.bin");
    let (mut seen, mut read, mut rays, mut booleans) = (BTreeSet::new(), 0, Vec::new(), Vec::new());
    while let Some((size, rest)) = records.split_first_chunk::<4>() {
        let (input, tail) = rest.split_at(u32::from_le_bytes(*size) as usize);
        records = tail;
        let hash = blake3::hash(input).to_hex()[..16].to_owned();
        if !seen.insert(hash.clone()) {
            continue;
        }
        let Ok(c) = Container::parse(input) else { continue };
        let Some(part) = c.part(FourCC::DXIL) else { continue };
        for program in native_programs(part.data).unwrap_or_default() {
            let Ok(p) = ir::build(&program.patched_code(), program.wave64, program.vgprs) else { continue };
            read += 1;
            let tests = p.blocks.iter().flat_map(|b| &b.insts).filter(|i| i.name().starts_with("image_bvh")).count();
            if tests > 0 {
                let text = texts.get(&hash).map_or("none", |t| if t.contains("TraceRayInline(") || t.contains("trace_shadow_rays") { "with queries" } else { "without" });
                rays.push(format!("{hash} {:?} node tests {tests}, text {text}", program.stage));
            }
            let n = signed_booleans(&p);
            if n > 0 {
                let text = if texts.contains_key(&hash) { ", has a text" } else { "" };
                booleans.push(format!("{hash} {:?} {n}{text}", program.stage));
            }
        }
    }
    println!("programs {}, read {read}", seen.len());
    println!("walk rays: {}\n{}", rays.len(), rays.join("\n"));
    println!("turn a signed boolean to a float: {}\n{}", booleans.len(), booleans.join("\n"));
    assert!(read > 0);
}
