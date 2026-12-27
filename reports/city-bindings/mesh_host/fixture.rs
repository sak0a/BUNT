#![allow(dead_code, non_snake_case, unused)]
extern crate self as jaxe_shader;
extern crate self as shader_cache;
// +TYPES
// +CODEC
// +ROOTS
macro_rules! once {
    ($($x:tt)*) => {};
}
mod tablefill {
    pub enum N {
        RootConstantsSame,
        RootConstants,
    }
    pub fn add(_: N, _: u32) {}
}
#[derive(Default)]
struct HostList {
    list: Sink,
}
#[derive(Default)]
struct Sink(std::cell::RefCell<Vec<Vec<u32>>>);
impl Sink {
    unsafe fn SetComputeRoot32BitConstants(&self, _: u32, _: u32, _: *const (), _: u32) {
        panic!()
    }
    unsafe fn SetGraphicsRoot32BitConstants(
        &self,
        param: u32,
        n: u32,
        data: *const (),
        offset: u32,
    ) {
        assert_eq!((param, offset), (3, 0));
        assert!(n == 8 || n == 4);
        self.0
            .borrow_mut()
            .push(unsafe { std::slice::from_raw_parts(data.cast::<u32>(), n as usize) }.to_vec());
    }
}
struct Heap {
    start: u64,
}
#[derive(Default)]
struct Scratch {
    values: Vec<u32>,
}
#[derive(Default)]
struct State {
    graphics: Vec<Root>,
    compute: Vec<Root>,
    scratch: Scratch,
    sent: Sent,
    upload_blocks: (),
    upload_min: (),
    upload_max: (),
    memo: (),
}
struct Stage {
    user_data: Option<(u32, u32)>,
}
struct Translated<'a> {
    host: &'a HostShader,
}
struct Plan {
    mesh_fields: bool,
}
struct TscAdd<'a>(&'a u32, u32);
const SC_STATS: [u32; 2] = [0; 2];
fn rec_tsc() -> u32 {
    0
}
fn view_bias_memo(_: &[Root], _: &(), _: (), _: (), _: u8, _: &mut ()) -> u32 {
    panic!()
}
impl State {
    // +METHODS
    fn host_word(&self, _: bool, kind: u32, _: u8, _: u32, _: Option<&()>) -> u32 {
        assert!(matches!(kind, USER_MESH_SLOT | USER_MESH_ORIGIN));
        const USER_VIEW_ADDRESS: u32 = 0x101;
        // +OLDHOST
        panic!("unexpected host word")
    }
    fn heap_of(&self, _: u64) -> Option<Heap> {
        None
    }
    #[cfg(feature = "city-root-predecode")]
    fn legacy(&mut self, list: &HostList, host: &HostShader) {
        let t = Translated { host };
        let stage = Stage {
            user_data: Some((3, host.user_data_dwords())),
        };
        let (compute, host_compute) = (false, false);
        let memory: Option<()> = None;
        let made = [(2u8, 33u32)];
        // +LEGACY
    }
    fn bind(&mut self, list: &HostList, host: &HostShader) {
        let t = Translated { host };
        let stage = Stage {
            user_data: Some((3, host.user_data_dwords())),
        };
        #[cfg(feature = "city-root-predecode")]
        let plan = Plan {
            mesh_fields: mesh_fields(host),
        };
        let (compute, host_compute) = (false, false);
        let memory: Option<()> = None;
        let made = [(2u8, 33u32)];
        // +BIND
    }
}
fn replacement(host: &HostShader) -> HostShader {
    // +REPLACEMENT
    with
}
fn control(top: u32) -> HostShader {
    HostShader {
        stage: HwStage::Ms,
        dxil: vec![0xdb, 0, 5],
        user_data: vec![
            UserData {
                index: 1,
                slot: 0,
                root: RootType::Constants,
                dword: 1,
            },
            UserData {
                index: top,
                slot: 2,
                root: RootType::Table,
                dword: 0,
            },
        ],
        samplers: vec![],
        static_samplers: vec![],
        root_cbvs: vec![],
        root_srvs: vec![],
        root_uavs: vec![],
        root_indexed_views: vec![],
        half_views: vec![],
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: vec![],
        slot_views: vec![],
        mesh_emu: None,
    }
}
#[cfg(feature = "city-root-predecode")]
fn main() {
    emitted_words();
    for prefix in [true, false] {
        let mut old = control(4);
        if prefix {
            old.user_data.insert(
                0,
                UserData {
                    index: 0,
                    slot: 0,
                    root: RootType::Constants,
                    dword: 0,
                },
            );
        }
        assert_eq!(decode(&encode(&old)).unwrap(), old);
        std::fs::write("control", encode(&old)).unwrap();
        let mut h = old.clone();
        h.user_data.extend([
            UserData {
                index: 6,
                slot: 0,
                dword: 1,
                root: RootType::Other(USER_MESH_SLOT),
            },
            UserData {
                index: 7,
                slot: 0,
                dword: 1,
                root: RootType::Other(USER_MESH_ORIGIN),
            },
        ]);
        assert_eq!(replacement(&h), old);
        assert_eq!((h.user_data_dwords(), old.user_data_dwords()), (8, 8));
        let mut state = State::default();
        let list = HostList::default();
        state.set_constants(false, 0, &[u32::MAX], 1);
        state.legacy(&list, &h);
        state.bind(&list, &h);
        let packets = list.list.0.borrow();
        assert_eq!(packets.len(), 2);
        assert_eq!(packets[0][1], u32::MAX);
        assert_eq!(&packets[0][6..], &[0, 0]);
        assert_eq!(&packets[1][6..], &[1023, 2097136]);
        let blob = encode(&h);
        std::fs::write("candidate", &blob).unwrap();
        assert_eq!(decode(&blob).unwrap(), h);
        let mut bad = blob.clone();
        bad[..4].copy_from_slice(b"VSH1");
        assert!(decode(&bad).is_none());
        for i in 0..blob.len() {
            assert!(decode(&blob[..i]).is_none());
        }
        for test in 0..16 {
            let mut s = h.clone();
            let u = &mut s.user_data[usize::from(prefix)..];
            match test {
                0 => s.stage = HwStage::Cs,
                1 => u[0].root = RootType::Table,
                2 => u[0].slot = 1,
                3 => u[0].dword = 0,
                4 => u[1].index = 3,
                5 => u[1].index = 6,
                6 => u[2].slot = 3,
                7 => u[3].dword = 2,
                8 => u.swap(2, 3),
                9 => u.swap(0, 1),
                10 => {
                    s.user_data.pop();
                }
                11 => s.user_data.truncate(2),
                12 => u[1].index = 5,
                13 => u[1].slot = 1,
                14 => u[1].dword = 1,
                _ => s.user_data.insert(1, s.user_data[0]),
            }
            assert!(!mesh_fields(&s));
            let mut raw = encode(&s);
            raw[..4].copy_from_slice(b"VMP1");
            assert!(decode(&raw).is_none());
        }
        let mut s = State::default();
        let l = HostList::default();
        s.set_constants(true, 0, &[99], 1);
        s.bind(&l, &h);
        s.bind(&l, &h);
        assert_eq!(l.list.0.borrow().len(), 1);
        assert_eq!(l.list.0.borrow()[0][1], 0);
        set(&mut s.graphics, 0, Root::Table(42));
        s.bind(&l, &h);
        s.set_constants(false, 0, &[0], 0);
        s.bind(&l, &h);
        assert_eq!(l.list.0.borrow().len(), 1);
        s.set_constants(false, 0, &[7], 27);
        let mut rng = 7u32;
        for i in 0..32768 {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            s.set_constants(false, 0, &[rng], 1);
            s.bind(&l, &h);
            s.bind(&l, &h);
            let packets = l.list.0.borrow();
            assert_eq!(packets.len(), i + 2);
            let mut expected = [0u32; 8];
            expected[1] = rng;
            expected[4] = 33;
            expected[6] = rng % 1024;
            expected[7] = (rng / 1024 % 131072) * 16;
            assert_eq!(packets.last().unwrap(), &expected);
            assert_eq!(s.user_value(false, 0, RootType::Constants, 27), 7);
        }
        s.sent.begin(false);
        s.bind(&l, &h);
        s.sent.forget(false, 3);
        s.bind(&l, &h);
        s.bind(&l, &old);
        assert_eq!(l.list.0.borrow().len(), 32772);
        assert_eq!(&l.list.0.borrow().last().unwrap()[6..], &[0, 0]);
    }
    for raw in 0u32..1 << 27 {
        let word = std::hint::black_box(raw | ((raw % 32) << 27));
        assert_eq!(mesh_address(word), [raw % 1024, raw / 1024 * 16]);
    }
    println!(
        "enabled: 134217728 field pairs, 65536 changed roots/repeats, 2 layouts, 32 invalid tagged records, truncations, replacement and reset checks passed"
    );
}
#[cfg(not(feature = "city-root-predecode"))]
fn main() {
    let old = control(4);
    assert_eq!(std::fs::read("control").unwrap(), encode(&old));
    let mut tagged = std::fs::read("candidate").unwrap();
    assert!(decode(&tagged).is_none());
    tagged[..4].copy_from_slice(b"VSH1");
    assert!(decode(&tagged).is_none());
    let mut s = State::default();
    let l = HostList::default();
    s.set_constants(false, 0, &[u32::MAX], 1);
    s.bind(&l, &old);
    s.bind(&l, &old);
    assert_eq!(
        l.list.0.borrow().as_slice(),
        &[vec![0, u32::MAX, 0, 0, 33, 0, 0, 0]]
    );
    println!(
        "disabled: unchanged ordinary encoding, candidate rejected and repeated bind deduplicated"
    );
}

