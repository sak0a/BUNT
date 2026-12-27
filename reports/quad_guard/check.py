"""Compile a small Rust consumer of this checkout's quad preload and queue paths.

Python 3.10+ and rustc with edition 2024. No GPU or game required.
--before optionally runs the same scenarios against #43's original make.rs first.
Only use trusted checkouts. Source fragments are compiled and run locally.
"""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

PIPELINE = Path(__file__).resolve().parents[2] / "crates/jaxe-gpu/src/pipeline"
BEFORE = "2e054e62ad34ded2ed06280ead387604c7864d2c8e18fa67380724c6b56bdc7c"
BLOBS = "a3181e663baab5886d10fbe60be1e9ade03bdb79ade12d80cd3dea5077021f32"


def read(path, expected=None):
    text = path.read_text(encoding="utf-8")
    if expected and hashlib.sha256(text.encode()).hexdigest() != expected:
        raise ValueError(f"unexpected revision of {path.name}")
    return text


def section(text, start, end):
    if text.count(start) != 1:
        raise ValueError(f"review anchor {start!r}")
    i = text.index(start)
    return text[i:text.index(end, i + len(start))]


def source(text):
    def part(a, b):
        return section(text, a, b)

    # Real unasked graphics queue guard and tail. The middle of queue()
    # only applies to compute pipelines, which are excluded in this fixture.
    graphics_queue = (part("fn queue(p: &Arc<Pending>)", "    if p.computes() && !compute_all()")
                      + "    assert!(!p.computes());\n" + part("    start(p, QUEUED);\n    true", "\n}") + "\n}")
    parts = [
        PRELUDE, section(read(PIPELINE / "blobs.rs", BLOBS), "thread_local! {\n    /// This thread makes",
                         "/// Whether [`pipeline`] passed over"),
        STUBS,
        part("static PREWARMING:", "#[repr(C)]"),
        part("const MESH_COMMIT_FLOOR:", "fn mesh_guard_supported"),
        part("fn drawn_commit_headroom_low(", "fn parse_keep_drawn_pipelines("),
        part("fn keep_drawn_pipeline(key:", "\n}") + "\n}",
        part("fn should_keep_made(", "// SAFETY: D3D12 objects are free-threaded"),
        "impl Pending {",
        part("    fn with_key(", "    pub(super) fn attribute("),
        part("    fn make(&self, worker_pending:", "    /// Whether what a draw or dispatch"),
        "}",
        part("static SHARED:", "/// Schedules `p` for preloading"),
        graphics_queue,
        part("/// A quad mask needs its own host pipeline.", "fn listed()"),
        part("fn count_new(", "/// Starts the thread that shows"),
        part("const NOT_QUEUED:", "static DEMAND:"),
        "fn list(bases: &[Arc<Pending>], hot_order: Vec<String>, targets: bool) -> u64 {",
        part("            let hot_keys: HashSet<String>", "            // Pipelines actually drawn"),
        part("            let mode = quad_prewarm();", "            let target_sets:"),
        "let mut variants = 0; for p in bases {let variant = targets && mode == QuadPrewarm::Targets;",
        part("                if variant || take_exact_quad(", "            // Live creations"),
        "variants }",
        TESTS,
    ]
    return "\n".join(parts)


PRELUDE = r"""
#![allow(dead_code, unused_variables, unused_assignments)]
mod tracing {
    macro_rules! discard { ($($t:tt)*) => {{} }; }
    pub(crate) use discard as info;
    pub(crate) use discard as debug;
    pub(crate) use discard as warn;
}
mod work { pub struct Losses; }
mod blobs {
"""

