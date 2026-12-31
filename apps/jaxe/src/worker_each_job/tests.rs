use super::*;
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
};

const SET_EVENT: usize = 0x5930;

/// (The most awake and the title's function are the whole process's.)
static ONE: Mutex<()> = Mutex::new(());
fn one() -> MutexGuard<'static, ()> {
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The title's functions at their places in a stand-in image, whose `SetEvent` counts.
fn image() -> usize {
    extern "system" fn set_event(set: &AtomicU32) {
        set.fetch_add(1, Relaxed);
    }
    // SAFETY: address space of the test's own, never given back: ours may be called from it.
    unsafe {
        let base = VirtualAlloc(std::ptr::null(), 0x4DA_5000, MEM_RESERVE, PAGE_NOACCESS) as usize;
        assert_ne!(base, 0);
        let mut thunk = vec![0xFF, 0x25, 0, 0, 0, 0];
        thunk.extend((set_event as *const () as usize).to_le_bytes());
        let code: [(usize, &[u8]); 4] = [
            (WAKE_FOR, &WAKE_FOR_BYTES),
            (WAKE_WORKERS, &WAKE_BYTES),
            (QUEUE_EMPTY, &QUEUE_EMPTY_BYTES),
            (SET_EVENT, &thunk),
        ];
        for (at, code) in code {
            assert!(!VirtualAlloc((base + at) as *const _, code.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), (base + at) as *mut u8, code.len());
        }
        base
    }
}

/// The two pools side by side, with their workers and queues.
struct Pools {
    pools: Box<[Pool; 2]>,
    workers: [Vec<Worker>; 2],
    queues: [Vec<Queue>; 2],
    /// How often each worker's event was set.
    set: [Vec<AtomicU32>; 2],
}

impl Pools {
    /// Of so many workers each, all asleep. The second pool's help the first where `helps`.
    fn new(counts: [usize; 2], helps: bool) -> Self {
        // SAFETY: numbers and addresses, for all of which 0 is one.
        let zeroed = |n: usize| (0..n).map(|_| unsafe { std::mem::zeroed() }).collect::<Vec<Worker>>();
        let set = counts.map(|n| (0..n).map(|_| AtomicU32::new(0)).collect::<Vec<_>>());
        let mut workers = counts.map(zeroed);
        for (workers, set) in workers.iter_mut().zip(&set) {
            for (worker, set) in workers.iter_mut().zip(set) {
                // (The event at 18h.)
                // SAFETY: within the worker.
                unsafe { std::ptr::from_mut(worker).byte_add(0x18).cast::<*const AtomicU32>().write(set) };
            }
        }
        // SAFETY: as above.
        let queues = counts.map(|_| (0..7).map(|_| unsafe { std::mem::zeroed() }).collect::<Vec<Queue>>());
        let pool = |i: usize| Pool {
            workers: workers[i].as_ptr(),
            queues: queues[i].as_ptr(),
            number: i as u32,
            count: counts[i] as u32,
            last: 6,
            _sum: 0,
            _20: [0; 2],
            helped_by: std::ptr::null(),
            _30: [0; 2],
        };
        let mut pools = Box::new([pool(0), pool(1)]);
        if helps {
            pools[0].helped_by = &raw const pools[1];
        }
        Pools { pools, workers, queues, set }
    }

    fn awake(&self, pool: usize, n: usize) -> &Self {
        self.workers[pool][..n].iter().for_each(|w| w.awake.store(1, Relaxed));
        self
    }

    /// `n` jobs wait in the queues of the first pool, which are read past the end of their numbers.
    fn wait(&self, n: u32) -> &Self {
        for (i, queue) in self.queues[0].iter().enumerate() {
            let here = n / 7 + u32::from((i as u32) < n % 7);
            queue.taken.store(u32::MAX - 1, Relaxed);
            queue.put.store((u32::MAX - 1).wrapping_add(here), Relaxed);
        }
        self
    }

    /// The title's function for the first pool with this sum: how many workers of each it wakes.
    fn wake(&self, base: usize, sum: u32) -> [u32; 2] {
        // SAFETY: the title's function in the stand-in.
        let wake: extern "system" fn(&Pool, u32) = unsafe { std::mem::transmute(base + WAKE_FOR) };
        wake(&self.pools[0], sum);
        for (workers, set) in self.workers.iter().zip(&self.set) {
            for (worker, set) in workers.iter().zip(set) {
                assert!(set.load(Relaxed) <= worker.awake.load(Relaxed), "who is woken is marked, and woken once");
            }
        }
        [0, 1].map(|p| self.set[p].iter().map(|s| s.load(Relaxed)).sum())
    }
}

