//! Translates a small mesh program whose corner its root constants give, and runs the DXIL that comes out.
use super::whole_places_tests::{V_MOV_B32, stores, vop1};
use super::*;
use crate::emit::lower;
use crate::emit::container::SigElement;
use crate::native::{HwStage, MeshIo, NativeProgram, RootParam, RootType, StageIo};
use crate::{io, ir, resource, structure};

/// The operation that gives out one part of a mesh program's corner.
const STORE_VERTEX_OUTPUT: u32 = 171;
/// The mesh stage's first user register.
const USER: u32 = 8;
/// The last float within 3.402823466e34, and the one after it.
const LAST: u32 = 0x78d1_b716;
const NEXT: u32 = LAST + 1;
const AWAY: [u32; 4] = [0, 0, (-1e18f32).to_bits(), 0x3f80_0000];

/// One wave of 32 that gives out three corners, each of the four root constants, and one triangle.
fn mesh() -> NativeProgram {
    let mut words = vec![vop1(V_MOV_B32, 9, 255), 2 << 10 | 1 << 20];
    words.extend([0xf800_0941, 9]); // exp prim v9 done
    words.extend((0..4).map(|k| vop1(V_MOV_B32, 1 + k, USER + k)));
    words.extend([0xf800_08cf, 0x0403_0201]); // exp pos0 v1, v2, v3, v4 done
    words.push(0xbf81_0000); // s_endpgm
    NativeProgram {
        stage: HwStage::Ms,
        wave64: false,
        vgprs: 10,
        layout: vec![RootParam {
            root: RootType::Constants,
            table_offset_dwords: 0,
            sgprs: 4,
            base_register: 0,
            user_data: 0,
            slot: 0,
        }],
        used: Vec::new(),
        io: StageIo::Ms(MeshIo {
            outputs: Vec::new(),
            clip_cntl: 0,
            threads: 32,
            max_vertices: 3,
            max_primitives: 1,
            topology: 2,
            lds_bytes: 0,
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

/// [`mesh`] as the program `hash`, translated for a card that is an RTX 50 or not.
fn translated(hash: u64, rtx50: bool) -> Vec<u8> {
    let native = mesh();
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let stage_io = io::raise(&p, &native).expect("io::raise");
    let position = SigElement {
        name: "SV_Position".into(),
        index: 0,
        kind: 3,
        comp: 9,
        interp: 4,
        row: Some(0),
        col: 0,
        cols: 4,
        usage: 0,
        half: false,
    };
    let was = held_corners::CARD.replace(Some(rtx50));
    let _hash = enter_hash(hash);
    let lowered = lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &stage_io,
        res: &res,
        inputs: Vec::new(),
        outputs: vec![position],
        prims: Vec::new(),
        mesh_stride: 0,
        unused_texcoords: &[],
    });
    held_corners::CARD.set(was);
    lowered.expect("lower").dxil
}

/// The corner the program gives out where its constants are `corner`.
fn given(dxil: &[u8], corner: [u32; 4]) -> [u32; 4] {
    let parts = stores(dxil, corner, None, STORE_VERTEX_OUTPUT);
    assert_eq!(parts.iter().map(|p| p.0).collect::<Vec<_>>(), [[0, 0], [0, 1], [0, 2], [0, 3]]);
    std::array::from_fn(|k| parts[k].1)
}

#[test]
fn a_corner_a_card_cannot_clip_goes_away_whole_and_every_other_keeps_its_bits() {
    let (held, title) = (translated(held_corners::PROGRAM, true), translated(held_corners::PROGRAM, false));
    let sound = [0.5f32, -3.25, 0.125, 7.0].map(f32::to_bits);
    for at in 0..4 {
        for (part, beyond) in [
            (0, false),
            (0x8000_0000, false), // -0
            (1, false),           // the smallest there is
            (1e18f32.to_bits(), false),
            (LAST, false),
            (LAST | 1 << 31, false),
            (NEXT, true),
            (NEXT | 1 << 31, true),
            (f32::MAX.to_bits(), true),
            (f32::MIN.to_bits(), true),
            (f32::INFINITY.to_bits(), true),
            (f32::NEG_INFINITY.to_bits(), true),
            (0x7fc0_0000, true), // no number
            (0xffc0_0000, true),
        ] {
            let mut corner = sound;
            corner[at] = part;
            assert_eq!(given(&held, corner), if beyond { AWAY } else { corner }, "part {at} is {part:#x}");
            assert_eq!(given(&title, corner), corner, "the title's, part {at} is {part:#x}");
        }
    }
    assert!(f64::from(f32::from_bits(LAST)) <= 3.402_823_466e34 && 3.402_823_466e34 < f64::from(f32::from_bits(NEXT)));
}

#[test]
fn another_program_and_another_card_have_the_translation_they_had() {
    let other = held_corners::PROGRAM ^ 1;
    let title = translated(other, false);
    assert!(translated(other, true) == title, "another program on an RTX 50");
    assert!(translated(held_corners::PROGRAM, false) == title, "the program on another card");
    assert!(translated(held_corners::PROGRAM, true) != title);
}

#[test]
fn only_the_one_program_is_keyed_apart_and_only_on_an_rtx_50() {
    let key = |hash: u64, rtx50: bool| {
        let was = held_corners::CARD.replace(Some(rtx50));
        let mut f = Feed(crate::key_sources::Hasher::new());
        let any = held_corners::feed(hash, &mut f);
        held_corners::CARD.set(was);
        (any, f.0.finalize())
    };
    let nothing = (false, blake3::Hasher::new().finalize());
    assert_eq!(key(held_corners::PROGRAM, false), nothing);
    // Its near twin for the same models among them.
    for other in [held_corners::PROGRAM ^ 1, 0x6004_555f_2283_c316, 0xa565_0efa_ef27_41c6] {
        assert_eq!(key(other, true), nothing, "{other:016x}");
    }
    let (any, digest) = key(held_corners::PROGRAM, true);
    assert!(any && digest != nothing.1);
}

#[test]
fn the_switch_takes_it_away_or_gives_it_to_any_card() {
    assert_eq!(["0", " 1 ", "", "on"].map(|v| held_corners::said(Some(v))), [Some(false), Some(true), None, None]);
    assert_eq!(held_corners::said(None), None);
}

/// On an RTX 50 the levels of textures read behind a branch are on as well (`bitcode/opt/quad_gradients.rs`). The program is a
/// mesh program and has its corners held with them and without, and where each corner is written once (`bitcode/mesh_once.rs`)
/// too. A pixel program beside it gets its levels whether corners are held or not.
#[test]
fn its_corners_are_held_beside_what_else_an_rtx_50_changes() {
    use crate::emit::bitcode::{mesh_once, opt::quad_gradients};
    let with = |levels: bool, once: bool, rtx50: bool| {
        let was = (quad_gradients::tests::ON.replace(Some(levels)), mesh_once::TEST_ON.replace(Some(once)));
        let dxil = translated(held_corners::PROGRAM, rtx50);
        (quad_gradients::tests::ON.set(was.0), mesh_once::TEST_ON.set(was.1));
        dxil
    };
    let wild = [0.5f32, f32::INFINITY, 0.125, 7.0].map(f32::to_bits);
    let sound = [0.5f32, -3.25, 0.125, 7.0].map(f32::to_bits);
    assert!(with(true, false, true) == with(false, false, true));
    assert!(with(true, false, false) == with(false, false, false));
    let held = with(true, false, true);
    assert_eq!((given(&held, wild), given(&held, sound)), (AWAY, sound));
    // (written once, a corner's parts are given out by one lane behind a wait, which the run above does not do)
    let all = [(false, false), (false, true), (true, false), (true, true)].map(|(once, rtx50)| with(true, once, rtx50));
    assert!((0..4).all(|n| !all[..n].contains(&all[n])));
    #[cfg(windows)]
    if let Some(mut v) =
        crate::emit::validator::Validator::default_path().and_then(|p| crate::emit::validator::Validator::load(Some(&p)).ok())
    {
        all.into_iter().for_each(|mut dxil| v.validate(&mut dxil).unwrap());
    }
    let pixel = quad_gradients::tests::behind_a_branch();
    let key = |rtx50: bool, levels: bool| {
        let was = (held_corners::CARD.replace(Some(rtx50)), quad_gradients::tests::ON.replace(Some(levels)));
        let of = (crate::emit::translate(&pixel).unwrap().dxil, rules_for(&pixel));
        (held_corners::CARD.set(was.0), quad_gradients::tests::ON.set(was.1));
        of
    };
    assert!(key(true, true) == key(false, true) && key(true, false) == key(false, false));
    assert!(key(true, true).0 != key(true, false).0 && key(true, true).1 != key(true, false).1);
}