STUBS = r"""
    pub fn hit(on_disk: bool) -> bool {
        if on_disk && WARMING.get().0 { WARMING.set((true, true)); true } else { false }
    }
}
mod created {
    pub fn quads() -> std::collections::HashSet<String> {
        (0..65).map(|i| format!("base{i}")).collect()
    }
}
fn skipped_shader(shaders: &[std::sync::Arc<make::Shader>]) -> Option<&str> {
    shaders.iter().find(|s| s.blocked).map(|s| s.stage)
}
mod make {
use super::tracing;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Barrier, Mutex, Condvar, OnceLock};
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicBool, Ordering};
use std::time::Instant;
use Ordering::Relaxed;

macro_rules! counters {
    ($($name:ident),*) => { $(static $name: AtomicU64 = AtomicU64::new(0);)* };
}
counters!(KEPT_FOR_DRAWS, KEPT_HOT, KEPT_COMPUTE, ENQUEUED, RELEASED, MADE_FOR_DRIVER,
          FINISHED, WAITING, COMPUTE_PENDING, PEAK, SAMPLES, CALLS, HOST_ENTRIES);
static DONE: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());
const LOW: u64 = 1 << 30;
const UNKNOWN: u64 = u64::MAX;
static ROOM: AtomicU64 = AtomicU64::new(8 << 30);
static BLOB: AtomicBool = AtomicBool::new(false);
static FAIL: AtomicBool = AtomicBool::new(false);
static DROP_ROOM: AtomicBool = AtomicBool::new(false);
static PAUSE: AtomicBool = AtomicBool::new(false);
static BARRIER: OnceLock<Barrier> = OnceLock::new();
fn sync() { BARRIER.get_or_init(|| Barrier::new(2)).wait(); }
fn system_commit() -> Option<(u64, u64)> {
    SAMPLES.fetch_add(1, Relaxed);
    let room = ROOM.load(Relaxed);
    (room != UNKNOWN).then(|| (16 << 30, (16 << 30) + room))
}
fn keep_drawn_pipelines_enabled() -> bool {false}
fn drawn_before(_: &str) -> bool {panic!("retention off")}
fn warms_driver(_: bool, _: &str) -> bool {false}
fn warm_compute_enabled() -> bool {false}
fn nvidia_mesh_headroom() -> Option<u64> {
    (std::env::args().nth(1).unwrap() == "mesh_guard").then_some(0)
}
fn workers() -> bool {std::env::args().nth(1).unwrap() != "inline"}
fn say_drained() {}
fn left_out(_: &[Arc<Shader>]) -> Option<&'static str> {None}
fn ret_b_worker(_: &Arc<Pending>, _: &str) {panic!("unexpected relay")}
fn quad_key(k: &str) -> String { format!("quad-{k}") }
pub struct Shader { pub stage: &'static str, pub blocked: bool }
pub struct GraphicsState;
struct HostPipeline;
impl HostPipeline {
    fn new(_: &[Arc<Shader>], g: Option<&GraphicsState>, quad: bool) -> Option<Self> {
        assert!(quad && g.is_some());
        HOST_ENTRIES.fetch_add(1, Relaxed);
        if super::blobs::hit(BLOB.load(Relaxed)) { return None; }
        CALLS.fetch_add(1, Relaxed);
        if PAUSE.swap(false, Relaxed) { sync(); sync(); }
        if DROP_ROOM.load(Relaxed) { ROOM.store(LOW, Relaxed); }
        (!FAIL.swap(false, Relaxed)).then_some(Self)
    }
}
"""

