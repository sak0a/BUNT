//! Substitute a CPU-only host. The instrumented logic itself comes from the kit.
#![allow(dead_code)]
extern crate self as jaxe_shader;
extern crate self as windows;

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
static HEAP_PICKS: Mutex<()> = Mutex::new(());
mod frame {
    pub fn current() -> u64 { 7 }
}
#[derive(Default)]
struct List {
    notes: Mutex<Vec<(String, Option<(u64, u64)>)>>,
    city: Mutex<Vec<city69::Row>>,
}
fn timing() -> bool { true }
fn dred_on() -> bool { true }
include!("hook.rs");
mod binding;
mod capture;
mod city69;
mod selection;
mod slot;
mod core {
    pub trait Interface {
        fn as_raw(&self) -> usize;
    }
}
impl core::Interface for usize {
    fn as_raw(&self) -> usize {
        *self
    }
}
mod emit {
    pub const USER_QUAD_MASK: u32 = 0x109;
    pub const SLOT_SHIFTS: u8 = 253;
    pub const SLOT_STRIDES: u8 = 255;
    pub fn host_is_amd_vendor() -> bool {
        true
    }
    pub fn host_is_amd() -> bool {
        true
    }
}
#[derive(PartialEq)]
enum HwStage {
    Ps,
}
struct Program {
    stage: HwStage,
    wave64: bool,
}
struct Container(u8);
struct Part {
    data: u8,
}
struct FourCC;
impl FourCC {
    const DXIL: Self = Self;
}
impl Container {
    fn parse(data: &[u8]) -> Result<Self, ()> {
        data.first().map(|n| Self(*n)).ok_or(())
    }
    fn part(&self, _: FourCC) -> Option<Part> {
        Some(Part { data: self.0 })
    }
}
fn native_programs(input: u8) -> Result<Vec<Program>, ()> {
    Ok(vec![Program {
        stage: HwStage::Ps,
        wave64: input == 64,
    }])
}

type This = usize;
#[derive(PartialEq)]
enum RootType {
    Other(u32),
    Constants,
    Table,
}
enum Root {
    Constants(Vec<u32>),
    Table,
}
enum Arg {
    Constants = 1,
    Srv = 2,
}
struct Had {
    words: Vec<u32>,
    kind: u8,
    value: u64,
}
struct Sent {
    had: [Vec<Had>; 2],
}
struct State {
    quad_bits: u32,
    host_pipeline: usize,
    host_roots: [usize; 2],
    host_heaps: [usize; 2],
    heaps: [usize; 2],
    graphics: Vec<Root>,
    sent: Sent,
}
struct HostPipeline {
    city: city69::Seen,
    pso: usize,
    mesh_emu: Option<()>,
    root: usize,
    stages: Vec<Stage>,
}
struct Shader {
    stage: &'static str,
    container: Vec<u8>,
}
struct Host {
    user_data: Vec<Word>,
    dxil: Vec<u8>,
}
struct Word {
    index: u32,
    slot: u8,
    dword: u32,
    root: RootType,
}
struct Translated {
    host: Host,
    replaced: bool,
}
struct Stage {
    shader: Shader,
    quad: bool,
    root_srvs: Vec<(u8, u32)>,
    user_data: Option<(u32, u32)>,
    t: Translated,
}
impl Stage {
    fn translated(&self) -> &Translated {
        &self.t
    }
}
fn stage() -> Stage {
    Stage {
        shader: Shader {
            stage: "pixel",
            container: vec![64],
        },
        quad: true,
        root_srvs: vec![(255, 1), (253, 2)],
        user_data: Some((0, 4)),
        t: Translated {
            host: Host {
                user_data: (0..2)
                    .map(|i| Word {
                        index: i,
                        slot: 0,
                        dword: i,
                        root: RootType::Constants,
                    })
                    .collect(),
                dxil: vec![42],
            },
            replaced: false,
        },
    }
}
struct Shifts {
    identity: capture::Identity,
    held: Vec<AtomicU8>,
}
struct HostHeap {
    sampler: bool,
    strides: Option<()>,
    count: u32,
    dynamic_base: u32,
    shifts: Option<((), (), Shifts)>,
    made: Mutex<Vec<u64>>,
    changed: Mutex<std::collections::HashSet<u32>>,
    buffer_views_frame: std::sync::atomic::AtomicU64,
    strides_held: Vec<AtomicU32>,
    city_width: Vec<AtomicU32>,
}
impl HostHeap {
    fn strides_gpu(&self) -> Option<u64> {
        Some(15)
    }
    fn shifts_gpu(&self) -> Option<u64> {
        Some(16)
    }
    fn existing69(&self) -> Option<&Self> {
        Some(self)
    }
    fn samplers(&self) -> bool {
        false
    }
}
mod descriptor {
    use super::*;
    pub(super) fn heap(id: This) -> &'static HostHeap {
        assert_eq!(id, 123);
        static HOST: std::sync::OnceLock<HostHeap> = std::sync::OnceLock::new();
        HOST.get_or_init(|| HostHeap {
            sampler: false,
            strides: Some(()),
            count: 1024,
            dynamic_base: 1025,
            shifts: Some((
                (),
                (),
                Shifts {
                    identity: capture::Identity::new(),
                    held: (0..1024).map(|_| AtomicU8::new(4)).collect(),
                },
            )),
            made: Mutex::new(vec![1 << 33; 1024]),
            changed: Mutex::default(),
            buffer_views_frame: std::sync::atomic::AtomicU64::new(7),
            strides_held: (0..1024).map(|_| AtomicU32::new(4)).collect(),
            city_width: (0..1024).map(|_| AtomicU32::new(2048)).collect(),
        })
    }
}

