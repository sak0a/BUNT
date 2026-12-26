//! Linked only by reports/quad_depth/run.py, inside a private test copy of lower.rs.
use super::{HwStage, NativeProgram, Parts, RootType, SigElement, StageIo};
use crate::{emit, io, ir, resource, structure};
use std::cell::Cell;

thread_local! {
    static ASK: Cell<bool> = const { Cell::new(false) };
    static VISITS: Cell<u32> = const { Cell::new(0) };
}

// The upstream test covers the guest's before-shader flag, export bits and
// semantics. This is compiler eligibility only. It cannot certify a draw.
pub(super) fn select(x: &Parts, stores: bool, ordered: bool) -> bool {
    if !ASK.get() {
        return false;
    }
    VISITS.set(VISITS.get() + 1);
    !stores
        && !ordered
        && x.native.stage == HwStage::Ps
        && x.res.scalar.iter().all(|(_, a)| a.param != super::MEMORY)
        && x.p.blocks.iter().flat_map(|b| &b.insts).all(|i| {
            let name = i.name();
            !super::writes_uav(&i.fields, name)
                && !matches!(i.fields, super::Fields::Flat { .. })
                && !name.contains("store")
                && !name.contains("atomic")
        })
        && super::early_depth(&x.native.io, &x.outputs)
        && !x.outputs.is_empty()
        && x.outputs.iter().all(|o| o.kind == 16)
}

fn requested<T>(enable: bool, compile: impl FnOnce() -> T) -> (T, u32) {
    assert!(!ASK.replace(enable));
    VISITS.set(0);
    let result = compile();
    ASK.set(false);
    (result, VISITS.take())
}