TESTS = r"""
fn base(i: usize, stage: &'static str) -> Arc<Pending> {
    let stages = match stage {
        "empty" => vec![],
        "mixed" => vec!["mesh", "compute"],
        _ => vec![stage],
    };
    let blocked = std::env::args().nth(1).unwrap() == "skip";
    let shaders = stages.into_iter().map(|stage| Arc::new(Shader{stage, blocked})).collect();
    Arc::new(Pending::with_key(shaders, Some(Box::new(GraphicsState)), format!("base{i}")))
}

fn ask(p: &Arc<Pending>) {
    // The demand handoff from ready(). Do not wait on a worker from here.
    p.asked.store(1, Relaxed);
    if p.made.get().is_none() { start(p, REQUESTED); }
}

fn run(p: &Arc<Pending>) {
    let Some(Work::Pipeline(work)) = the_queue().lock().unwrap().pop(0) else {
        panic!("no queued pipeline")
    };
    assert!(Arc::ptr_eq(&work, p));
    work.make(Some(&work));
    finished(&work);
}

fn deferred(q: &Arc<Pending>) {
    assert!(q.warmed.load(Relaxed));
    assert_eq!(q.queue_state.load(Relaxed), NOT_QUEUED);
    assert!(q.made.get().is_none());
    assert_eq!(WAITING.load(Relaxed), 0);
    assert_eq!(KEPT_HOT.load(Relaxed), 0);
    assert!(!queue(q));
    ask(q);
    assert_eq!(q.queue_state.load(Relaxed), REQUESTED);
    run(q);
    assert!(matches!(q.made.get(), Some(Some(_))));
}

fn check(case: &str, old: bool) {
    let stage = match case {
        "empty" => "empty", "mixed" => "mixed", "pixel" => "pixel", _ => "mesh",
    };
    let p = base(0, stage);
    let q = shared(Pending::quad_of(&p));
    let hot = vec![q.key.clone()];
    let schedule = || list(std::slice::from_ref(&p), hot.clone(), false);
    match case {
        "startup" => {
            ROOM.store(LOW, Relaxed);
            let bases: Vec<_> = (0..64).map(|i| base(i, "mesh")).collect();
            let variants: Vec<_> = bases.iter().map(|b| shared(Pending::quad_of(b))).collect();
            let queued = list(&bases, variants.iter().map(|v| v.key.clone()).collect(), false);
            assert_eq!(queued, if old {64} else {0});
            for v in variants.iter().take(queued as usize) { run(v); }
            assert_eq!(KEPT_HOT.load(Relaxed), queued);
            assert_eq!(CALLS.load(Relaxed), queued);
            assert_eq!(DRAWN_COMMIT_LOW.load(Relaxed), old);
        }
        "unknown" | "below" | "floor" | "sticky" => {
            ROOM.store(match case {
                "unknown" => UNKNOWN,
                "below" => (4 << 30)-1,
                _ => 4 << 30,
            }, Relaxed);
            DRAWN_COMMIT_LOW.store(case == "sticky", Relaxed);
            let admit = case == "floor" || (old && case != "sticky");
            assert_eq!(schedule(), u64::from(admit));
            if admit { run(&q); }
            assert_eq!(CALLS.load(Relaxed), u64::from(admit));
        }
        "off" | "zero_cap" | "no_resident" | "offline" => {
            PREWARMING.store(case == "offline", Relaxed);
            assert_eq!(schedule(), 0);
            assert_eq!(SAMPLES.load(Relaxed), 0);
        }
        "empty" | "mixed" | "pixel" | "skip" => {
            let admitted = old && matches!(case, "mixed" | "pixel");
            assert_eq!(schedule(), u64::from(admitted));
            assert_eq!(q.preload_resident.load(Relaxed), old);
            if admitted { run(&q); }
            assert_eq!(CALLS.load(Relaxed), u64::from(admitted));
        }
        "mesh_guard" => {
            assert_eq!(schedule(), 1);
            run(&q);
            assert_eq!(HOST_ENTRIES.load(Relaxed), 0);
            deferred(&q);
        }
        "inline" => {
            FAIL.store(true, Relaxed);
            assert_eq!(schedule(), 1);
            assert_eq!(q.made.get().is_none(), !old);
            ask(&q);
            assert_eq!(q.made.get().unwrap().is_none(), old);
            assert_eq!(CALLS.load(Relaxed), if old {1} else {2});
        }
        "legacy" | "legacy_failure" => {
            ROOM.store(LOW, Relaxed);
            FAIL.store(case == "legacy_failure", Relaxed);
            assert_eq!(list(&[p], hot, true), 1);
            run(&q);
            assert_eq!(SAMPLES.load(Relaxed), 0);
            assert_eq!(q.made.get().unwrap().is_none(), case == "legacy_failure");
        }
        "history" => {
            let other = base(1, "mesh");
            let absent = base(65, "mesh");
            p.warmed.store(true, Relaxed);
            let entries = [p.clone(), p.clone(), other, absent.clone()];
            assert_eq!(list(&entries, vec![q.key.clone(), quad_key(absent.key())], false), 1);
            run(&q);
            assert!(matches!(q.made.get(), Some(Some(_))));
            assert_eq!(CALLS.load(Relaxed), 1);
        }
        "after_queue" | "after_unknown" | "blob_hit" | "blob_miss" => {
            assert_eq!(schedule(), 1);
            if case.starts_with("blob") {
                DRAWN_COMMIT_LOW.store(true, Relaxed);
                BLOB.store(case == "blob_hit", Relaxed);
            }
            ROOM.store(if case == "after_unknown" {UNKNOWN} else {LOW}, Relaxed);
            run(&q);
            assert_eq!(HOST_ENTRIES.load(Relaxed), u64::from(old));
            assert_eq!(CALLS.load(Relaxed), u64::from(old && case != "blob_hit"));
            if old && case.starts_with("after") {
                assert!(matches!(q.made.get(), Some(Some(_))));
            } else {
                deferred(&q);
            }
        }
        "after_build" => {
            assert_eq!(schedule(), 1);
            DROP_ROOM.store(true, Relaxed);
            run(&q);
            assert_eq!(CALLS.load(Relaxed), 1);
            if old { assert!(matches!(q.made.get(), Some(Some(_)))); }
            else { deferred(&q); }
        }
        "failed" | "failed_low" => {
            assert_eq!(schedule(), 1);
            DRAWN_COMMIT_LOW.store(case == "failed_low", Relaxed);
            FAIL.store(true, Relaxed);
            run(&q);
            if old {
                ask(&q);
                assert!(matches!(q.made.get(), Some(None)));
                assert_eq!(CALLS.load(Relaxed), 1);
            } else {
                let attempts = u64::from(case == "failed");
                assert_eq!(CALLS.load(Relaxed), attempts);
                FAIL.store(false, Relaxed);
                deferred(&q);
                assert_eq!(CALLS.load(Relaxed), attempts + 1);
            }
        }
        "demand" | "demand_failure" => {
            assert_eq!(schedule(), 1);
            ROOM.store(LOW, Relaxed);
            ask(&q);
            FAIL.store(case == "demand_failure", Relaxed);
            run(&q);
            ask(&q);
            assert_eq!(q.made.get().unwrap().is_none(), case == "demand_failure");
            assert_eq!(CALLS.load(Relaxed), 1);
        }
        "race_success" | "race_failure" => {
            assert_eq!(schedule(), 1);
            let fail = case == "race_failure";
            FAIL.store(fail, Relaxed);
            DROP_ROOM.store(true, Relaxed);
            PAUSE.store(true, Relaxed);
            std::thread::scope(|s| {
                s.spawn(|| run(&q));
                sync();
                ask(&q); // Worker is inside its first simulated host creation.
                assert_eq!(WAITING.load(Relaxed), 1);
                sync();
            });
            assert_eq!(q.made.get().unwrap().is_none(), old && fail);
            assert_eq!(CALLS.load(Relaxed), 1 + u64::from(fail && !old));
            assert_eq!(ENQUEUED.load(Relaxed), 1);
        }
        _ => panic!("unknown case"),
    }
    assert!(the_queue().lock().unwrap().pop(0).is_none());
    assert_eq!(WAITING.load(Relaxed), 0);
    assert_eq!(ENQUEUED.load(Relaxed), FINISHED.load(Relaxed));
    println!("{case} jobs={} host_entries={} creations={} kept_hot={} samples={}",
             FINISHED.load(Relaxed), HOST_ENTRIES.load(Relaxed), CALLS.load(Relaxed),
             KEPT_HOT.load(Relaxed), SAMPLES.load(Relaxed));
}

pub fn main() {
    check(&std::env::args().nth(1).unwrap(), cfg!(original));
}
}

fn main() {make::main();}
"""

