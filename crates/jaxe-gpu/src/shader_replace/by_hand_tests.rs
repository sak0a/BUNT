use super::*;
use jaxe_shader::emit::{SLOT_SHIFTS, SLOT_TABLES, StaticSampler, UserData};

#[path = "by_hand_gpu_tests.rs"]
mod gpu;

pub(in crate::shader_replace) const PROBES: &str = "8cb27ccf2d50c606";

/// A compute container around the bitcode `code`, which binds `bindings`: kind, space, register.
pub(in crate::shader_replace) fn container(code: &[u8], bindings: &[[u32; 3]]) -> Vec<u8> {
    let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let size = (24 + code.len()) as u32 / 4;
    let mut dxil = words(&[
        5 << 16 | 0x66,
        size,
        u32::from_le_bytes(*b"DXIL"),
        0x106,
        16,
        code.len() as u32,
    ]);
    dxil.extend(code);
    let mut psv = words(&[24, 0, 0, 0, 0, 0, u32::MAX, bindings.len() as u32]);
    if !bindings.is_empty() {
        psv.extend(words(&[16]));
        psv.extend(
            bindings
                .iter()
                .flat_map(|&[kind, space, at]| words(&[kind, space, at, at])),
        );
    }
    let parts = [(*b"PSV0", psv), (*b"DXIL", dxil)];
    let table = 32 + 4 * parts.len();
    let total = table + parts.iter().map(|p| 8 + p.1.len()).sum::<usize>();
    let mut out = b"DXBC".to_vec();
    out.extend([0; 16]);
    out.extend(words(&[1, total as u32, parts.len() as u32]));
    let mut at = table;
    for (_, data) in &parts {
        out.extend(words(&[at as u32]));
        at += 8 + data.len();
    }
    for (name, data) in &parts {
        out.extend(name);
        out.extend(words(&[data.len() as u32]));
        out.extend(data);
    }
    let digest = jaxe_shader::emit::container_digest(&out);
    out[4..20].copy_from_slice(&digest);
    out
}

/// What the program binds: its user data, the two tables of the layer, a sampler.
const BINDS: [[u32; 3]; 4] = [
    [2, 0, 0],
    [4, 1, SLOT_TABLES as u32],
    [4, 1, SLOT_SHIFTS as u32],
    [1, 0, 0],
];

/// The interface a translation of the program has, by what its file was written against.
pub(in crate::shader_replace) fn translation(dxil: Vec<u8>) -> HostShader {
    let word = |index, slot, root| UserData {
        index,
        slot,
        root,
        dword: 0,
    };
    // Linear, clamped, every level.
    let sampler = [0x0000_0092, 0x00ff_f000, 0x0550_0000, 0];
    HostShader {
        stage: HwStage::Cs,
        dxil,
        user_data: vec![
            word(4, 0, RootType::Table),
            word(5, 1, RootType::Table),
            word(6, 0, RootType::Other(USER_GROUP_BASE)),
        ],
        samplers: vec![sampler],
        static_samplers: vec![StaticSampler::from_words(sampler)],
        root_cbvs: Vec::new(),
        root_srvs: vec![SLOT_TABLES, SLOT_SHIFTS],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        mesh_emu: None,
    }
}

/// The same of the two blurs.
pub(in crate::shader_replace) fn blur_translation(dxil: Vec<u8>) -> HostShader {
    let mut of = translation(dxil);
    of.user_data[2] = UserData {
        index: 6,
        slot: 2,
        root: RootType::Constants,
        dword: 0,
    };
    of.samplers.clear();
    of.static_samplers.clear();
    of
}

