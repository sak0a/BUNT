//! Some hundred programs made up by lot, and what the translator makes of them.
//!
//! [`crate::key_sources`] lets an older text stand in for a file of the translator that was changed,
//! so that nobody's shaders are prepared again. The numbers there are easily made to fit after any
//! edit, and then nothing tells that the shaders kept are no longer those the translator makes.
//! These digests do: they are of the translations themselves.
use super::{HwStage, NativeProgram, Parts, ResourceType, RootType, SigElement, StageIo, UsedResource};
use crate::native::{ComputeIo, RootParam, nvidia};
use crate::{io, ir, resource, structure};

const S_ENDPGM: u32 = 0xBF81_0000;

const fn s_mov_b32(to: u32, from: u32) -> u32 {
    0xBE80_0300 | to << 16 | from
}

const fn vop1(op: u32, to: u32, from: u32) -> u32 {
    0x7E00_0000 | to << 17 | op << 9 | from
}

const fn vop2(op: u32, to: u32, b: u32, a: u32) -> u32 {
    op << 25 | to << 17 | b << 9 | a
}

const fn vop3(op: u32, to: u32, a: u32, b: u32, c: u32) -> [u32; 2] {
    [0x35 << 26 | op << 16 | to, c << 18 | b << 9 | a]
}

struct Lot(u64);

impl Lot {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(n)) as u32
    }

    fn one_of<const N: usize>(&mut self, all: [u32; N]) -> u32 {
        all[self.below(N as u32) as usize]
    }

    /// A source: a root constant or one of v0 to v7.
    fn source(&mut self) -> u32 {
        if self.below(3) == 0 { self.below(4) } else { 256 + self.below(8) }
    }
}

/// One instruction: moves and conversions, sums, products and bit operations, multiply-adds fused
/// and not, scalar arithmetic, and with `lds` the group's shared memory.
fn instruction(lot: &mut Lot, lds: bool, code: &mut Vec<u32>) {
    match lot.below(if lds { 9 } else { 7 }) {
        0 => {
            let op = lot.one_of([1, 5, 6, 7, 8, 0x20, 0x21, 0x24, 0x2a, 0x33]);
            code.push(vop1(op, lot.below(8), lot.source()));
        }
        1 | 2 => {
            let op = lot.one_of([3, 4, 8, 0xf, 0x10, 0x16, 0x1a, 0x1b, 0x1c, 0x1d, 0x25, 0x2b]);
            code.push(vop2(op, lot.below(8), lot.below(8), lot.source()));
        }
        3 | 4 => {
            let op = lot.one_of([0x14b, 0x141, 0x14b, 0x36d]);
            code.extend(vop3(op, lot.below(8), 256 + lot.below(8), 256 + lot.below(8), lot.source()));
        }
        5 => {
            let op = lot.one_of([0, 1, 14, 16]);
            code.push(0x8000_0000 | op << 23 | (13 + lot.below(2)) << 16 | lot.below(4) << 8 | (13 + lot.below(2)));
        }
        6 => code.push(vop1(1, lot.below(8), 13 + lot.below(2))),
        // ds_write_b32 and ds_read_b32 at v6
        7 => code.extend([0xD834_0000 | lot.below(8) * 4, 6 | lot.below(8) << 8]),
        _ => code.extend([0xD8D8_0000 | lot.below(8) * 4, 6 | lot.below(6) << 24]),
    }
}

/// Up to five parts: straight on, behind a branch some lanes take, or in a loop closed by a jump
/// or by a test.
fn body(lot: &mut Lot, lds: bool, wave64: bool) -> Vec<u32> {
    let mut code = vec![s_mov_b32(13, 0x81), s_mov_b32(14, 0x82)];
    let to = |from: usize, code: &Vec<u32>| (from as i32 - (code.len() as i32 + 1)) as u32 & 0xffff;
    for _ in 0..1 + lot.below(5) {
        let mut part = Vec::new();
        for _ in 0..1 + lot.below(4) {
            instruction(lot, lds, &mut part);
        }
        let ahead = part.len() as u32;
        let s_add_u32_s12_1 = 0x800C_810C;
        match lot.below(4) {
            0 => {
                code.push(vop2(0x3e, 0xc1, lot.below(8), lot.below(4))); // v_cmp_lt_u32 vcc
                let (save, back) = if wave64 { (0xBE90_246A, 0xBEFE_0410) } else { (0xBE90_3C6A, 0xBEFE_0310) };
                code.extend([save, 0xBF88_0000 | ahead]); // s_and_saveexec, s_cbranch_execz
                code.extend(part);
                code.push(back);
            }
            1 => {
                code.push(s_mov_b32(12, 0x80));
                let start = code.len();
                // s_cmp_ge_u32 s12, s_cbranch_scc1 past the jump
                code.extend([s_add_u32_s12_1, 0xBF09_000C | lot.below(4) << 8, 0xBF85_0001 + ahead]);
                code.extend(part);
                code.push(0xBF82_0000 | to(start, &code));
            }
            2 => {
                code.push(s_mov_b32(12, 0x80));
                let start = code.len();
                code.push(s_add_u32_s12_1);
                code.extend(part);
                code.push(0xBF0A_000C | lot.below(4) << 8); // s_cmp_lt_u32 s12
                code.push(0xBF85_0000 | to(start, &code));
            }
            _ => code.extend(part),
        }
    }
    code
}

