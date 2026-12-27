// Synthetic GFX10 mesh test, attached only to an external copy of emit/mod.rs.
// No user shader files. Both the guest descriptor and decoded IR must agree on width.
use crate::emit::{container, container::SigElement};
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};

fn v2(op: u32, dst: u32, src1: u32, src0: u32) -> u32 {
    op << 25 | dst << 17 | src1 << 9 | src0
}

fn mbcnt(high: bool, dst: u32, mask: u32, base: u32) -> [u32; 2] {
    [
        if high { 0xd766_0000 } else { 0xd765_0000 } | dst,
        base << 9 | mask,
    ]
}

fn guest(wide: bool, threads: u32, rows: u8, split: bool) -> NativeProgram {
    let save = if wide { 0xbe8c_047e } else { 0xbe8c_037e };
    let restore = if wide { 0xbefe_040c } else { 0xbefe_030c };
    let mut code = Vec::new();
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
        0xbf88_0002,
        0xbefc_0308,
        0xbf90_0009,
        restore,
        0xbf8a_0000,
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
    // Two independent generic vertex exports. Both have real producers.
    for r in [8, 9] {
        code.extend([
            v2(0x25, r, 5, 9),           // v_add_nc_u32
            v2(0x1d, r, r, 128 + r),     // v_xor_b32
            0x7e00_0d00 | (r << 17) | r, // v_cvt_f32_u32
        ]);
    }
    code.extend([
        0x7e0e_0209, // packed primitive
        0x7e0c_0208,
        v2(0x1b, 6, 6, 255),
        4095,
        0x7da8_0b06,
        0xf800_00cf,
        0x0302_0100, // pos0
    ]);
    for p in 0..rows {
        if split && p == rows / 2 {
            // Different guard for the last half. Must stay separate.
            code.extend([
                restore,
                0x7e0c_0208,
                v2(0x16, 6, 6, 140),
                v2(0x1b, 6, 6, 255),
                4095,
                0x7da8_0b06,
            ]);
        }
        code.extend([
            0xf800_020f + (u32::from(p) << 4),
            if p % 2 == 0 { 0x0808_0808 } else { 0x0909_0909 },
        ]);
    }
    code.extend([
        restore,
        0x7e0c_0208,
        v2(0x16, 6, 6, 140),
        v2(0x1b, 6, 6, 255),
        4095,
        0x7da8_0b06,
        0xf800_0941,
        7,
        0xbf81_0000,
    ]);
    NativeProgram {
        stage: HwStage::Ms,
        wave64: wide,
        vgprs: 10,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 2,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ms(MeshIo {
            outputs: (0..rows)
                .map(|p| crate::native::VsOutput {
                    usage: crate::native::Usage::Generic,
                    row: p + 1,
                    param: p,
                    fp16: false,
                    pack2: false,
                })
                .collect(),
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
    for (rows, split) in [(2u8, false), (4, false), (6, false), (6, true), (8, false)] {
        let mut output = vec![position.clone()];
        for index in 0..u32::from(rows) {
            output.push(SigElement {
                name: "TEXCOORD".into(),
                index,
                kind: 0,
                comp: 9,
                interp: 2,
                row: Some(index + 1),
                col: 0,
                cols: 4,
                usage: 15,
                half: false,
            });
        }
        use super::pair::{Consumer::*, keep};
        let ps = |i| std::fs::read(out.parent().unwrap().join(format!("ps{i}.dxil"))).unwrap();
        let blobs = [ps(0), ps(1), ps(2), ps(3)];
        for width in [64, 32] {
            for threads in [128, 64, 32] {
                let native = guest(width == 64, threads, rows, split);
                let p = crate::spill::build(&native).unwrap();
                if rows > 2 {
                    let name = if split {
                        "split".to_string()
                    } else {
                        format!("rows{rows}")
                    };
                    let sig = container::signature(&output, false);
                    let bytes = container::build(&[(b"OSG1", &sig)]);
                    let c = crate::dxbc::Container::parse(&bytes).unwrap();
                    let shader = super::translate_built(&c, &native, &p).unwrap();
                    std::fs::write(
                        out.join(format!("w{width}-{name}-{threads}.dxil")),
                        shader.dxil,
                    )
                    .unwrap();
                    continue;
                }
                let cases = [
                    ("full", Unknown, 3),
                    ("depth", VerifiedDepthOnly, 1),
                    ("position", ValidatedPixel(&blobs[0]), 1),
                    ("prefix", ValidatedPixel(&blobs[1]), 2),
                    ("both", ValidatedPixel(&blobs[2]), 3),
                    ("declared", ValidatedPixel(&blobs[3]), 3),
                    ("bad", ValidatedPixel(&blobs[1][..32]), 3),
                    ("reused", ValidatedPixel(&blobs[2]), 3),
                ];
                for (name, consumer, expected) in cases {
                    let n = keep(&native, &output, consumer);
                    assert_eq!(
                        n,
                        if width == 64 && threads == 128 {
                            expected
                        } else {
                            3
                        },
                        "{name}"
                    );
                    // Only synthetic containers are rebuilt here. In an engine this must
                    // be a separate pair-local variant AFTER the original hash rules.
                    let sig = container::signature(&output[..n], false);
                    let bytes = container::build(&[(b"OSG1", &sig)]);
                    let c = crate::dxbc::Container::parse(&bytes).unwrap();
                    let shader = super::translate_built(&c, &native, &p).unwrap();
                    std::fs::write(
                        out.join(format!("w{width}-{name}-{threads}.dxil")),
                        shader.dxil,
                    )
                    .unwrap();
                }
                for i in 0..5 {
                    let mut other = output.clone();
                    match i {
                        0 => other[2].index = 0,
                        1 => other[2].col = 1,
                        2 => other[2].half = true,
                        3 => other[2].name = "SV_ClipDistance".into(),
                        _ => other[2].row = None,
                    }
                    assert_eq!(keep(&native, &other, VerifiedDepthOnly), 3);
                }
            }
        }
    }
}
