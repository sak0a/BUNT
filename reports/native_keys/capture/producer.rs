// Linux-only host adapter. The test supplies unmodified passrec.rs sections in OUT_DIR.
#![allow(dead_code, unused_variables)]
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

include!(concat!(env!("OUT_DIR"), "/writer.rs"));

mod tracing {
    macro_rules! discard {
        ($($t:tt)*) => {};
    }
    pub(crate) use discard as warn;
    pub(crate) use discard as debug;
}
type This = usize;
struct HostList(u64);
impl HostList {
    fn id(&self) -> u64 {
        self.0
    }
}
struct Shader {
    stage: &'static str,
    hash: String,
}
struct Stage {
    shader: Shader,
}
struct HostPipeline {
    stages: Vec<Stage>,
}
enum View {
    Constant(u64, u32),
    Other,
}
struct Named {
    stage: &'static str,
    slot: u32,
    entry: u32,
    view: View,
}

static TOGGLE: AtomicBool = AtomicBool::new(true);
static SUBMISSION: AtomicU64 = AtomicU64::new(71);
static PRESENTED: AtomicU64 = AtomicU64::new(15);
fn session_folder() -> Option<PathBuf> {
    Some(PathBuf::new())
}
mod queue {
    pub fn presented() -> u64 {
        super::PRESENTED.load(super::Relaxed)
    }
}
mod host {
    pub fn started() -> u64 {
        super::SUBMISSION.load(super::Relaxed)
    }
    pub fn read_title(_: *const u8, _: &mut [u8]) -> bool {
        panic!("unexpected host read")
    }
}
mod barriers {
    pub enum Wait {
        CopyAfter,
    }
    pub fn wait(_: &super::HostList, _: Wait) {
        panic!("unexpected copy")
    }
}
mod resource {
    pub struct HostTexture;
    pub fn host_copy_made(_: super::This) -> Option<super::Arc<HostTexture>> {
        panic!("unexpected texture request")
    }
}
fn texture_of(_: &View) -> Option<(usize, bool)> {
    panic!("unexpected texture request")
}
fn host_texture(_: usize, _: bool) -> Option<Arc<resource::HostTexture>> {
    unreachable!()
}
fn texture(
    _: &HostList,
    _: &Config,
    _: &Arc<resource::HostTexture>,
    _: &str,
    _: String,
    _: usize,
    _: u64,
    _: u64,
) -> TexCopy {
    unreachable!()
}
fn card_constants(
    _: &HostList,
    _: &Exec,
    _: usize,
    _: u64,
    _: u32,
    _: &mut bool,
) -> Result<Dest, &'static str> {
    panic!("unexpected constants request")
}
struct Entry {
    offset: u64,
    ordinal: Option<u64>,
    path: Option<PathBuf>,
    tail: String,
}
struct Chunk {
    entries: Vec<Entry>,
}
#[derive(Default)]
struct Alloc {
    chunks: Vec<Chunk>,
    consts: u32,
}
fn with_alloc<R>(f: impl FnOnce(&mut Alloc) -> R) -> R {
    f(&mut Alloc::default())
}
fn frame_turn(_: &mut Alloc, _: u64) {}

fn record(list: &HostList, mesh: &str, pixel: &str, command: &str) {
    let stage = |stage, hash: &str| Stage {
        shader: Shader {
            stage,
            hash: hash.to_owned(),
        },
    };
    let pipeline = HostPipeline {
        stages: vec![stage("mesh", mesh), stage("pixel", pixel)],
    };
    let token = before(
        list,
        &pipeline,
        || command.to_owned(),
        || {
            vec![Named {
                stage: "mesh",
                slot: 0,
                entry: 1,
                view: View::Constant(0x1000, 16),
            }]
        },
        &[123],
        Some((234, true)),
    );
    after(list, token);
}

fn main() {
    let a = HostList(31);
    let b = HostList(32);
    let tree = |list: &HostList, n| {
        record(
            list,
            "8f690b0f5dbbce02",
            "271a87c54ac648a5",
            &format!("mesh {n}"),
        )
    };
    clear(&a, 777, || "synthetic clear".to_owned());
    tree(&a, 5);
    tree(&a, 0);
    record(
        &b,
        "9bfc2a16c35cb95b",
        "6590393ed93ff071",
        "indirect kind 10 max 7 stride 12 at 0xdeadbeef",
    );
    record(&b, "9bfc2a16c35cb95b", "8a5351822b1a4929", "mesh 3");
    tree(&HostList(44), 99); // Never submitted.
    submitted(&HostList(77)); // Even a list without watched work advances the index.
    submitted(&b);
    PRESENTED.store(16, Relaxed);
    SUBMISSION.store(73, Relaxed);
    submitted(&a); // Recorded in 16, submitted in 17.
    SUBMISSION.store(74, Relaxed);
    submitted(&a); // No reset. Stock recorder has consumed the pending entry.
    tree(&HostList(45), 6);
    submitted(&HostList(45));
    let mut frames = lock(&FRAMES);
    for f in &mut frames.toggle {
        f.present = Some(if f.frame == 16 { 71 } else { 74 });
        f.host_present = f.present;
    }
    let text = index_text(
        frames.toggle.make_contiguous(),
        "continuous recording",
        "from frame 16",
        None,
        &[],
    );
    print!("{text}");
}
