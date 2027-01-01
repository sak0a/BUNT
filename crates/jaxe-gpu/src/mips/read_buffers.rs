//! Transient read allocations. The map, detiler and each queued request
//! share one Arc. Only its last drop can return the storage to this pool.
//! Reused bytes are initialized but private until storage replaces every
//! successful range (including the zero tail of a short read).

use std::alloc::{Layout, alloc_zeroed};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
};

const MIN: usize = 64 << 10;
const MAX: usize = 8 << 20;
const LARGE: usize = 256 << 10;
const LIMIT: usize = 64 << 20;
const IDLE: Duration = Duration::from_secs(10);

struct Options {
    pool: Option<Mutex<Pool>>,
    demand_zero: bool,
}

static OPTIONS: OnceLock<Options> = OnceLock::new();
static REUSES: AtomicU64 = AtomicU64::new(0);
static VIRTUAL: AtomicU64 = AtomicU64::new(0);
static HEAP: AtomicU64 = AtomicU64::new(0);

fn options() -> &'static Options {
    static POOL: OnceLock<bool> = OnceLock::new();
    static DEMAND: OnceLock<bool> = OnceLock::new();
    OPTIONS.get_or_init(|| Options {
        pool: crate::perf_flags::env_bool(&POOL, "JAXE_MIP_READ_POOL", "reuse mip read buffers")
            .then(|| {
                let small = jaxe_core::support::requested("ram")
                    && std::env::var_os("JAXE_MIP_READ_POOL").is_none()
                    && limited_ram(crate::host::physical_ram());
                Mutex::new(Pool::with_policy(crate::host::memory_headroom(), small))
            }),
        demand_zero: crate::perf_flags::env_bool(
            &DEMAND,
            "JAXE_MIP_DEMAND_ZERO",
            "demand-zero pages for large mip reads",
        ),
    })
}

struct Block {
    at: *mut u8,
    capacity: usize,
    virtual_pages: bool,
}

// SAFETY: owned storage with no thread-affine destructor. While registered,
// requests write disjoint ranges and detiling waits for complete coverage.
unsafe impl Send for Block {}
unsafe impl Sync for Block {}

impl Block {
    fn charge(&self) -> usize {
        // A private reservation commits whole pages on x64 Windows.
        if self.virtual_pages {
            self.capacity.next_multiple_of(4096)
        } else {
            self.capacity
        }
    }

    /// None where there is no memory left for it.
    fn new(capacity: usize, demand_zero: bool) -> Option<Self> {
        Self::allocate(capacity, demand_zero, Self::try_virtual)
    }

    fn try_virtual(capacity: usize) -> Option<Self> {
        let _call = crate::memcalls::call(crate::memcalls::Call::Allocate, capacity);
        // SAFETY: request a fresh private, writable reservation. Windows
        // supplies initialized zero pages on first access.
        let started = Instant::now();
        let at = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                capacity,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        };
        crate::keepmem::count(crate::keepmem::Call::Read, capacity, started.elapsed());
        (!at.is_null()).then(|| Self {
            at: at.cast(),
            capacity,
            virtual_pages: true,
        })
    }

    fn allocate(
        capacity: usize,
        demand_zero: bool,
        reserve: impl FnOnce(usize) -> Option<Self>,
    ) -> Option<Self> {
        if demand_zero
            && capacity >= LARGE
            && let Some(pages) = reserve(capacity)
        {
            return Some(pages);
        }
        let layout = Layout::array::<u8>(capacity).ok()?;
        assert_ne!(capacity, 0);
        // SAFETY: the layout, a boxed slice's as `drop` takes it, is not empty.
        let at = unsafe { alloc_zeroed(layout) };
        (!at.is_null()).then(|| Self {
            at,
            capacity,
            virtual_pages: false,
        })
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        if self.virtual_pages && crate::keepmem::free_later(self.at as usize, self.charge()) {
            return;
        }
        let started = Instant::now();
        // SAFETY: the allocator and original allocation size travel with
        // the block across reuses. Only the final owner frees it.
        unsafe {
            if self.virtual_pages {
                let _call = crate::memcalls::call(crate::memcalls::Call::Release, self.capacity);
                VirtualFree(self.at.cast(), 0, MEM_RELEASE);
                crate::keepmem::count(crate::keepmem::Call::ReadFree, self.charge(), started.elapsed());
            } else {
                drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                    self.at,
                    self.capacity,
                )));
            }
        }
    }
}

