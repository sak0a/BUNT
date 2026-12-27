// Synthetic GFX10 inputs. This test is attached to a scratch copy of emit/mod.rs.
use crate::emit::{container, container::SigElement};
use crate::native::{
    HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo, Usage, VsOutput,
};
use crate::{io, ir, resource, structure};

fn compile(name: &str, words: &[u32], lanes: u32, pmax: u32, lds_bytes: u32) -> Vec<u8> {
    let native = NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: if matches!(
                name,
                "other_word" | "spaced_word" | "other_dynamic" | "local_dynamic" | "spaced_dynamic"
            ) {
                2
            } else {
                1
            },
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ms(MeshIo {
            outputs: if name == "row_alias" {
                vec![VsOutput {
                    usage: Usage::Generic,
                    row: 0,
                    param: 0,
                    fp16: false,
                    pack2: false,
                }]
            } else {
                vec![]
            },
            clip_cntl: 0,
            threads: lanes,
            max_vertices: lanes,
            max_primitives: pmax,
            topology: 2,
            lds_bytes,
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let stage_io = io::raise(&p, &native).unwrap();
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
    let shader = super::emit(&c, &native, &p, &st, &stage_io, &res).unwrap();
    shader.dxil
}

fn emit(name: &str, threads: u32, lds: u32) {
    fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }
    let masked = !matches!(
        name,
        "main"
            | "duplicate"
            | "request_export"
            | "uniform"
            | "missing"
            | "two_barriers"
            | "existing"
            | "full"
    );
    let mut words = vec![
        0xd765_0004,
        0x0001_00c1,              // v_mbcnt_lo_u32_b32 v4, -1, 0
        0x7e0a_0203,              // v_mov_b32 v5, s3
        v2(0x16, 5, 5, 128 + 19), // wave index << 5
        v2(0x1c, 5, 4, 256 + 5),  // v5 = flat thread id
        0xbe8c_037e,              // s_mov_b32 s12, exec_lo
    ];
    if lds != 0 {
        // Declared shared memory must actually be used for a valid PSV.
        words.extend([
            v2(0x1a, 6, 5, 128 + 2), // flat * 4
            0xd834_0000,
            0x0000_0506, // ds_write_b32 v6, v5
        ]);
    }
    let request = [0xbefc_0308, 0xbf90_0009]; // m0 = s8, s_sendmsg GS_ALLOC_REQ
    let mut body = request.to_vec();
    if matches!(name, "duplicate" | "repeat") {
        // Negative shape. One request block can contain two instructions.
        body.push(0xbf90_0009);
    } else if matches!(name, "request_export" | "early") {
        body.extend([0x7e0e_02ff, 0x8000_0000, 0xf800_0941, 7]); // exp prim, culled
    }
    if name == "uniform" {
        // The request dominates the only barrier. No separate join site.
        words.extend(request);
    } else {
        words.push(0x7da4_0a80); // v_cmpx_eq_u32 0, v5
        words.push(0xbf88_0000 | body.len() as u32); // s_cbranch_execz to join
        words.extend(body);
        words.push(0xbefe_030c); // s_mov_b32 exec_lo, s12
    }
    if name != "missing" {
        words.push(0xbf8a_0000); // s_barrier
    }
    if name == "two_barriers" {
        words.push(0xbf8a_0000); // Keep this second, independent guest barrier.
    }
    words.extend([
        0x7e00_0280, // v_mov_b32 v0, 0
        0x7e06_02f2, // v_mov_b32 v3, 1.0
        0x7e0e_02ff,
        0x0020_0400, // v_mov_b32 v7, [0,1,2]
    ]);
    if matches!(
        name,
        "triangle" | "wave" | "row_alias" | "zero_triangle" | "zero_reverse"
    ) {
        // Vertex i = (i&1, (i>>1)&1, 0, 1). The first three span a triangle.
        words.extend([
            v2(0x1b, 0, 5, 129),
            0x7e00_0d00,
            v2(0x16, 1, 5, 129),
            v2(0x1b, 1, 1, 129),
            0x7e02_0d01,
            0x7e04_0280,
        ]);
    }
    if name == "wave" {
        // Reuse v4 (formerly lane) for a second OR. The W component
        // catches a mistaken rewrite of this unrelated OR for even lanes.
        words.extend([
            v2(0x1c, 4, 5, 129), // v4 = flat | 1
            v2(0x16, 2, 4, 133), // v2 = (flat | 1) >> 5
            0x7e04_0d02,         // v_cvt_f32_u32 v2, v2
            v2(0x1b, 3, 4, 129), // v3 = (flat | 1) & 1
            0x7e06_0d03,         // v_cvt_f32_u32 v3, v3
        ]);
    }
    if name == "readfirst" {
        words.extend([
            0x7e1a_0505, // v_readfirstlane_b32 s13, v5, first flat index of each guest Wave32
            0x7e04_020d, // v_mov_b32 v2, s13
            0x7e04_0d02, // v_cvt_f32_u32 v2, v2
        ]);
    }
    if masked {
        words.extend([
            0x7e0c_0208, // v_mov_b32 v6, s8
            v2(0x1b, 6, 6, 255),
            4095,
            0x7da8_0b06, // v_cmpx_gt_u32 v6, v5, vertex count > lane
        ]);
    }
    words.extend([
        0xf800_00cf,
        if name == "readfirst" {
            0x0302_0000
        } else if matches!(
            name,
            "triangle" | "wave" | "row_alias" | "zero_triangle" | "zero_reverse"
        ) {
            0x0302_0100
        } else {
            0x0300_0000
        },
    ]); // exp pos0, v0,v0,v0,v3
    if masked {
        words.extend([
            0xbefe_030c, // s_mov_b32 exec_lo, s12
            0x7e0c_0208, // v_mov_b32 v6, s8
            v2(0x16, 6, 6, 128 + 12),
            v2(0x1b, 6, 6, 255),
            4095,
            0x7da8_0b06, // v_cmpx_gt_u32 v6, v5, primitive count > lane
        ]);
    }
    words.extend([0xf800_0941, 7, 0xbf81_0000]); // exp prim, v7 then s_endpgm
    let pmax = if matches!(name, "wide" | "zero_wide") {
        threads * 2
    } else {
        threads
    };
    let mutate = |words: &mut Vec<u32>, old, new| {
        let i = words.iter().position(|&w| w == old).unwrap();
        words[i] = new;
    };
    if name.starts_with("zero_") {
        // Keep the vertex coordinates computed from the real thread ID.
        // Set the predicate operand to zero only after those definitions.
        let at = words.iter().position(|&w| w == 0x7e0c_0208).unwrap();
        words.insert(at, 0x7e0a_0280);
    }
    match name {
        "zero_reverse" => mutate(&mut words, 0x0020_0400, 0x0010_0800),
        "zero_far" => mutate(&mut words, 0x0020_0400, 0x1000_0400),
        "zero_culled" => mutate(&mut words, 0x0020_0400, 0x8020_0400),
        "zero_dynamic" => {
            let at = words.iter().position(|&w| w == 0x7e0e_02ff).unwrap();
            words.splice(at..at + 2, [0x7e0e_0208]);
        }
        "zero_earlier" => {
            // A second primitive site can observe the effect of skipping a write.
            let at = words.iter().position(|&w| w == 0x7e0c_0208).unwrap();
            words.splice(at..at, [0xf800_0141, 7]);
        }
        "row_alias" => {
            // The parameter targets position row 0 on the complementary
            // lanes. Do not infer position coverage from pos0 alone.
            let i = words.iter().rposition(|&w| w == 0xbefe_030c).unwrap() + 1;
            words.splice(i..i, [0x7dac_0d05, 0xf800_020f, 0x0302_0100, 0xbefe_030c]);
        }
        "local_far" | "local_gap" | "local_wrap" => {
            mutate(&mut words, 0x7da8_0b06, 0x7da8_0906);
            let indices = if name == "local_wrap" {
                0x0200_0400
            } else if name == "local_far" {
                0x0400_8000
            } else {
                0x0210_8000
            };
            mutate(&mut words, 0x0020_0400, indices);
        }
        "spaced_word" | "spaced_shift" | "spaced_far" => {
            mutate(&mut words, v2(0x16, 5, 5, 147), v2(0x16, 5, 5, 146));
            match name {
                "spaced_word" => mutate(&mut words, 0x7e0c_0208, 0x7e0c_0209),
                "spaced_shift" => mutate(&mut words, v2(0x16, 6, 6, 140), v2(0x16, 6, 6, 139)),
                _ => mutate(&mut words, 0x0020_0400, 0x0400_8000),
            }
        }
        "wave_shift" => mutate(&mut words, v2(0x16, 5, 5, 147), v2(0x16, 5, 5, 146)),
        "branch_nz" => mutate(&mut words, 0xbf88_0002, 0xbf89_0002),
        "no_writer" => mutate(&mut words, 0x7da4_0a80, 0x7da4_0ac1),
        "multi_writer" => mutate(&mut words, 0x7da4_0a80, 0x7da4_0880),
        "missing_position" => mutate(&mut words, 0xf800_00cf, 0xf800_00c7),
        "other_word" => mutate(&mut words, 0x7e0c_0208, 0x7e0c_0209),
        "v_hole" => mutate(&mut words, 4095, 255),
        "p_hole" => {
            let at = words.iter().rposition(|&w| w == 4095).unwrap();
            words[at] = 63;
        }
        "bad_shift" => mutate(&mut words, v2(0x16, 6, 6, 140), v2(0x16, 6, 6, 139)),
        "wrong_lane" => mutate(&mut words, 0x7da8_0b06, 0x7da8_0906),
        "alias" => mutate(&mut words, 0x7e00_0280, 0x7e0a_0280),
        "culled" => mutate(&mut words, 0x0020_0400, 0x8020_0400),
        "dynamic" | "other_dynamic" | "local_dynamic" | "spaced_dynamic" => {
            if name == "local_dynamic" {
                mutate(&mut words, 0x7da8_0b06, 0x7da8_0906);
            }
            if name == "spaced_dynamic" {
                mutate(&mut words, v2(0x16, 5, 5, 147), v2(0x16, 5, 5, 146));
            }
            if name != "dynamic" {
                mutate(&mut words, 0x7e0c_0208, 0x7e0c_0209);
            }
            let at = words.iter().position(|&w| w == 0x7e0e_02ff).unwrap();
            words.splice(at..at + 2, [0x7e0e_0208]);
        }
        _ => {}
    }
    let bytes = compile(name, &words, threads, pmax, lds);
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_DIR").unwrap());
    std::fs::write(out.join(format!("{name}-{threads}.dxil")), bytes).unwrap();
}

#[test]
fn exact_cases() {
    for threads in [32, 64, 128] {
        emit("main", threads, 0);
        emit("duplicate", threads, 0);
        emit("masked", threads, 0);
        emit("missing", threads, 0);
        emit("existing", threads, 1024);
        emit("full", threads, 28 * 1024);
        emit("uniform", threads, 0);
        emit("two_barriers", threads, 1024);
        emit("request_export", threads, 0);
        emit("shared", threads, 1024);
        for case in [
            "triangle",
            "wave",
            "wave_shift",
            "branch_nz",
            "wide",
            "repeat",
            "early",
            "no_writer",
            "multi_writer",
            "other_word",
            "v_hole",
            "p_hole",
            "bad_shift",
            "wrong_lane",
            "alias",
            "culled",
            "dynamic",
            "missing_position",
        ] {
            eprintln!("checking {case} {threads}");
            emit(case, threads, 0);
        }
    }
}

// Use the same parsed guest and entry path as the mesh fixture. A compute
// shader with a console lane instruction still requires its declared width.
fn compute(wave64: bool) -> Vec<u8> {
    let words = [0xd765_0004_u32, 0x0001_00c1, 0xbf81_0000]; // mbcnt_lo, endpgm
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64,
        vgprs: 8,
        layout: vec![],
        used: vec![],
        io: StageIo::Cs(crate::native::ComputeIo {
            rsrc2: 0,
            threads: [128, 1, 1],
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.code, wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let stage_io = io::raise(&p, &native).unwrap();
    let sig = container::signature(&[], false);
    let bytes = container::build(&[(b"OSG1", &sig)]);
    let c = crate::dxbc::Container::parse(&bytes).unwrap();
    let (shader, width) = super::emit_program(&c, &native, &p, &st, &stage_io, &res).unwrap();
    assert_eq!(width, Some(if wave64 { 64 } else { 32 }));
    shader.dxil
}

#[test]
fn wave_controls() {
    super::set_host_max_wave(64);
    let out = std::path::PathBuf::from(std::env::var_os("EXACT_DIR").unwrap());
    for threads in [32, 64, 128] {
        emit("readfirst", threads, 0);
        emit("row_alias", threads, 0);
        for case in [
            "local_far",
            "local_gap",
            "local_wrap",
            "local_dynamic",
            "spaced_dynamic",
            "spaced_word",
            "spaced_shift",
            "spaced_far",
            "other_dynamic",
            "zero_triangle",
            "zero_reverse",
            "zero_far",
            "zero_culled",
            "zero_dynamic",
            "zero_earlier",
            "zero_wide",
        ] {
            emit(case, threads, 0);
        }
    }
    for (wave64, file) in [(false, "compute-32.dxil"), (true, "compute-64.dxil")] {
        std::fs::write(out.join(file), compute(wave64)).unwrap();
    }
}
