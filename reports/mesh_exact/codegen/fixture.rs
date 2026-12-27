// Synthetic GFX10 inputs. This test is attached to a scratch copy of emit/mod.rs.
use crate::emit::{container::SigElement, lower};
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};

fn compile(words: &[u32], lanes: u32, pmax: u32, lds_bytes: u32) -> Vec<u8> {
    let native = NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 8,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 1,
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
    let shader = lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &stage_io,
        res: &res,
        inputs: Vec::new(),
        outputs: vec![position],
        prims: Vec::new(),
        mesh_stride: lanes.max(pmax),
        unused_texcoords: &[],
    })
    .unwrap();
    shader.dxil
}

fn emit(name: &str, threads: u32, lds: u32) {
    fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }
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
    if name == "duplicate" {
        // Negative shape. One request block can contain two instructions.
        body.push(0xbf90_0009);
    } else if name == "request_export" {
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
    if name == "masked" {
        words.extend([
            0x7e0c_0208, // v_mov_b32 v6, s8
            v2(0x1b, 6, 6, 255),
            4095,
            0x7da8_0b06, // v_cmpx_gt_u32 v6, v5, vertex count > lane
        ]);
    }
    words.extend([0xf800_00cf, 0x0300_0000]); // exp pos0, v0,v0,v0,v3
    if name == "masked" {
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
    let bytes = compile(&words, threads, threads, lds);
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
    }
}
