//! Prefer long, ready work at a recording worker's existing dequeue point.
//! Adapted from ka1qux/clancy-larp (GPL-3.0-or-later, 43b986fd and
//! 3caa9354). We never hold start events, change submission order, or
//! increase thread priority. At most one displaced task can be running.
//! Always give the original head the next turn, even if the moved task
//! finishes before another worker wakes up.
//!
//! `BUNT_SUBRENDER_ORDER=1` gives that one place to any job of 3 ms. The
//! longest comes into the queue some milliseconds after the first ones and
//! then waits behind such a job. `longest` keeps the place for it.
//!
//! **Not a harmless trial.** The title keeps command pages for its oldest
//! jobs only, as many as it has recording threads. A job ahead of its turn
//! has none of its own, and where the shared ones run out it stands in the
//! middle of a call, with its locks, until all older jobs are done. One of
//! them may need such a lock: then the game stands still for good. Tequila
//! lends such a job pages (`command_pages.rs`). We do not.
//!
//! `BUNT_RECORD_TIMES=1` uses the same two places to see when a thread comes
//! and what it finds ([`crate::recording`]), and changes no order.

use crate::recording::contexts;
use crate::recording::queue::{self, Found};
use bunt_game::hooks::{CallSite, PhaseQueue};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

const RING: usize = 128;
const HEAVY_US: u32 = 3_000;
const LOOKAHEAD: usize = 24;
static QUEUE: OnceLock<(PhaseQueue, usize, usize)> = OnceLock::new();
/// Whether the order is changed.
static ORDERS: AtomicBool = AtomicBool::new(false);
static ORDER: Order = Order::new();
static COST: [AtomicU64; 512] = [const { AtomicU64::new(0) }; 512];
/// With `longest`.
static LONGEST: OnceLock<Longest> = OnceLock::new();

struct Order {
    active: AtomicUsize,
    // Only the queue lock's owner changes this value.
    next_fifo: std::sync::atomic::AtomicBool,
}

impl Order {
    const fn new() -> Self {
        Self {
            active: AtomicUsize::new(0),
            next_fifo: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The caller holds the queue lock. The first entry after read is
    /// next. Zero ends a batch, and a missing cost means unready or untimed.
    /// Returns how far back the entry was that is first now.
    fn choose(
        &self,
        ring: &mut [usize; RING],
        read: usize,
        count: usize,
        cost: impl Fn(usize) -> u32,
    ) -> usize {
        if self.next_fifo.swap(false, Ordering::Relaxed) || self.active.load(Ordering::Acquire) != 0
        {
            return 0;
        }
        let at = |i: usize| (read + 1 + i) % RING;
        let mut best = 0;
        let mut longest = HEAVY_US - 1;
        for i in 0..count.min(LOOKAHEAD) {
            let task = ring[at(i)];
            if task == 0 {
                break;
            }
            let us = cost(task);
            if us > longest {
                best = i;
                longest = us;
            }
        }
        if best == 0 {
            return 0;
        }
        let selected = ring[at(best)];
        for i in (1..=best).rev() {
            ring[at(i)] = ring[at(i - 1)];
        }
        ring[at(0)] = selected;
        self.next_fifo.store(true, Ordering::Relaxed);
        self.active.store(selected, Ordering::Release);
        best
    }

    fn complete(&self, task: usize) {
        if task != 0 && self.active.load(Ordering::Relaxed) == task {
            let _ = self
                .active
                .compare_exchange(task, 0, Ordering::Release, Ordering::Relaxed);
        }
    }
}

// Store the exact (function RVA, phase id) beside the moving average.
// Collisions lose a timing sample but cannot give a different phase its cost.
#[derive(Clone, Copy)]
struct Phase(u64);
impl Phase {
    fn cost(self, slot: &AtomicU64) -> u32 {
        let value = slot.load(Ordering::Relaxed);
        if value >> 16 == self.0 {
            value as u16 as u32
        } else {
            0
        }
    }

    fn remember(self, slot: &AtomicU64, us: u32) -> u32 {
        let old = self.cost(slot);
        let sample = us.min(50_000);
        let average = if old == 0 {
            sample
        } else {
            (7 * old + sample) / 8
        };
        slot.store(self.0 << 16 | u64::from(average), Ordering::Relaxed);
        average
    }

    fn slot(self) -> &'static AtomicU64 {
        &COST[(self.0 as usize ^ (self.0 >> 20) as usize) % COST.len()]
    }
}

/// The longest phase of the last frames, as [`Phase`] writes it, and how many others ran since it did.
#[derive(Default)]
struct Longest(AtomicU64, AtomicU32);

impl Longest {
    /// More jobs than some ten frames have: it is not recorded any more.
    const GONE: u32 = 512;