#[cfg(feature = "city-root-predecode")]
fn emitted_words() {
    for arg in std::env::args_os().skip(1) {
        let path = std::path::Path::new(&arg);
        let mut h = control(4);
        h.dxil = std::fs::read(path.with_extension("dxil")).unwrap();
        assert_eq!(&h.dxil[..4], b"DXBC");
        h.user_data = std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| {
                let v: Vec<_> = line.split_whitespace().collect();
                assert_eq!(v.len(), 4);
                let root = match v[2] {
                    "Constants" => RootType::Constants,
                    "Table" => RootType::Table,
                    "Other(266)" => RootType::Other(USER_MESH_SLOT),
                    "Other(267)" => RootType::Other(USER_MESH_ORIGIN),
                    _ => panic!("unknown fixture kind {line}"),
                };
                UserData {
                    index: v[0].parse().unwrap(),
                    slot: v[1].parse().unwrap(),
                    root,
                    dword: v[3].parse().unwrap(),
                }
            })
            .collect();
        let marker = h.user_data.iter().any(mesh_marker);
        assert_eq!(mesh_fields(&h), marker);
        assert!(h.user_data_dwords() == 8 || (!marker && h.user_data_dwords() == 4));
        let cached = decode(&encode(&h)).unwrap();
        assert_eq!(cached, h);
        let mut s = State::default();
        let list = HostList::default();
        for word in [0u32, 1, 1023, 1024, 0x76543210, u32::MAX] {
            s.set_constants(false, 0, &[17, word], 0);
            s.bind(&list, &h);
            s.bind(&list, &cached);
            let captured = list.list.0.borrow();
            let packet = captured.last().unwrap();
            if packet.len() == 8 {
                assert_eq!(packet[4], 33);
            }
            if marker {
                assert_eq!(packet[1], word);
                assert_eq!(&packet[6..], &[word % 1024, word / 1024 % 131072 * 16]);
            } else {
                if packet.len() == 8 {
                    assert_eq!(&packet[6..], &[0, 0]);
                }
            }
        }
        if marker {
            assert_eq!(list.list.0.borrow().len(), 6);
        }
    }
}
