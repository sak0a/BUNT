#![cfg(test)]
mod ledger;
mod packed;
use ledger::Ledger;
use std::sync::{atomic::AtomicUsize, mpsc};
use std::thread;

include!("cache.rs");

mod gate {
    #![allow(dead_code)]
    include!("gate.rs");

    static GATE: Gate = Gate::new();
    pub fn enter() -> impl Drop {
        GATE.enter("test translation", 1, || Some(8 << 30))
    }
    pub fn active() -> usize {
        GATE.state.lock().unwrap().active
    }
}

// The fixture supplies an explicit identity. Fail if migration ever activates.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
enum Identity {
    Current,
    Unsealed,
    BeforeRoadTest,
}
fn build(_: Identity) -> &'static [u8; 32] {
    panic!("unexpected identity lookup")
}
mod perf_flags {
    pub fn env_bool(_: &std::sync::OnceLock<bool>, _: &str, _: &str) -> bool {
        panic!("unexpected global cache")
    }
}
mod work {
    use super::AtomicU64;
    pub static PACKED_HITS: AtomicU64 = AtomicU64::new(0);
    pub static MIGRATED: AtomicU64 = AtomicU64::new(0);
}
const WATCHDOG: std::time::Duration = std::time::Duration::from_secs(5);
static EVENTS: OnceLock<mpsc::Sender<bool>> = OnceLock::new();
fn before_lock() {
    if let Some(tx) = EVENTS.get() {
        tx.send(thread::current().name() == Some("persistence"))
            .unwrap();
    }
}

// Use the production emitter and an artificial depth-only vertex layout.
// Two different signature rows exercise two distinct payloads.
fn shader(input: &[u8]) -> HostShader {
    use jaxe_shader::emit::{MeshEmu, MeshOutput, quad_mask_ps, unpack_vertex_shader};
    static GENERATED: [OnceLock<HostShader>; 2] = [const { OnceLock::new() }; 2];
    let row = usize::from(input == b"first");
    GENERATED[row]
        .get_or_init(|| {
            let layout = MeshEmu {
                threads: 32,
                max_vertices: 64,
                max_primitives: 64,
                vertex_dwords: 4,
                prim_dwords: 0,
                reads_group_id: false,
                prim_outputs: vec![],
                vertex_outputs: vec![MeshOutput {
                    name: "SV_Position".into(),
                    index: 0,
                    kind: 3,
                    comp: 9,
                    interp: 4,
                    row: Some(row as u32),
                    col: 0,
                    cols: 4,
                    dword_offset: 0,
                }],
            };
            let vertex = unpack_vertex_shader(&layout, None).unwrap();
            let generated = quad_mask_ps(&vertex).unwrap();
            let container = jaxe_shader::Container::parse(&generated.dxil).unwrap();
            assert!(container.part(jaxe_shader::FourCC::DXIL).is_some());
            println!(
                "Generated pixel shader with {} DXIL bytes",
                generated.dxil.len()
            );
            generated
        })
        .clone()
}
static TRANSLATED: AtomicUsize = AtomicUsize::new(0);
fn make(input: &[u8]) -> Result<HostShader, String> {
    TRANSLATED.fetch_add(1, Ordering::Relaxed);
    Ok(shader(input))
}
const ID: &str = "shader-quad-mask.dxil";
fn key(input: &[u8]) -> jaxe_pipeline::CacheKey {
    let mut prefix = vec![0; KEYED];
    prefix[33] = u8::from(jaxe_shader::emit::polaris()) << 1;
    prefix.extend_from_slice(input);
    jaxe_pipeline::CacheKey::new(
        &Translate {
            id: ID,
            translate: make,
            ran: AtomicBool::new(false),
        },
        &prefix,
    )
}

fn publish(cell: &OnceLock<HostShader>, cache: &Cache, queue: Option<&Ledger>, input: &[u8]) {
    let output = cell.get_or_init(|| {
        let _permit = gate::enter();
        match queue {
            None => cached(cache, ID, &[0; 32], false, false, &[0; 32], input, make),
            Some(q) => deferred(
                q, &q.cache, ID, &[0; 32], false, false, &[0; 32], input, make,
            ),
        }
        .unwrap()
    });
    assert_eq!(*output, shader(input));
}