struct Pool {
    bins: BTreeMap<usize, Vec<Block>>,
    bytes: usize,
    limit: usize,
    last_use: Instant,
    // Only selected low-RAM systems count pressure samples on the maintenance
    // worker. Active allocations are never taken out of their owners' hands.
    recovery: Option<Recovery>,
}

fn limited_ram(total: Option<u64>) -> bool {
    total.is_some_and(|n| n > 0 && n <= 16 << 30)
}

#[derive(Default)]
struct Recovery {
    low: u8,
    healthy: u8,
    paused: bool,
}

impl Recovery {
    fn sample(&mut self, free: Option<(u64, u64)>) {
        let Some((ram, commit)) = free else {
            self.low = 0;
            self.healthy = 0;
            return;
        };
        let spare = ram.min(commit);
        self.low = if spare < 3 << 30 {
            self.low.saturating_add(1)
        } else {
            0
        };
        self.healthy = if spare >= 4 << 30 {
            self.healthy.saturating_add(1)
        } else {
            0
        };
        if self.low >= 2 {
            self.paused = true;
        } else if self.healthy >= 3 {
            self.paused = false;
        }
    }
}

/// With `JAXE_KEEP_MEMORY=reads` what a read of `len` bytes gets, so that the next of about its size finds it:
/// at most an eighth more, as much as [`Pool::take`] looks past the length.
fn class(len: usize) -> usize {
    len.next_multiple_of((len.next_power_of_two() / 16).max(4096))
}

/// The pool, or nothing while another thread has it: for a few steps of a map, which `reads` waits for.
fn pool(lock: &Mutex<Pool>) -> Option<std::sync::MutexGuard<'_, Pool>> {
    if crate::keepmem::on(crate::keepmem::READS) {
        return Some(lock.lock().unwrap_or_else(|e| e.into_inner()));
    }
    lock.try_lock().ok()
}

/// The most bytes that may lie idle, with `idle` of them doing so now.
fn most_idle(free: Option<(u64, u64)>, idle: usize) -> usize {
    crate::keepmem::idle_reads(idle).max(limit(free))
}

fn limit(free: Option<(u64, u64)>) -> usize {
    match free.map(|(ram, commit)| ram.min(commit)) {
        Some(n) if n >= 4 << 30 => LIMIT,
        Some(n) if n >= 2 << 30 => LIMIT / 4,
        _ => 0,
    }
}

impl Pool {
    #[cfg(test)]
    fn new(free: Option<(u64, u64)>) -> Self {
        Self::with_policy(free, false)
    }

    fn with_policy(free: Option<(u64, u64)>, small: bool) -> Self {
        if small {
            tracing::info!("support pack RAM: adaptive idle mip buffer release");
        }
        Self {
            recovery: small.then(Recovery::default),
            bins: BTreeMap::new(),
            bytes: 0,
            limit: most_idle(free, 0),
            last_use: Instant::now(),
        }
    }

    fn take(&mut self, len: usize) -> Option<Block> {
        // Best fit without rounding fresh allocations up. Bound slack on
        // active reads, which do not count against the idle-byte limit.
        let (&size, bin) = self.bins.range_mut(len..=len + len / 8).next()?;
        let block = bin.pop()?;
        if bin.is_empty() {
            self.bins.remove(&size);
        }
        self.bytes -= block.charge();
        self.last_use = Instant::now();
        Some(block)
    }

