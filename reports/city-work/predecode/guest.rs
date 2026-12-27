// Synthetic GFX10 mesh test, attached only to an external copy of emit/mod.rs.
// No user shader files. Both the guest descriptor and decoded IR must agree on width.
use crate::emit::{container, container::SigElement};
use crate::native::{
    HwStage, MeshIo, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};

fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
    op << 25 | dst << 17 | src1 << 9 | src0
}

fn mbcnt(high: bool, dst: u32, mask: u32, base: u32) -> [u32; 2] {
    [
        if high { 0xd766_0000 } else { 0xd765_0000 } | dst,
        base << 9 | mask,
    ]
}

fn guest(shape: &str, wide: bool, threads: u32) -> NativeProgram {
    let save = if wide { 0xbe8c_047e } else { 0xbe8c_037e };
    let restore = if wide { 0xbefe_040c } else { 0xbefe_030c };
    let mut code = Vec::new();
    code.push(0x7e28_0505); // v_readfirstlane_b32 s20, v5, native group id * group stride
    let chain = shape != "group";
    let heap = chain || matches!(shape, "packed" | "thread" | "mixed" | "masked" | "guarded");
    if chain {
        code.extend([0xbe8d_0380, 0xf408_0606, 0xfa00_0000]); // s_load_dwordx4 s[24:27],s[12:13],0
    }
    if heap {
        code.extend([
            0x870e_ff09,
            if shape == "badslot" { 0x1ff } else { 0x3ff },
            0x8f0e_850e,
            0x800a_0e0a,
        ]); // s10 += (s9 & 1023) << 5
        code.extend([
            if shape == "badshift" {
                0x9015_8509
            } else if shape == "badroot" {
                0x9015_8608
            } else {
                0x9015_8609
            },
            0x8715_ff15,
            if shape == "badbase" {
                0xffff0
            } else {
                0x1ffff0
            },
        ]); // s21 = (s9 >> 6) & 0x1ffff0
        code.push(0x9014_8714); // s20 = (group*128) >> 7
        code.extend([0x8714_ff14, 0x1ffffff]); // s20 &= 0x1ffffff
        code.push(0x8014_1514); // s20 += s21
    }
    code.push(0xbe8b_0380); // s11 = 0
    code.extend([0xf408_0405, 0xfa00_0000]); // s_load_dwordx4 s[16:19], s[10:11], 0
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
    code.extend([
        0x7da4_0a80,
        0xbf88_0002, // compare and branch around single-sender request
        0xbefc_0308,
        0xbf90_0009, // m0 = s8, s_sendmsg GS_ALLOC_REQ
        restore,
        0xbf8a_0000, // s_barrier
    ]);
    // v0..3 = (float(flat & 1), float((flat >> 1) & 1), 0, 1)
    code.extend([
        v2(0x1b, 0, 5, 129),
        0x7e00_0d00,
        v2(0x16, 1, 5, 129),
        v2(0x1b, 1, 1, 129),
        0x7e02_0d01,
        0x7e04_0280,
        0x7e06_02f2,
    ]);
    code.extend([0x7e0e_02ff, 0x0020_0400]); // triangle (0,1,2)
    code.push(if shape == "lane" {
        0x7e0c_0305
    } else {
        0x7e0c_0214
    }); // v6 = flat or group*stride
    if matches!(shape, "thread" | "mixed") {
        if shape == "thread" {
            code.push(v2(0x25, 6, 5, 20));
        }
        // mix in thread ID
        else {
            code.push(v2(0x25, 6, 5, 21));
        }
    }
    if matches!(shape, "partial" | "masked") {
        code.extend([0x7e04_0280, 0x7da4_0a80]); // v2=0, EXEC = flat==0
    }
    if shape != "chain" && shape != "group" {
        // Leave the SRV untouched when a root word says to skip it.
        code.extend([0xbe8e_0380, 0x8716_8109, 0xbf84_0005]); // s14 = 0, s22 = s9 & 1, s_cbranch_scc0
    }
    let op = if shape == "raw" {
        0xe030_2000
    } else {
        0xe000_2000
    }; // format_x or raw dword, idxen
    code.extend([op, 0x8004_0206]); // v2 from [s16:19] at v6
    if matches!(shape, "partial" | "masked") {
        code.push(restore);
    }
    if shape == "guarded" {
        code.push(0x7da4_0a80); // EXEC = flat==0 before the broadcast
    }
    code.push(0x7e1c_0502); // s14 = first(v2)
    if shape != "chain" && shape != "group" {
        code.extend([0x870e_ff0e, 65535]); // s14 &= 65535 (phi on the following join)
    } else {
        code.extend([0x7e04_020e, 0x7e04_0d02]); // Z = float(uint(first(v2)))
    }
    if shape == "guarded" {
        code.push(restore);
    }
    if chain {
        code.extend([
            0x7e0c_020e,
            v2(0x1b, 6, 6, 255),
            65535,
            v2(0x1a, 6, 6, 132),
            v2(0x25, 6, 6, 140),
        ]);
        code.extend([0xe030_1000, 0x8006_0206, 0x7e04_0d02]); // raw load at (low16 << 4) + 12
    }
    if shape != "partial" {
        code.extend([0x7e0c_0208, v2(0x1b, 6, 6, 255), 4095, 0x7da8_0b06]);
    }
    code.extend([0xf800_00cf, 0x0302_0100]); // exp pos0, v0,v1,v2,v3
    {
        code.extend([
            restore,
            0x7e0c_0208,
            v2(0x16, 6, 6, 140),
            v2(0x1b, 6, 6, 255),
            4095,
            0x7da8_0b06,
        ]);
    }
    code.extend([0xf800_0941, 7, 0xbf81_0000]); // exp prim, v7, s_endpgm
    NativeProgram {
        stage: HwStage::Ms,
        wave64: wide,
        vgprs: 8,
        layout: vec![
            RootParam {
                root: RootType::Constants,
                table_offset_dwords: 0,
                sgprs: 2,
                base_register: 0,
                user_data: 0,
                slot: 0,
            },
            RootParam {
                root: if heap {
                    RootType::ResourceHeap
                } else {
                    RootType::Table
                },
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 2,
                slot: 1,
            },
            RootParam {
                root: RootType::Table,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 4,
                slot: 2,
            },
        ],
        used: if chain {
            vec![UsedResource {
                kind: ResourceType::Srv,
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 4,
                dwords: 4,
                user_data: 4,
                slot: 2,
            }]
        } else if heap {
            Vec::new()
        } else {
            vec![UsedResource {
                kind: if shape == "uav" {
                    ResourceType::Uav
                } else {
                    ResourceType::Srv
                },
                root: RootType::Table,
                table_offset_dwords: 0,
                lower_bound: 0,
                stride: 4,
                dwords: 4,
                user_data: 2,
                slot: 1,
            }]
        },
        io: StageIo::Ms(MeshIo {
            outputs: vec![],
            clip_cntl: 0,
            threads,
            max_vertices: threads,
            max_primitives: threads,
            topology: 2,
            lds_bytes: 0,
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
    for width in [64, 32] {
        let wide = width == 64;
        for threads in [128] {
            let shapes = [
                "branch",
                "chain",
                "badslot",
                "badshift",
                "badbase",
                "badroot",
                "group",
                "badlayout",
            ];
            for shape in shapes {
                let name = format!("w{width}-{shape}-{threads}");
                eprintln!("checking {name}");
                let mut native = guest(shape, wide, threads);
                let first: u8 = std::env::var("JAXE_TEST_SLOT").unwrap().parse().unwrap();
                if first != 0 {
                    native.layout.push(RootParam {
                        root: RootType::Constants,
                        table_offset_dwords: 0,
                        sgprs: if shape == "badlayout" { 1 } else { 2 },
                        base_register: 0,
                        user_data: first,
                        slot: 3,
                    });
                }
                let p = crate::spill::build(&native).unwrap();
                assert_eq!(native.wave64, wide);
                assert_eq!(p.wave64, wide);
                let names: Vec<_> = p
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .map(|i| i.name())
                    .collect();
                assert!(names.contains(&"v_mbcnt_lo_u32_b32"));
                assert_eq!(names.contains(&"v_mbcnt_hi_u32_b32"), wide);
                assert_eq!(names.contains(&"s_mov_b64"), wide);
                if wide && std::env::var_os("JAXE_TEST_WAVE_BFE").is_some() {
                    assert!(names.windows(4).any(|w| w
                        == [
                            "v_mbcnt_lo_u32_b32",
                            "s_bfe_u32",
                            "v_mbcnt_hi_u32_b32",
                            "v_lshl_add_u32"
                        ]));
                }
                let shader = super::translate_built(&c, &native, &p).unwrap();
                let reserved = first != 0
                    && wide
                    && shape != "badlayout"
                    && shape != "group"
                    && std::env::var_os("JAXE_MESH_COUNTS").is_none();
                let extra: Vec<_> = shader.user_data.iter().filter(|u| u.slot == 3).collect();
                assert_eq!(extra.len(), if reserved { 2 } else { 0 }, "{name}");
                for (i, u) in extra.iter().enumerate() {
                    assert_eq!(
                        (u.index, u.dword, u.root),
                        (u32::from(first) + i as u32, i as u32, RootType::Constants)
                    );
                }
                std::fs::write(out.join(format!("{name}.dxil")), shader.dxil).unwrap();
            }
        }
    }
}
