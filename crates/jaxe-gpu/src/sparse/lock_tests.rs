//! What the lock of all reserved buffers is held around, seen from a device that stands in for
//! the host's: it is told of every heap made and let go of, and asks for the lock then.

use super::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicUsize};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_NOINTERFACE, E_OUTOFMEMORY, S_OK};
use windows::core::{GUID, HRESULT, IUnknown_Vtbl};

/// The size of a chunk here: the largest piece a heap is cut into, and the heap made for it is
/// as large, so that a chunk needs a heap of its own.
const CHUNK: u64 = 32 << 20;

/// Heaps made and gone again, and those of these calls made with the lock held by their thread.
static MADE: AtomicUsize = AtomicUsize::new(0);
static GONE: AtomicUsize = AtomicUsize::new(0);
static LOCKED: AtomicUsize = AtomicUsize::new(0);

/// What the next heap's making does first, and what it answers.
type Step = Box<dyn FnOnce() -> HRESULT + Send>;
static NEXT: Mutex<Option<Step>> = Mutex::new(None);

/// One of these tests at a time: they share the heaps' pool and the counts.
static ALONE: Mutex<()> = Mutex::new(());

/// The host destroys objects and makes heaps here. Another thread may have the lock for a
/// moment; this one has it if it does not come free.
fn driver_call() {
    if LOCKED.load(Ordering::Relaxed) > 0 {
        return;
    }
    let until = Instant::now() + Duration::from_secs(5);
    while matches!(SPARSE.try_lock(), Err(std::sync::TryLockError::WouldBlock)) {
        if Instant::now() > until {
            LOCKED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        std::thread::yield_now();
    }
}

/// A heap or a buffer: a count of its holders. (The first holds a device's place too.)
#[repr(C)]
struct Object {
    table: *const c_void,
    holders: AtomicU32,
    heap: bool,
}

const METHODS: usize = size_of::<ID3D12Device_Vtbl>() / size_of::<usize>();

/// A table of methods for all of them, those of [`Object`] first.
struct Table([usize; METHODS]);
static TABLE: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = Table([unexpected as unsafe extern "system" fn() as usize; METHODS]);
    let table = methods.0.as_mut_ptr();
    // SAFETY: room for a device's table, every entry a function; those written have their types.
    unsafe {
        table.cast::<IUnknown_Vtbl>().write(IUnknown_Vtbl { QueryInterface: query, AddRef: add, Release: let_go });
        (*table.cast::<ID3D12Device_Vtbl>()).CreateHeap = create_heap;
    }
    methods
});

unsafe extern "system" fn unexpected() {
    eprintln!("a device call no span makes");
    std::process::abort();
}

unsafe extern "system" fn query(_: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = std::ptr::null_mut() };
    E_NOINTERFACE
}