    fn put(&mut self, block: Block) -> Result<(), Block> {
        let charge = block.charge();
        if charge > self.limit.saturating_sub(self.bytes) {
            return Err(block);
        }
        self.bytes += charge;
        self.bins.entry(block.capacity).or_default().push(block);
        Ok(())
    }

    fn trim(&mut self, free: Option<(u64, u64)>, now: Instant) -> BTreeMap<usize, Vec<Block>> {
        self.limit = most_idle(free, self.bytes);
        if let Some(state) = &mut self.recovery {
            state.sample(free);
            if state.paused {
                self.limit = 0;
            }
        }
        let idle = now.saturating_duration_since(self.last_use) >= IDLE;
        if crate::keepmem::frees_reads() {
            let gone = self.thin(if idle { 0 } else { self.limit }, crate::keepmem::takes_buffers());
            if self.bytes == 0 {
                self.last_use = now;
            }
            return gone;
        }
        if self.bytes > self.limit || idle {
            self.bytes = 0;
            self.last_use = now;
            return std::mem::take(&mut self.bins);
        }
        BTreeMap::new()
    }

    /// Lets go of what is over `limit`, the largest first and at most `takes` bytes, which the thread that gives memory
    /// back frees in pieces; the rest at the next look.
    fn thin(&mut self, limit: usize, mut takes: usize) -> BTreeMap<usize, Vec<Block>> {
        let mut gone: BTreeMap<usize, Vec<Block>> = BTreeMap::new();
        while self.bytes > limit
            && let Some(mut bin) = self.bins.last_entry()
        {
            let charge = bin.get().last().map_or(0, Block::charge);
            if charge > takes {
                break;
            }
            takes -= charge;
            self.bytes -= charge;
            gone.entry(*bin.key()).or_default().extend(bin.get_mut().pop());
            if bin.get().is_empty() {
                bin.remove();
            }
        }
        gone
    }
}

/// Every idle buffer is let go of: Windows refused to commit memory.
pub(crate) fn let_go_of_idle_reads() {
    let idle = OPTIONS.get().and_then(|o| o.pool.as_ref()).and_then(|lock| {
        let mut pool = lock.try_lock().ok()?;
        pool.bytes = 0;
        Some(std::mem::take(&mut pool.bins))
    });
    drop(idle);
}

pub(crate) fn pooling() -> bool {
    OPTIONS.get().is_some_and(|o| o.pool.is_some())
}

/// Evidence of executed paths for ordinary builds, outside the timed run.
pub(crate) fn report_allocations() {
    if let Some(o) = OPTIONS.get()
        && (o.demand_zero || o.pool.is_some())
    {
        tracing::info!(
            reused = REUSES.load(Relaxed),
            demand_zero = VIRTUAL.load(Relaxed),
            heap = HEAP.load(Relaxed),
            "mip read allocations"
        );
    }
}

/// Sample pressure with the frame statistics, never once per allocation.
pub(crate) fn maintain() {
    if let Some(lock) = OPTIONS.get().and_then(|o| o.pool.as_ref()) {
        let free = crate::host::memory_headroom();
        if let Ok(mut pool) = lock.try_lock() {
            let was_paused = pool.recovery.as_ref().is_some_and(|s| s.paused);
            let before = pool.bytes;
            let retired = pool.trim(free, Instant::now());
            let paused = pool.recovery.as_ref().is_some_and(|s| s.paused);
            let released = before - pool.bytes;
            drop(pool);
            drop(retired);
            if paused != was_paused {
                tracing::info!(paused, released, "support pack RAM: idle mip retention");
            }
        }
    }
}

pub(super) struct Memory {
    block: Option<Block>,
    pub(super) len: usize,
    pub(super) reused: bool,
}

