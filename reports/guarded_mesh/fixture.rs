// Synthetic GFX10 inputs. This test is attached to a scratch copy of emit/mod.rs.
use crate::emit::{container, container::SigElement};
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};

fn compile(name: &str, words: &[u32], lanes: u32, pmax: u32, lds_bytes: u32) -> Vec<u8> {
    let native = NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: if matches!(name, "other_word" | "spaced_word") {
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
            outputs: vec![],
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
    if matches!(name, "triangle" | "wave") {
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
    // Put both reads in the converged setup. The first leader reaches Y
    // through v1, independently of the second leader's Z channel.
    let pair = matches!(
        name,
        "pair_flat"
            | "pair_shift"
            | "pair_reuse"
            | "pair_mixed"
            | "pair_unused"
            | "pair_unproved"
            | "pair_exchange"
            | "two_exchange"
    );
    if pair {
        if name == "two_exchange" {
            // Unknown first producer: (flat | 3) >> 1. Both broadcasts are live.
            words.extend([
                v2(0x1c, 1, 5, 131),
                v2(0x16, 1, 1, 129),
                0x7e1c_0501, // readfirstlane s14, v1
                0x7e02_020e, // v_mov_b32 v1, s14
            ]);
        } else if name == "pair_reuse" {
            // The later read writes s13 again. Its SSA identity must differ.
            words.extend([0x7e1a_0505, 0x7e02_020d]); // read s13, v5 then move s13 to v1
        } else {
            words.extend([0x7e1c_0505, 0x7e02_020e]); // read s14, v5 then move s14 to v1
        }
        words.push(0x7e02_0d01); // v_cvt_f32_u32 v1, v1
    }
    let derived = matches!(
        name,
        "derived"
            | "derived_shared"
            | "derived_full"
            | "dead"
            | "dead_shift"
            | "pair_shift"
            | "pair_reuse"
            | "pair_mixed"
            | "pair_unused"
            | "pair_unproved"
            | "pair_exchange"
            | "two_exchange"
            | "shifted"
            | "shifted_full"
            | "shift_zero"
            | "shift_four"
            | "shift_five"
            | "shift_last"
            | "shift_literal"
            | "shift_alias"
            | "shift_oversize"
            | "foreign_high"
            | "foreign_or"
            | "high_or"
    );
    let read = derived || pair || matches!(name, "readfirst" | "late" | "twice");
    if derived {
        match name {
            "shifted" | "shifted_full" | "pair_shift" => words.push(v2(0x16, 2, 5, 129)), // flat >> 1
            "shift_zero" => words.push(v2(0x16, 2, 5, 128)),
            "shift_four" => words.push(v2(0x16, 2, 5, 132)),
            "shift_five" => words.push(v2(0x16, 2, 5, 133)),
            "shift_last" => words.push(v2(0x16, 2, 5, 159)),
            "shift_literal" => words.extend([v2(0x16, 2, 5, 255), 2]),
            // Preserve the exchange for a different SSA input or an
            // amount outside the proof, even if the ISA masks the shift.
            "shift_alias" | "dead_shift" | "pair_mixed" | "pair_unused" | "pair_unproved"
            | "pair_exchange" | "two_exchange" => {
                words.extend([v2(0x1c, 2, 5, 135), v2(0x16, 2, 2, 129)])
            }
            "shift_oversize" => words.push(v2(0x16, 2, 5, 160)),
            "foreign_high" => words.extend([v2(0x1c, 2, 4, 255), 65]),
            "foreign_or" => words.push(v2(0x1c, 2, 4, 135)), // local lane | 7
            "high_or" => words.extend([v2(0x1c, 2, 5, 255), 65]),
            _ => words.push(v2(0x1c, 2, 5, 135)), // flat | 7
        }
    }
    if name == "payload_only" {
        // Only the primitive export observes this leader. The first
        // corner is 0, 32, 64 or 96. Y and Z remain zero at every lane.
        words.extend([
            0x7e1a_0505, // readfirstlane s13, v5
            0x7e0e_020d, // v_mov_b32 v7, s13
            v2(0x1c, 7, 7, 255),
            0x0020_0400, // v7 = (flat & !31) | [0,1,2]
        ]);
    }
    if name == "twice" {
        words.push(0x7e1c_0505); // discarded s14, followed by a live read to s13
    }
    let first = [
        if derived { 0x7e1a_0502 } else { 0x7e1a_0505 }, // readfirstlane s13, v2 or v5
        0x7e04_020d,                                     // v_mov_b32 v2, s13
        0x7e04_0d02,                                     // v_cvt_f32_u32 v2, v2
    ];
    if name == "pair_unused" {
        words.push(first[0]); // The unproved read has no SSA uses at all.
    } else if read && name != "late" {
        words.extend(first);
    }
    if masked {
        words.extend([
            0x7e0c_0208, // v_mov_b32 v6, s8
            v2(0x1b, 6, 6, 255),
            4095,
            0x7da8_0b06, // v_cmpx_gt_u32 v6, v5, vertex count > lane
        ]);
    }
    if name == "late" {
        words.extend(first); // Partial EXEC, outside the converged setup.
    }
    words.extend([
        0xf800_00cf,
        if matches!(name, "pair_mixed" | "pair_unused") {
            0x0300_0100 // Y live, Z from v0. No second leader reaches an export.
        } else if pair {
            0x0302_0100 // Both reads reach the position.
        } else if read && !matches!(name, "dead" | "dead_shift") {
            0x0302_0000
        } else if matches!(name, "triangle" | "wave") {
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
    let pmax = if name == "wide" { threads * 2 } else { threads };
    let mutate = |words: &mut Vec<u32>, old, new| {
        let i = words.iter().position(|&w| w == old).unwrap();
        words[i] = new;
    };
    match name {
        // flat > count. With count 2 the first active guest lane is 3.
        "late" => mutate(&mut words, 0x7da8_0b06, 0x7da8_0d05),
        "aliased_store" => mutate(&mut words, v2(0x1a, 6, 5, 130), v2(0x1a, 6, 4, 130)),
        "other_mask" => mutate(&mut words, 4095, 0x8000_0000),
        "high_shift" => mutate(&mut words, v2(0x16, 5, 5, 147), v2(0x16, 5, 5, 145)),
        "uninit_index" => mutate(&mut words, 0x7e0e_02ff, 0x7e04_02ff),
        "spaced_word" | "spaced_shift" => {
            mutate(&mut words, v2(0x16, 5, 5, 147), v2(0x16, 5, 5, 146));
            if name == "spaced_word" {
                mutate(&mut words, 0x7e0c_0208, 0x7e0c_0209);
            } else {
                mutate(&mut words, v2(0x16, 6, 6, 140), v2(0x16, 6, 6, 139));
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
        "dynamic" => {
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
        emit("derived", threads, 0);
        emit("derived_shared", threads, 1024);
        emit("derived_full", threads, 28 * 1024);
        emit("twice", threads, 0);
        emit("late", threads, 0);
        emit("dead", threads, 0);
        // No room for a private exchange if the second source is live.
        emit("pair_unproved", threads, 28 * 1024);
        emit("pair_exchange", threads, 0);
        emit("two_exchange", threads, 0);
        emit("payload_only", threads, 0);
        for case in [
            "pair_flat",
            "pair_shift",
            "pair_reuse",
            "pair_mixed",
            "pair_unused",
            "dead_shift",
        ] {
            emit(case, threads, 0);
        }
        emit("shifted", threads, 0);
        emit("shifted_full", threads, 28 * 1024);
        for name in [
            "shift_zero",
            "shift_four",
            "shift_five",
            "shift_last",
            "shift_literal",
            "shift_alias",
            "shift_oversize",
            "foreign_high",
        ] {
            emit(name, threads, 0);
        }
        emit("foreign_or", threads, 0);
        emit("high_or", threads, 0);
        emit("spaced_shift", threads, 0);
        emit("spaced_word", threads, 0);
        emit("uninit_index", threads, 0);
        emit("other_mask", threads, 0);
        emit("high_shift", threads, 0);
        emit("aliased_store", threads, 1024);
    }
    for (wave64, file) in [(false, "compute-32.dxil"), (true, "compute-64.dxil")] {
        std::fs::write(out.join(file), compute(wave64)).unwrap();
    }
}