fn main() {
    let mut stages = vec![stage(), stage()];
    stages[1].t.host.user_data.push(Word {
        index: 3,
        root: RootType::Other(emit::USER_QUAD_MASK),
        slot: 0,
        dword: 0,
    });
    assert_eq!(selection::select(&stages, true, false).host, "probe");
    assert_eq!(selection::select(&stages, false, true).host, "pipeline");
    assert_eq!(selection::select(&stages[..1], false, false).host, "no_ps");
    stages[1].shader.container[0] = 32;
    assert_eq!(selection::select(&stages, false, false).host, "guest");
    stages[1].shader.container[0] = 64;
    stages[0].t.replaced = true;
    assert_eq!(selection::select(&stages, false, false).host, "replaced");
    stages[0].t.replaced = false;
    let selected = selection::select(&stages, false, false);
    assert_eq!(selected.host, "selected");
    assert!(selected.quad);
    let mut p = HostPipeline {
        city: selected,
        pso: 12,
        mesh_emu: None,
        root: 1,
        stages,
    };
    let packet = vec![510, u32::MAX, 0, 15];
    let mut state = State {
        quad_bits: 15,
        host_pipeline: 12,
        host_roots: [1, 0],
        host_heaps: [123, 0],
        heaps: [123, 0],
        graphics: vec![Root::Constants(packet.clone())],
        sent: Sent {
            had: [
                vec![
                    Had {
                        words: packet,
                        kind: 1,
                        value: 0,
                    },
                    Had {
                        words: vec![],
                        kind: 2,
                        value: 15,
                    },
                    Had {
                        words: vec![],
                        kind: 2,
                        value: 16,
                    },
                ],
                vec![],
            ],
        },
    };
    macro_rules! result {
        ($e:expr) => {
            assert_eq!(state.screen69(&p).host, $e)
        };
    }
    result!("bounded");
    city69::indirect(state.screen69(&p));
    state.quad_bits = 0;
    result!("roots");
    state.sent.had[0][0].words[3] = 0;
    result!("empty");
    state.sent.had[0][0].words[3] = 15;
    state.quad_bits = 15;
    state.host_pipeline = 33;
    result!("pipeline");
    state.host_pipeline = 12;
    state.host_roots[0] = 2;
    result!("roots");
    state.host_roots[0] = 1;
    p.stages[1].user_data = Some((0, 8));
    result!("roots");
    p.stages[1].user_data = Some((0, 4));
    p.stages[1].t.host.user_data[0].root = RootType::Table;
    result!("roots");
    p.stages[1].t.host.user_data[0].root = RootType::Constants;
    state.sent.had[0][0].words[1] = 0;
    result!("roots");
    state.sent.had[0][0].words[1] = u32::MAX;
    state.sent.had[0][2].value = 15;
    result!("heap");
    state.sent.had[0][2].value = 16;
    state.host_heaps[0] = 0;
    result!("heap");
    state.host_heaps[0] = 123;
    let host = descriptor::heap(123);
    for unavailable in [u64::MAX - 1, u64::MAX, 6] {
        host.buffer_views_frame.store(unavailable, Ordering::Release);
        result!("snapshot");
    }
    host.buffer_views_frame.store(7, Ordering::Release);
    host.changed.lock().unwrap().insert(1023);
    result!("snapshot");
    host.changed.lock().unwrap().remove(&1023);
    host.changed.lock().unwrap().insert(100);
    result!("bounded");
    {
        let _held = host.changed.lock().unwrap();
        result!("snapshot");
    }
    {
        let _held = HEAP_PICKS.lock().unwrap();
        result!("sweep");
    }
    result!("bounded");
    host.city_width[1023].store(2044, Ordering::Relaxed);
    result!("range");
    host.city_width[1023].store(0, Ordering::Relaxed);
    result!("view");
    host.city_width[1023].store(2048, Ordering::Relaxed);
    host.strides_held[1023].store(0, Ordering::Relaxed);
    result!("marker");
    host.strides_held[1023].store(4, Ordering::Relaxed);
    host.made.lock().unwrap()[1023] = 1;
    result!("snapshot");
    host.made.lock().unwrap()[1023] = 1 << 33;
    {
        let _held = host.made.lock().unwrap();
        result!("snapshot");
    }
    {
        let _copy = capture::Copying::begin();
        result!("snapshot");
    }
    result!("bounded");
    host.shifts.as_ref().unwrap().2.identity.invalidate();
    result!("snapshot");
    city69::test();
    println!(
        "PASS final PS selection, roots, clipped view, publication refusals, arithmetic, indirect joins and batch records"
    );
}