/// So many jobs of the usual kind, worth five each, for eight workers that sleep: how many wake.
fn for_jobs(base: usize) -> [u32; 6] {
    [1, 2, 3, 4, 8, 20].map(|n| Pools::new([8, 5], false).wait(n).wake(base, 5 * n)[0])
}

#[test]
fn as_many_workers_wake_as_there_are_jobs() {
    let _one = one();
    let base = image();
    let title = for_jobs(base);
    // (What the title's own program gave Clancy's test for the same jobs.)
    assert_eq!(title, [1, 1, 1, 2, 3, 7]);
    // SAFETY: the stand-in, whose code nobody runs meanwhile.
    unsafe { place(base, u32::MAX) }.unwrap();
    assert_eq!(for_jobs(base), [1, 2, 3, 4, 8, 8]);
    // One that ends a job and lets three others begin is awake itself.
    let begins = |waiting: u32, sum: u32| Pools::new([8, 5], false).awake(0, 1).wait(waiting).wake(base, sum)[0];
    assert_eq!((begins(2, 15), begins(0, 5)), (2, 0));
    // What the title asks for beyond the jobs that wait stays asked for: it may have seen one more.
    assert_eq!(begins(0, 33), 2);
}

/// The pool's own workers first, then those of the pool that helps it, as the title has it.
#[test]
fn the_pool_that_helps_gets_what_is_left_and_nobody_is_woken_twice() {
    let _one = one();
    let base = image();
    // SAFETY: as above.
    unsafe { place(base, u32::MAX) }.unwrap();
    let woken = |helps, awake: [usize; 2], waiting: u32| {
        Pools::new([8, 5], helps).awake(0, awake[0]).awake(1, awake[1]).wait(waiting).wake(base, 5 * (awake[0] as u32 + waiting))
    };
    assert_eq!(woken(true, [6, 0], 5), [2, 3]);
    assert_eq!(woken(true, [0, 0], 40), [8, 5]);
    // The pool's own are all at work: only the others can come.
    assert_eq!(woken(true, [8, 0], 3), [0, 3]);
    // Those awake there count as some that will come, and without a helper nobody else does.
    assert_eq!(woken(true, [6, 2], 5), [2, 1]);
    assert_eq!(woken(false, [6, 0], 5), [2, 0]);
    // All awake, a pool that is not made yet, and one with a single worker.
    assert_eq!(woken(true, [8, 5], 9), [0, 0]);
    let mut unmade = Pools::new([8, 5], false);
    unmade.pools[0].queues = std::ptr::null();
    assert_eq!(unmade.wake(base, 15), [1, 0]);
    let mut single = Pools::new([1, 5], false);
    single.pools[0].number = 2;
    assert_eq!(single.wait(3).wake(base, 1), [1, 0]);
}

/// A PC whose processors the frame's other threads need gets no more workers than the title's sum asks for.
#[test]
fn no_worker_wakes_beyond_the_processors_left_for_them() {
    let _one = one();
    assert_eq!([4, 8, 12, 16, 24].map(most), [0, 0, 4, 8, 16]);
    let base = image();
    // SAFETY: as above.
    unsafe { place(base, most(12)) }.unwrap();
    let woken = |awake: [usize; 2], waiting, sum| Pools::new([8, 5], false).awake(0, awake[0]).awake(1, awake[1]).wait(waiting).wake(base, sum)[0];
    // Four at most, those of the other pool among them.
    assert_eq!((woken([0, 0], 8, 8), woken([1, 2], 8, 8), woken([2, 2], 8, 8)), (4, 1, 0));
    // The title's own sum goes on beyond.
    assert_eq!((woken([0, 0], 8, 96), woken([4, 5], 8, 96)), (6, 2));
}

#[test]
fn the_switch_says_how_many() {
    assert_eq!([Some("1"), Some(" on "), Some("all")].map(|asked| limit(asked, 16)), [Some(8), Some(8), Some(u32::MAX)]);
    assert_eq!([None, Some(""), Some("0"), Some("2")].map(|asked| limit(asked, 16)), [None; 4]);
    // SAFETY: nothing is asked for, and nothing is read.
    assert!(!unsafe { install(KNOWN_BLAKE3, 0) });
}

#[test]
fn with_other_code_in_one_of_the_places_nothing_is_changed() {
    let _one = one();
    for at in [WAKE_FOR + 59, WAKE_FOR, WAKE_WORKERS + 149, QUEUE_EMPTY + 4] {
        let base = image();
        // SAFETY: a byte of the stand-in's code, and that code read.
        let code = || unsafe { ((base + WAKE_FOR) as *const [u8; 60]).read() };
        unsafe { *((base + at) as *mut u8) ^= 1 };
        let before = code();
        // SAFETY: as above.
        assert!(unsafe { place(base, 8) }.is_err(), "{at:#x}");
        assert_eq!(code(), before);
    }
}
