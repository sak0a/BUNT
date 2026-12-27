// Standalone fixture filled by build.py with the actual recorder, latch and setters.
#![allow(dead_code, unused_imports)]
#![deny(unsafe_op_in_unsafe_fn)]
use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::hint::black_box;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Condvar, Mutex};
type This = *const core::ffi::c_void;
type HRESULT = i32;
type Iid = ();
const S_OK: i32 = 0;
macro_rules! once {
    ($($t:tt)*) => {};
}

mod frame {
    pub fn current() -> u64 {
        77
    }
}
mod rootsize {
    // include capture
}
mod tablefill {
    use std::cell::Cell;
    // include tables
    pub fn fill(at: u64, layout: u64) {
        NOTE.set((at, layout));
    }
    pub fn unfilled(at: u64) -> Described {
        if at == 0x1040 {
            Described::Persistent(2)
        } else {
            Described::None
        }
    }
}
mod prof {
    // include counters
    pub fn enable() {
        ON.store(true, Ordering::Relaxed);
    }
}
mod host {
    pub struct HostList;
}
mod draw {
    use crate::tablefill::{self, Described};
    // include words
    // include slots
    // include set
    #[derive(Default)]
    struct Built {
        prior: bool,
        made: bool,
    }
    #[derive(Default)]
    pub struct State {
        graphics: Vec<Root>,
        compute: Vec<Root>,
        table_slots: [Vec<SlotTable>; 2],
    }
    enum RootType {
        Table,
        Constants,
        Other(u8),
    }
    struct Heap {
        start: u64,
    }
    impl State {
        fn heap_of(&self, _: u64) -> Option<Heap> {
            Some(Heap { start: 0x1000 })
        }
        // include setters
        #[cfg(verify)]
        pub fn snapshot(&self) -> String {
            use std::fmt::Write;
            let mut out = format!("{:?} {:?}", self.graphics, self.compute);
            for (side, slots) in self.table_slots.iter().enumerate() {
                for (i, s) in slots.iter().enumerate() {
                    let offset = self.user_value(side == 1, i as u8, RootType::Table, 0);
                    write!(
                        out,
                        " {side}/{i}:{}-{:?}-{}-{}-{}-{offset}",
                        s.table, s.described, s.serial, s.built.prior, s.built.made
                    )
                    .unwrap();
                }
            }
            out
        }
        #[cfg(verify)]
        pub fn built(&mut self) {
            self.table_slots[0][1].built.made = true;
        }
        #[cfg(verify)]
        pub fn confirm(&self) {
            assert!(matches!(self.graphics[1], Root::Table(0x1020)));
            assert_eq!(self.user_value(false, 1, RootType::Table, 0), 32);
            let slot = &self.table_slots[0][1];
            assert_eq!(
                (
                    slot.serial,
                    slot.described,
                    slot.built.prior,
                    slot.built.made
                ),
                (2, Described::Transient(9), true, false)
            );
            assert!(matches!(self.graphics[2], Root::View(42, 0)));
            assert!(matches!(self.graphics[3], Root::View(42, 123)));
            assert!(matches!(self.graphics[4], Root::View(42, 0)));
            assert!(matches!(self.compute[1], Root::View(42, 456)));
            assert_eq!(self.table_slots[1][2].described, Described::Persistent(2));
        }
    }
}
mod state {
    // include size
}
// include latch
use noted::{Stream, barriers};
struct List {
    noted: Arc<Stream>,
    state: Latch<draw::State>,
    host: Option<host::HostList>,
}
impl List {
    fn new() -> Self {
        Self {
            noted: Arc::default(),
            state: Latch::new(draw::State::default()),
            host: Some(host::HostList),
        }
    }
    fn ptr(&self) -> This {
        std::ptr::from_ref(self).cast()
    }
}
fn on() -> bool {
    true
}
// include profile
mod noted {
    use super::*;
    // include stream
    // include args
    // include bind
    // include groups
    // include close
    // include pair