/// The same of a program that shades what the probes' rays hit: seven samplers, the fifth one that
/// compares.
pub(in crate::shader_replace) fn hits_translation(hash: &str, dxil: Vec<u8>) -> HostShader {
    let mut of = translation(dxil);
    of.user_data[2].index = if hash == "a53a7977fe762268" { 8 } else { 7 };
    let [clamped, wrapped] = [0x92, 0].map(|sides| [sides, 0x00ff_f000, 0x0550_0000, 0]);
    of.samplers = vec![clamped; 7];
    of.samplers[5..].fill(wrapped);
    of.static_samplers = of
        .samplers
        .iter()
        .map(|&s| StaticSampler::from_words(s))
        .collect();
    // (At most as far, which a sampler of the console says with its picture.)
    of.static_samplers[4].filter |= 0x80;
    of.static_samplers[4].comparison = 4;
    of
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("jaxe-by-hand-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(FOLDER)).unwrap();
    dir
}

#[test]
fn a_shader_written_by_hand_comes_only_when_asked_and_only_the_one_asked() {
    let dir = folder("asked");
    let name = |hash: &str| dir.join(FOLDER).join(format!("{hash}.compute.dxil"));
    let other = "0123456789abcdef";
    let bytes = container(b"BC\xc0\xde", &BINDS);
    std::fs::write(name(PROBES), &bytes).unwrap();
    std::fs::write(name(other), &bytes).unwrap();
    std::fs::write(name("fedcba9876543210"), b"broken").unwrap();
    std::fs::write(dir.join(FOLDER).join("notes.txt"), b"").unwrap();
    let with = |value: Option<&str>| {
        let mut files = Files::new();
        let refused = overlay_as(&parse_fast_compute_mode(value), &dir, &mut files);
        let mut have: Vec<_> = files.keys().map(|k| k.0.clone()).collect();
        have.sort();
        (have, refused)
    };
    for off in [None, Some("0"), Some("")] {
        assert_eq!(with(off), (vec![], 0), "{off:?}");
    }
    assert_eq!(with(Some(PROBES)), (vec![PROBES.to_owned()], 0));
    assert_eq!(
        with(Some("1")),
        (vec![other.to_owned(), PROBES.to_owned()], 1),
        "the broken one is refused"
    );
    // A pack without the folder keeps what it has.
    assert_eq!(
        overlay_as(&FastComputeMode::All, &dir.join("none"), &mut Files::new()),
        0
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Each file only where the title's program hands over its own words and samplers, on a card that
/// has its lanes. In a process of its own, as the heap's layout and the card are the process's.
#[test]
fn each_program_fits_its_own_interface_and_lanes_alone() {
    const CASE: &str = "JAXE_TEST_BY_HAND_FITS";
    const LAMPS: &str = "5cf00dc39042edaf";
    const MIRRORS: &str = "71883e40620a567a";
    const BLURS: [&str; 2] = ["3d002bca51069e01", "f753697c1c03772b"];
    const HITS: [&str; 3] = ["a53a7977fe762268", "5a51983c7d66607b", "2fe078146e7045ff"];
    if std::env::var_os(CASE).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "shader_replace::by_hand::tests::each_program_fits_its_own_interface_and_lanes_alone",
            ])
            .env(CASE, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    jaxe_shader::emit::set_view_heap_limit(999_999);
    jaxe_shader::emit::set_view_title_limit(606_782);
    let probes = translation(Vec::new());
    let mut lamps = translation(Vec::new());
    lamps.user_data.truncate(2);
    lamps.static_samplers = vec![lamps.static_samplers[0]; 4];
    let mut mirrors = translation(Vec::new());
    mirrors.user_data[2].index = 10;
    mirrors.static_samplers.clear();
    let blurs = blur_translation(Vec::new());
    let hits = HITS.map(|hash| hits_translation(hash, Vec::new()));
    for (lanes, both) in [(64, true), (32, false)] {
        jaxe_shader::emit::set_host_max_wave(lanes);
        assert_eq!(fits(PROBES, &probes), both, "it asks for 64 lanes");
        assert_eq!(fits(MIRRORS, &mirrors), both, "it asks for 64 lanes");
        assert!(fits(LAMPS, &lamps), "it asks for 32");
        assert!(
            BLURS.into_iter().all(|hash| fits(hash, &blurs)),
            "any lanes"
        );
        assert!((0..3).all(|n| fits(HITS[n], &hits[n])), "any lanes");
        for (hash, other) in [
            (HITS[0], &hits[1]),
            (HITS[1], &hits[0]),
            (HITS[2], &probes),
            (LAMPS, &probes),
            (PROBES, &lamps),
            (MIRRORS, &probes),
            (BLURS[0], &lamps),
            (BLURS[1], &probes),
            (PROBES, &blurs),
        ] {
            assert!(!fits(hash, other), "{hash}: another's");
        }
        assert!(!fits("0123456789abcdef", &lamps), "no file of ours");
    }
    let mut less = lamps.clone();
    less.static_samplers.pop();
    assert!(!fits(LAMPS, &less), "a sampler less");
    let mut moved = lamps.clone();
    moved.user_data[1].index = 6;
    assert!(!fits(LAMPS, &moved), "a table elsewhere");
    jaxe_shader::emit::set_view_title_limit(511_000);
    assert!(!fits(LAMPS, &lamps), "a smaller heap");
}

/// Less or more than something: dxc makes one question of the two, `fcmp one`, and AMD's driver says yes to
/// it where a value is no number. The title's programs say no there. So no text by hand asks both at once,
/// `Some` and `Apart` of `views.hlsli` are for that.
#[test]
fn no_program_written_by_hand_asks_for_less_or_more_at_once() {
    fn sides(question: &str) -> Option<[String; 2]> {
        let [a, b] = ["<", ">"].map(|sign| question.split_once(sign));
        let (lower, upper) = a.or(b.map(|(upper, lower)| (lower, upper)))?;
        let bare = |side: &str| side.split_whitespace().collect::<String>();
        (!upper.starts_with('=') && !lower.starts_with('=')).then(|| [bare(lower), bare(upper)])
    }
    // Each `or(a, b)` of a line whose two parts are the same comparison the other way round.
    fn both_ways(line: &str) -> bool {
        line.match_indices("or(").any(|(at, _)| {
            let (mut depth, mut from, mut parts) = (0, at + 3, Vec::new());
            for (n, sign) in line[at + 2..].char_indices().map(|(n, sign)| (at + 2 + n, sign)) {
                match sign {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                if depth == 0 || depth == 1 && sign == ',' {
                    parts.push(sides(&line[from..n]));
                    from = n + 1;
                }
                if depth == 0 {
                    break;
                }
            }
            matches!(&parts[..], [Some([a, b]), Some([c, d])] if a == d && b == c)
        })
    }
    assert!(both_ways("x = or(0.0 < k, 0.0 > k) ? 1 : 2;"));
    assert!(both_ways("any(or(light < 0.0, light > 0.0))"));
    assert!(both_ways("and(a, or(f(x, y) < z, z < f(x, y)))"));
    assert!(!both_ways("or(0.0 < t.x, 0.0 < t.y)") && !both_ways("or(a <= b, a >= b)"));
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/by-hand");
    for file in std::fs::read_dir(texts).unwrap() {
        let path = file.unwrap().path();
        for line in std::fs::read_to_string(&path).unwrap().lines() {
            let code = line.split("//").next().unwrap();
            assert!(!both_ways(code), "{}: {code}", path.display());
        }
    }
}

/// The console rounds a half to the nearest, of two as near to the even one. A card's own conversion
/// may cut off, and AMD's does: no text by hand leaves a rounding to it, and what one does in its place
/// gives the nearest half, for every half, every middle between two and one last bit to its sides.
#[test]
fn no_program_written_by_hand_leaves_the_rounding_of_a_half_to_the_card() {
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/by-hand");
    let mut rounding = String::new();
    for file in std::fs::read_dir(texts).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let code: Vec<&str> = text
            .lines()
            .map(|line| line.split("//").next().unwrap())
            .collect();
        for call in code.join("\n").split("f32tof16(").skip(1) {
            let call = call.lines().next().unwrap();
            let made = |of: &str| {
                let by = of.trim_start().split('(').next();
                matches!(by, Some("F16" | "F16Small" | "Half" | "HalfSum"))
            };
            let all = match call.strip_prefix("float4(") {
                Some(four) => four.split(", ").all(made),
                None => made(call),
            };
            assert!(all, "{}: f32tof16({call}", path.display());
        }
        if path.ends_with("71883e40620a567a.compute.hlsl") {
            rounding = code.join("\n");
        }
    }
    // The two of the text, as they stand there and here.
    for line in [
        "return asfloat((bits + 0xfff + ((bits >> 13) & 1)) & 0xffffe000);",
        "return x < asfloat(0x38800000) ? round(x * 16777216.0) * asfloat(0x33800000) : F16(x);",
        "F16Small(r1 * r2);",
        "F16Small(saturate(",
        "F16Small(Odd(c1 * F16(1.0 - conf), conf))",
    ] {
        assert!(rounding.contains(line), "{line}");
    }
    let f16 = |x: f32| {
        let bits = x.to_bits();
        f32::from_bits((bits + 0xfff + (bits >> 13 & 1)) & 0xffff_e000)
    };
    let least = f32::from_bits(0x3880_0000);
    let f16_small = |x: f32| {
        if x < least {
            (x * 16_777_216.0).round_ties_even() * f32::from_bits(0x3380_0000)
        } else {
            f16(x)
        }
    };
    let nearest = |x: f32| {
        let power = ((x.to_bits() >> 23) as i32 - 127).max(-14);
        let step = 2f64.powi(power - 10);
        ((f64::from(x) / step).round_ties_even() * step) as f32
    };
    let value = |half: u32| {
        let (power, digits) = ((half >> 10) as i32, f64::from(half & 0x3ff));
        match power {
            0 => digits * 2f64.powi(-24),
            _ => (1024.0 + digits) * 2f64.powi(power - 25),
        }
    };
    let mut cut = 0;
    for half in 0..0x7bff {
        let (one, next) = (value(half), value(half + 1));
        let middle = ((one + next) / 2.0) as f32;
        let below = f32::from_bits(middle.to_bits() - 1);
        let above = f32::from_bits(middle.to_bits() + 1);
        for x in [one as f32, below, middle, above] {
            assert_eq!(f16_small(x), nearest(x), "{x:e}");
            assert!(x != 0.0 && x < least || f16(x) == nearest(x), "{x:e}");
            cut += u32::from(nearest(x) != one as f32);
        }
        assert_eq!(
            [nearest(below), nearest(above)],
            [one as f32, next as f32],
            "{half:#x}"
        );
    }
    // (So many a card that cuts off gets wrong.)
    assert_eq!(cut, 0x7bff + 0x7bff / 2);
}

/// `Half` and `HalfSum` of `by-hand/halves.hlsli`, for every half, every middle between two and one last
/// bit to its sides, of both signs, and for what no half holds.
#[test]
fn both_ways_to_a_half_give_the_nearest_of_any_sign() {
    let text =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/by-hand/halves.hlsli");
    let text = std::fs::read_to_string(text).unwrap();
    // As they stand there and here.
    for line in [
        "float near = asfloat((bits + 0xfff + ((bits >> 13) & 1)) & 0xffffe000);",
        "near = abs(x) < asfloat(0x38800000) ? round(x * 16777216.0) * asfloat(0x33800000) : near;",
        "return abs(x) >= 65520.0 ? asfloat((bits & 0x80000000) | 0x7f800000) : near;",
        "float large = asfloat(max(asuint(x) & 0x7f800000, 0x38800000) + 0x06c00000);",
        "float sum = x + large;",
        "return sum - large;",
    ] {
        assert!(text.contains(line), "{line}");
    }
    let half = |x: f32| {
        let bits = x.to_bits();
        let near = f32::from_bits((bits.wrapping_add(0xfff + (bits >> 13 & 1))) & 0xffff_e000);
        let near = if x.abs() < f32::from_bits(0x3880_0000) {
            (x * 16_777_216.0).round_ties_even() * f32::from_bits(0x3380_0000)
        } else {
            near
        };
        if x.abs() >= 65_520.0 {
            f32::from_bits(bits & 0x8000_0000 | 0x7f80_0000)
        } else {
            near
        }
    };
    let half_sum = |x: f32| {
        let large = (x.to_bits() & 0x7f80_0000)
            .max(0x3880_0000)
            .wrapping_add(0x06c0_0000);
        let sum = x + f32::from_bits(large);
        sum - f32::from_bits(large)
    };
    use gpu::scene::blurs::rounded;
    let value = |half: u32| {
        let (power, digits) = ((half >> 10) as i32, f64::from(half & 0x3ff));
        match power {
            0 => digits * 2f64.powi(-24),
            _ => (1024.0 + digits) * 2f64.powi(power - 25),
        }
    };
    for at in 0..=0x7bffu32 {
        let (one, next) = (
            value(at),
            if at == 0x7bff {
                65_536.0
            } else {
                value(at + 1)
            },
        );
        let middle = ((one + next) / 2.0) as f32;
        let (below, above) = (middle.to_bits() - 1, middle.to_bits() + 1);
        let [below, above] = [below, above].map(f32::from_bits);
        // (Of two as near the even one.)
        let even = if at % 2 == 0 { one } else { next };
        for (x, near) in [
            (one as f32, one),
            (below, one),
            (middle, even),
            (above, next),
        ] {
            let near = if near == 65_536.0 {
                f32::INFINITY
            } else {
                near as f32
            };
            for (x, near) in [(x, near), (-x, -near)] {
                assert_eq!(half(x), near, "{x:e}");
                assert_eq!(
                    rounded(f64::from(x)),
                    near,
                    "{x:e}, as the scenes have it"
                );
                if x.abs() < 65_520.0 {
                    assert_eq!(half_sum(x), near, "{x:e}");
                }
            }
        }
    }
    for x in [65_520.0, 1.0e9, 1.0e38, f32::INFINITY] {
        assert_eq!((half(x), half(-x)), (f32::INFINITY, f32::NEG_INFINITY));
    }
    assert_eq!(half_sum(f32::INFINITY), f32::INFINITY);
    assert_eq!(half_sum(f32::NEG_INFINITY), f32::NEG_INFINITY);
    assert!(half(f32::NAN).is_nan() && half_sum(f32::NAN).is_nan());
}

/// What the blurs' scenes take for a product and a sum of halves rounded once, against whole numbers in steps
/// of 2^-48, which hold both exactly. Most sums are made to lie on a middle between two halves, or a hair beside
/// it, where rounding them as a float first goes wrong.
#[test]
fn a_product_and_a_sum_of_halves_are_rounded_once() {
    use gpu::scene::{Dice, blurs};
    // In steps of 2^-24.
    let steps = |half: u32| match half >> 10 & 31 {
        0 => i128::from(half & 0x3ff),
        power => i128::from(1024 + (half & 0x3ff)) << (power - 1),
    };
    let float = |half: u32| (steps(half) as f64 / 2f64.powi(24)) as f32;
    let mut dice = Dice::new(1);
    let (mut middles, mut twice) = (0, 0);
    for _ in 0..400_000 {
        let mut half = |from: u32, to: u32| (from + dice.next() % (to - from)) << 10 | dice.next() & 0x3ff;
        let (a, mut b) = (half(5, 15), half(0, 29));
        let mut c = half(0, 20);
        // (Few digits: the product then lies on a middle often, and next to nothing beside it is lost to a float.)
        if dice.next() % 2 == 0 {
            b = b & !0x3ff | 0x200;
        }
        if dice.next() % 4 == 0 {
            c = dice.next() % 64;
        }
        let exact = steps(a) * steps(b) + (steps(c) << 24);
        // The half below and above, by steps of 2^-24 and more.
        let digits = 128 - exact.leading_zeros() as i32;
        let grid = (digits - 11).max(24);
        let (below, rest) = (exact >> grid, exact & ((1 << grid) - 1));
        let middle = 1i128 << (grid - 1);
        let near = below + i128::from(rest > middle || rest == middle && below & 1 == 1);
        let near = (near as f64 * 2f64.powi(grid - 48)) as f32;
        let [x, y, z] = [a, b, c].map(float);
        assert_eq!(blurs::fused(x, y, z), near, "{a:x} * {b:x} + {c:x}");
        assert_eq!(blurs::fused(-x, y, -z), -near, "-({a:x} * {b:x} + {c:x})");
        middles += u32::from(rest == middle);
        twice += u32::from(rounded_as_float(x.mul_add(y, z)) != near);
    }
    assert!(middles > 5_000 && twice > 1_000, "{middles} {twice}");

    fn rounded_as_float(x: f32) -> f32 {
        blurs::rounded(f64::from(x))
    }
}

/// Through the switch, the folder and [`apply`], as a start of the engine takes it. In a process of
/// its own for each case, as the folder and the switch are read once.
#[test]
fn the_switch_reaches_the_program_and_its_neighbour_keeps_its_translation() {
    const CASE: &str = "JAXE_TEST_BY_HAND_CASE";
    let translated = b"the translation".to_vec();
    if let Ok(case) = std::env::var(CASE) {
        let amd = case.contains("radeon");
        jaxe_shader::emit::set_host_amd(amd);
        jaxe_shader::emit::set_host_max_wave(if case.contains("32 lanes") { 32 } else { 64 });
        on_rx9000::set(0x1002, if case.contains("RX 9000") { 0x7550 } else { 0x744c }, false);
        jaxe_shader::emit::set_view_heap_limit(999_999);
        jaxe_shader::emit::set_view_title_limit(if case.contains("small") {
            511_000
        } else {
            606_782
        });
        open().unwrap();
        let mut host = translation(translated.clone());
        if case.contains("moved") {
            host.user_data[2].index = 7;
        }
        let path = apply(PROBES, "compute", &mut host);
        let built = std::fs::read(
            Path::new(&std::env::var_os("JAXE_SHADER_REPLACE").unwrap())
                .join(FOLDER)
                .join(format!("{PROBES}.compute.dxil")),
        )
        .unwrap();
        if case.starts_with("on") {
            assert!(path.is_some_and(made), "{case}");
            // As built, but on a Radeon without the marks.
            let expected = if amd {
                precise::without_marks(&built).unwrap().0
            } else {
                built
            };
            assert_eq!(host.dxil, expected, "{case}");
        } else {
            assert!(path.is_none(), "{case}");
            assert_eq!(host.dxil, translated, "{case}");
        }
        let mut neighbour = translation(translated.clone());
        assert!(apply("8cb27ccf2d50c607", "compute", &mut neighbour).is_none());
        assert_eq!(neighbour.dxil, translated);
        return;
    }
    let dir = folder("switch");
    let strict = precise::tests::marked();
    std::fs::write(
        dir.join(FOLDER).join(format!("{PROBES}.compute.dxil")),
        container(&strict, &BINDS),
    )
    .unwrap();
    // (A pack needs a shader of its own to be one.)
    std::fs::write(
        dir.join("0123456789abcdef.compute.dxil"),
        container(&strict, &BINDS),
    )
    .unwrap();
    for (case, switch) in [
        ("on", Some("1")),
        ("on, radeon", Some(PROBES)),
        ("on, radeon, RX 9000, no word", None),
        ("off, radeon, RX 9000", Some("0")),
        ("off, radeon, RX 9000, moved, no word", None),
        ("off, radeon, no word", None),
        ("off", None),
        ("off, radeon, other", Some("0123456789abcdef")),
        ("off, user data moved", Some("1")),
        ("off, small heap", Some("1")),
        ("off, 32 lanes", Some("1")),
    ] {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "shader_replace::by_hand::tests::the_switch_reaches_the_program_and_its_neighbour_keeps_its_translation"])
            .env(CASE, case)
            .env("JAXE_SHADER_REPLACE", &dir)
            .env_remove("JAXE_BY_HAND_SHADERS")
            .env_remove("JAXE_FAST_COMPUTE_SHADERS");
        if let Some(value) = switch {
            child.env("JAXE_BY_HAND_SHADERS", value);
        }
        let run = child.output().unwrap();
        assert!(
            run.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{case}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}
