//! Refreshes of host copies over real title memory, write-watched or in
//! guarded views, against a model that keeps one "stale" note per page.
//! Everything from [`Shadow::update`] down to `GetWriteWatch` and the page
//! guards is the engine's own code. Only the D3D12 buffer is a stand-in.

use super::*;
use std::mem::ManuallyDrop;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEM_COMMIT, MEM_RESERVE, MapViewOfFileEx, PAGE_READWRITE,
    VirtualAlloc,
};

const CHUNK: usize = cold_skip::CHUNK_PAGES * PAGE;

thread_local! {
    /// This thread's counts of refreshed pages: calls, looked at, passed over.
    pub(super) static COUNTED: std::cell::Cell<(u64, u64, u64)> = const { std::cell::Cell::new((0, 0, 0)) };
}

/// The journal is the process's: one test at a time.
static ALONE: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// `GetWriteWatch` answers.
    Watched,
    /// A mapped view: 64 KiB guards.
    View,
    /// Neither: copied whole every time.
    Plain,
}

/// `len` bytes of title memory at a 2 MiB boundary near 53 GiB, where the
/// title's GPU heap lies.
struct Title {
    base: usize,
    len: usize,
}

impl Title {
    fn new(kind: Kind, len: usize) -> Title {
        static NEXT: std::sync::atomic::AtomicUsize =
            std::sync::atomic::AtomicUsize::new(0xd_6300_0000);
        for _ in 0..64 {
            let hint = NEXT.fetch_add(len.next_multiple_of(CHUNK) + 4 * CHUNK, Ordering::Relaxed);
            // SAFETY: new pages of our own.
            let at = unsafe {
                match kind {
                    Kind::View => {
                        let file = CreateFileMappingW(
                            INVALID_HANDLE_VALUE,
                            std::ptr::null(),
                            PAGE_READWRITE,
                            0,
                            len as u32,
                            std::ptr::null(),
                        );
                        assert!(!file.is_null());
                        MapViewOfFileEx(file, FILE_MAP_ALL_ACCESS, 0, 0, len, hint as *const _).Value
                    }
                    _ => VirtualAlloc(
                        hint as *const _,
                        len,
                        MEM_RESERVE | MEM_COMMIT | if kind == Kind::Watched { 0x20_0000 } else { 0 },
                        PAGE_READWRITE,
                    ),
                }
            };
            if at as usize == hint {
                assert_eq!(hint % CHUNK, 0);
                let title = Title { base: hint, len };
                // Windows notes a page never touched as written when it is first read, too: the
                // copy would take it once more than the model below, which knows only writes.
                // (Each of its own pages of 4 KiB, not one in each of ours of 64.)
                (0..len).step_by(4096).for_each(|page| title.write(page, 0));
                return title;
            }
        }
        panic!("no title memory");
    }

    fn write(&self, offset: usize, value: u8) {
        assert!(offset < self.len);
        // SAFETY: inside the allocation. A guarded page faults and is opened.
        unsafe { ((self.base + offset) as *mut u8).write_volatile(value) }
    }

    fn bytes(&self, at: usize, len: usize) -> &[u8] {
        assert!(at >= self.base && at + len <= self.base + self.len);
        // SAFETY: inside the allocation, and nothing writes it meanwhile.
        unsafe { std::slice::from_raw_parts(at as *const u8, len) }
    }
}

struct Mirror {
    /// Never dropped: the buffer has no methods.
    shadow: ManuallyDrop<Shadow>,
    data: *mut u8,
    start: usize,
    len: usize,
    /// Per page: never taken whole, or written since.
    stale: Vec<bool>,
}
// SAFETY: test-only, the mapping is written under the copy's own lock.
unsafe impl Send for Mirror {}
unsafe impl Sync for Mirror {}