    pub(super) mod barriers {
        pub const MOST_GROUPS: u32 = 256;
        pub const MOST_RECORDS: u32 = 1024;
        pub fn record_words(_: u32) -> Option<usize> {
            Some(2)
        }
    }
    fn barrier_groups(this: This, count: u32, groups: *const u8) {
        assert_eq!(count, 1);
        // SAFETY: the fixture supplies one group and one two-word record.
        unsafe {
            let p = *groups.cast::<u64>().add(1) as *const [u64; 2];
            assert_eq!(*p, [0, u64::MAX]);
        }
        observe(this, "barrier");
    }
    fn close(this: This) {
        observe(this, "close");
    }
    fn reset(this: This, _: This, _: This) -> HRESULT {
        observe(this, "reset");
        with_state(this, |_, s| *s = draw::State::default());
        S_OK
    }
    fn reset_x(this: This, a: This, b: This, _: u32) -> HRESULT {
        reset(this, a, b)
    }
    fn list_release(this: This) -> u32 {
        observe(this, "release");
        0
    }
    unsafe fn pair(this: This, _words: *mut u64) {
        // SAFETY: extend appended a fourth word to the three-word record.
        #[cfg(verify)]
        assert_eq!(unsafe { _words.cast::<[u64; 4]>().read() }, [4, 8, 16, 32]);
        observe(this, "pair");
    }
    fn observe(this: This, event: &str) {
        #[cfg(verify)]
        println!(
            "{event} {}",
            unsafe { &*this.cast::<List>() }.state.lock().snapshot()
        );
        black_box((this, event));
    }
    unsafe fn draw_call(this: This, _: *mut u64) {
        observe(this, "draw");
    }
    fn draw(this: This) {
        note(this, draw_call, |w| w.extend([0; 4]));
    }
    fn issue(this: This, i: usize) {
        let slot = (i % 12) as u32;
        let addr = 0x1000 + (i as u64 % 13) * 32;
        match i % 6 {
            0 => graphics_table(this, slot, addr),
            1 => compute_srv(this, slot, addr),
            2 => graphics_uav(this, slot, addr),
            3 => compute_table(this, slot, addr),
            4 => graphics_srv(this, slot, addr),
            _ => compute_uav(this, slot, addr),
        }
    }
    #[cfg(verify)]
    fn locks() -> u64 {
        take_state_profile().2
    }
    #[cfg(verify)]
    fn check() {
        // A draw between two uses of the same slot must see the intervening
        // view. Check this with profiling off, before the counter tests.
        unsafe fn tagged_draw(this: This, words: *mut u64) {
            // SAFETY: this callback is used only for the four words below.
            assert_eq!(unsafe { words.cast::<[u64; 4]>().read() }, [0, 7, 0, 9]);
            observe(this, "view in table slot");
        }
        let mixed = List::new();
        let q = mixed.ptr();
        tablefill::fill(0x1020, 15);
        graphics_table(q, 1, 0x1020);
        graphics_srv(q, 1, 0x1020);
        note(q, tagged_draw, |w| w.extend([0, 7, 0, 9]));
        graphics_table(q, 1, 0x1020);
        drain(q);
        observe(q, "table restored");
        assert_eq!(COUNTS[0].swap(0, Relaxed), 4);
        assert_eq!(locks(), 0);
        #[cfg(feature = "batch-root-replay")]
        assert_eq!(SAVED_LOCKS.swap(0, Relaxed), 0);
        prof::enable();
        rootsize::hooked();
        let list = List::new();
        let p = list.ptr();
        tablefill::fill(0x1020, 7);
        graphics_table(p, 1, 0x1020);
        drain(p);
        list.state.lock().built();
        assert_eq!(locks(), 1);
        tablefill::fill(0x1020, 9);
        graphics_table(p, 1, 0x1020);
        graphics_table(p, 1, 0x1020);
        rootsize::learned(false, 42, 123);
        rootsize::learned(true, 42, 456);
        graphics_uav(p, 2, 42);
        graphics_srv(p, 3, 42);
        graphics_srv(p, 4, 42);
        compute_srv(p, 1, 42);
        compute_table(p, 2, 0x1040);
        draw(p);
        let records = [0u64, u64::MAX];
        let group = [1u64 << 32, records.as_ptr() as u64];
        groups(p, 1, group.as_ptr().cast());
        // Replay on a different thread with different pending notes.
        std::thread::scope(|s| {
            let list = &list;
            s.spawn(move || {
                rootsize::learned(false, 42, 999);
                tablefill::fill(0x1020, 999);
                drain(list.ptr());
            })
            .join()
            .unwrap();
        });
        let count = locks();
        list.state.lock().confirm();
        assert_eq!(
            count,
            if cfg!(feature = "batch-root-replay") {
                1
            } else {
                7
            }
        );
        assert_eq!(COUNTS[0].swap(0, Relaxed), 10);
        #[cfg(feature = "batch-root-replay")]
        assert_eq!(SAVED_LOCKS.swap(0, Relaxed), 6);
        eprintln!(
            "7 bindings, {count} lock acquisitions, 10 logical calls including setup, draw and barrier"
        );
        for n in [511, 512, 513] {
            note(p, draw_call, |w| w.resize(n - 6, 0));
            graphics_srv(p, 0, u64::MAX);
            assert_eq!(lock(&list.noted.line).chunks.len(), usize::from(n >= 512));
            graphics_srv(p, 0, 0);
            submitted(&[p]);
            assert_eq!(
                locks(),
                if cfg!(feature = "batch-root-replay") && n < 512 {
                    1
                } else {
                    2
                }
            );
            assert_eq!(COUNTS[0].swap(0, Relaxed), 3);
        }
        // A six-word paired mesh record is never a view. An intervening bind blocks pairing.
        for intervening in [false, true] {
            note(p, draw_call, |w| w.extend([4, 8, 16]));
            if intervening {
                graphics_uav(p, 0, 0);
            }
            let open = unsafe { &mut *list.noted.open.get() };
            assert_eq!(extend(open, 5, 4, 8, 32), !intervening);
            graphics_table(p, 1, 0x1040);
            drain(p);
        }
        // Interleaved lists, repeated handles and slot changes. Snapshot every boundary.
        let other = List::new();
        let mut seed = 12345678u64;
        let null = std::ptr::null_mut();
        for i in 0..20000 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let q = if seed >> 63 == 0 { p } else { other.ptr() };
            let k = (seed >> 32) as usize;
            let addr = 0x1000 + (k as u64 % 13) * 32;
            match k % 23 {
                0 => draw(q),
                1 => groups(q, 1, group.as_ptr().cast()),
                2 => drain(q),
                3 => {
                    begun(q, null, null);
                }
                4 => {
                    closed(q);
                    begun_x(q, null, null, 0);
                }
                _ => {
                    if i % 7 == 0 {
                        tablefill::fill(addr, seed);
                    }
                    rootsize::learned(i % 2 == 0, addr, seed);
                    issue(q, k);
                }
            }
        }
        submitted(&[p, other.ptr()]);
        released(p);
        released(other.ptr());
        // A worker can take a handed-off chunk before the recorder has finished.
        // Clear stale jobs left by synchronous drains. This process has no other workers.
        lock(&JOBS).clear();
        let split = List::new();
        std::thread::scope(|threads| {
            let split = &split;
            let worker = threads.spawn(move || {
                let mut jobs = lock(&JOBS);
                while jobs.is_empty() {
                    jobs = GIVEN.wait(jobs).unwrap();
                }
                let Job(this, s) = jobs.pop_front().unwrap();
                drop(jobs);
                assert_eq!(this, split.ptr() as usize);
                assert!(run_line(split.ptr(), &s));
            });
            for i in 0..96 {
                issue(split.ptr(), i);
            }
            worker.join().unwrap();
            drain(split.ptr());
        });
        observe(split.ptr(), "worker");
        #[cfg(feature = "batch-root-replay")]
        SAVED_LOCKS.swap(0, Relaxed);
        let hostless = List {
            host: None,
            ..List::new()
        };
        COUNTS[0].store(0, Relaxed);
        for i in 0..24 {
            issue(hostless.ptr(), i);
        }
        closed(hostless.ptr());
        released(hostless.ptr());
        assert_eq!(COUNTS[0].load(Relaxed), 25);
        assert_eq!(hostless.state.lock().snapshot(), "[] []");
        #[cfg(feature = "batch-root-replay")]
        assert_eq!(SAVED_LOCKS.swap(0, Relaxed), 0);
        println!("PASS");
    }
    #[cfg(not(verify))]
    fn time(width: usize) {
        let list = List::new();
        let p = list.ptr();
        rootsize::hooked();
        // Exactly 60 logical calls per round, below the first 512-word handoff.
        let mut samples = Vec::new();
        const N: usize = 20000;
        let mut steps = 0;
        for block in 0..10 {
            let start = std::time::Instant::now();
            for _ in 0..N {
                for i in 0..60 {
                    if i % (width + 1) == width {
                        draw(p);
                    } else {
                        issue(p, black_box(steps));
                        steps += 1;
                    }
                }
                drain(p);
                black_box(&*list.state.lock());
            }
            let ns = start.elapsed().as_nanos() as f64 / (N * 60) as f64;
            assert_eq!(COUNTS[0].swap(0, Relaxed), (N * 60) as u64);
            if block > 0 {
                samples.push(ns);
            }
        }
        samples.sort_by(f64::total_cmp);
        println!("{} {:?}", samples[4], samples);
    }
    pub fn run() {
        #[cfg(verify)]
        check();
        #[cfg(not(verify))]
        time(std::env::args().nth(1).unwrap().parse().unwrap());
    }
}
fn main() {
    noted::run();
}