/// A compute program that stores v0, or a pixel program that writes v0 to v3 to its target. Root
/// constants in s0 to s3, a table in s4.
fn program(stage: HwStage, wave64: bool, body: Vec<u32>) -> NativeProgram {
    let compute = stage == HwStage::Cs;
    let mut code = vec![s_mov_b32(5, 0x80)];
    if compute {
        code.extend([0xF408_0202, 0xFA00_0000]); // s_load_dwordx4 s[8:11], s[4:5], 0
    }
    code.extend((0..4).map(|i| vop1(1, i + 1, i)));
    if compute {
        code.extend(vop3(0x365, 6, 193, 128, 0)); // v_mbcnt_lo_u32_b32 v6
    }
    code.extend(body);
    if compute {
        code.extend([0xE070_0000, 0x8002_0000]); // buffer_store_dword v0, s[8:11]
    } else {
        code.extend([0xF800_180F, 0x0302_0100]); // exp mrt0 v0..v3
    }
    code.push(S_ENDPGM);
    let root = |root, sgprs, user_data, slot| RootParam {
        root,
        table_offset_dwords: 0,
        sgprs,
        base_register: 0,
        user_data,
        slot,
    };
    NativeProgram {
        stage,
        wave64,
        vgprs: 16,
        layout: vec![root(RootType::Constants, 4, 0, 0), root(RootType::Table, 1, 4, 1)],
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
        io: if compute {
            StageIo::Cs(ComputeIo { rsrc2: 1 << 15 | 7 << 1, threads: [8, 8, 1] })
        } else {
            StageIo::Ps {
                inputs: Vec::new(),
                input_addr: 0,
                db_shader_control: 0,
                cb_shader_mask: 0xf,
                patches: Vec::new(),
            }
        },
        code: code.iter().flat_map(|w| w.to_le_bytes()).collect(),
    }
}

fn translated(native: &NativeProgram) -> Vec<u8> {
    let p = ir::build(&native.code, native.wave64, native.vgprs).unwrap();
    let st = structure::structure(&p).unwrap();
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).unwrap();
    let raised = io::raise(&p, native).unwrap();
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
    let parts = Parts {
        native,
        p: &p,
        st: &st,
        io: &raised,
        res: &res,
        inputs: Vec::new(),
        outputs: if native.stage == HwStage::Ps { vec![target] } else { Vec::new() },
        prims: Vec::new(),
        mesh_stride: 0,
        unused_texcoords: &[],
    };
    super::lower(&parts).unwrap_or_else(|e| panic!("{e}")).dxil
}

/// The stage, whether the console runs it in 64 lanes, whether the host has 32 at most, whether it
/// has shared memory.
const KINDS: [(HwStage, bool, bool, bool); 6] = [
    (HwStage::Cs, true, false, true),
    (HwStage::Cs, true, true, true),
    (HwStage::Cs, false, true, true),
    (HwStage::Cs, false, false, false),
    (HwStage::Cs, true, true, false),
    (HwStage::Ps, false, true, false),
];

/// By kind, the digest of 100 translations, on a Radeon or not.
fn digests(amd: bool) -> [String; 6] {
    super::TEST_HOST_AMD.set(Some(amd));
    KINDS.map(|(stage, wave64, host32, lds)| {
        super::TEST_HOST_WAVE32.set(Some(host32));
        let mut all = blake3::Hasher::new();
        for seed in 1..=100u64 {
            let mut lot = Lot(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            all.update(&translated(&program(stage, wave64, body(&mut lot, lds, wave64))));
        }
        all.finalize().to_hex()[..16].to_owned()
    })
}

#[test]
fn what_is_made_of_programs_by_lot_is_what_the_kept_shaders_hold() {
    // The switches of the translation are read once in a process, and go by the machine.
    const CHILD: &str = "TEST_MADE_UP_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        for (name, _) in std::env::vars_os().filter(|(n, _)| n.to_string_lossy().starts_with("JAXE_")) {
            child.env_remove(name);
        }
        let name = std::thread::current().name().unwrap().to_owned();
        child.args(["--exact", &name]).env(CHILD, "1").env("JAXE_JOIN_EDGES", "1").env("JAXE_UNIFORM_LOADS", "1");
        let out = child.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    // As v2026.12.31.5 made them (taken from its code, the same under Wine and without it).
    const RADEON: [&str; 6] = [
        "f3702bd40494de01",
        "84c7f03854ae2317",
        "8f3a53225958d46c",
        "65dc711fd4a3ce8d",
        "dd031037bac64cc0",
        "8f59da344da89d52",
    ];
    assert_eq!(
        digests(true),
        RADEON,
        "a Radeon's shaders are others now. If that is meant, the changed files must be in the key as they are: take \
         their entries out of key_sources.rs, with new digests here and there. New numbers alone would leave every \
         player with the shaders of before."
    );
    const NVIDIA: [&str; 6] = [
        "2cc9c25fb819e07e",
        "f44bfb4529dcb42d",
        "f3cf0d7fd3aa9346",
        "65dc711fd4a3ce8d",
        "324c8a1e1853b730",
        "ec289f6ed7df5ed2",
    ];
    assert_eq!(
        nvidia::with(nvidia::USER_ZERO | nvidia::SPLIT_LOOPS, || digests(false)),
        NVIDIA,
        "a mend of NVIDIA cards makes other shaders now. If a tester or a player has had a build with it, raise its \
         mark (by_hash.rs, `feed_nvidia`), and take the new digests here."
    );
}