// Import the pinned runtime mask classifier verbatim. It needs only two PSO fields.
struct HostPipeline {
    samples: u32,
    sample_mask: u32,
}
struct State;
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/classifier.rs"));

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Surface {
    DepthReadOnly,
    DepthWritable,
    // Requires independent proof of private, initialized, lifetime-stable
    // parity tags. Guest stencil must be disabled.
    PrivateTaggedDepth,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Plan {
    Stock,
    EarlyRead,
    EarlyTagged {
        read_mask: u8,
        invert: bool,
        reference: u8,
    },
}

#[derive(Clone, Copy)]
struct Draw {
    // All facts must be known, including the actual bound PS variant, guest
    // pair, material purity, stable single-sample full-rate raster, strict
    // depth, output state, and absence of guest stencil or other coverage.
    // Reject wave, helper and unresolved derivative dependencies.
    reviewed: bool,
    masked_bound: bool,
    guest_stencil: bool,
    ready: bool,
    query_free: bool,
    extra_kill: bool,
    surface: Surface,
}

fn choose(pso: &HostPipeline, raw: u64, draw: Draw) -> Plan {
    if pso.samples != 1
        || !draw.reviewed
        || !draw.query_free
        || !draw.masked_bound
        || draw.guest_stencil
        || !draw.ready
    {
        return Plan::Stock;
    }
    let Quad::Pixels(bits @ 1..=14, false) = State::quad_class_of(raw, pso) else {
        return Plan::Stock;
    };
    match draw.surface {
        Surface::DepthReadOnly => Plan::EarlyRead,
        Surface::PrivateTaggedDepth if !draw.extra_kill => stencil(bits),
        _ => Plan::Stock,
    }
}

// Three EQUAL keys select complementary pairs by X, Y or X xor Y.
// EQUAL and NOT_EQUAL on all tag bits handle singletons and triples.
// Only the reference varies within each PSO. All stencil writes are off.
const TAGS: [u8; 4] = [0, 5, 6, 3];
fn stencil(bits: u32) -> Plan {
    let (read_mask, invert, reference) = match bits {
        5 | 10 => (1, false, u8::from(bits == 10)),
        3 | 12 => (2, false, if bits == 12 { 2 } else { 0 }),
        6 | 9 => (4, false, if bits == 6 { 4 } else { 0 }),
        1 | 2 | 4 | 8 => (7, false, TAGS[bits.trailing_zeros() as usize]),
        7 | 11 | 13 | 14 => (7, true, TAGS[(15 ^ bits).trailing_zeros() as usize]),
        _ => return Plan::Stock,
    };
    Plan::EarlyTagged {
        read_mask,
        invert,
        reference,
    }
}

fn fields(bits: u32) -> u64 {
    (0..4).fold(0, |acc, i| acc | (u64::from(bits >> i & 1) << (16 * i)))
}

fn standard(surface: Surface) -> Draw {
    Draw {
        reviewed: true,
        masked_bound: true,
        guest_stencil: false,
        ready: true,
        query_free: true,
        extra_kill: false,
        surface,
    }
}

#[test]
fn uses_window_parity_and_refuses_unsafe_state() {
    use Plan::*;
    use Surface::*;
    let pso = HostPipeline {
        samples: 1,
        sample_mask: 1,
    };
    for bits in 0..16 {
        for high in [0, !0x0001_0001_0001_0001u64] {
            let raw = fields(bits) | high;
            let read = standard(DepthReadOnly);
            let tagged = standard(PrivateTaggedDepth);
            let active = (1..=14).contains(&bits);
            let expected = if active { EarlyRead } else { Stock };
            assert_eq!(choose(&pso, raw, read), expected);
            assert_eq!(
                choose(
                    &pso,
                    raw,
                    Draw {
                        extra_kill: true,
                        ..read
                    }
                ),
                expected
            );
            let plan = choose(&pso, raw, tagged);
            if active {
                let EarlyTagged {
                    read_mask,
                    invert,
                    reference,
                } = plan
                else {
                    panic!("missing tagged plan")
                };
                for (lane, tag) in TAGS.into_iter().enumerate() {
                    let pass = ((tag & read_mask) == (reference & read_mask)) ^ invert;
                    assert_eq!(pass, (raw >> (lane * 16)) & 1 != 0);
                }
            } else {
                assert_eq!(plan, Stock);
            }
            for draw in [read, tagged] {
                for invalid in [
                    Draw {
                        masked_bound: false,
                        ..draw
                    },
                    Draw {
                        guest_stencil: true,
                        ..draw
                    },
                    Draw {
                        ready: false,
                        ..draw
                    },
                ] {
                    assert_eq!(choose(&pso, raw, invalid), Stock);
                }
                assert_eq!(
                    choose(
                        &pso,
                        raw,
                        Draw {
                            query_free: false,
                            ..draw
                        }
                    ),
                    Stock
                );
                assert_eq!(
                    choose(
                        &pso,
                        raw,
                        Draw {
                            reviewed: false,
                            ..draw
                        }
                    ),
                    Stock
                );
                for samples in [0, 2, 4, 8, 16] {
                    assert_eq!(
                        choose(
                            &HostPipeline {
                                samples,
                                sample_mask: 1
                            },
                            raw,
                            draw
                        ),
                        Stock
                    );
                }
            }
            assert_eq!(choose(&pso, raw, standard(DepthWritable)), Stock);
            assert_eq!(
                choose(
                    &pso,
                    raw,
                    Draw {
                        extra_kill: true,
                        ..tagged
                    }
                ),
                Stock
            );
        }
    }
}

fn compile(db: u32, wave64: bool, masked: bool, plan: Plan) -> super::Lowered {
    // A native GFX10 pixel program exporting a constant RGBA. No game input.
    let words: [u32; 7] = [
        0x7e00_02f2,
        0x7e02_0280,
        0x7e04_02f0,
        0x7e06_02f2,
        0xf800_180f,
        0x0302_0100,
        0xbf81_0000,
    ];
    let native = NativeProgram {
        stage: HwStage::Ps,
        wave64,
        vgprs: 8,
        layout: Vec::new(),
        used: Vec::new(),
        io: StageIo::Ps {
            inputs: Vec::new(),
            input_addr: 0,
            db_shader_control: db,
            cb_shader_mask: 15,
            patches: Vec::new(),
        },
        code: words.into_iter().flat_map(u32::to_le_bytes).collect(),
    };
    let p = ir::build(&native.code, wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let stage_io = io::raise(&p, &native).unwrap();
    let target = SigElement {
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
    let mut parts = Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &stage_io,
        res: &res,
        inputs: Vec::new(),
        outputs: vec![target],
        prims: Vec::new(),
        mesh_stride: 0,
        unused_texcoords: &[],
    };
    let enable = plan != Plan::Stock;
    let (result, visits) = requested(enable, || {
        let lower = || super::lower(&parts).unwrap();
        if masked {
            super::with_quad_mask(lower)
        } else {
            lower()
        }
    });
    assert_eq!(visits, u32::from(enable && masked));
    assert_eq!(result.user_data.len(), usize::from(masked));
    if masked {
        let u = result.user_data[0];
        assert_eq!(u.root, RootType::Other(emit::USER_QUAD_MASK));
        assert_eq!((u.index, u.slot, u.dword), (0, 0, 0));
    }
    requested(true, || {
        assert!(!select(&parts, true, false));
        assert!(!select(&parts, false, true));
        for kind in [0, 14, 17, 18, 19, 20] {
            parts.outputs[0].kind = kind;
            assert!(!select(&parts, false, false));
        }
    });
    result
}

#[test]
fn masked_pixel_depth_flag() {
    use Surface::*;
    let dir = std::env::var_os("JAXE_TEST_QUAD_OUT").map(std::path::PathBuf::from);
    let pso = HostPipeline {
        samples: 1,
        sample_mask: 1,
    };
    let plan = |draw| choose(&pso, fields(9), draw);
    for wave64 in [false, true] {
        let size = if wave64 { 64 } else { 32 };
        for db in [0, 4096, 4097, 4098, 4100, 4352] {
            let base = compile(db, wave64, true, Plan::Stock);
            let ordinary = compile(db, wave64, false, Plan::Stock);
            assert_eq!(
                ordinary.dxil,
                compile(db, wave64, false, plan(standard(DepthReadOnly))).dxil
            );
            assert_ne!(base.dxil, ordinary.dxil);
            let read = compile(db, wave64, true, plan(standard(DepthReadOnly)));
            let tag = compile(db, wave64, true, plan(standard(PrivateTaggedDepth)));
            assert_eq!(base.user_data, read.user_data);
            assert_eq!(read.dxil, tag.dxil);
            assert_eq!(read.dxil != base.dxil, db == 4096);
            for draw in [
                standard(DepthWritable),
                Draw {
                    query_free: false,
                    ..standard(DepthReadOnly)
                },
                Draw {
                    extra_kill: true,
                    ..standard(PrivateTaggedDepth)
                },
            ] {
                assert_eq!(base.dxil, compile(db, wave64, true, plan(draw)).dxil);
            }
            assert_eq!(base.dxil, compile(db, wave64, true, Plan::Stock).dxil);
            if let Some(dir) = &dir {
                for (name, program) in [("plain", ordinary), ("masked", base), ("early", read)] {
                    std::fs::write(dir.join(format!("{size}-{db}-{name}.dxil")), program.dxil)
                        .unwrap();
                }
            }
        }
    }
}

#[path = "materials.rs"]
mod materials;