    fn ran(&self, phase: Phase, average: u32) {
        let known = self.0.load(Ordering::Relaxed);
        if known >> 16 == phase.0
            || average > u32::from(known as u16)
            || self.1.fetch_add(1, Ordering::Relaxed) >= Self::GONE
        {
            self.0.store(phase.0 << 16 | u64::from(average), Ordering::Relaxed);
            self.1.store(0, Ordering::Relaxed);
        }
    }

    /// `us` of a job that may go ahead, 0 of one that would only take the place. (Two may be about as long.)
    fn cost(&self, us: u32) -> u32 {
        if us * 8 >= u32::from(self.0.load(Ordering::Relaxed) as u16) * 7 { us } else { 0 }
    }
}

/// Whether what the job's phase waits for is still to come.
///
/// # Safety
/// As for [`ready`].
unsafe fn stands(task: usize) -> bool {
    // SAFETY: the caller's.
    unsafe {
        let phase = if task == 0 { 0 } else { (task as *const usize).read() };
        let wait = if phase == 0 { 0 } else { (phase as *const usize).read() };
        wait != 0 && (*(wait as *const std::sync::atomic::AtomicI32)).load(Ordering::Acquire) >= 0
    }
}

/// # Safety
/// The task, phase and optional semaphore are live under the queue lock
/// or owned by the worker before calling the original task runner.
unsafe fn ready(task: usize, base: usize, id_offset: usize) -> Option<Phase> {
    if task == 0 {
        return None;
    }
    // SAFETY: the supported title build's task and phase layout, as above.
    unsafe {
        let phase = (task as *const usize).read();
        if phase == 0 || stands(task) {
            return None;
        }
        let function = ((phase + 8) as *const usize).read().checked_sub(base)?;
        let id = ((phase + id_offset) as *const u32).read();
        Some(Phase(
            (u64::from(u32::try_from(function).ok()?) << 16) | u64::from(u16::try_from(id).ok()?),
        ))
    }
}

fn valid_ring(read: usize, write: usize, count: usize) -> bool {
    read < RING && write < RING && (2..=RING).contains(&count) && (read + count) % RING == write
}

extern "system" fn pop(lock: usize) -> usize {
    let &(q, base, id_offset) = QUEUE.get().expect("queue registered before recording");
    // SAFETY: same lock function and argument as the verified call site.
    let acquire: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(base + q.lock) };
    let asked = queue::asks();
    let result = acquire(lock);
    // SAFETY: the original lock is now held until the title releases it
    // after its pop. No queue reference escapes this critical section.
    unsafe {
        let load = |offset| ((base + offset) as *const u32).read_volatile() as usize;
        let (read, write, count) = (load(q.read_at), load(q.write_at), load(q.count_at));
        if ORDERS.load(Ordering::Relaxed) && valid_ring(read, write, count) {
            let ring = &mut *((base + q.ring) as *mut [usize; RING]);
            let from = ORDER.choose(ring, read, count, |task| {
                let us = ready(task, base, id_offset).map_or(0, |p| p.cost(p.slot()));
                LONGEST.get().map_or(us, |longest| longest.cost(us))
            });
            queue::moved(read, from);
        }
        if asked.is_some() {
            let place = (read + 1) % RING;
            let found = match ((base + q.ring) as *const usize).add(place).read_volatile() {
                _ if count == 0 => Found::Nothing,
                0 => Found::End,
                task => Found::Job(place, stands(task)),
            };
            queue::looks_at_pages(&q, base);
            queue::finds(asked, write, found);
        }
    }
    result
}