CASES = """
startup unknown below floor sticky off zero_cap no_resident offline legacy history
after_queue after_unknown blob_hit blob_miss after_build failed failed_low
demand demand_failure race_success race_failure
empty mixed pixel skip mesh_guard inline legacy_failure
""".split()


def exercise(path, original):
    text = read(path, BEFORE if original else None)
    label = "original" if original else "candidate"
    print(label, hashlib.sha256(text.encode()).hexdigest(), flush=True)
    with TemporaryDirectory() as work:
        main = Path(work) / "check.rs"
        main.write_text(source(text), encoding="utf-8")
        exe = main.with_suffix(".exe" if os.name == "nt" else "")
        flags = ["--cfg", "original"] if original else []
        subprocess.run(["rustc", "--edition=2024", "-Dwarnings", *flags, main, "-o", exe], check=True)
        for case in CASES:
            env = dict(os.environ, JAXE_QUAD_PREWARM={"off": "0", "legacy": "1",
                                                      "legacy_failure": "1"}.get(case, "exact"),
                       JAXE_PRELOAD_HOT_MAX="0" if case == "zero_cap" else "128",
                       JAXE_PRELOAD_RESIDENT="0" if case == "no_resident" else "1")
            subprocess.run([exe, case], env=env, timeout=15, check=True)
    print(label, len(CASES), "scenarios passed", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, help="make.rs with #43's unmodified diff applied")
    args = parser.parse_args()
    if args.before:
        exercise(args.before, True)
    exercise(PIPELINE / "make.rs", False)
