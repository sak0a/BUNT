//! A worker of the title's marks itself asleep before it looks for the last
//! time into the pool it helps, and so does not sleep past a job there.
//!
//! The title's workers belong to pools, and those of one pool also take jobs
//! of a second. One that finds nothing looks into the second pool, marks
//! itself asleep, looks into its own pool once more and waits for its event.
//! Who gives a pool jobs wakes workers for them, of the pool itself and, for
//! what is more than those can do, of the pool that helps it. It counts each
//! worker that is not marked asleep as one that will find a job by itself.
//!
//! That is not so for a worker between its look into the second pool and its
//! mark. A job that comes there is counted on it, nobody is woken, and it
//! goes to sleep. The job waits until a worker of its own pool has nothing
//! else to do, or for the wake-up of a later job. Should the pool's own
//! workers all wait for this one job, nothing goes on until then.
//!
//! With the mark in front of both looks, who gives a job either comes before
//! a look, which finds it, or reads the mark. The mark is an `xchg`, and a
//! giver adds to the pool's count of work with a locked instruction before it
//! reads the marks (as Jaxe's Linux tree has that function), so the store of
//! neither is late. All 51 bytes are compared, and the first 28 replaced: the
//! same instructions in another order. A job the worker finds in the second
//! pool now goes the way of one it finds in its own at that point, which
//! marks it awake again.
//!
//! The same repair is in Jaxe's Linux tree (`job_workers.rs`, 73de5e48,
//! JaxeMaster) and, after PengVIn, in larp #1641 (2094185a, gamingwithhomie),
//! both GPL-3.0-or-later.

/// `0` leaves the title's order.
const SWITCH: &str = "BUNT_JOB_WAKE_FIX";

/// BLAKE3 of build 1.0.2.1's image, the only one the offset describes.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

/// Where a worker that found no job goes to sleep. RDI is its pool, whose
/// word at 30h is the second pool or null, and RSI the worker, whose 32-bit
/// mark at 10h is 0 asleep and 1 awake.
const SLEEP: usize = 0x221_C381;
/// mov rcx, [rdi+30h]; test rcx, rcx; je +0Eh; call take; test rax, rax;
/// jne title+0x221C26A; xor eax, eax; xchg [rsi+10h], eax; mov rcx, rdi;
/// call take; test rax, rax; je +0Fh, to the wait; mov rbx, rax;
/// mov dword [rsi+10h], 1.
const TITLES: [u8; 51] = [
    0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x61, 0x16, 0xB8, 0x02, 0x48, 0x85,
    0xC0, 0x0F, 0x85, 0xD2, 0xFE, 0xFF, 0xFF, 0x31, 0xC0, 0x87, 0x46, 0x10, 0x48, 0x89, 0xF9, 0xE8,
    0x4B, 0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x74, 0x0F, 0x48, 0x89, 0xC3, 0xC7, 0x46, 0x10, 0x01,
    0x00, 0x00, 0x00,
];
/// xor eax, eax; xchg [rsi+10h], eax; mov rcx, [rdi+30h]; test rcx, rcx;
/// je +0Eh; call take; test rax, rax; jne +0Dh, to the `mov rbx, rax`. Behind
/// them the title's look into its own pool goes on as it was.
const MARK_FIRST: [u8; 28] = [
    0x31, 0xC0, 0x87, 0x46, 0x10, 0x48, 0x8B, 0x4F, 0x30, 0x48, 0x85, 0xC9, 0x74, 0x0E, 0xE8, 0x5C,
    0x16, 0xB8, 0x02, 0x48, 0x85, 0xC0, 0x0F, 0x85, 0x0D, 0x00, 0x00, 0x00,
];

/// Puts the mark first in the image at `base`. Whether it is.
///
/// # Safety
/// The image of the title with this hash is mapped at `base`, stays so, and
/// no thread runs its code yet.
pub unsafe fn install(blake3_hex: &str, base: usize) -> bool {
    let wanted = !crate::job_pools::off(std::env::var(SWITCH).ok().as_deref());
    // SAFETY: as this function's.
    unsafe { install_if(wanted, blake3_hex, base) }
}

