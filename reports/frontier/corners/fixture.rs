#[cfg(test)]
mod frontier_mesh {
    use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
    use crate::{io, ir, resource, structure};

    #[test]
    fn emit_cases() {
        let out = std::path::PathBuf::from(std::env::var_os("EXPERIMENT_DIR").unwrap());
        for (limit, lanes) in [(128, 128), (96, 128), (192, 128), (64, 64)] {
            // Dynamic packed word from s8 (first root constant), then position, primitive and end.
            let words = [
                0x7e000208u32,
                0x7e020280,
                0x7e0402f2,
                0xf80000cf,
                0x02010101,
                0xf8000941,
                0,
                0xbf810000,
            ];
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
                    max_vertices: limit,
                    max_primitives: lanes,
                    topology: 2,
                    lds_bytes: 0,
                }),
                code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
            };
            let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
            let st = structure::structure(&p).unwrap();
            let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
            let stage_io = io::raise(&p, &native).unwrap();
            let position = super::SigElement {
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
            let shader = super::lower(&super::Parts {
                native: &native,
                p: &p,
                st: &st,
                io: &stage_io,
                res: &res,
                inputs: Vec::new(),
                outputs: vec![position],
                prims: Vec::new(),
                mesh_stride: lanes,
                unused_texcoords: &[],
            })
            .unwrap();
            std::fs::write(out.join(format!("{limit}-{lanes}.dxil")), shader.dxil).unwrap();
        }
    }
}

// Linux linking of unrelated unit tests pulls in Win32 validator loading.
// Fail immediately if this offline emitter test ever reaches that path.
// Validate every generated module with the separate dxv executable instead.
#[cfg(all(test, target_os = "linux"))]
mod unavailable {
    #[unsafe(no_mangle)]
    extern "system" fn LoadLibraryW(_: *const u16) -> *mut core::ffi::c_void {
        std::process::abort()
    }

    #[unsafe(no_mangle)]
    extern "system" fn GetProcAddress(_: *mut core::ffi::c_void, _: *const u8) -> *const () {
        std::process::abort()
    }
}