impl Memory {
    /// None where there is no memory left for it.
    pub(super) fn for_read(len: usize) -> Option<Arc<Self>> {
        #[cfg(feature = "diagnostics")]
        let mut timing = crate::mip_trace::span(crate::mip_trace::Kind::Heap, len as u64);
        let opts = options();
        let spare = opts
            .pool
            .as_ref()
            .filter(|_| (MIN..=MAX).contains(&len))
            .and_then(|lock| pool(lock)?.take(len));
        let reused = spare.is_some();
        let block = spare.or_else(|| {
            let demand_zero = opts.demand_zero && jaxe_shader::emit::rdna4::allow_mip_demand_zero();
            let pooled = crate::keepmem::on(crate::keepmem::READS) && opts.pool.is_some() && (MIN..=MAX).contains(&len);
            Block::new(if pooled { class(len) } else { len }, demand_zero)
        })?;
        if opts.pool.is_some() || opts.demand_zero {
            let counter = if reused {
                &REUSES
            } else if block.virtual_pages {
                &VIRTUAL
            } else {
                &HEAP
            };
            counter.fetch_add(1, Relaxed);
        }
        #[cfg(feature = "diagnostics")]
        if let Some(timing) = &mut timing {
            use crate::mip_trace::Kind;
            timing.outcome(if reused {
                Kind::Reuse
            } else if block.virtual_pages {
                Kind::Virtual
            } else {
                Kind::Heap
            });
        }
        Some(Arc::new(Self {
            block: Some(block),
            len,
            reused,
        }))
    }

    pub(super) fn at(&self) -> *mut u8 {
        self.block.as_ref().expect("live mip buffer").at
    }