impl Mirror {
    fn new(start: usize, len: usize) -> Mirror {
        let data = Box::leak(vec![0xcdu8; len].into_boxed_slice()).as_mut_ptr();
        let object = Box::into_raw(Box::new(0usize));
        // SAFETY: no method of the buffer is called and it is not released.
        let buffer = unsafe { crate::host::test_card::stand_in(object.cast()) };
        let shadow = Shadow::new(buffer, data, 0, start as u64, len as u64);
        let pages = (start + len).div_ceil(PAGE) - start / PAGE;
        Mirror {
            shadow: ManuallyDrop::new(shadow),
            data,
            start,
            len,
            stale: vec![true; pages],
        }
    }

    fn held(&self, at: usize, len: usize) -> &[u8] {
        assert!(at >= self.start && at + len <= self.start + self.len);
        // SAFETY: inside the mapping, and no refresh runs meanwhile.
        unsafe { std::slice::from_raw_parts(self.data.add(at - self.start), len) }
    }

    fn written(&mut self, at: usize) {
        if at / PAGE >= self.start / PAGE
            && let Some(p) = self.stale.get_mut(at / PAGE - self.start / PAGE)
        {
            *p = true;
        }
    }

    /// The bytes a plain walk copies for `[a, b)`, noting whole pages taken.
    fn plain(&mut self, a: usize, b: usize) -> usize {
        let (start, end) = (self.start, self.start + self.len);
        let mut bytes = 0;
        for page in a / PAGE..b.div_ceil(PAGE) {
            let stale = &mut self.stale[page - start / PAGE];
            let (lo, hi) = (page * PAGE, (page + 1) * PAGE);
            if *stale {
                bytes += hi.min(b) - lo.max(a);
                if lo.max(start) >= a && hi.min(end) <= b {
                    *stale = false;
                }
            }
        }
        bytes
    }
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
    /// An offset under `n`, half of the time within bytes of a page or chunk
    /// boundary.
    fn edge(&mut self, n: usize) -> usize {
        let unit = [PAGE, CHUNK][self.below(2)];
        match self.below(4) {
            0 => self.below(n),
            1 => (self.below(n / unit + 1) * unit).min(n - 1),
            2 => (self.below(n / unit + 1) * unit + self.below(3)).min(n - 1),
            _ => (self.below(n / unit + 1) * unit).saturating_sub(1 + self.below(3)).min(n - 1),
        }
    }
}

fn outside_busy(a: usize, b: usize, busy: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut busy = busy.to_vec();
    busy.sort_unstable();
    let (mut at, mut free) = (a, Vec::new());
    for (x, y) in busy.into_iter().filter(|r| r.0 < b && r.1 > a) {
        if x > at {
            free.push((at, x));
        }
        at = at.max(y);
    }
    if at < b {
        free.push((at, b));
    }
    free
}

#[derive(Default, Debug)]
struct Tally {
    refreshes: usize,
    whole_chunks: usize,
    /// Refreshes that left title bytes behind, and the pages.
    behind: usize,
    behind_pages: usize,
    /// Refreshes that copied more (less) than the plain walk, and the bytes.
    over: usize,
    over_bytes: usize,
    under: usize,
    /// Refreshes that touched a range shaders may be writing.
    trod: usize,
}

