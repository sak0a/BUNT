// Native GFX10 PS. Compute a descriptor offset from s1 and load s[16:19].
// An indexed fetch needs stride and shift. The offset-only control needs no stride.
use crate::emit::{container::SigElement, lower};
use crate::native::{HwStage, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};
fn shape(count: usize, wave64: bool, masked: bool) -> (Vec<u8>, Option<&'static [u8]>) {
    let mut code: Vec<u32> = vec![
        0x870e_ff01,
        match count {
            2 => 0x1f_ffff, // last valid slot
            3 => 0x3f_ffff, // guest index may exceed heap. Require the lowerer's explicit clamp.
            _ => 0x3ff,
        },
        0x8f0e_850e,
        0x8002_0e02,
        0xbe83_0380,
        0xf408_0401,
        0xfa00_0000,
        0x7e0c_0200,
        if count == 1 { 0xe030_1000 } else { 0xe030_2000 },
        0x8004_0206,
    ];
    code.extend([0xF800_180F, 0x0302_0100, 0xbf81_0000]);
    let native = NativeProgram {
        stage: HwStage::Ps,
        wave64,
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
                root: RootType::ResourceHeap,
                table_offset_dwords: 0,
                sgprs: 1,
                base_register: 0,
                user_data: 2,
                slot: 1,
            },
        ],
        used: Vec::new(),
        io: StageIo::Ps {
            inputs: Vec::new(),
            input_addr: 0xf00,
            db_shader_control: 0,
            cb_shader_mask: 0xf,
            patches: Vec::new(),
        },
        code: code.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let stage_io = io::raise(&p, &native).unwrap();
    let colour = SigElement {
        name: "SV_Target".into(),
        index: 0,
        kind: 16,
        comp: 9,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 15,
        half: false,
    };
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
    let parts = lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &stage_io,
        res: &res,
        inputs: vec![position],
        outputs: vec![colour],
        prims: vec![],
        mesh_stride: 0,
        unused_texcoords: &[],
    };
    let build = || {
        let control = lower::lower(&parts).expect("pixel lowering").dxil;
        // REQUEST
        (control, None)
    };
    if masked {
        lower::with_quad_mask(build)
    } else {
        build()
    }
}
#[test]
fn pixel_sweep() {
    // Translation switches only. No driver execution.
    let profile = std::env::var("JAXE_TEST_PROFILE").unwrap();
    if profile != "generic" {
        super::set_host_amd(true);
        super::set_host_rdna(true);
        super::set_host_max_wave(64);
        super::set_host_rdna2(profile == "rdna2");
        super::set_view_heap_limit(999_999);
        super::set_view_title_limit(606_782);
    }
    let dir = std::path::PathBuf::from(std::env::var_os("WAVE_GUEST_OUT").unwrap());
    for w in [32, 64] {
        for k in ["plain", "masked"] {
            for n in [0, 1, 2, 3] {
                let (dxil, abi) = shape(n, w == 64, k == "masked");
                if let Some(abi) = abi {
                    std::fs::write(dir.join(format!("w{w}-{k}-{n}.abi")), abi).unwrap();
                }
                std::fs::write(dir.join(format!("w{w}-{k}-{n}.dxil")), dxil).unwrap();
            }
        }
    }
}
