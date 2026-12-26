// Derived from sak0a/BUNT 7a10c95 reports/frontier/corners/fixture.rs, GPL-3.0.
#[cfg(test)]
pub(super) fn city_exact_mode() -> bool {
    mesh_counts_exact()
}

#[cfg(test)]
mod city_mesh {
    use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
    use crate::{io, ir, resource, structure};

    #[test]
    fn emit_cases() {
        use crate::emit::bitcode::shapes::city_gate;
        assert_eq!(city_gate(0, false), Ok(()));
        assert_eq!(city_gate(1, false), Err("shared memory"));
        assert_eq!(city_gate(4096, false), Err("shared memory"));
        assert_eq!(city_gate(0, true), Err("exact mode"));
        let out = std::path::PathBuf::from(std::env::var_os("EXPERIMENT_DIR").unwrap());
        for (limit, lanes) in [(128, 128), (96, 128), (192, 128), (64, 64)] {
            for case in [
                "plain",
                "wave",
                "masked",
                "alternate",
                "early",
                "overwrite",
                "exact",
                "wide",
                "exits",
                "cycle",
                "other_slot",
                "no_clear",
                "tail",
                "short",
            ] {
                if (limit, lanes) != (128, 128) && case != "plain" {
                    continue;
                }
                if super::city_exact_mode() != (case == "exact") {
                    continue;
                }
                for enabled in [false, true] {
                    crate::emit::bitcode::shapes::CASE.set((case, enabled));
                    let pmax = match case {
                        "tail" => 192,
                        "short" => 96,
                        _ => lanes,
                    };
                    // Dynamic packed word from s8 (first root constant), then position, primitive and end.
                    let mut words = vec![
                        0x7e000208u32,
                        0x7e020280,
                        0x7e0402f2,
                        0xf80000cf,
                        0x02010101,
                        0xf8000941,
                        0,
                        0xbf810000,
                    ];
                    // Native EXEC mask: v3 = s3 (wave index at bits 24..27).
                    // Only the first console wave executes the primitive export.
                    if case == "wave" {
                        words.splice(5..5, [0x7e06_0203, 0x7da4_0680]);
                    }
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
                        mesh_stride: lanes.max(limit).max(pmax),
                        unused_texcoords: &[],
                    })
                    .unwrap();
                    assert_eq!(
                        crate::emit::bitcode::shapes::CASE.get(),
                        ("", false),
                        "probe never ran for {case}"
                    );
                    let arm = if enabled { "after" } else { "before" };
                    std::fs::write(
                        out.join(format!("{case}-{limit}-{lanes}-{arm}.dxil")),
                        shader.dxil,
                    )
                    .unwrap();
                }
            }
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