/// Random writes and refreshes of three copies that overlap.
fn schedule(kind: Kind, seed: u64, steps: usize, until: std::time::Instant, submissions: bool) -> Tally {
    let title = Title::new(kind, 5 * CHUNK);
    let mut rng = Rng(seed | 1);
    let mut mirrors = [
        Mirror::new(title.base, 5 * CHUNK),
        Mirror::new(title.base + 13, 4 * CHUNK - 84),
        Mirror::new(title.base + CHUNK / 2, 3 * CHUNK + 5 * PAGE + 7),
    ];
    let mut tally = Tally::default();
    let mut step = 0;
    while step < steps || std::time::Instant::now() < until {
        step += 1;
        // A submission's one asking over some of the memory.
        let asked = submissions && rng.below(2) == 0;
        if asked {
            let ranges: Vec<_> = (0..1 + rng.below(3))
                .map(|_| {
                    let m = &mirrors[rng.below(3)];
                    let a = rng.edge(m.len);
                    (m.start + a, m.start + a + 1 + rng.edge(m.len - a))
                })
                .collect();
            crate::watch::ask_once(&ranges);
        }
        for _ in 0..1 + rng.below(3) {
            for _ in 0..rng.below(3) {
                let at = rng.edge(title.len);
                title.write(at, rng.below(256) as u8);
                if asked {
                    crate::watch::wrote(title.base + at, 1);
                }
                for m in &mut mirrors {
                    m.written(title.base + at);
                }
            }
            let m = &mut mirrors[rng.below(3)];
            let (lo, hi) = match rng.below(6) {
                0 | 1 => (0, m.len),
                2 => {
                    let c = (m.start.next_multiple_of(CHUNK) - m.start) + CHUNK * rng.below(2);
                    (c, c + CHUNK * (1 + rng.below(2)))
                }
                3 => (rng.edge(m.len), m.len),
                4 => (0, 1 + rng.edge(m.len)),
                _ => {
                    let a = rng.edge(m.len);
                    (a, a + 1 + rng.edge(m.len - a))
                }
            };
            let (from, to) = (m.start + lo, m.start + hi.min(m.len));
            let busy: Vec<(usize, usize)> = (0..if rng.below(4) == 0 { 1 + rng.below(2) } else { 0 })
                .map(|_| {
                    let a = rng.edge(m.len - 1);
                    (m.start + a, m.start + a + 1 + rng.below(3 * PAGE).min(m.len - a - 1))
                })
                .collect();
            for &r in &busy {
                m.shadow.pending.lock().unwrap().push(r);
            }
            m.shadow.has_pending.store(!busy.is_empty(), Ordering::Release);
            let free = outside_busy(from, to, &busy);
            let kept: Vec<Vec<u8>> = busy.iter().map(|&(a, b)| m.held(a, b - a).to_vec()).collect();
            let copied = m.shadow.update(from, to - from);
            let plain: usize = if kind == Kind::Plain {
                free.iter().map(|r| r.1 - r.0).sum()
            } else {
                free.iter().map(|&(a, b)| m.plain(a, b)).sum()
            };
            m.shadow.has_pending.store(false, Ordering::Release);
            m.shadow.pending.lock().unwrap().retain(|_| false);
            tally.refreshes += 1;
            tally.whole_chunks += free
                .iter()
                .map(|&(a, b)| (b / CHUNK).saturating_sub(a.div_ceil(CHUNK)))
                .sum::<usize>();
            // In pieces of a page: comparing byte by byte is slow in a debug build.
            let behind: usize = free
                .iter()
                .map(|&(a, b)| {
                    let title = title.bytes(a, b - a).chunks(PAGE);
                    m.held(a, b - a).chunks(PAGE).zip(title).filter(|(x, y)| x != y).count()
                })
                .sum();
            tally.behind += usize::from(behind > 0);
            tally.behind_pages += behind;
            tally.over += usize::from(copied > plain);
            tally.over_bytes += copied.saturating_sub(plain);
            tally.under += usize::from(copied < plain);
            tally.trod += usize::from(busy.iter().zip(&kept).any(|(&(a, b), k)| m.held(a, b - a) != &k[..]));
        }
        if asked {
            crate::watch::ask_once_end();
        }
    }
    tally
}