#[test]
fn publication_and_drain() {
    let path = std::path::Path::new("snapshot.pack");
    let cache = Cache::open(std::env::current_dir().unwrap().join("loose")).unwrap();
    packed::init(path);
    let (tx, rx) = mpsc::channel();
    EVENTS.set(tx).unwrap();
    assert_ne!(shader(b"first").dxil, shader(b"other").dxil);
    let sync = OnceLock::new();
    thread::scope(|scope| {
        let lock = packed::hold();
        let worker = scope.spawn(|| publish(&sync, &cache, None, b"base"));
        assert!(!rx.recv_timeout(WATCHDOG).unwrap());
        assert_eq!(gate::active(), 1);
        assert!(sync.get().is_none());
        assert!(cache.path_for(&key(b"base")).is_file());
        drop(lock);
        worker.join().unwrap();
    });
    assert_eq!(gate::active(), 0);
    println!("sync: loose file ready, permit held, shader unavailable until pack unlocked");
    let q = Ledger::start(cache.clone(), 4, 65536).unwrap();
    let first = OnceLock::new();
    let other = OnceLock::new();
    thread::scope(|scope| {
        let lock = packed::hold();
        let (done, published) = mpsc::channel();
        let worker = scope.spawn(|| {
            publish(&first, &cache, Some(&q), b"first");
            let _ = done.send(()); // The supervisor can already be reporting a timeout.
            drop(done);
        });
        assert!(rx.recv_timeout(WATCHDOG).unwrap());
        if let Err(e) = published.recv_timeout(WATCHDOG) {
            drop(lock);
            panic!("first publication blocked: {e}");
        }
        worker.join().unwrap();
        assert_eq!(gate::active(), 0);
        assert_eq!(first.get(), Some(&shader(b"first")));

        let (done, published) = mpsc::channel();
        let more = scope.spawn(|| {
            // The first loose file exists before the writer attempts the lock.
            publish(&OnceLock::new(), &cache, Some(&q), b"first");
            publish(&other, &cache, Some(&q), b"other");
            publish(&other, &cache, Some(&q), b"other");
            assert_eq!(TRANSLATED.load(Ordering::Relaxed), 3);
            // A different cell misses again before its loose file exists.
            publish(&OnceLock::new(), &cache, Some(&q), b"other");
            assert_eq!(TRANSLATED.load(Ordering::Relaxed), 4);
            let _ = done.send(()); // The supervisor can already be reporting a timeout.
            drop(done);
        });
        if let Err(e) = published.recv_timeout(WATCHDOG) {
            drop(lock);
            panic!("unexpected early synchronous fallback: {e}");
        }
        more.join().unwrap();
        assert!(!cache.path_for(&key(b"other")).exists());
        let worker = scope.spawn(|| publish(&OnceLock::new(), &cache, Some(&q), b"full"));
        assert!(!rx.recv_timeout(WATCHDOG).unwrap());
        assert!(cache.path_for(&key(b"full")).is_file());
        assert_eq!(gate::active(), 1);
        drop(lock);
        worker.join().unwrap();
    });
    let s = q.drain();
    assert_eq!(
        (
            s.accepted,
            s.fallback,
            s.pending,
            s.bytes,
            s.store_errors,
            s.loose_writes
        ),
        (4, 1, 0, 0, 0, 4)
    );
    assert_eq!(rx.try_iter().count(), 3);
    println!(
        "queued: permit released, shared cell converted once, independent second cell missed, {s:?}"
    );

    // Both payloads fit separately. Their total exceeds the byte limit by one.
    // Re-append existing entries to avoid counting a new loose write.
    let payload = |input: &[u8]| {
        let k = key(input);
        (k, seal(k.bytes(), &encode(&shader(input))))
    };
    let (k1, a) = payload(b"first");
    let (k2, b) = payload(b"other");
    let cap = a.capacity() + b.capacity() - 1;
    assert!(a.capacity() <= cap && b.capacity() <= cap);
    let byte_q = Ledger::start(cache.clone(), 5, cap).unwrap();
    thread::scope(|scope| {
        let lock = packed::hold();
        let submit = scope.spawn(|| byte_q.send(k1, a, false));
        assert!(rx.recv_timeout(WATCHDOG).unwrap());
        submit.join().unwrap();
        let fallback = scope.spawn(|| byte_q.send(k2, b, false));
        assert!(!rx.recv_timeout(WATCHDOG).unwrap());
        drop(lock);
        fallback.join().unwrap();
    });
    let s = byte_q.drain();
    assert_eq!((s.accepted, s.fallback, s.pending, s.bytes), (1, 1, 0, 0));
    println!("active payload counted against {cap} bytes, {s:?}");
    // A translator error must never enter either persistence path.
    let rejected = Ledger::start(cache.clone(), 2, 65536).unwrap();
    let bad = deferred(
        &rejected,
        &cache,
        ID,
        &[0; 32],
        false,
        false,
        &[0; 32],
        b"invalid",
        |_| Err("invalid fixture".to_owned()),
    );
    assert!(bad.unwrap_err().contains("invalid fixture"));
    let stats = rejected.drain();
    assert_eq!((stats.accepted, stats.fallback), (0, 0));
    assert!(!cache.path_for(&key(b"invalid")).exists());
    let tiny = Ledger::start(cache.clone(), 5, 1).unwrap();
    publish(&OnceLock::new(), &cache, Some(&tiny), b"large");
    assert_eq!(tiny.drain().fallback, 1);

    let bad = key(b"loose-failure");
    let shard = cache.path_for(&bad).parent().unwrap().to_owned();
    assert!(!shard.exists());
    std::fs::write(shard, b"blocked").unwrap();
    let err = Ledger::start(cache.clone(), 2, 65536).unwrap();
    publish(&OnceLock::new(), &cache, Some(&err), b"loose-failure");
    assert_eq!(err.drain().store_errors, 1);
    assert!(!cache.path_for(&bad).exists());

    packed::fail_writes(path);
    let failed = Ledger::start(cache.clone(), 2, 65536).unwrap();
    publish(&OnceLock::new(), &cache, Some(&failed), b"pack-failure");
    assert_eq!(failed.drain().store_errors, 0);
    assert!(packed::disabled());
    // No writable pack and a different blocked shard. Publication still succeeds.
    let lost = key(b"both-failure");
    let blocked = cache.path_for(&lost).parent().unwrap().to_owned();
    assert!(!blocked.exists());
    std::fs::write(blocked, b"blocked").unwrap();
    let dual = Ledger::start(cache.clone(), 2, 65536).unwrap();
    let cell = OnceLock::new();
    publish(&cell, &cache, Some(&dual), b"both-failure");
    assert_eq!(cell.get(), Some(&shader(b"both-failure")));
    let s = dual.drain();
    assert_eq!(
        (
            s.accepted,
            s.pending,
            s.bytes,
            s.loose_writes,
            s.store_errors
        ),
        (1, 0, 0, 0, 1)
    );
    assert!(!cache.path_for(&lost).exists());
    packed::finish();
    // Re-run exactly the same input synchronously in a different, empty cache.
    let reference = Cache::open(std::env::current_dir().unwrap().join("reference")).unwrap();
    publish(&OnceLock::new(), &reference, None, b"other");
    let matched = key(b"other");
    assert_eq!(
        std::fs::read(reference.path_for(&matched)).unwrap(),
        std::fs::read(cache.path_for(&matched)).unwrap()
    );
    // A damaged loose entry must go through validation and repair.
    let repaired = Ledger::start(reference.clone(), 2, 65536).unwrap();
    let mut corrupt = std::fs::read(reference.path_for(&matched)).unwrap();
    corrupt[0] ^= 1;
    std::fs::write(reference.path_for(&matched), corrupt).unwrap();
    let before = TRANSLATED.load(Ordering::Relaxed);
    publish(&OnceLock::new(), &reference, Some(&repaired), b"other");
    assert_eq!(repaired.drain().accepted, 1);
    assert_eq!(TRANSLATED.load(Ordering::Relaxed), before + 1);
    assert_eq!(
        std::fs::read(reference.path_for(&matched)).unwrap(),
        std::fs::read(cache.path_for(&matched)).unwrap()
    );
    let mut data = std::fs::read(path).unwrap();
    let pack = packed::Pack::from_bytes(data.clone()).unwrap();
    data.pop();
    assert!(packed::Pack::from_bytes(data).is_none());
    assert!(PACK.set(Some(pack)).is_ok());
    let read = PACK.get().unwrap().as_ref().unwrap();
    let n = TRANSLATED.load(Ordering::Relaxed);
    for tag in [
        "base",
        "first",
        "other",
        "full",
        "large",
        "loose-failure",
        "pack-failure",
    ] {
        let input = tag.as_bytes();
        let k = key(input);
        let expected = seal(k.bytes(), &encode(&shader(input)));
        if tag != "loose-failure" {
            assert_eq!(std::fs::read(cache.path_for(&k)).unwrap(), expected);
        }
        if tag != "pack-failure" {
            let bytes = read.get(k.bytes()).unwrap();
            assert_eq!(bytes, expected);
            assert_eq!(
                decode(checked(k.bytes(), bytes).unwrap()),
                Some(shader(input))
            );
            assert!(checked(&[1; 32], bytes).is_none());
        }
        publish(&OnceLock::new(), &cache, None, input);
    }
    assert_eq!(TRANSLATED.load(Ordering::Relaxed), n);
    assert_eq!(work::PACKED_HITS.load(Ordering::Relaxed), 6);
    println!("reopen: 6 pack hits, one loose fallback, zero conversions, duplicate suppressed");
    assert!(read.get(lost.bytes()).is_none());
    publish(&OnceLock::new(), &cache, None, b"both-failure");
    assert_eq!(TRANSLATED.load(Ordering::Relaxed), n + 1);
    assert!(!cache.path_for(&lost).exists());
    println!(
        "dual failure: published, neither copy persisted, fresh reader converted again, {s:?}"
    );
}