extern "system" fn run(task: usize, context: usize, async_context: usize) -> u64 {
    let &(q, base, id_offset) = QUEUE.get().expect("queue registered before recording");
    // SAFETY: the original task runner and the arguments passed to it.
    let original: extern "system" fn(usize, usize, usize) -> u64 =
        unsafe { std::mem::transmute(base + q.exec) };
    // SAFETY: sample only before the runner, which may free the phase.
    let phase = unsafe { ready(task, base, id_offset) };
    let start = Instant::now();
    let result = {
        let _job = crate::recording::task();
        // SAFETY: the thread's own contexts, which the title gives this job.
        let before = unsafe { contexts::begins(context, async_context) };
        let result = original(task, context, async_context);
        contexts::ends(before);
        // SAFETY: the job just recorded, which the title tells done behind this.
        crate::recording::had(unsafe { queue::pages_of(&q, task) });
        result
    };
    if let Some(p) = phase {
        let average = p.remember(p.slot(), start.elapsed().as_micros().min(50_000) as u32);
        if let Some(longest) = LONGEST.get() {
            longest.ran(p, average);
        }
    }
    ORDER.complete(task);
    result
}

pub fn install(hash: &str, base: usize) {
    let asked = std::env::var("BUNT_SUBRENDER_ORDER");
    let longest = asked.as_deref() == Ok("longest");
    let order = longest || asked.as_deref() == Ok("1");
    if !order && !crate::recording::wanted() {
        return;
    }
    if longest {
        LONGEST.get_or_init(Longest::default);
    }
    let Some(phases) = bunt_game::hooks::hooks(hash).and_then(|h| h.render_phases) else {
        return;
    };
    let Some(q) = phases.queue else { return };
    // Check both first. If installing the second fails, the first only
    // times original calls and the recording order stays unchanged.
    let matches = |s: &CallSite| {
        // SAFETY: the table is for this exact image hash, mapped at base.
        unsafe { std::slice::from_raw_parts((base + s.rva) as *const u8, 5) == s.bytes }
    };
    if !matches(&q.exec_call) || !matches(&q.pop_lock) {
        tracing::warn!("render queue differs from the supported build, keeping original order");
        return;
    }
    if QUEUE.set((q, base, phases.id)).is_err() {
        return;
    }
    ORDERS.store(order, Ordering::Relaxed);
    for (site, func) in [
        (q.exec_call, run as *const () as usize),
        (q.pop_lock, pop as *const () as usize),
    ] {
        // SAFETY: same ABI as each checked site, installed before the title runs.
        if let Err(e) = unsafe { bunt_loader::call_site(base + site.rva, &site.bytes, func) } {
            tracing::warn!(%e, "render phase ordering unavailable");
            return;
        }
    }
    // SAFETY: as above.
    unsafe { queue::install(q, base) };
    if order {
        tracing::warn!(
            longest,
            "recording workers prefer long ready phases with one promotion at a time; such a job has no command pages of its own, and the game can stand still for good (BUNT_SUBRENDER_ORDER)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_with_wraparound_and_batch_boundaries() {
        for read in 0..RING {
            let at = |i| (read + 1 + i) % RING;
            let order = Order::new();
            let mut ring = [0; RING];
            for (i, t) in [1, 2, 3, 4, 0, 5].into_iter().enumerate() {
                ring[at(i)] = t;
            }
            let weight = |t| [0, 500, 0, 5000, 5000, 9000][t];
            order.choose(&mut ring, read, 6, weight);
            assert_eq!(std::array::from_fn(|i| ring[at(i)]), [3, 1, 2, 4, 0, 5]);
            // The original front gets a turn, and another worker finishing
            // cannot free a slot while the long task is still running.
            order.choose(&mut ring, at(0), 5, weight);
            assert_eq!(ring[at(1)], 1);
            order.complete(1);
            order.choose(&mut ring, at(1), 4, weight);
            assert_eq!(ring[at(2)], 2);
            order.complete(3);
            order.choose(&mut ring, at(1), 4, weight);
            assert_eq!(ring[at(2)], 4);
        }
    }

    /// A frame as the title queues it: a job of 4 ms is there before the longest, of 9.
    #[test]
    fn the_longest_does_not_wait_for_a_shorter_one_that_went_ahead() {
        let weight = |t| [0, 500, 500, 4_000, 9_000, 8_500][t];
        let first = |longest: Option<&Longest>| {
            let cost = |t| longest.map_or(weight(t), |l| l.cost(weight(t)));
            let (order, mut ring) = (Order::new(), [0; RING]);
            ring[1..4].copy_from_slice(&[1, 2, 3]);
            order.choose(&mut ring, 0, 3, cost);
            let ahead = ring[1];
            // The title's order has its turn, and the longest comes.
            order.choose(&mut ring, 1, 2, cost);
            ring[4..6].copy_from_slice(&[2, 4]);
            order.choose(&mut ring, 3, 2, cost);
            (ahead, ring[4])
        };
        let longest = Longest::default();
        for t in 1..5 {
            longest.ran(Phase(t as u64), weight(t));
        }
        // As it is with 1: the shorter one has the place.
        assert_eq!(first(None), (3, 2));
        assert_eq!(first(Some(&longest)), (1, 4));
        // One about as long may go too. The longest is shorter in another street, or is not there any more.
        assert_eq!((longest.cost(weight(5)), longest.cost(weight(3))), (8_500, 0));
        longest.ran(Phase(4), 4_100);
        assert_eq!(longest.cost(weight(3)), 4_000);
        for _ in 0..=Longest::GONE {
            longest.ran(Phase(1), 500);
        }
        assert_eq!(longest.cost(500), 500);
    }

    #[test]
    fn short_unready_and_untimed_tasks_never_jump_the_queue() {
        let mut ring = [0; RING];
        ring[1..6].copy_from_slice(&[1, 2, 3, 4, 5]);
        let order = Order::new();
        order.choose(&mut ring, 0, 5, |_| HEAVY_US - 1);
        assert_eq!(ring[1], 1);
        order.choose(&mut ring, 0, 5, |v| if v == 2 { HEAVY_US } else { 0 });
        order.complete(2);
        order.choose(&mut ring, 1, 4, |v| if v == 5 { 20_000 } else { 0 });
        assert_eq!(&ring[1..6], &[2, 1, 3, 4, 5]);
        assert!(valid_ring(127, 1, 2));
        for (r, w, n) in [
            (0, 2, 1),
            (0, 4, 3),
            (128, 2, 2),
            (0, 128, 128),
            (0, 1, 129),
        ] {
            assert!(!valid_ring(r, w, n));
        }
    }

    #[test]
    fn timings_do_not_cross_phase_ids_or_functions() {
        let slot = AtomicU64::new(0);
        let id = Phase(0xABCD_0102_0042);
        id.remember(&slot, 4000);
        id.remember(&slot, 8000);
        assert_eq!(id.cost(&slot), 4500);
        assert_eq!(Phase(id.0 + 1).cost(&slot), 0);
        assert_eq!(Phase(id.0 + 0x10000).cost(&slot), 0);
        id.remember(&slot, u32::MAX);
        assert_eq!(id.cost(&slot), 10187);
    }

    #[test]
    fn honors_readiness_and_build_metadata() {
        use std::sync::atomic::AtomicI32;
        let semaphore = AtomicI32::new(0);
        let base = 0x1000;
        let phase = [
            &semaphore as *const _ as usize,
            base + 0xabcd,
            0,
            42usize << 32,
        ];
        let task = phase.as_ptr() as usize;
        let ptr = &task as *const _ as usize;
        // SAFETY: local fixture is live for both reads.
        assert!(unsafe { ready(ptr, base, 0x1c) }.is_none());
        semaphore.store(-1, Ordering::Release);
        assert_eq!(unsafe { ready(ptr, base, 0x1c) }.unwrap().0, 0xabcd_002a);
        let h = bunt_game::hooks::hooks(
            "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93",
        )
        .unwrap();
        let phases = h.render_phases.unwrap();
        assert_eq!(phases.id, 0x1c);
        let q = phases.queue.unwrap();
        for (site, target) in [(q.pop_lock, q.lock), (q.exec_call, q.exec)] {
            assert_eq!(site.bytes[0], 0xe8);
            let delta = i32::from_le_bytes(site.bytes[1..].try_into().unwrap());
            assert_eq!((site.rva + 5).wrapping_add_signed(delta as isize), target);
        }
    }

    /// The title's two calls at their places in a stand-in image.
    #[test]
    fn the_order_is_changed_only_where_asked_and_a_job_is_timed_without() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, VirtualAlloc,
        };
        const CHILD: &str = "BUNT_TEST_PHASE_ORDER_CHILD";
        let Ok(child) = std::env::var(CHILD) else {
            for (order, times, placed) in [("0", "0", "false false"), ("0", "1", "true true"), ("1", "0", "true true"), ("longest", "0", "true true")] {
                let output = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "phase_order::tests::the_order_is_changed_only_where_asked_and_a_job_is_timed_without"])
                    .envs([(CHILD, placed), ("BUNT_SUBRENDER_ORDER", order), ("BUNT_RECORD_TIMES", times)])
                    .output()
                    .unwrap();
                let out = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && out.contains("1 passed"),
                    "{order} {times}: {out}{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };
        let hash = bunt_game::KNOWN_BUILDS[0].blake3;
        let q = bunt_game::hooks::hooks(hash).and_then(|h| h.render_phases).and_then(|p| p.queue).unwrap();
        extern "system" fn exec(task: usize, _: usize, _: usize) -> u64 {
            assert_eq!(crate::recording::told(), crate::recording::wanted().then_some(None));
            task as u64 + 1
        }
        // SAFETY: address space of the test's own, with the two calls in it that nothing runs, and the title's
        // function for a job, which goes on in ours.
        let placed = unsafe {
            let base = VirtualAlloc(std::ptr::null(), q.exec_call.rva.max(q.pop_lock.rva).max(q.exec) + 0x1000, MEM_RESERVE, PAGE_NOACCESS) as usize;
            assert_ne!(base, 0);
            let runs = base + q.exec;
            assert!(!VirtualAlloc(runs as *const _, 12, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            // `mov rax, exec`, `jmp rax`
            std::slice::from_raw_parts_mut(runs as *mut u8, 12).copy_from_slice(
                &[&[0x48, 0xB8][..], &(exec as *const () as usize).to_le_bytes(), &[0xFF, 0xE0]].concat());
            let sites = [q.exec_call, q.pop_lock].map(|site| {
                let at = base + site.rva;
                assert!(!VirtualAlloc(at as *const _, 5, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                (at as *mut [u8; 5]).write_unaligned(site.bytes);
                (at as *const [u8; 5], site.bytes)
            });
            // The render thread's calls, which stay unless jobs are timed.
            let others = [q.push_lock, q.end_lock, q.wake, q.done_wait].map(|site| {
                let at = base + site.rva;
                assert!(!VirtualAlloc(at as *const _, 5, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
                (at as *mut [u8; 5]).write_unaligned(site.bytes);
                (at as *const [u8; 5], site.bytes)
            });
            install(hash, base);
            for (at, was) in others {
                assert_eq!(at.read_unaligned() != was, crate::recording::wanted());
            }
            let asked = std::env::var("BUNT_SUBRENDER_ORDER").unwrap();
            assert_eq!((LONGEST.get().is_some(), ORDERS.load(Ordering::Relaxed)), (asked == "longest", asked != "0"));
            if QUEUE.get().is_some() {
                assert_eq!(run(0, 1, 2), 1);
                assert_eq!(crate::recording::told(), None);
            }
            sites.map(|(at, was)| at.read_unaligned() != was)
        };
        assert_eq!(format!("{} {}", placed[0], placed[1]), child);
    }
}
