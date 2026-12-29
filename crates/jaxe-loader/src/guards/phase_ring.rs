//! An entry for the title's full ring of recording jobs waits for room.
//!
//! The render thread puts the jobs of a frame's parallel render phases into a
//! ring of 128 entries, and at the end of each batch one null for every
//! recording thread, which ends that thread's turn. At each place it takes
//! the ring's lock, reads how many entries wait and, at 128, gives the lock
//! back and goes on without the entry. A job left out is waited for without
//! end, and a recording thread that finds no null never ends its turn: the
//! picture stands still until the title's watchdog ends the run. The title is
//! built for five recording threads. With more of them (up to eight on a
//! processor with more than 12 threads, `JAXE_SUBRENDER_WORKERS`) each batch
//! puts more nulls into the same ring.
//!
//! The three reads of the count go by [`room`] here, under the title's lock.
//! Below 128 it is the count, as before. At 128 the lock is given back, the
//! recording threads get time to take an entry out, and the count is read
//! again under the lock. The entries and their order are the title's. With no
//! room after [`WAIT_MOST`] the title goes its own way.
//!
//! The fault was found by Edynu (vodka-rdna2-21x9), and OreoFR (Mandy) showed
//! that a wait before the title's own test is enough. The places and the wait
//! are from Clancy (ka1qux, 958e61ad, 4330a182, eec9326a) and LarpCity
//! (3d150012, `subrender/room.rs`), both GPL-3.0-or-later.

use super::Image;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub(super) const SWITCH: &str = "JAXE_PHASE_RING_WAIT";

/// How many entries wait (`u32`), and the title's lock and unlock.
const COUNT: usize = 0x9C3_BE50;
const LOCK: usize = 0x4E9_B640;
const UNLOCK: usize = 0x4E9_B630;
/// The ring's length: `cmp eax, 80h` behind each read, and `je`.
const PLACES: u32 = 128;
const FULL_TEST: [u8; 7] = [0x3D, 0x80, 0x00, 0x00, 0x00, 0x0F, 0x84];

/// A read of the count: `mov eax, [COUNT]`, right behind the call of the lock.
struct Read {
    at: usize,
    code: [u8; 6],
    /// Where the lock goes into `rcx` for that call, and from which register:
    /// it still holds the lock at the read.
    lock_at: usize,
    lock: [u8; 3],
}
const FROM_RBX: [u8; 3] = [0x48, 0x89, 0xD9];
const FROM_RDI: [u8; 3] = [0x48, 0x89, 0xF9];
const READS: [Read; 3] = [
    // A null that ends a recording thread's turn.
    Read {
        at: 0x43C_3B46,
        code: [0x8B, 0x05, 0x04, 0x83, 0x87, 0x05],
        lock_at: 0x43C_3B3E,
        lock: FROM_RBX,
    },
    // A phase's job.
    Read {
        at: 0x43C_3C7C,
        code: [0x8B, 0x05, 0xCE, 0x81, 0x87, 0x05],
        lock_at: 0x43C_3C74,
        lock: FROM_RBX,
    },
    // A null that ends a recording thread for good.
    Read {
        at: 0x43C_3155,
        code: [0x8B, 0x05, 0xF5, 0x8C, 0x87, 0x05],
        lock_at: 0x43C_3143,
        lock: FROM_RDI,
    },
];
/// `call rel32`: the call of the lock may go to a hook of ours.
const CALL: u8 = 0xE8;

/// The longest wait, by the clock at each look. The title's watchdog stays
/// what ends a run that stands still.
const WAIT_MOST: Duration = Duration::from_secs(10);
/// Turns that only yield; from then on a turn sleeps a millisecond.
const YIELDS: u32 = 64;
/// Counts the log names when a thread first meets them.
const MARKS: [u32; 3] = [64, 96, 120];

