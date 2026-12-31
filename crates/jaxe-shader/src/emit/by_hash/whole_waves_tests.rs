use super::*;
use crate::emit::lower;
use crate::native::{
    ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource,
};

const PROBES: u64 = 0x8cb2_7ccf_2d50_c606;

/// Sets what decides for the test's thread, and puts it back.
fn with<R>(switch: bool, amd: bool, f: impl FnOnce() -> R) -> R {
    let was = (
        TEST_ON.replace(Some(switch)),
        lower::TEST_HOST_AMD.replace(Some(amd)),
    );
    let r = f();
    TEST_ON.set(was.0);
    lower::TEST_HOST_AMD.set(was.1);
    r
}

/// A compute program without anything its lanes share: v0 to the thread's own place in a buffer.
fn program(wave64: bool, threads: [u32; 3]) -> NativeProgram {
    let words = [
        0xBE85_0380u32, // s_mov_b32 s5, 0
        0xF408_0202,
        0xFA00_0000, // s_load_dwordx4 s[8:11], s[4:5], 0
        0x3402_0082, // v_lshlrev_b32_e32 v1, 2, v0
        0xE070_1000,
        0x8002_0001, // buffer_store_dword v0, v1, s[8:11], 0 offen
        0xBF81_0000, // s_endpgm
    ];
    let table = |root, user_data, slot, sgprs| RootParam {
        root,
        table_offset_dwords: 0,
        sgprs,
        base_register: 0,
        user_data,
        slot,
    };
    NativeProgram {
        stage: HwStage::Cs,
        wave64,
        vgprs: 4,
        layout: vec![
            table(RootType::Constants, 0, 0, 4),
            table(RootType::Table, 4, 1, 1),
        ],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        io: StageIo::Cs(ComputeIo {
            rsrc2: 6 << 1,
            threads,
        }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

/// The container of the program, translated as `hash`.
fn translated(hash: u64, wave64: bool, threads: [u32; 3]) -> Vec<u8> {
    let native = program(wave64, threads);
    let _hash = super::super::enter_hash(hash);
    let p = crate::ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = crate::structure::structure(&p).unwrap();
    let res = crate::resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let io = crate::io::raise(&p, &native).unwrap();
    lower::lower(&lower::Parts {
        native: &native,
        p: &p,
        st: &st,
        io: &io,
        res: &res,
        inputs: Vec::new(),
        outputs: Vec::new(),
        prims: Vec::new(),
        mesh_stride: 0,
        unused_texcoords: &[],
    })
    .expect("a translation")
    .dxil
}

/// The widths it tells the host: least and most. Its thread group is the console's own when nothing
/// but the speed asks for a width.
fn width(hash: u64, wave64: bool, threads: [u32; 3]) -> (u32, u32) {
    let dxil = translated(hash, wave64, threads);
    let container = crate::Container::parse(&dxil).unwrap();
    let psv = container.part(crate::FourCC::PSV0).unwrap().data;
    let dword = |at: usize| u32::from_le_bytes(psv[at..at + 4].try_into().unwrap());
    let width = (dword(20), dword(24));
    if width == (64, 64) || width == FREE {
        assert_eq!(
            [dword(40), dword(44), dword(48)],
            threads,
            "the group's shape"
        );
    }
    width
}

/// (The least and most of a container that leaves the width to the driver.)
const FREE: (u32, u32) = (0, u32::MAX);

#[test]
fn a_listed_program_tells_the_driver_64_lanes_only_when_asked() {
    assert_eq!(
        with(true, true, || width(PROBES, true, [8, 8, 1])),
        (64, 64)
    );
    assert_eq!(
        with(true, true, || width(PROBES, true, [128, 1, 1])),
        (64, 64),
        "two whole waves"
    );
    assert_eq!(
        with(false, true, || width(PROBES, true, [8, 8, 1])),
        FREE,
        "the switch is off"
    );
}

#[test]
fn nothing_else_asks_for_64_lanes() {
    assert_eq!(
        with(true, true, || width(PROBES + 1, true, [8, 8, 1])),
        FREE,
        "another program"
    );
    assert_eq!(
        with(true, true, || width(PROBES, true, [8, 4, 1])),
        FREE,
        "half a wave"
    );
    assert_eq!(
        with(true, true, || width(PROBES, true, [96, 1, 1])),
        FREE,
        "a wave and a half"
    );
    assert_eq!(
        with(true, false, || width(PROBES, true, [8, 8, 1])),
        FREE,
        "a card of another maker"
    );
    assert_ne!(
        with(true, true, || width(PROBES, false, [8, 8, 1])),
        (64, 64),
        "the console runs it in 32"
    );
    let forced = lower::with_forced_wave32(|| with(true, true, || width(PROBES, true, [8, 8, 1])));
    assert_ne!(forced, (64, 64), "forms for 32 lanes");
}

#[test]
fn only_the_listed_programs_get_a_key_of_their_own_and_only_when_asked() {
    let key = |switch: bool, amd: bool, hash: u64| {
        with(switch, amd, || {
            let mut f = super::super::Feed(blake3::Hasher::new());
            (feed(hash, &mut f), *f.0.finalize().as_bytes())
        })
    };
    let none = *blake3::Hasher::new().finalize().as_bytes();
    for &(hash, ..) in LISTED {
        let (fed, digest) = key(true, true, hash);
        assert!(fed && digest != none, "{hash:016x}");
        assert_eq!(key(false, true, hash), (false, none), "{hash:016x}, off");
        assert_eq!(
            key(true, false, hash),
            (false, none),
            "{hash:016x}, no Radeon"
        );
    }
    assert_eq!(key(true, true, PROBES + 1), (false, none));
}

/// Through the key every kept translation is asked by, of a container that parses.
#[test]
fn the_shader_cache_asks_for_the_key() {
    let container = translated(0, true, [8, 8, 1]);
    let hash = super::super::hash(&crate::Container::parse(&container).unwrap());
    let key = |listed: u64, switch: bool| {
        let was = TEST_LISTED.replace(listed);
        let key = with(switch, true, || crate::emit::rules_for(&container));
        TEST_LISTED.set(was);
        key
    };
    let plain = key(0, true);
    assert_ne!(key(hash, true), plain, "a listed program, asked");
    assert_eq!(key(hash, false), plain, "a listed program, not asked");
    assert_eq!(key(hash ^ 1, true), plain, "another program is listed");
}

#[test]
fn the_switch_is_off_unless_1_and_the_list_names_each_program_once() {
    for off in [None, Some(""), Some("0"), Some("64"), Some("on")] {
        assert!(!asked(off), "{off:?}");
    }
    assert!(asked(Some(" 1 ")));
    let mut hashes: Vec<u64> = LISTED.iter().map(|l| l.0).collect();
    hashes.sort_unstable();
    assert!(hashes.windows(2).all(|w| w[0] != w[1]));
    assert!(
        LISTED.iter().all(|&(_, narrow, wide)| wide < narrow),
        "faster in 64 lanes, each one"
    );
}