    /// # Safety
    /// All held ranges have been successfully filled and no writer remains.
    pub(super) unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: the caller checked coverage. Only the logical length is visible.
        unsafe { std::slice::from_raw_parts(self.at(), self.len) }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        if let Some(lock) = &options().pool
            && (MIN..=MAX).contains(&self.len)
            && let Some(mut pool) = pool(lock)
        {
            let refused = pool.put(self.block.take().expect("last mip buffer reference"));
            drop(pool);
            drop(refused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Option<(u64, u64)> = Some((8 << 30, 8 << 30));

    #[test]
    fn demand_zero_threshold_and_allocation_failure_keep_initialized_storage() {
        for (len, enabled, fail, expect_virtual) in [
            (LARGE - 1, true, false, false),
            (LARGE, false, false, false),
            (LARGE, true, true, false),
            (LARGE, true, false, true),
        ] {
            let block = Block::allocate(len, enabled, |n| {
                if fail { None } else { Block::try_virtual(n) }
            })
            .unwrap();
            assert_eq!(block.virtual_pages, expect_virtual);
            if expect_virtual {
                assert_eq!(block.at as usize % 4096, 0);
            }
            // SAFETY: new exclusive storage of exactly len initialized bytes.
            let bytes = unsafe { std::slice::from_raw_parts_mut(block.at, len) };
            assert!(bytes.iter().all(|&b| b == 0));
            bytes[len - 1] = 9;
        }
    }

    #[test]
    fn large_mip_reads_are_zeroed_and_live_through_the_last_hold() {
        let len = LARGE + 1;
        let read = Arc::new(Memory {
            block: Block::new(len, true),
            len,
            reused: false,
        });
        let held = read.clone();
        drop(read);
        // SAFETY: the last hold owns the allocation and no worker is using it.
        unsafe {
            assert!(held.bytes().iter().all(|&b| b == 0));
            held.at().add(len - 1).write(17);
            assert_eq!(held.bytes()[len - 1], 17);
        }
    }

    #[test]
    fn reuse_selects_smallest_fit_and_accounts_for_real_capacity() {
        let mut pool = Pool::new(ROOM);
        for len in [LARGE, LARGE + 128] {
            assert!(pool.put(Block::new(len, true).unwrap()).is_ok());
        }
        assert!(pool.take(LARGE / 2).is_none());
        assert!(pool.take(LARGE + 129).is_none());
        let active = pool.take(LARGE - 1).unwrap();
        assert_eq!(active.capacity, LARGE);
        assert_eq!(pool.bytes, LARGE + 4096);
        // A live allocation survives a trim and cannot return under pressure.
        let retired = pool.trim(Some((8 << 30, 1 << 30)), Instant::now());
        assert_eq!(retired.len(), 1);
        assert_eq!(pool.bytes, 0);
        assert!(pool.put(active).is_err());
        assert!(pool.take(LARGE).is_none());
        assert!(pool.trim(ROOM, Instant::now()).is_empty());
        assert!(pool.put(Block::new(MIN, false).unwrap()).is_ok());
        drop(pool.trim(ROOM, pool.last_use + IDLE));
        assert_eq!(pool.bytes, 0);
    }

    #[test]
    fn support_ram_retires_only_idle_blocks_and_waits_for_stable_recovery() {
        for total in [None, Some(0), Some(32 << 30)] {
            assert!(!limited_ram(total));
        }
        for total in [8, 16] {
            assert!(limited_ram(Some(total << 30)));
        }
        let mut pool = Pool::with_policy(ROOM, true);
        let now = pool.last_use;
        assert!(pool.put(Block::new(MIN, false).unwrap()).is_ok());
        let held = pool.take(MIN).unwrap();
        assert!(pool.put(Block::new(MIN, false).unwrap()).is_ok());
        let low = Some((8 << 30, 2500 << 20));
        assert!(pool.trim(low, now).is_empty());
        assert_eq!(pool.bytes, MIN);
        assert!(!pool.trim(low, now).is_empty());
        assert_eq!(pool.bytes, 0);
        assert_eq!(pool.limit, 0);
        let held = pool.put(held).unwrap_err();
        for sample in [ROOM, None, ROOM, ROOM, Some((3 << 30, 8 << 30)), ROOM, ROOM] {
            drop(pool.trim(sample, now));
            assert_eq!(pool.limit, 0);
        }
        drop(pool.trim(ROOM, now));
        assert_eq!(pool.limit, LIMIT);
        assert!(pool.put(held).is_ok());
        let mut control = Pool::new(ROOM);
        for _ in 0..4 {
            drop(control.trim(low, now));
            assert_eq!(control.limit, LIMIT / 4);
        }
    }

    /// With `JAXE_KEEP_MEMORY=reads` a read finds the buffer of one a little shorter, which it does not without.
    #[test]
    fn a_kept_buffer_serves_the_next_read_of_about_its_size() {
        for (keep, reused) in [("0", false), ("reads=64", true)] {
            if crate::host::test_card::apart_with(&[("JAXE_KEEP_MEMORY", keep)]) {
                continue;
            }
            // (The child runs the pair it was started for.)
            let reused = if std::env::var("JAXE_KEEP_MEMORY").unwrap() == keep { reused } else { continue };
            for len in [300_000, 700_000, 5_000_000] {
                drop(Memory::for_read(len));
                assert_eq!(Memory::for_read(len + len / 100).unwrap().reused, reused, "{len}");
            }
            return;
        }
    }

    /// The idle pool goes in portions that the thread takes, the largest first, and never past what is asked for.
    #[test]
    fn an_idle_pool_is_let_go_of_a_portion_at_a_time() {
        let mut pool = Pool::new(ROOM);
        for len in [1 << 20, 1 << 20, 2 << 20, 3 << 20, 100 << 10] {
            assert!(pool.put(Block::new(len, true).unwrap()).is_ok());
        }
        let mut portion = |limit, takes| {
            let gone = pool.thin(limit, takes);
            let sizes: Vec<_> = gone.iter().flat_map(|(size, blocks)| vec![size >> 10; blocks.len()]).collect();
            (sizes, pool.bytes >> 10)
        };
        assert_eq!(portion(0, 0), (vec![], 7268));
        assert_eq!(portion(6 << 20, usize::MAX), (vec![3072], 4196));
        assert_eq!(portion(0, 3 << 20), (vec![1024, 2048], 1124));
        assert_eq!(portion(0, 1 << 20), (vec![1024], 100));
        assert_eq!(portion(0, 1 << 20), (vec![100], 0));
        assert_eq!(portion(0, 1 << 20), (vec![], 0));
        assert!(pool.bins.is_empty());
    }

    /// Ten seconds without a read: what the thread takes goes now, the rest at the next look.
    #[test]
    fn an_idle_pool_goes_by_the_thread_and_not_all_at_once() {
        if crate::host::test_card::apart_with(&[("JAXE_KEEP_MEMORY", "reads")]) {
            return;
        }
        const ALL: usize = 64 << 20;
        crate::keepmem::start();
        while !crate::keepmem::frees_reads() {
            std::thread::yield_now();
        }
        let mut pool = Pool::new(ROOM);
        pool.limit = usize::MAX;
        for _ in 0..100 {
            assert!(pool.put(Block::new(1 << 20, true).unwrap()).is_ok());
        }
        let idle = pool.last_use + IDLE;
        let gone = pool.trim(ROOM, idle);
        assert_eq!((gone.values().map(Vec::len).sum::<usize>(), pool.bytes), (64, 36 << 20));
        drop(gone);
        while crate::keepmem::takes_buffers() < ALL {
            std::thread::yield_now();
        }
        assert_ne!(pool.last_use, idle);
        assert_eq!(pool.trim(ROOM, idle).values().map(Vec::len).sum::<usize>(), 36);
        assert_eq!((pool.bytes, pool.last_use), (0, idle));
    }

    /// Idle buffers count against the commit limit too: a commit that Windows refuses elsewhere empties the pool.
    #[test]
    fn a_refused_commit_empties_the_pool() {
        if crate::host::test_card::apart_with(&[("JAXE_KEEP_MEMORY", "reads")]) {
            return;
        }
        // (No memory is touched there.)
        crate::keepmem::STREAMED.open(1 << 30, 64 << 16);
        let mut reads = [(); 2].map(|()| {
            drop(Memory::for_read(1 << 20));
            let refused = crate::keepmem::STREAMED.take(1 << 30, 1 << 16, |_, _| Err::<(), ()>(()));
            (refused, Memory::for_read(1 << 20).unwrap().reused)
        });
        assert_eq!(reads, [(Err(()), false); 2]);
        reads[0].1 = Memory::for_read(1 << 20).unwrap().reused;
        assert!(reads[0].1, "without a refusal it is found");
    }

    #[test]
    fn a_buffers_class_is_found_by_every_read_it_is_for() {
        for len in (MIN..=MAX).step_by(4097).chain([MIN, LARGE, MAX]) {
            let class = class(len);
            assert!(class >= len && class <= MAX && class <= len + len / 8, "{len} {class}");
        }
    }

    #[test]
    fn pool_rejects_excess_and_trims_on_ram_or_commit_pressure() {
        let mut pool = Pool::new(ROOM);
        assert_eq!(pool.limit, LIMIT);
        pool.limit = MIN;
        assert!(pool.put(Block::new(MIN, false).unwrap()).is_ok());
        assert!(pool.put(Block::new(MIN, false).unwrap()).is_err());
        assert_eq!(pool.bytes, MIN);
        assert_eq!(limit(Some((3 << 30, 8 << 30))), LIMIT / 4);
        assert_eq!(limit(Some((8 << 30, 3 << 30))), LIMIT / 4);
        assert_eq!(limit(None), 0);
        drop(pool.trim(Some((1 << 30, 8 << 30)), Instant::now()));
        assert_eq!(pool.limit, 0);
        assert_eq!(pool.bytes, 0);
    }
}
