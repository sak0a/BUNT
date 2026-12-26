use super::{REQUEST, STATUS};
use crate::emit::{container::SigElement, lower};
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};

fn compile(words: &[u32], lanes: u32, pmax: u32) -> Vec<u8> {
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
            lds_bytes: 0,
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

#[test]
fn native_mesh_keys() {
    let dir = std::env::var_os("JAXE_TEST_MESH_KEY_DIR").map(std::path::PathBuf::from);
    let exact =
        std::env::var("JAXE_MESH_COUNTS").is_ok_and(|v| v.trim().eq_ignore_ascii_case("exact"));
    for lanes in [32, 64, 128] {
        for name in ["plain", "tie", "guarded", "short"] {
            if lanes == 32 && name == "guarded" {
                continue;
            }
            let mut words = triangle_words(name == "tie");
            if name == "guarded" {
                let i = words.iter().position(|&w| w == 0xf800_00cf).unwrap();
                words.splice(i..i, [0x7e0a_0203, 0x7da4_0a80]);
            }
            let pmax = if name == "short" { lanes - 1 } else { lanes };
            let before = compile(&words, lanes, pmax);
            super::SCREEN.set(true);
            assert_eq!(compile(&words, lanes, pmax), before);
            super::SCREEN.set(false);
            let observation = STATUS.take().unwrap();
            let save = |tag: &str, bytes: &[u8]| {
                if let Some(d) = &dir {
                    std::fs::write(d.join(format!("{name}-{lanes}-{tag}.dxil")), bytes).unwrap();
                }
            };
            save("before", &before);
            for (tag, reverse) in [("lt", false), ("gt", true)] {
                assert!(REQUEST.replace(Some(reverse)).is_none());
                let candidate = compile(&words, lanes, pmax);
                let result = STATUS.take().expect("native mesh hook did not run");
                let reason = match name {
                    "short" => Err("capacity"),
                    _ if exact => Err("exact"),
                    _ if crate::emit::fast_fp().on() => Err("module"),
                    "guarded" => Err("control flow"),
                    _ => Ok(()),
                };
                assert_eq!(observation, reason);
                assert_eq!(result, reason, "{name} / {lanes}");
                if result.is_err() {
                    assert_eq!(candidate, before);
                } else {
                    assert_ne!(candidate, before);
                }
                save(tag, &candidate);
            }
            assert_eq!(compile(&words, lanes, pmax), before);
        }
    }
}

// Synthetic native GFX10 mesh. V=P=thread count, wave32, eight VGPRs.
// Set s8 to (2 << 20) | (1 << 10) for corners [base, base+1, base+2].
fn triangle_words(tie: bool) -> Vec<u32> {
    fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
        op << 25 | dst << 17 | src1 << 9 | src0
    }
    vec![
        0xd765_0004,
        0x0001_00c1,              // v_mbcnt_lo_u32_b32 v4, -1, 0 = flat & 31
        v2(0x1a, 0, 4, 128 + 31), // x sign from bit 0
        v2(0x1d, 0, 0, 255),
        0xbf00_0000, // xor -0.5
        v2(0x1b, 1, 4, 128 + 2),
        v2(0x1a, 1, 1, 128 + 30), // y sign from bit 1
        v2(0x1d, 1, 1, 255),
        0xbf00_0000,
        v2(0x1b, 2, 4, if tie { 128 } else { 128 + 4 }),
        v2(0x1a, 2, 2, 128 + 20), // z = 6/16 if bit 2 clear else 4/16
        v2(0x1d, 2, 2, 255),
        0x3ec0_0000,
        0x7e06_02f2, // v_mov_b32 v3, 1.0
        0xf800_00cf,
        0x0302_0100,              // exp pos0, v0, v1, v2, v3
        0x7e0a_0203,              // v_mov_b32 v5, s3
        v2(0x16, 5, 5, 128 + 19), // wave index << 5
        v2(0x1b, 6, 4, 128 + 7),
        v2(0x1a, 6, 6, 128 + 2),
        v2(0x1c, 6, 6, 256 + 5), // base = (flat & 96) | ((flat & 7) << 2)
        v2(0x1a, 5, 6, 128 + 10),
        v2(0x1c, 7, 6, 256 + 5),
        v2(0x1a, 5, 6, 128 + 20),
        v2(0x1c, 7, 7, 256 + 5), // replicate base into three 10-bit fields
        v2(0x25, 7, 7, 8),       // v_add_nc_u32 v7, s8, v7
        0xf800_0941,
        7,           // exp prim, v7
        0xbf81_0000, // s_endpgm
    ]
}