/// Addresses in the title, written before its code is changed.
static COUNT_AT: AtomicUsize = AtomicUsize::new(0);
static LOCK_AT: AtomicUsize = AtomicUsize::new(0);
static UNLOCK_AT: AtomicUsize = AtomicUsize::new(0);
/// The most entries met, the waits that found room and those that did not.
static MOST: AtomicU32 = AtomicU32::new(0);
static WAITS: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// In place of a read of the count, with the ring's lock, which is held: the
/// count the title compares, below [`PLACES`] if there is room or comes to be.
extern "system" fn room(lock: usize) -> u32 {
    // SAFETY: the title's count in its mapped image, changed under its lock.
    let count = || {
        unsafe { AtomicU32::from_ptr(COUNT_AT.load(Ordering::Relaxed) as *mut u32) }
            .load(Ordering::Relaxed)
    };
    let now = count();
    let most = MOST.load(Ordering::Relaxed);
    if now > most {
        // Relaxed: only a thread with the ring's lock comes here.
        MOST.store(now, Ordering::Relaxed);
        if MARKS.iter().any(|mark| (most + 1..=now).contains(mark)) {
            tracing::info!("guard: {now} entries at once in the ring of {PLACES} recording jobs");
        }
    }
    if now < PLACES {
        return now;
    }
    let call = |function: &AtomicUsize| {
        // SAFETY: the title's lock and unlock, `fn(lock)`, as it calls both
        // right before and behind its own test.
        let function: extern "system" fn(usize) -> usize =
            unsafe { std::mem::transmute(function.load(Ordering::Relaxed)) };
        function(lock);
    };
    let began = Instant::now();
    let after = wait_for_room(count, || call(&UNLOCK_AT), || call(&LOCK_AT), WAIT_MOST);
    let ms = began.elapsed().as_secs_f64() * 1e3;
    if after < PLACES {
        let waits = WAITS.fetch_add(1, Ordering::Relaxed) + 1;
        if waits.is_power_of_two() {
            tracing::warn!(
                waits,
                "guard: the ring of recording jobs was full; the next entry waited {ms:.2} ms for room ({SWITCH})"
            );
        }
    } else {
        let left_out = LEFT_OUT.fetch_add(1, Ordering::Relaxed) + 1;
        if left_out.is_power_of_two() {
            tracing::error!(
                left_out,
                "guard: the ring of recording jobs stayed full for {ms:.0} ms; the title leaves an entry out"
            );
        }
    }
    after
}