unsafe extern "system" fn add(this: *mut c_void) -> u32 {
    // SAFETY: called on a live `Object`.
    unsafe { &*this.cast::<Object>() }.holders.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn let_go(this: *mut c_void) -> u32 {
    // SAFETY: as above.
    let object = unsafe { &*this.cast::<Object>() };
    let left = object.holders.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        if object.heap {
            driver_call();
            GONE.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: its last holder, made by `object`.
        drop(unsafe { Box::from_raw(this.cast::<Object>()) });
    }
    left
}

fn object(heap: bool) -> *mut c_void {
    let table = TABLE.0.as_ptr().cast();
    Box::into_raw(Box::new(Object { table, holders: AtomicU32::new(1), heap })).cast()
}

unsafe extern "system" fn create_heap(
    _: *mut c_void,
    _: *const D3D12_HEAP_DESC,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    driver_call();
    let step = NEXT.lock().unwrap().take();
    let answer = step.map_or(S_OK, |step| step());
    if answer == S_OK {
        MADE.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's pointer.
        unsafe { *out = object(true) };
    }
    answer
}

/// Holds the tests apart, and starts with no heap in the pool.
struct Bench {
    device: ID3D12Device,
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Bench {
    fn new() -> Self {
        let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let bench = Self {
            // SAFETY: an object whose table is a device's.
            device: unsafe { ID3D12Device::from_raw(object(false)) },
            _alone: alone,
        };
        // After a test that had a heap refused the pool asks for none for a while.
        let until = Instant::now() + Duration::from_secs(20);
        let pool = Class::Structures.pool();
        while crate::heaps::tiles(&bench.device, crate::heaps::Kind::Card, pool, CHUNK).is_none() {
            assert!(Instant::now() < until, "no heap is asked for");
            std::thread::sleep(Duration::from_millis(20));
        }
        bench.no_heaps();
        for count in [&MADE, &GONE, &LOCKED] {
            count.store(0, Ordering::Relaxed);
        }
        bench
    }

    /// Lets the pool's empty heaps go.
    fn no_heaps(&self) {
        crate::heaps::trim_empty(crate::host::now_ms(), Some(0), true);
    }

    fn sparse(&self, class: Class, chunks: u64, chunk: u64) -> Arc<Sparse> {
        // SAFETY: an object nothing asks for more than its holders.
        let resource = unsafe { ID3D12Resource::from_raw(object(false)) };
        let mut r = registry();
        let id = r.next;
        r.next += 1;
        let width = chunks * chunk;
        let entry = Entry { resource: resource.clone(), chunk, width, class, chunks: BTreeMap::new(), dead: false };
        r.buffers.insert(id, entry);
        BUFFERS[class as usize].fetch_add(1, Ordering::Relaxed);
        RESERVED[class as usize].fetch_add(width, Ordering::Relaxed);
        Arc::new(Sparse { id, resource, width, chunk, class })
    }
}

/// Each chunk of `s` with memory: its number and users.
fn users(s: &Sparse) -> Vec<(u32, u32)> {
    registry().buffers[&s.id].chunks.iter().map(|(&c, k)| (c, k.users)).collect()
}

fn held() -> u64 {
    HELD.iter().map(|h| h.load(Ordering::Relaxed)).sum()
}

/// The mappings a submission takes with it ([`send`] without a queue), and chunks with no user
/// unmapped at once; their pieces go back after the lock.
fn sent() {
    let mut back = Vec::new();
    {
        let mut r = registry();
        let Registry { buffers, to_map, .. } = &mut *r;
        for (id, c) in std::mem::take(to_map) {
            let k = buffers.get_mut(&id).unwrap().chunks.get_mut(&c).unwrap();
            assert!(k.users > 0 && !k.mapped);
            k.mapped = true;
        }
        for e in buffers.values_mut() {
            let idle: Vec<u32> = e.chunks.iter().filter(|(_, k)| k.users == 0).map(|(&c, _)| c).collect();
            for c in idle {
                back.push(e.chunks.remove(&c).unwrap().tiles);
                HELD[e.class as usize].fetch_sub(e.chunk, Ordering::Relaxed);
            }
        }
    }
    drop(back);
}

#[test]
fn a_heap_in_the_making_holds_up_no_other_span() {
    let bench = Bench::new();
    let before = held();
    let (new, old) = (bench.sparse(Class::Structures, 2, CHUNK), bench.sparse(Class::Geometry, 1, CHUNK));
    let kept = old.span_on(&bench.device, 0, 1).unwrap();

    let (making, asked) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    *NEXT.lock().unwrap() = Some(Box::new(move || {
        making.send(()).unwrap();
        // (with the lock held the other thread never gets to say it)
        if wait.recv_timeout(Duration::from_secs(5)).is_err() {
            LOCKED.fetch_add(1, Ordering::Relaxed);
        }
        S_OK
    }));
    std::thread::scope(|s| {
        let slow = s.spawn(|| new.span_on(&bench.device, 0, 1));
        asked.recv().unwrap();
        // Another buffer's span is had and let go of, and nothing of the heap is to be seen.
        drop(old.span_on(&bench.device, 0, 1).unwrap());
        assert!(users(&new).is_empty(), "a chunk with a heap that is not made yet");
        assert!(!registry().to_map.iter().any(|&(id, _)| id == new.id));
        let _ = go.send(());
        assert!(slow.join().unwrap().is_some());
    });
    assert_eq!(LOCKED.load(Ordering::Relaxed), 0, "the heap was made with the lock held");
    assert_eq!((users(&new), users(&old)), (Vec::new(), vec![(0, 1)]));
    drop((kept, new, old));
    bench.no_heaps();
    assert_eq!((MADE.load(Ordering::Relaxed), GONE.load(Ordering::Relaxed)), (2, 2));
    assert_eq!(held(), before);
}

#[test]
fn heaps_are_made_and_let_go_of_without_the_lock() {
    let bench = Bench::new();
    let sparse = bench.sparse(Class::Structures, 3, CHUNK);
    // Three heaps, and as the span goes two of them do: the pool keeps one.
    let span = sparse.span_on(&bench.device, 0, 3 * CHUNK).unwrap();
    assert_eq!(users(&sparse), [(0, 1), (1, 1), (2, 1)]);
    assert_eq!(MADE.load(Ordering::Relaxed), 3);
    drop(span);
    assert!(users(&sparse).is_empty());
    assert_eq!(GONE.load(Ordering::Relaxed), 2);
    assert_eq!(LOCKED.load(Ordering::Relaxed), 0, "a heap was made or let go of with the lock held");
    drop(sparse);
    bench.no_heaps();
    assert_eq!(GONE.load(Ordering::Relaxed), 3);
}

#[test]
fn a_refused_span_leaves_nothing_behind() {
    let bench = Bench::new();
    let before = held();
    let sparse = bench.sparse(Class::Structures, 3, CHUNK);
    let first = sparse.span_on(&bench.device, 0, 1).unwrap();
    let refused = || REFUSED[Class::Structures as usize].load(Ordering::Relaxed);
    let was = refused();
    *NEXT.lock().unwrap() = Some(Box::new(|| E_OUTOFMEMORY));
    assert!(sparse.span_on(&bench.device, 0, 3 * CHUNK).is_none());
    assert_eq!((users(&sparse), refused()), (vec![(0, 1)], was + 1));
    assert_eq!(held() - before, CHUNK);

    // The heaps' pool asks for no more for a while, then all are had.
    let until = Instant::now() + Duration::from_secs(20);
    let all = loop {
        match sparse.span_on(&bench.device, 0, 3 * CHUNK) {
            Some(all) => break all,
            None => assert!(Instant::now() < until, "never had again"),
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(users(&sparse), [(0, 2), (1, 1), (2, 1)]);
    drop((first, all, sparse));
    bench.no_heaps();
    assert_eq!(MADE.load(Ordering::Relaxed), GONE.load(Ordering::Relaxed));
    assert_eq!((held(), LOCKED.load(Ordering::Relaxed)), (before, 0));
}

/// While one thread's heap is made, or refused, another gives the chunk its memory.
#[test]
fn a_chunk_another_thread_gave_memory_meanwhile_is_shared() {
    for answer in [S_OK, E_OUTOFMEMORY] {
        let bench = Bench::new();
        let before = held();
        let sparse = bench.sparse(Class::Structures, 1, CHUNK);
        let (quick, slot) = (sparse.clone(), Arc::new(Mutex::new(None)));
        let (device, other) = (bench.device.clone(), slot.clone());
        // SAFETY: the stand-in is a count and a table.
        struct Sent<T>(T);
        unsafe impl<T> Send for Sent<T> {}
        let sent = Sent((quick, device));
        *NEXT.lock().unwrap() = Some(Box::new(move || {
            let sent = sent;
            if LOCKED.load(Ordering::Relaxed) > 0 {
                return answer;
            }
            // (this thread again, which holds nothing: a heap of its own is made for it)
            *other.lock().unwrap() = sent.0.0.span_on(&sent.0.1, 0, 1);
            answer
        }));
        let span = sparse.span_on(&bench.device, 0, 1);
        assert!(span.is_some(), "{answer:?}: refused with the chunk's memory there");
        assert_eq!(users(&sparse), [(0, 2)]);
        assert_eq!(held() - before, CHUNK, "one piece, not two");
        drop((span, slot.lock().unwrap().take(), sparse));
        bench.no_heaps();
        assert_eq!(MADE.load(Ordering::Relaxed), GONE.load(Ordering::Relaxed));
        assert_eq!((held(), LOCKED.load(Ordering::Relaxed)), (before, 0));
    }
}

#[test]
fn many_threads_share_chunks_and_lose_no_piece() {
    const THREADS: u64 = 8;
    const ROUNDS: usize = 600;
    const CHUNKS: u64 = 12;
    // Chunks that share heaps, of two sizes.
    let bench = Bench::new();
    let before = held();
    let buffers = [
        bench.sparse(Class::Structures, CHUNKS, 1 << 20),
        bench.sparse(Class::Positions, CHUNKS, 1 << 20),
        bench.sparse(Class::Geometry, CHUNKS, 4 << 20),
    ];
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..THREADS)
            .map(|t| {
                let (buffers, device) = (&buffers, &bench.device);
                s.spawn(move || {
                    let mut seed = 0x9e37_79b9_7f4a_7c15 ^ t;
                    let mut any = |n: u64| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        seed % n
                    };
                    let mut spans = std::collections::VecDeque::new();
                    for _ in 0..ROUNDS {
                        let b = &buffers[any(3) as usize];
                        let (at, len) = (any(b.width), any(4 * b.chunk));
                        let span = b.span_on(device, at, len).expect("a span");
                        // Mapped or to be mapped, with a user, for as long as it is held.
                        {
                            let r = registry();
                            for c in span.first..=span.last {
                                let k = &r.buffers[&b.id].chunks[&c];
                                assert!(k.users > 0 && k.mapped != r.to_map.contains(&(b.id, c)));
                            }
                        }
                        spans.push_back(span);
                        if spans.len() as u64 > any(6) {
                            spans.pop_front();
                        }
                    }
                })
            })
            .collect();
        s.spawn(|| {
            while !stop.load(Ordering::Relaxed) {
                sent();
                let r = registry();
                let mut pieces = BTreeSet::new();
                for k in r.buffers.values().flat_map(|e| e.chunks.values()) {
                    let place = (k.tiles.heap().as_raw() as usize, k.tiles.at());
                    assert!(pieces.insert(place), "one piece in two chunks");
                }
                drop(r);
                std::thread::yield_now();
            }
        });
        let ends: Vec<_> = workers.into_iter().map(|w| w.join()).collect();
        stop.store(true, Ordering::Relaxed);
        assert!(ends.iter().all(Result::is_ok));
    });
    sent();
    for b in &buffers {
        assert!(users(b).is_empty(), "users or memory left");
    }
    assert_eq!((held(), registry().to_map.len()), (before, 0));
    drop(buffers);
    bench.no_heaps();
    let [made, gone, locked] = [&MADE, &GONE, &LOCKED].map(|n| n.load(Ordering::Relaxed));
    assert_eq!(locked, 0, "a heap was made or let go of with the lock held");
    assert!(made > 1);
    assert_eq!(made, gone, "a piece did not come back");
}
