// Synthetic GFX10 mesh test, attached only to an external copy of emit/mod.rs.
// No user shader files. Both the guest descriptor and decoded IR must agree on width.
use crate::emit::{container, container::SigElement};
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};

fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
    op << 25 | dst << 17 | src1 << 9 | src0
}

fn mbcnt(high: bool, dst: u32, mask: u32, base: u32) -> [u32; 2] {
    [if high { 0xd766_0000 } else { 0xd765_0000 } | dst, base << 9 | mask]
}

fn guest(shape: &str, wide: bool, threads: u32) -> NativeProgram {
    let save = if wide { 0xbe8c_047e } else { 0xbe8c_037e };
    let restore = if wide { 0xbefe_040c } else { 0xbefe_030c };
    let mut code = Vec::new();
    let dynamic = matches!(shape, "dynamic" | "city" | "select" | "odd" | "tight" | "wide");
    code.extend(mbcnt(false, 4, 193, 128)); // v4 = mbcnt_lo(-1, 0)
    if wide && let Ok(width) = std::env::var("JAXE_TEST_WAVE_BFE") {
        let width: u32 = width.parse().unwrap();
        assert!((1..=8).contains(&width));
        code.extend([0x938a_ff03, width << 16 | 24]); // s_bfe_u32 s10, s3, width:24
        code.extend(mbcnt(true, 4, 193, 260)); // v4 = mbcnt_hi(-1, v4)
        code.extend([0xd746_0005, 0x0411_0c0a]); // v_lshl_add_u32 v5, s10, 6, v4
    } else {
        if wide {
            code.extend(mbcnt(true, 4, 193, 260));
        }
        code.extend([
            0x7e0a_0203, // v5 = merged wave info (s3)
            v2(0x16, 5, 5, if wide { 146 } else { 147 }),
            v2(0x1c, 5, 4, 261), // v5 = (wave << log2(width)) | lane
        ]);
    }
    code.push(save);
    if shape == "lds" {
        // Write different index payloads on alternate threads. Read after the guest barrier.
        code.extend([
            v2(0x1b, 7, 5, 129),
            v2(0x1a, 7, 7, 159), // cull bit
            v2(0x1c, 7, 7, 255), 0x0020_0400,
            v2(0x1a, 6, 5, 130), // byte address
            0xd834_0000, 0x0000_0706, // ds_write_b32 v6, v7
        ]);
    }
    if shape == "prior" {
        // A live triangle in an earlier block makes the later cull necessary.
        code.extend([0x7e0e_02ff, 0x0020_0400, 0xf800_0141, 7]);
    }
    code.extend([
        0x7da4_0a80, // v_cmpx_eq_u32 0, v5, a single sender
        match shape { // s_cbranch_execz to join
            "city" | "reverse" => 0xbf88_0006,
            "select" | "prior" => 0xbf88_0005,
            "same" => 0xbf88_0009,
            _ => 0xbf88_0002,
        },
        0xbefc_0308, 0xbf90_0009, // m0 = s8, s_sendmsg GS_ALLOC_REQ
    ]);
    if shape == "city" {
        // An early culled primitive, then a later dynamic one in the common tail.
        code.extend([0x7e0e_02ff, 0x8000_0000, 0xf800_0941, 7]);
    } else if shape == "reverse" {
        // The source has bit 31 set. Bfrev restores the valid triangle (1,2,0).
        code.extend([0x7e0e_70ff, 0x0000_0801u32.reverse_bits(), 0xf800_0941, 7]);
    } else if matches!(shape, "select" | "prior" | "same") {
        if shape == "same" {
            code.extend([0x7e0e_02ff, 0x0020_0400, 0xf800_0141, 7]);
        }
        // Bit-reversing one gives the same cull bit.
        code.extend([0x7e0e_7081, 0xf800_0941, 7]);
    }
    code.extend([
        restore, 0xbf8a_0000, // s_barrier
    ]);
    // v0..3 = (float(flat & 1), float((flat >> 1) & 1), 0, 1)
    code.extend([
        v2(0x1b, 0, 5, 129), 0x7e00_0d00,
        v2(0x16, 1, 5, 129), v2(0x1b, 1, 1, 129), 0x7e02_0d01,
        0x7e04_0280, 0x7e06_02f2,
    ]);
    match shape {
        "select" => {
            // Select a packed root word on lane zero and a cull for the other lanes.
            code.extend([0x7e0e_0209, 0x7d84_0a80, v2(1, 7, 7, 255), 0x8000_0000]);
        }
        _ if dynamic => code.push(0x7e0e_0209), // v7 from second root dword
        "culled" => code.extend([0x7e0e_02ff, 0x8020_0400]),
        "lds" => code.extend([0xd8d8_0000, 0x0700_0006]), // ds_read_b32 v7, v6
        _ => code.extend([0x7e0e_02ff, 0x0020_0400]), // triangle (0,1,2)
    }
    if shape == "leader" {
        code.extend([0x7e1c_0505, 0x7e04_020e, 0x7e04_0d02]); // Z = float(first(flat))
    }
    if shape == "partial" {
        // Restrict EXEC before computing the value observed through Z.
        code.extend([0x7e0c_0208, v2(0x1b, 6, 6, 255), 4095, 0x7da8_0b06]);
    }
    if matches!(shape, "low" | "high" | "biased" | "unrelated" | "twice"
        | "masklo" | "maskhi" | "maskboth" | "partial")
    {
        // The extra calculation feeds Z, never the canonical flat ordinal above.
        let lo_mask = if matches!(shape, "masklo" | "maskboth") { 8 } else { 193 };
        let hi_mask = if matches!(shape, "maskhi" | "maskboth") { 8 } else { 193 };
        if shape != "high" {
            code.extend(mbcnt(false, 2, lo_mask, if shape == "biased" { 135 } else { 128 }));
        }
        if shape != "low" {
            let base = match shape {
                "high" => 128,        // zero
                "unrelated" => 261,   // flat, no use of v2
                _ => 258,             // v2
            };
            code.extend(mbcnt(true, 2, hi_mask, base));
        }
        code.push(0x7e04_0d02);
    }
    if shape != "unmasked" && shape != "partial" {
        code.extend([0x7e0c_0208, v2(0x1b, 6, 6, 255), 4095, 0x7da8_0b06]);
    }
    code.extend([0xf800_00cf, 0x0302_0100]); // exp pos0, v0,v1,v2,v3
    if shape != "unmasked" {
        code.extend([
            restore, 0x7e0c_0208, v2(0x16, 6, 6, 140),
            v2(0x1b, 6, 6, 255), 4095, 0x7da8_0b06,
        ]);
    }
    code.extend([0xf800_0941, 7, 0xbf81_0000]); // exp prim, v7, s_endpgm
    NativeProgram {
        stage: HwStage::Ms,
        wave64: wide,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: if dynamic { 2 } else { 1 },
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ms(MeshIo {
            outputs: vec![],
            clip_cntl: 0,
            threads,
            max_vertices: match shape {
                "odd" => threads - 1,
                "tight" => threads / 2,
                "wide" => threads * 2,
                _ => threads,
            },
            max_primitives: threads,
            topology: 2,
            lds_bytes: if shape == "lds" { threads * 4 } else { 0 },
        }),
        code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

#[test]
fn synthetic_meshes() {
    super::set_host_max_wave(64);
    let out = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
    let position = SigElement {
        name: "SV_Position".into(),
        index: 0,
        kind: 3,
        comp: 9,
        interp: 4,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 15,
        half: false,
    };
    let sig = container::signature(&[position], false);
    let bytes = container::build(&[(b"OSG1", &sig)]);
    let c = crate::dxbc::Container::parse(&bytes).unwrap();
    let common = ["triangle", "dynamic", "odd", "tight", "wide", "city", "select", "culled", "lds", "leader", "unmasked"];
    let extra = ["low", "high", "biased", "unrelated", "twice", "masklo", "maskhi",
        "maskboth", "partial"];
    for width in [64, 32] {
        let wide = width == 64;
        for threads in [128, 64, 32] {
            let shapes = if std::env::var_os("JAXE_TEST_PRIMITIVE_ORDER").is_some() {
                vec!["prior", "same", "reverse", "select"]
            } else {
                common.into_iter().chain(extra.into_iter().filter(|_| wide)).collect()
            };
            for shape in shapes {
                let name = format!("w{width}-{shape}-{threads}");
                eprintln!("checking {name}");
                let native = guest(shape, wide, threads);
                let p = crate::spill::build(&native).unwrap();
                assert_eq!(native.wave64, wide);
                assert_eq!(p.wave64, wide);
                let names: Vec<_> = p.blocks.iter().flat_map(|b| &b.insts).map(|i| i.name()).collect();
                assert!(names.contains(&"v_mbcnt_lo_u32_b32"));
                assert_eq!(names.contains(&"v_mbcnt_hi_u32_b32"), wide);
                assert_eq!(names.contains(&"s_mov_b64"), wide);
                if wide && std::env::var_os("JAXE_TEST_WAVE_BFE").is_some() {
                    assert!(names.windows(4).any(|w| w == ["v_mbcnt_lo_u32_b32", "s_bfe_u32",
                        "v_mbcnt_hi_u32_b32", "v_lshl_add_u32"]));
                }
                if matches!(shape, "prior" | "same" | "reverse" | "select") {
                    assert!(names.contains(&"v_bfrev_b32"));
                }
                let shader = super::translate_built(&c, &native, &p).unwrap();
                std::fs::write(out.join(format!("{name}.dxil")), shader.dxil).unwrap();
            }
        }
    }
}