/// Reads `count` with the lock held until there is room or a look comes
/// `most` after the first, and gives back what it read last. Between two
/// looks the lock is free.
fn wait_for_room(
    count: impl Fn() -> u32,
    unlock: impl Fn(),
    lock: impl Fn(),
    most: Duration,
) -> u32 {
    let began = Instant::now();
    let mut turn = 0;
    loop {
        let now = count();
        if now < PLACES || began.elapsed() >= most {
            return now;
        }
        unlock();
        if turn < YIELDS {
            std::thread::yield_now();
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
        lock();
        turn += 1;
    }
}

/// What is called at a read: [`room`] with the lock, whose answer is in `eax`.
/// The title has just come back from the call of its lock, so nothing a call
/// may change is in use and its stack lies on 16 bytes.
fn stub(lock: [u8; 3]) -> Vec<u8> {
    // sub rsp, 28h; mov rcx, rbx or rdi; mov rax, room; call rax
    let mut stub = vec![0x48, 0x83, 0xEC, 0x28];
    stub.extend(lock);
    stub.extend([0x48, 0xB8]);
    stub.extend((room as *const () as usize).to_le_bytes());
    // add rsp, 28h; ret
    stub.extend([0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0xC3]);
    stub
}

/// Has the three reads of `image` go by [`room`].
///
/// # Safety
/// [`super::install_guards`]'s contract.
pub(super) unsafe fn install(image: Image) -> Result<(), String> {
    for read in &READS {
        image.holds(&[
            (read.lock_at, &read.lock),
            (read.at - 5, &[CALL]),
            (read.at, &read.code),
            (read.at + read.code.len(), &FULL_TEST),
        ])?;
    }
    let (Some(count), Some(lock), Some(unlock)) =
        (image.at(COUNT, 4), image.at(LOCK, 1), image.at(UNLOCK, 1))
    else {
        return Err("the ring of recording jobs is not in the image".into());
    };
    COUNT_AT.store(count, Ordering::Relaxed);
    LOCK_AT.store(lock, Ordering::Relaxed);
    UNLOCK_AT.store(unlock, Ordering::Relaxed);
    for (done, read) in READS.iter().enumerate() {
        // SAFETY: one whole instruction of this build, compared above, that
        // the title enters from the call before it. No thread runs it yet.
        unsafe { crate::call_stub(image.base + read.at, &read.code, &stub(read.lock)) }.map_err(
            |e| {
                format!(
                    "{done} of {} places wait: title+{:#x}: {e}",
                    READS.len(),
                    read.at
                )
            },
        )?;
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::super::testing::{Title, refuses_every_changed_byte};
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    /// The title's addresses are one for the process.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static HELD: AtomicBool = AtomicBool::new(false);
    static UNLOCKS: AtomicUsize = AtomicUsize::new(0);

    extern "system" fn lock(ring: usize) -> usize {
        assert_eq!(ring, 7);
        while HELD.swap(true, Ordering::Acquire) {
            std::thread::yield_now();
        }
        // The title counts on nothing a call may change.
        usize::MAX
    }

    extern "system" fn unlock(ring: usize) -> usize {
        assert_eq!(ring, 7);
        UNLOCKS.fetch_add(1, Ordering::Relaxed);
        assert!(HELD.swap(false, Ordering::Release));
        usize::MAX
    }

    /// The title's bytes at each read, as `fn(lock) -> whether the title goes
    /// its way for a full ring`, which comes back with the lock held.
    fn stand_in() -> Title {
        let title = Title::new(
            0x9C3_C000,
            &[(0x43C_3000, 0x1000), (UNLOCK, 0x40), (COUNT, 4)],
        );
        title.jump_to(LOCK, lock as *const () as usize);
        title.jump_to(UNLOCK, unlock as *const () as usize);
        for read in &READS {
            let into = read.lock[2];
            // push rbx; push rdi; sub rsp, 28h; mov rbx or rdi, rcx
            let entry = [0x53, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];
            title.write(read.lock_at - 9, &entry);
            let saved = if into == FROM_RBX[2] { 0xCB } else { 0xCF };
            title.write(read.lock_at - 1, &[saved]);
            title.write(read.lock_at, &read.lock);
            // What the title has between the two at the third read.
            for at in read.lock_at + 3..read.at - 5 {
                title.write(at, &[0x90]);
            }
            title.write(read.at - 5, &[CALL]);
            let by = i32::try_from(LOCK as i64 - read.at as i64).unwrap();
            title.write(read.at - 4, &by.to_le_bytes());
            title.write(read.at, &read.code);
            title.write(read.at + 6, &FULL_TEST);
            // je +9; xor eax, eax; the epilogue; mov eax, 1; the epilogue
            let epilogue = [0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5B, 0xC3];
            title.write(read.at + 13, &9i32.to_le_bytes());
            title.write(read.at + 17, &[0x31, 0xC0]);
            title.write(read.at + 19, &epilogue);
            title.write(read.at + 26, &[0xB8, 1, 0, 0, 0]);
            title.write(read.at + 31, &epilogue);
        }
        title
    }

    /// One entry at each of the three places while the ring is full and a
    /// recording thread takes one out 20 ms later: which places leave it out.
    fn left_out(title: Title) -> [bool; 3] {
        let count = title.word(COUNT);
        READS.each_ref().map(|read| {
            // SAFETY: the function written at the read.
            let full: extern "system" fn(usize) -> u32 =
                unsafe { std::mem::transmute(title.base + read.lock_at - 9) };
            for some in [0, 95, PLACES - 1] {
                count.store(some, Ordering::Relaxed);
                assert_eq!(full(7), 0, "with room the title goes on as before");
                assert_eq!(count.load(Ordering::Relaxed), some);
                unlock(7);
            }
            count.store(PLACES, Ordering::Relaxed);
            let left_out = std::thread::scope(|threads| {
                threads.spawn(|| {
                    std::thread::sleep(Duration::from_millis(20));
                    lock(7);
                    count.fetch_sub(1, Ordering::Relaxed);
                    unlock(7);
                });
                let left_out = full(7) != 0;
                assert!(HELD.load(Ordering::Relaxed), "it goes on with the lock");
                unlock(7);
                left_out
            });
            assert_eq!(count.load(Ordering::Relaxed), PLACES - 1);
            left_out
        })
    }

    #[test]
    fn an_entry_for_a_full_ring_waits_until_a_thread_takes_one_out() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        assert_eq!(left_out(title), [true; 3], "the title as it is");
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        assert_eq!(left_out(title), [false; 3]);
    }

    /// 1,000 jobs in batches that end with eight nulls, and eight threads
    /// that take them as the title's do.
    #[test]
    fn eight_threads_get_every_job_and_every_null_in_order() {
        const THREADS: u32 = 8;
        const BATCHES: u32 = 10;
        const JOBS: u32 = 100;
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        // SAFETY: the stand-in, which no thread runs now.
        unsafe { install(title.image()) }.unwrap();
        let count = title.word(COUNT);
        let ring: Vec<_> = (0..PLACES).map(|_| AtomicU32::new(0)).collect();
        let put = |read: &Read, at: u32, entry: u32| {
            // SAFETY: the function written at the read.
            let full: extern "system" fn(usize) -> u32 =
                unsafe { std::mem::transmute(title.base + read.lock_at - 9) };
            let room = full(7) == 0;
            if room {
                ring[(at % PLACES) as usize].store(entry, Ordering::Relaxed);
                count.fetch_add(1, Ordering::Relaxed);
            }
            unlock(7);
            u32::from(room)
        };
        let waits = WAITS.load(Ordering::Relaxed);
        let taken = AtomicU32::new(0);
        let all_put = AtomicBool::new(false);
        let seen = Mutex::new(Vec::new());
        std::thread::scope(|threads| {
            for _ in 0..THREADS {
                threads.spawn(|| {
                    // They begin once the ring is full.
                    while count.load(Ordering::Relaxed) != PLACES
                        && taken.load(Ordering::Relaxed) == 0
                    {
                        std::thread::yield_now();
                    }
                    let mut nulls = 0;
                    while nulls < BATCHES {
                        lock(7);
                        if count.load(Ordering::Relaxed) == 0 {
                            unlock(7);
                            // In the title this thread's turn has no end.
                            if all_put.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::yield_now();
                            continue;
                        }
                        let at = taken.fetch_add(1, Ordering::Relaxed);
                        let entry = ring[(at % PLACES) as usize].load(Ordering::Relaxed);
                        count.fetch_sub(1, Ordering::Relaxed);
                        seen.lock().unwrap().push(entry);
                        unlock(7);
                        nulls += u32::from(entry == 0);
                    }
                });
            }
            let mut at = 0;
            for batch in 0..BATCHES {
                for job in 0..JOBS {
                    at += put(&READS[1], at, batch * JOBS + job + 1);
                }
                for _ in 0..THREADS {
                    at += put(&READS[0], at, 0);
                }
            }
            all_put.store(true, Ordering::Relaxed);
            let left_out = BATCHES * (JOBS + THREADS) - at;
            assert_eq!(left_out, 0, "entries left out");
        });
        assert!(WAITS.load(Ordering::Relaxed) > waits, "it was full");
        let seen = seen.into_inner().unwrap();
        let jobs: Vec<_> = seen.iter().copied().filter(|&job| job != 0).collect();
        assert_eq!(jobs, (1..=BATCHES * JOBS).collect::<Vec<_>>());
        assert_eq!(seen.len() - jobs.len(), (THREADS * BATCHES) as usize);
    }

    #[test]
    fn a_ring_that_stays_full_is_given_up_with_the_lock_held() {
        let held = std::cell::Cell::new(true);
        let looks = std::cell::Cell::new(0);
        let full = wait_for_room(
            || {
                assert!(held.get());
                looks.set(looks.get() + 1);
                PLACES
            },
            || assert!(held.replace(false)),
            || assert!(!held.replace(true)),
            Duration::from_millis(5),
        );
        assert_eq!(full, PLACES);
        assert!(held.get() && looks.get() > 1);
    }

    #[test]
    fn the_reads_are_of_the_one_count_and_the_test_of_the_rings_length() {
        for read in &READS {
            assert_eq!(read.code[..2], [0x8B, 0x05]);
            let by = i32::from_le_bytes(read.code[2..].try_into().unwrap());
            let end = read.at + read.code.len();
            assert_eq!(end.wrapping_add_signed(by as isize), COUNT);
        }
        assert_eq!(FULL_TEST[1..5], PLACES.to_le_bytes());
    }

    #[test]
    fn one_changed_byte_leaves_all_three_places_as_they_are() {
        let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let title = stand_in();
        let sites: Vec<(usize, &[u8])> = READS
            .iter()
            .flat_map(|read| {
                [
                    (read.lock_at, &read.lock[..]),
                    (read.at - 5, &[CALL]),
                    (read.at, &read.code),
                    (read.at + read.code.len(), &FULL_TEST),
                ]
            })
            .collect();
        refuses_every_changed_byte(title, &sites, install);
        assert_eq!(left_out(title), [true; 3]);
    }
}