/// # Safety
/// As [`install`].
unsafe fn install_if(wanted: bool, blake3_hex: &str, base: usize) -> bool {
    const WITHOUT: &str = "a worker of the title may sleep while a job waits for it";
    if blake3_hex != BUILD {
        tracing::debug!("job wakes: none for this build");
        return false;
    }
    if !wanted {
        tracing::info!("job wakes: the title's order stays: {WITHOUT} ({SWITCH})");
        return false;
    }
    let at = base + SLEEP;
    // SAFETY: by contract, inside the image.
    if unsafe { std::slice::from_raw_parts(at as *const u8, TITLES.len()) } != TITLES {
        tracing::warn!(
            "job wakes: the code at title+{SLEEP:#x} is not the code expected: {WITHOUT} ({SWITCH})"
        );
        return false;
    }
    // SAFETY: compared above. Whole instructions of the same length, which
    // nothing jumps into but at their first, and nothing runs them yet.
    match unsafe { bunt_loader::patch(at, &TITLES[..MARK_FIRST.len()], &MARK_FIRST) } {
        Ok(()) => {
            tracing::debug!("hook: a job worker marks itself asleep before it looks for jobs");
            true
        }
        Err(e) => {
            tracing::warn!("job wakes: title+{SLEEP:#x} is left as it is: {e}: {WITHOUT}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
        VirtualFree,
    };

    /// `take(pool) -> job`, which both looks call.
    const TAKE: usize = 0x4D9_D9F0;
    /// Where the title's order goes with a job of the second pool, and both
    /// with one found at the end of the code above.
    const RUN: [usize; 2] = [0x221_C26A, 0x221_C3B4];
    /// mov rcx, [rsi+18h]; call title+0x1784D0, which waits for good.
    const WAIT: (usize, [u8; 9]) = (
        0x221_C3B9,
        [0x48, 0x8B, 0x4E, 0x18, 0xE8, 0x0E, 0xC1, 0xF5, 0xFD],
    );
    const WAIT_THUNK: usize = 0x17_84D0;
    const SET_EVENT_THUNK: usize = 0x5930;
    /// `wake(pool, work)`, whole, which who gives a pool jobs calls: a worker
    /// for each 16 of its work with `WAKE`, and what is more than the pool has
    /// of the pool at 28h.
    const WAKE_FOR: (usize, [u8; 60]) = (
        0x4DA_4200,
        [
            0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD6, 0x48, 0x89, 0xCF, 0x83, 0xC6, 0x0F,
            0xC1, 0xEE, 0x04, 0x89, 0xF2, 0xE8, 0x28, 0x00, 0x00, 0x00, 0x2B, 0x77, 0x14, 0x85,
            0xF6, 0x7E, 0x09, 0x48, 0x8B, 0x4F, 0x28, 0x48, 0x85, 0xC9, 0x75, 0x07, 0x48, 0x83,
            0xC4, 0x28, 0x5F, 0x5E, 0xC3, 0x89, 0xF2, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xE9,
            0x04, 0x00, 0x00, 0x00,
        ],
    );
    /// `wake(pool, count)`, whole (`bunt_hle::joinwake` has it too): from
    /// `count` it takes the workers marked awake, then marks as many of the
    /// others awake and sets their events, the first ones first.
    const WAKE: (usize, [u8; 150]) = (
        0x4DA_4240,
        [
            0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x71, 0x14, 0x48,
            0x85, 0xF6, 0x74, 0x79, 0x48, 0x8B, 0x01, 0x39, 0xF2, 0x49, 0x89, 0xF0, 0x0F, 0x4D,
            0xD6, 0x49, 0xC1, 0xE0, 0x06, 0x45, 0x31, 0xC9, 0x66, 0x66, 0x66, 0x2E, 0x0F, 0x1F,
            0x84, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46, 0x8B, 0x54, 0x08, 0x10, 0x49, 0x83, 0xC1,
            0x40, 0x44, 0x29, 0xD2, 0x4D, 0x39, 0xC8, 0x75, 0xEF, 0x85, 0xD2, 0x7E, 0x46, 0xBF,
            0x01, 0x00, 0x00, 0x00, 0xBB, 0x10, 0x00, 0x00, 0x00, 0x48, 0x8B, 0x01, 0x44, 0x8B,
            0x04, 0x18, 0x45, 0x85, 0xC0, 0x75, 0x20, 0xC7, 0x04, 0x18, 0x01, 0x00, 0x00, 0x00,
            0xFF, 0xCA, 0x49, 0x89, 0xCE, 0x48, 0x8B, 0x44, 0x18, 0x08, 0x89, 0xD5, 0x48, 0x89,
            0xC1, 0xE8, 0x7A, 0x16, 0x26, 0xFB, 0x4C, 0x89, 0xF1, 0x89, 0xEA, 0x48, 0x39, 0xF7,
            0x73, 0x0B, 0x48, 0xFF, 0xC7, 0x48, 0x83, 0xC3, 0x40, 0x85, 0xD2, 0x7F, 0xC4, 0x48,
            0x83, 0xC4, 0x20, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5E, 0xC3,
        ],
    );
    const SIZE: usize = 0x4DA_5000;
    /// The test's own code, on a page of the worker's.
    const START: usize = 0x221_C800;
    const FOUND: usize = 0x221_C840;
    const END: usize = 0x221_C880;

    #[repr(C, align(64))]
    #[derive(Default)]
    struct Worker {
        _0: [u64; 2],
        mark: AtomicU32,
        _14: u32,
        /// The address of `set` below, as the handle.
        event: usize,
        set: AtomicU32,
    }

    #[repr(C)]
    struct Pool {
        workers: *const Worker,
        _queues: usize,
        _index: u32,
        count: u32,
        _18: [u32; 4],
        helped_by: *const Pool,
        second: *const Pool,
        _38: usize,
        jobs: AtomicU32,
    }

    impl Pool {
        fn new(workers: &[Worker]) -> Self {
            for worker in workers {
                let event = std::ptr::from_ref(&worker.set) as usize;
                // SAFETY: the test's own, before anything uses it.
                unsafe { (std::ptr::from_ref(&worker.event) as *mut usize).write(event) };
            }
            Self {
                workers: workers.as_ptr(),
                _queues: 0,
                _index: 0,
                count: workers.len() as u32,
                _18: [0; 4],
                helped_by: std::ptr::null(),
                second: std::ptr::null(),
                _38: 0,
                jobs: AtomicU32::new(0),
            }
        }
    }

    thread_local! {
        /// How many looks and moments between them are still to come before
        /// the job is given, to which pool, and `WAKE_FOR`.
        static GIVE: Cell<(u32, *const Pool, usize)> = const { Cell::new((0, std::ptr::null(), 0)) };
        static WAITED: Cell<Option<bool>> = const { Cell::new(None) };
    }

    /// A moment between two of the worker's accesses to what others share:
    /// the giver has all of its own here, if it is this one's turn.
    fn moment() {
        let (moments, to, wake) = GIVE.get();
        GIVE.set((moments.wrapping_sub(1), to, wake));
        if moments == 0 && !to.is_null() {
            // SAFETY: a pool of the test's, and the title's function.
            unsafe {
                (*to).jobs.fetch_add(1, Ordering::SeqCst);
                let wake: extern "system" fn(*const Pool, u32) = std::mem::transmute(wake);
                // Work for one worker more than the pool has.
                wake(to, (*to).count * 16 + 1);
            }
        }
    }

    extern "system" fn take(pool: &Pool) -> usize {
        moment();
        let job = pool
            .jobs
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |jobs| {
                jobs.checked_sub(1)
            });
        moment();
        usize::from(job.is_ok())
    }
    extern "system" fn wait(event: &AtomicU32) {
        WAITED.set(Some(event.swap(0, Ordering::SeqCst) != 0));
    }
    extern "system" fn set_event(event: &AtomicU32) {
        event.store(1, Ordering::SeqCst);
    }

    struct Image(usize);

    impl Image {
        fn new() -> Self {
            // SAFETY: fresh memory of the test's own.
            let base = unsafe {
                let base = VirtualAlloc(std::ptr::null(), SIZE, MEM_RESERVE, PAGE_NOACCESS);
                assert!(!base.is_null());
                for at in [SET_EVENT_THUNK, WAIT_THUNK, SLEEP, TAKE, WAKE.0] {
                    let kind = PAGE_EXECUTE_READWRITE;
                    assert!(!VirtualAlloc(base.byte_add(at), 1, MEM_COMMIT, kind).is_null());
                }
                base as usize
            };
            let image = Self(base);
            image.write(SLEEP, &TITLES);
            image.write(WAIT.0, &WAIT.1);
            image.write(WAKE_FOR.0, &WAKE_FOR.1);
            image.write(WAKE.0, &WAKE.1);
            for (at, to) in [
                (TAKE, take as *const () as usize),
                (WAIT_THUNK, wait as *const () as usize),
                (SET_EVENT_THUNK, set_event as *const () as usize),
            ] {
                image.write(at, &[0xFF, 0x25, 0, 0, 0, 0]);
                image.write(at + 6, &to.to_le_bytes());
            }
            // push rbx; push rsi; push rdi; sub rsp, 20h; mov rdi, rcx;
            // mov rsi, rdx; jmp to the code.
            image.write(START, &[0x53, 0x56, 0x57, 0x48, 0x83, 0xEC, 0x20]);
            image.write(START + 7, &[0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6]);
            image.jump(START + 13, SLEEP);
            // The worker's code runs the job in rbx, `RUN[0]` after a
            // `mov rbx, rax`. Here: mov eax, 1; and, past the wait, 0.
            image.write(FOUND, &[0xB8, 1, 0, 0, 0]);
            image.jump(FOUND + 5, END);
            for at in RUN {
                image.jump(at, FOUND);
            }
            image.write(WAIT.0 + 9, &[0x31, 0xC0]);
            image.jump(WAIT.0 + 11, END);
            image.write(END, &[0x48, 0x83, 0xC4, 0x20, 0x5F, 0x5E, 0x5B, 0xC3]);
            image
        }

        fn write(&self, at: usize, bytes: &[u8]) {
            // SAFETY: committed above, and nothing runs it now.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (self.0 + at) as *mut u8, bytes.len())
            };
        }

        fn jump(&self, at: usize, to: usize) {
            let away = i32::try_from(to as i64 - at as i64 - 5).unwrap();
            self.write(at, &[0xE9]);
            self.write(at + 1, &away.to_le_bytes());
        }

        fn code(&self) -> [u8; 51] {
            // SAFETY: committed above.
            unsafe { ((self.0 + SLEEP) as *const [u8; 51]).read() }
        }

        /// Runs a worker of `pool` from `SLEEP` on. Whether it found a job.
        fn sleep(&self, pool: &Pool, worker: &Worker) -> bool {
            // SAFETY: the test's code above, with this signature.
            let start: extern "system" fn(&Pool, &Worker) -> usize =
                unsafe { std::mem::transmute(self.0 + START) };
            start(pool, worker) != 0
        }
    }

    impl Drop for Image {
        fn drop(&mut self) {
            // SAFETY: reserved by `new`, and nothing uses it any more.
            unsafe { VirtualFree(self.0 as *mut _, 0, MEM_RELEASE) };
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum End {
        /// It took the job on its way.
        Found,
        /// It waited, and its event was set.
        Woken,
        /// It sleeps, and nobody has the job.
        Asleep,
    }

    /// The title's own code of the worker and of who gives a job, with the job
    /// given in moment `moment` of the worker's way to sleep, into the pool it
    /// helps or its own. The other worker is that of the helped pool, at work.
    fn given(image: &Image, moment: u32, helped: bool) -> End {
        let (busy, worker) = ([Worker::default()], [Worker::default()]);
        let (mut second, mut own) = (Pool::new(&busy), Pool::new(&worker));
        busy[0].mark.store(1, Ordering::SeqCst);
        worker[0].mark.store(1, Ordering::SeqCst);
        second.helped_by = &own;
        own.second = &second;
        let to = if helped { &second } else { &own };
        GIVE.set((moment, to, image.0 + WAKE_FOR.0));
        WAITED.set(None);
        let found = image.sleep(&own, &worker[0]);
        let left = second.jobs.load(Ordering::SeqCst) + own.jobs.load(Ordering::SeqCst);
        let mark = worker[0].mark.load(Ordering::SeqCst);
        GIVE.set((0, std::ptr::null(), 0));
        if found {
            assert_eq!((left, mark), (0, 1), "awake with the job");
            return End::Found;
        }
        assert_eq!(left, 1);
        if WAITED.get() == Some(true) {
            End::Woken
        } else {
            End::Asleep
        }
    }

    #[test]
    fn a_job_for_the_helped_pool_is_never_slept_past() {
        let image = Image::new();
        // Before and after each of the two looks. The mark is between the
        // second and the third moment in the title's order, and before the
        // first in ours.
        let ends = |helped| [0, 1, 2, 3].map(|moment| given(&image, moment, helped));
        assert_eq!(
            ends(true),
            [End::Found, End::Asleep, End::Woken, End::Woken]
        );
        assert_eq!(
            ends(false),
            [End::Found, End::Found, End::Found, End::Woken]
        );
        // SAFETY: the test's image, whose code nothing runs now.
        assert!(unsafe { install_if(true, BUILD, image.0) });
        assert_eq!(ends(true), [End::Found, End::Woken, End::Woken, End::Woken]);
        assert_eq!(
            ends(false),
            [End::Found, End::Found, End::Found, End::Woken]
        );
    }

    /// With no job in the way, both orders leave the same behind, with a
    /// second pool and without one.
    #[test]
    fn a_worker_with_nobody_in_between_ends_as_before() {
        let image = Image::new();
        let ends = || {
            let mut ends = Vec::new();
            for (in_second, in_own, helps) in [
                (0, 0, true),
                (0, 0, false),
                (1, 0, true),
                (0, 1, true),
                (0, 1, false),
                (2, 2, true),
            ] {
                let (nobody, worker) = ([], [Worker::default()]);
                let (second, mut own) = (Pool::new(&nobody), Pool::new(&worker));
                second.jobs.store(in_second, Ordering::SeqCst);
                own.jobs.store(in_own, Ordering::SeqCst);
                worker[0].mark.store(1, Ordering::SeqCst);
                if helps {
                    own.second = &second;
                }
                WAITED.set(None);
                let found = image.sleep(&own, &worker[0]);
                let mark = worker[0].mark.load(Ordering::SeqCst);
                let left = [&second, &own].map(|pool| pool.jobs.load(Ordering::SeqCst));
                ends.push((found, mark, left, WAITED.get()));
            }
            ends
        };
        let before = ends();
        assert_eq!(before[0], (false, 0, [0, 0], Some(false)));
        assert_eq!(before[2], (true, 1, [0, 0], None));
        assert_eq!(
            before[5],
            (true, 1, [1, 2], None),
            "of the second pool first"
        );
        // SAFETY: the test's image.
        assert!(unsafe { install_if(true, BUILD, image.0) });
        assert_eq!(ends(), before);
    }

    /// The new order only ever shows a worker as asleep that was shown as
    /// awake. The title's own `WAKE` then wakes the others it would have
    /// woken before, and maybe one more, for all marks of up to six workers.
    #[test]
    fn a_worker_marked_asleep_takes_no_wake_up_from_another() {
        let image = Image::new();
        // SAFETY: the title's function, compared by nothing here but whole.
        let wake: extern "system" fn(&Pool, i32) = unsafe { std::mem::transmute(image.0 + WAKE.0) };
        let mut more = 0;
        for count in 1..=6usize {
            let workers: Vec<_> = (0..count).map(|_| Worker::default()).collect();
            let pool = Pool::new(&workers);
            let woken = |marks: u32, ask: i32| {
                for (n, worker) in workers.iter().enumerate() {
                    worker.mark.store(marks >> n & 1, Ordering::SeqCst);
                    worker.set.store(0, Ordering::SeqCst);
                }
                wake(&pool, ask);
                workers.iter().enumerate().fold(0, |all, (n, worker)| {
                    let set = worker.set.load(Ordering::SeqCst);
                    assert!(set == 0 || worker.mark.load(Ordering::SeqCst) == 1);
                    all | set << n
                })
            };
            for marks in 0..1u32 << count {
                for ask in 0..=count as i32 + 1 {
                    let before = woken(marks, ask);
                    for n in (0..count).filter(|n| marks >> n & 1 == 1) {
                        let after = woken(marks & !(1 << n), ask);
                        assert_eq!(after & !(1 << n) & before, before, "{marks:b} {ask} {n}");
                        more += u32::from(after != before);
                    }
                }
            }
        }
        assert!(more > 0);
    }

    /// Two workers of one pool that help another, and two that give the other
    /// pool a job each, one access at a time in every order there is.
    mod model {
        use super::*;

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        enum Doing {
            /// Looks into its pools as one at work does.
            Work,
            Look,
            Mark,
            /// The last look into its own pool, which no job comes to here.
            LookOwn,
            MarkAwake,
            Wait,
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        enum Giving {
            Job,
            /// Reads the marks to count who is awake.
            Count(usize, i8),
            /// Looks at the mark of one after the other.
            Claim(usize, i8),
            Mark(usize, i8),
            Set(usize, i8),
            Done,
        }

        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        struct State {
            jobs: u8,
            asleep: [bool; 2],
            set: [bool; 2],
            workers: [Doing; 2],
            givers: [Giving; 2],
        }

        fn worker(s: &State, n: usize, mark_first: bool, awake_after_wait: bool) -> Option<State> {
            let mut to = *s;
            to.workers[n] = match s.workers[n] {
                Doing::Work if s.jobs > 0 => {
                    to.jobs -= 1;
                    Doing::Work
                }
                Doing::Work if mark_first => Doing::Mark,
                Doing::Work => Doing::Look,
                Doing::Look if s.jobs > 0 => {
                    to.jobs -= 1;
                    if mark_first {
                        Doing::MarkAwake
                    } else {
                        Doing::Work
                    }
                }
                Doing::Look if mark_first => Doing::LookOwn,
                Doing::Look => Doing::Mark,
                Doing::Mark => {
                    to.asleep[n] = true;
                    if mark_first {
                        Doing::Look
                    } else {
                        Doing::LookOwn
                    }
                }
                Doing::LookOwn => Doing::Wait,
                Doing::MarkAwake => {
                    to.asleep[n] = false;
                    Doing::Work
                }
                Doing::Wait if s.set[n] => {
                    to.set[n] = false;
                    to.asleep[n] &= !awake_after_wait;
                    Doing::Work
                }
                Doing::Wait => return None,
            };
            Some(to)
        }

        fn giver(s: &State, n: usize) -> Option<State> {
            let mut to = *s;
            to.givers[n] = match s.givers[n] {
                Giving::Job => {
                    to.jobs += 1;
                    Giving::Count(0, 1)
                }
                Giving::Count(2, need) if need <= 0 => Giving::Done,
                Giving::Count(2, need) => Giving::Claim(0, need),
                Giving::Count(i, need) => Giving::Count(i + 1, need - i8::from(!s.asleep[i])),
                Giving::Claim(2, _) | Giving::Claim(_, 0) => Giving::Done,
                Giving::Claim(i, need) if s.asleep[i] => Giving::Mark(i, need),
                Giving::Claim(i, need) => Giving::Claim(i + 1, need),
                Giving::Mark(i, need) => {
                    to.asleep[i] = false;
                    Giving::Set(i, need)
                }
                Giving::Set(i, need) => {
                    to.set[i] = true;
                    Giving::Claim(i + 1, need - 1)
                }
                Giving::Done => return None,
            };
            Some(to)
        }

        /// All states, and those where everybody sleeps with a job left.
        fn explore(mark_first: bool, awake_after_wait: bool) -> (usize, Vec<State>) {
            let start = State {
                jobs: 0,
                asleep: [false; 2],
                set: [false; 2],
                workers: [Doing::Work; 2],
                givers: [Giving::Job; 2],
            };
            let (mut seen, mut next) = (HashSet::from([start]), vec![start]);
            let mut stuck = Vec::new();
            while let Some(state) = next.pop() {
                let steps: Vec<_> = (0..2)
                    .flat_map(|n| {
                        [
                            worker(&state, n, mark_first, awake_after_wait),
                            giver(&state, n),
                        ]
                    })
                    .flatten()
                    .collect();
                if steps.is_empty() && state.jobs > 0 {
                    stuck.push(state);
                }
                next.extend(steps.into_iter().filter(|step| seen.insert(*step)));
            }
            (seen.len(), stuck)
        }

        #[test]
        fn no_order_of_accesses_leaves_a_job_with_everybody_asleep() {
            for awake_after_wait in [false, true] {
                let (states, stuck) = explore(false, awake_after_wait);
                assert!(!stuck.is_empty(), "the title's order, {states} states");
                let (states, stuck) = explore(true, awake_after_wait);
                assert!(states > 1000, "{states}");
                assert_eq!(stuck, []);
            }
        }
    }

    #[test]
    fn other_code_another_build_and_off_leave_the_titles_order() {
        let image = Image::new();
        for at in 0..TITLES.len() {
            let mut other = TITLES;
            other[at] ^= 0x40;
            image.write(SLEEP, &other);
            // SAFETY: the test's image.
            assert!(!unsafe { install_if(true, BUILD, image.0) }, "byte {at}");
            assert_eq!(image.code(), other);
        }
        image.write(SLEEP, &TITLES);
        // SAFETY: as above.
        assert!(!unsafe { install_if(true, "0000", image.0) });
        // SAFETY: as above.
        assert!(!unsafe { install_if(false, BUILD, image.0) });
        assert_eq!(image.code(), TITLES);
        // SAFETY: as above.
        assert!(unsafe { install_if(true, BUILD, image.0) });
        // SAFETY: as above.
        assert!(!unsafe { install_if(true, BUILD, image.0) }, "in already");
    }

    /// Both orders have the same instructions, and their calls and jumps go
    /// where the text above says.
    #[test]
    fn the_new_order_has_the_titles_instructions() {
        let mut ours = TITLES;
        ours[..28].copy_from_slice(&MARK_FIRST);
        let goes = |code: &[u8], end: usize| {
            let away = i32::from_le_bytes(code[end - 4..end].try_into().unwrap());
            (SLEEP + end).wrapping_add_signed(away as isize)
        };
        // The mark, the look with its call, and the test of its answer.
        assert_eq!(ours[..5], TITLES[23..28]);
        assert_eq!(ours[5..15], TITLES[..10]);
        assert_eq!(ours[19..24], TITLES[14..19]);
        assert_eq!([goes(&TITLES, 14), goes(&ours, 19)], [TAKE; 2]);
        assert_eq!(goes(&TITLES, 36), TAKE);
        // No second pool: past the look. A job in it: to the title's run of
        // it, and here to where a job of its own pool goes.
        assert_eq!((9 + 0x0E, 14 + 0x0E), (23, 28));
        assert_eq!(goes(&TITLES, 23), RUN[0]);
        assert_eq!(goes(&ours, 28), SLEEP + 41);
        assert_eq!(TITLES[41..44], [0x48, 0x89, 0xC3]);
        assert_eq!(SLEEP + TITLES.len(), RUN[1]);
        assert_eq!(SLEEP + 41 + 0x0F, WAIT.0);
    }
}