#[test]
fn refresh_matches_a_plain_page_walk_over_real_title_memory() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    // `alt` changes every 20 s: long enough to see both changes.
    let least = std::time::Duration::from_secs(if cold_skip::mode() == 2 { 43 } else { 0 });
    let mut bad = Vec::new();
    for kind in [Kind::Watched, Kind::View, Kind::Plain] {
        for (i, submissions) in [(1u64, false), (2, true)] {
            let long = kind == Kind::Watched && !submissions;
            let until = std::time::Instant::now() + if long { least } else { Default::default() };
            let mut all = Tally::default();
            for seed in 0..3u64 {
                let t = schedule(kind, 0x9e37_79b9 * (seed + 1) + i, 200, until, submissions);
                all.refreshes += t.refreshes;
                all.whole_chunks += t.whole_chunks;
                all.behind += t.behind;
                all.behind_pages += t.behind_pages;
                all.over += t.over;
                all.over_bytes += t.over_bytes;
                all.under += t.under;
                all.trod += t.trod;
            }
            println!("mode={} {kind:?} one_asking={submissions} {all:?}", cold_skip::mode());
            // A page told to the journal under a submission's one asking is
            // found again by the next asking: copied once more, on purpose.
            let counted = !submissions && (all.over > 0 || all.under > 0);
            if all.behind > 0 || all.trod > 0 || counted {
                bad.push((kind, submissions, all));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Refreshes of overlapping copies on several threads while the title
/// writes. Once it stops, one more refresh must leave nothing behind.
#[test]
fn concurrent_refreshes_never_hide_a_title_write() {
    // It starts threads in each of 400 rounds, and the stall watch has 256 places for threads and gives
    // none back: a test of it that came later in the same process found no place.
    if crate::host::test_card::apart() {
        return;
    }
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    for kind in [Kind::Watched, Kind::View] {
        let title = Title::new(kind, 2 * CHUNK);
        let mirrors = [
            Mirror::new(title.base, 2 * CHUNK),
            Mirror::new(title.base + 13, 2 * CHUNK - 84),
            Mirror::new(title.base, CHUNK + 3 * PAGE),
        ];
        let (mut hidden, mut rounds) = (0, 0);
        let started = std::time::Instant::now();
        while rounds < 400 && started.elapsed().as_secs() < 60 {
            rounds += 1;
            std::thread::scope(|scope| {
                for t in 0..3usize {
                    let mirrors = &mirrors;
                    scope.spawn(move || {
                        for k in 0..6 {
                            let m = &mirrors[(t + k / 3) % 3];
                            m.shadow.update(m.start, m.len);
                        }
                    });
                }
                let title = &title;
                scope.spawn(move || {
                    let mut rng = Rng(rounds as u64 * 0x1234_5677 + 1);
                    for _ in 0..3 {
                        title.write(rng.below(CHUNK), rng.below(256) as u8);
                        for _ in 0..rng.below(4000) {
                            std::hint::spin_loop();
                        }
                    }
                });
            });
            for m in &mirrors {
                m.shadow.update(m.start, m.len);
                hidden += usize::from(m.held(m.start, m.len) != title.bytes(m.start, m.len));
            }
        }
        println!("mode={} {kind:?} rounds={rounds} copies left behind={hidden}", cold_skip::mode());
        assert_eq!(hidden, 0, "{kind:?}");
    }
}

/// What the copy keeps per 2 MiB chunk is sized by the copy, not by where in
/// the address space its title memory lies.
#[test]
fn chunk_record_is_sized_by_the_copy() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let title = Title::new(Kind::Watched, 2 * CHUNK);
    let small = Mirror::new(title.base + PAGE, 3 * PAGE);
    let large = Mirror::new(title.base, 2 * CHUNK);
    for m in [&small, &large] {
        m.shadow.update(m.start, m.len);
        m.shadow.update(m.start, m.len);
    }
    let entries = |m: &Mirror| m.shadow.verified.lock().unwrap().len();
    println!("entries: small {} large {}", entries(&small), entries(&large));
    assert!(entries(&small) <= 1);
    assert!(entries(&large) <= 2);
}

/// Counting reads the clock and two shared counters: once a refresh, not
/// once a page, with the same totals.
#[test]
fn refresh_counts_its_pages_once() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let title = Title::new(Kind::Watched, 4 * CHUNK);
    let m = Mirror::new(title.base, 4 * CHUNK);
    let pages = 4 * cold_skip::CHUNK_PAGES as u64;
    for refresh in 0..3 {
        COUNTED.set((0, 0, 0));
        m.shadow.update(m.start, m.len);
        let (calls, looked, passed) = COUNTED.get();
        println!("refresh {refresh}: calls {calls}, looked at {looked}, passed over {passed}");
        assert_eq!((calls, looked + passed), (1, pages));
    }
}
