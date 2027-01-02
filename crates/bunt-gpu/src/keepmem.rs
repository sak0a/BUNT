//! Memory nobody uses any more stays ours for a while, and goes back to Windows in small pieces on a thread of ours.
//!
//! Committing, giving back and discarding pages each take a lock of Windows' over the whole process, and as far as can be
//! told from outside the first touch of a page on any thread waits for it too. While streets load, the title's streaming
//! thread makes such a call for every chunk, under its pager's lock and ours. `BUNT_KEEP_MEMORY` (read once; off) takes them away from it, by parts:
//! - `arena`: streamed memory given back (`crate::pager`) stays committed for the next hand-out, up to a bound.
//! - `pages`: pages of loaded textures, which nothing reads once they are on the card (`crate::streamed::placed`), stay
//!   as they are up to a bound of their own.
//! - `reads`: read buffers of 256 KiB and more (`crate::mips::read_buffers`) are found again more often, and those that
//!   are too many are freed by the thread.
//! - `heap`: the write-combined heap's freed pages (`crate::wcdemand`) stay committed, and are committed outside its lock.
//!
//! `1` is all of them, `0` none, `auto` the first two on a PC with more than 20 GiB. `arena=1024` keeps that many MiB in
//! place of the bound. With `count` among the words, or with long frames traced, the calls are counted and said every ten
//! seconds.
//!
//! **What stays** is a set of pages by address ([`Set`]): committed, and nobody's. Whoever takes a range over takes its
//! pages out of the set first and commits only what is missing ([`Area::take`]). The thread takes the highest pages out
//! (the pager hands out the lowest free address first), at most [`PIECE`] at once, and calls Windows with no lock of ours
//! held; a hand-out that wants those very pages waits for that one call. After some calls it rests for as long as they
//! took ([`Pace`]). **How much stays** goes by the PC's memory ([`look`]), looked at every second. What would come to more
//! than [`SLACK`] over that goes back where it is let go of, as without the switch, so nothing piles up however fast
//! streets go by, nor where the thread does not run.
//!
//! **No hand-out promises zeros.** What stayed holds what its last owner wrote. A small page's slots have always come back
//! so here, and the ports named below hand whole blocks out so by default.
//!
//! That streamed memory may stay committed, bounded by free commit and memory, is from larpcity #6758 (ExzoTikStyle) as
//! Bedrock 420813b and Vodka 0209b943 carry it; the thread is Tequila's (4d901129, `pager.rs`), its rests Darner's
//! (e2781bed); telling a texture's pages no longer needed and then letting them leave the working set is Coroq's
//! (f5a5a20b, `memory/streamed/chunks.rs`). All GPL-3.0-or-later; written anew for this allocator.

use std::sync::atomic::{AtomicU64, Ordering::*};
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const ARENA: u8 = 1;
pub(crate) const PAGES: u8 = 2;
pub(crate) const READS: u8 = 4;
pub(crate) const HEAP: u8 = 8;
const PARTS: [&str; 4] = ["arena", "pages", "reads", "heap"];
/// The most one call of the thread gives back.
const PIECE: usize = 256 << 10;
/// What may wait for the thread, over the bound, before whoever lets go of memory gives it back itself.
const SLACK: u64 = 128 << 20;
/// Installed memory above which a PC has some to spare.
const ROOMY: u64 = 20 << 30;
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the switch asks for: parts, by part how many bytes stay in place of the bound, and the line of calls.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Asked {
    parts: u8,
    most: [Option<u64>; PARTS.len()],
    count: bool,
}

/// What `value` asks for on a PC with `installed` memory, and the words of it that say nothing.
fn parse(value: &str, installed: Option<u64>) -> (Asked, Vec<&str>) {
    let mut asked = Asked::default();
    let mut unknown = Vec::new();
    for word in value.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        let (name, most) = word.split_once('=').map_or((word, None), |(name, mib)| (name.trim(), Some(mib.trim().parse::<u32>())));
        match (PARTS.iter().position(|part| name.eq_ignore_ascii_case(part)), most) {
            (Some(i), None) => asked.parts |= 1 << i,
            (Some(i), Some(Ok(mib))) => {
                asked.parts |= 1 << i;
                asked.most[i] = Some(u64::from(mib) * MIB);
            }
            (None, None) if matches!(word, "1" | "on") => asked.parts = u8::MAX >> (8 - PARTS.len()),
            (None, None) if matches!(word, "0" | "off") => {}
            (None, None) if word.eq_ignore_ascii_case("count") => asked.count = true,
            (None, None) if word.eq_ignore_ascii_case("auto") => {
                asked.parts |= if installed.is_some_and(|b| b > ROOMY) { ARENA | PAGES } else { 0 };
            }
            _ => unknown.push(word),
        }
    }
    (asked, unknown)
}

/// What the switch asks for; none where it is not set.
fn asked() -> Option<Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("BUNT_KEEP_MEMORY").ok()?;
        let (asked, unknown) = parse(&value, crate::host::physical_ram());
        tracing::info!(?asked, ?unknown, "memory nobody uses stays ours for a while (BUNT_KEEP_MEMORY: {}, auto, count)", PARTS.join(", "));
        Some(asked)
    })
}

pub(crate) fn on(part: u8) -> bool {
    asked().is_some_and(|a| a.parts & part != 0)
}

/// Pages of one reservation, a bit each: which are committed as far as this knows, and which of those are nobody's.
struct Set {
    base: usize,
    there: Vec<u64>,
    kept: Vec<u64>,
    /// How many are nobody's, and the highest word that may name one.
    held: usize,
    top: usize,
    /// The pages the thread took out last, first and end, and the how manieth that was.
    leaving: (usize, usize),
    left: u64,
}

/// The words of a set that pages `a..b` lie in, with their bits.
fn words(a: usize, b: usize) -> impl Iterator<Item = (usize, u64)> {
    (a / 64..if a < b { b.div_ceil(64) } else { a / 64 }).map(move |w| {
        let (from, to) = (a.max(w * 64) - w * 64, b.min(w * 64 + 64) - w * 64);
        (w, (u64::MAX >> (64 - (to - from))) << from)
    })
}

impl Set {
    /// The runs of pages `a..b` that are committed, or that are not.
    fn runs(&self, a: usize, b: usize, committed: bool) -> Vec<(usize, usize)> {
        let mut runs: Vec<(usize, usize)> = Vec::new();
        for (w, bits) in words(a, b) {
            let mut left = bits & if committed { self.there[w] } else { !self.there[w] };
            while left != 0 {
                let page = w * 64 + left.trailing_zeros() as usize;
                left &= left - 1;
                match runs.last_mut() {
                    Some(run) if run.1 == page => run.1 += 1,
                    _ => runs.push((page, page + 1)),
                }
            }
        }
        runs
    }

    /// Pages `a..b` are somebody's now; the runs of them that are not committed.
    fn take(&mut self, a: usize, b: usize) -> Vec<(usize, usize)> {
        for (w, bits) in words(a, b) {
            self.held -= (self.kept[w] & bits).count_ones() as usize;
            self.kept[w] &= !bits;
        }
        self.runs(a, b, false)
    }

    /// Those of pages `a..b` that are committed are nobody's now.
    fn keep(&mut self, a: usize, b: usize) {
        for (w, bits) in words(a, b) {
            let new = bits & self.there[w] & !self.kept[w];
            self.held += new.count_ones() as usize;
            self.kept[w] |= new;
            self.top = self.top.max(w);
        }
    }

    /// Takes the highest run of at most `most` pages out, to be given back.
    fn highest(&mut self, most: usize) -> Option<(usize, usize)> {
        while self.kept[self.top] == 0 {
            self.top = self.top.checked_sub(1)?;
        }
        let w = self.top;
        let end = 64 - self.kept[w].leading_zeros() as usize;
        let run = (self.kept[w] << (64 - end)).leading_ones() as usize;
        let (a, b) = (w * 64 + end - run.min(most), w * 64 + end);
        for (w, bits) in words(a, b) {
            self.kept[w] &= !bits;
            self.there[w] &= !bits;
        }
        self.held -= b - a;
        Some((a, b))
    }
}

/// One reservation's [`Set`], and how its pages go back.
pub(crate) struct Area {
    page: usize,
    set: Mutex<Option<Set>>,
    /// Held over a whole [`Area::step`]: one at a time.
    stepping: Mutex<()>,
    /// How many runs are gone since the start ([`Set::left`]).
    gone: AtomicU64,
    give: fn(usize, usize),
    /// Bytes that are nobody's ([`Set::held`]), to be looked at without the lock.
    held: AtomicU64,
    /// The most of them there may be, 0 until the thread runs: past it they go back where they are let go of.
    most: AtomicU64,
    /// Pages taken over since the last line, and those of them that had to be committed.
    taken: [AtomicU64; 2],
}

/// Streamed memory (`crate::pager`), 64 KiB each.
pub(crate) static STREAMED: Area = Area::new(crate::pager::PAGE, crate::pager::system_decommit);
/// Pages of streamed memory that hold nothing but loaded textures' bytes: a chunk's still, but read by nobody.
pub(crate) static TEXTURES: Area = Area::new(4096, crate::streamed::give_back);
/// The write-combined heap (`crate::wcdemand`).
pub(crate) static WC_HEAP: Area = Area::new(4096, crate::wcdemand::system_decommit);

/// Committed memory of a chunk of its own that nothing reads stays until the thread finds it too much, or until
/// [`released`].
pub(crate) fn hold(at: usize, len: usize) {
    released(at, len);
    TEXTURES.keep(at, len);
}

/// `[at, at + len)` of streamed memory goes back to the pager: from now on the thread leaves it alone.
pub(crate) fn released(at: usize, len: usize) {
    if on(PAGES) {
        let _ = TEXTURES.take(at, len, |_, _| Ok::<(), ()>(()));
    }
}

impl Area {
    const fn new(page: usize, give: fn(usize, usize)) -> Area {
        let [gone, held, most] = [const { AtomicU64::new(0) }; 3];
        let taken = [const { AtomicU64::new(0) }; 2];
        Area { page, set: Mutex::new(None), stepping: Mutex::new(()), gone, give, held, most, taken }
    }

    /// The reservation is `[base, base + len)`, none of it committed.
    pub(crate) fn open(&self, base: usize, len: usize) {
        let _none_under_way = lock(&self.stepping);
        let n = (len / self.page).div_ceil(64).max(1);
        let (there, kept) = (vec![0; n], vec![0; n]);
        *lock(&self.set) = Some(Set { base, there, kept, held: 0, top: 0, leaving: (0, 0), left: self.gone.load(Relaxed) });
        self.held.store(0, Relaxed);
        // (Tests take the pieces themselves.)
        #[cfg(not(test))]
        start();
    }

    /// Whole pages of `[at, at + len)` that nobody else holds stay as they are when the caller lets go of them. Where that
    /// would be too much ([`Area::most`]), they go back here and now: until this returns they are the caller's.
    pub(crate) fn keep(&self, at: usize, len: usize) {
        let mut set = lock(&self.set);
        let Some(s) = set.as_mut() else { return };
        let (a, b) = ((at - s.base).div_ceil(self.page), ((at + len - s.base) / self.page).min(s.there.len() * 64));
        let runs = s.runs(a, b, true);
        let bytes = runs.iter().map(|(a, b)| b - a).sum::<usize>() * self.page;
        if self.held.load(Relaxed) + bytes as u64 <= self.most.load(Relaxed) {
            s.keep(a, b);
            self.held.store((s.held * self.page) as u64, Relaxed);
            return;
        }
        words(a, b).for_each(|(w, bits)| s.there[w] &= !bits);
        let base = s.base;
        drop(set);
        for (a, b) in runs {
            (self.give)(base + a * self.page, (b - a) * self.page);
        }
    }

    /// Whoever holds `[at, at + len)` from now on finds it committed: `commit` is asked for what is not. False where that
    /// was refused, also after all that stays elsewhere went back. What of the range is committed then, the caller gives
    /// to [`Area::keep`], as far as it is nobody else's.
    pub(crate) fn take<E>(&self, at: usize, len: usize, commit: impl Fn(usize, usize) -> Result<(), E>) -> Result<(), E> {
        let (base, missing, wait) = {
            let mut set = lock(&self.set);
            let Some(s) = set.as_mut() else { return commit(at, len) };
            let (a, b) = ((at - s.base) / self.page, (at + len - s.base).div_ceil(self.page));
            // Past the reservation, which Windows refuses.
            if b > s.there.len() * 64 {
                return commit(at, len);
            }
            self.taken[0].fetch_add((b - a) as u64, Relaxed);
            let missing = s.take(a, b);
            self.held.store((s.held * self.page) as u64, Relaxed);
            (s.base, missing, if s.leaving.0 < b && a < s.leaving.1 { s.left } else { 0 })
        };
        // Those very pages are in the thread's hands: only behind its call.
        let mut looks = 0;
        while self.gone.load(Acquire) < wait {
            looks += 1;
            if looks < 200 { std::hint::spin_loop() } else { std::thread::yield_now() }
        }
        for (a, b) in missing {
            let (at, len) = (base + a * self.page, (b - a) * self.page);
            if commit(at, len).is_err() {
                give_all();
                commit(at, len)?;
            }
            self.taken[1].fetch_add((b - a) as u64, Relaxed);
            if let Some(s) = lock(&self.set).as_mut() {
                words(a, b).for_each(|(w, bits)| s.there[w] |= bits);
            }
        }
        Ok(())
    }

    /// (Without the thread.) As much stays as there is.
    #[cfg(test)]
    pub(crate) fn allow_all(&self) {
        self.most.store(u64::MAX, Relaxed);
    }

    /// Bytes that are nobody's.
    pub(crate) fn held(&self) -> u64 {
        self.held.load(Relaxed)
    }

    /// Gives one piece back where more than `bound` bytes stay; how long that took.
    pub(crate) fn step(&self, bound: u64) -> Option<Duration> {
        if self.held() <= bound {
            return None;
        }
        let _one = lock(&self.stepping);
        let (at, len) = {
            let mut set = lock(&self.set);
            let s = set.as_mut()?;
            let over = s.held.saturating_sub((bound / self.page as u64) as usize);
            let (a, b) = if over == 0 { None } else { s.highest(over.min(PIECE / self.page)) }?;
            self.held.store((s.held * self.page) as u64, Relaxed);
            s.leaving = (a, b);
            s.left += 1;
            (s.base + a * self.page, (b - a) * self.page)
        };
        let began = Instant::now();
        (self.give)(at, len);
        self.gone.fetch_add(1, Release);
        Some(began.elapsed())
    }
}

/// Everything that counts against the PC's commit limit goes back at once: Windows refused to commit more.
fn give_all() {
    while STREAMED.step(0).is_some() || WC_HEAP.step(0).is_some() {}
    crate::mips::let_go_of_idle_reads();
    while free_piece().is_some() {}
}

/// How much free memory a PC has: 2 for 8 GiB and [`ROOMY`], 1 for 4 GiB, else 0. From less to more (`was`) only with half
/// a GiB on top, so that another program that moves about such a step does not make all that stays come and go.
fn level(installed: Option<u64>, spare: Option<u64>, was: usize) -> usize {
    let has = |gib: u64, level| spare.unwrap_or(0) >= gib * GIB + if was < level { GIB / 2 } else { 0 };
    match installed.is_some_and(|b| b > ROOMY) {
        true if has(8, 2) => 2,
        _ => usize::from(has(4, 1)),
    }
}

/// By [`level`] and part, how many MiB stay. A PC of 16 GiB (Windows tells a little less) gives most of it back as before.
/// (Coroq f6b88554 kept 2 GiB, then saw reads queue up and fewer objects drawn on a fast road, and none of it at 512 MiB.)
const BOUNDS: [[u64; PARTS.len()]; 3] = [[0; 4], [256, 0, 64, 32], [512, 512, 256, 64]];

/// What [`level`] goes by, of `free` memory and commit: the smaller, with what is kept here, which goes back as soon as it
/// is wanted. A texture's pages are memory, but their commit stays whatever becomes of them.
fn spare(free: Option<(u64, u64)>) -> Option<u64> {
    let kept = STREAMED.held() + WC_HEAP.held() + IDLE_READS.load(Relaxed);
    free.map(|(ram, commit)| (ram + TEXTURES.held()).min(commit) + kept)
}

/// The thread's look at the PC's memory, every second: the bounds for this `level`, and what may wait over them.
fn look(level: usize) -> [u64; PARTS.len()] {
    let most = asked().unwrap_or_default().most;
    let bounds: [u64; PARTS.len()] = std::array::from_fn(|i| most[i].unwrap_or(BOUNDS[level][i] * MIB));
    BOUND.iter().zip(bounds).for_each(|(at, bytes)| at.store(bytes, Relaxed));
    for (area, part) in AREAS {
        area.most.store(bounds[part].saturating_add(SLACK), Relaxed);
    }
    bounds
}

/// Bytes of read buffers that lie idle in their pool.
static IDLE_READS: AtomicU64 = AtomicU64::new(0);

/// How many bytes of read buffers may lie idle by `reads`, of which `idle` do now; none before the thread runs.
pub(crate) fn idle_reads(idle: usize) -> usize {
    if !on(READS) {
        return 0;
    }
    IDLE_READS.store(idle as u64, Relaxed);
    #[cfg(not(test))]
    start();
    BOUND[2].load(Relaxed) as usize
}

/// Read buffers nobody uses, each a reservation of its own, for the thread to free: address and length.
static BUFFERS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// Whether `reads` is on and the thread runs, which frees them.
pub(crate) fn frees_reads() -> bool {
    on(READS) && RUNS.load(Relaxed)
}

/// How many bytes of them the thread takes now.
pub(crate) fn takes_buffers() -> usize {
    let most = if frees_reads() { 64 << 20 } else { 0 };
    lock(&BUFFERS).iter().fold(most, |left: usize, (_, len)| left.saturating_sub(*len))
}

/// The thread frees the committed reservation `[at, at + len)`; false where it has enough to do, or does not run.
pub(crate) fn free_later(at: usize, len: usize) -> bool {
    let takes = len <= takes_buffers();
    if takes {
        lock(&BUFFERS).push((at, len));
    }
    takes
}

/// Gives a piece of the last buffer back, the buffer with its first piece; how long that took.
fn free_piece() -> Option<Duration> {
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, MEM_RELEASE, VirtualFree};
    let (at, len) = lock(&BUFFERS).pop()?;
    let began = Instant::now();
    let _call = crate::memcalls::call(crate::memcalls::Call::Release, len.min(PIECE));
    if len > PIECE {
        // SAFETY: a buffer nobody uses, handed over by its last owner, and out of the list meanwhile.
        unsafe { VirtualFree((at + len - PIECE) as *mut _, PIECE, MEM_DECOMMIT) };
        lock(&BUFFERS).push((at, len - PIECE));
    } else {
        // SAFETY: as above, the whole reservation.
        unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
    }
    let took = began.elapsed();
    count(Call::ReadFree, len.min(PIECE), took);
    Some(took)
}

/// The calls counted; [`CALLS`] says under which lock. The thread's own are under none.
#[derive(Clone, Copy)]
pub(crate) enum Call {
    Commit,
    Decommit,
    Texture,
    Read,
    ReadFree,
    HeapCommit,
    HeapDecommit,
    Protect,
    View,
}
const CALLS: [(&str, &str); 9] = [
    ("streamed memory committed", "under the pager's two locks"),
    ("streamed memory given back", "under the pager's two locks"),
    ("loaded textures' pages given back", "under none"),
    ("read buffers made", "under none"),
    ("read buffers freed", "under none"),
    ("write-combined heap committed", "under its lock"),
    ("write-combined heap given back", "under its lock"),
    ("title memory opened and closed for writes", "under the write watch's"),
    ("views of title memory mapped and taken away", "under the runtime's"),
];
const WHO: [&str; 4] = ["the title's threads", "its main thread", "ours", "the thread for it"];
const THREAD: usize = 3;
/// By call and by thread: how many, bytes, nanoseconds, the longest's microseconds and thread (the low 32 bits).
static COUNTS: [[[AtomicU64; 4]; WHO.len()]; CALLS.len()] = [const { [const { [const { AtomicU64::new(0) }; 4] }; WHO.len()] }; CALLS.len()];
static BOUND: [AtomicU64; PARTS.len()] = [const { AtomicU64::new(0) }; PARTS.len()];

thread_local! {
    /// Which of [`WHO`] this thread is, where that is known.
    static WHO_AM_I: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The switch says `count`, or long frames are traced.
pub(crate) fn counting() -> bool {
    asked().is_some_and(|a| a.count) || crate::frame_trace::tail::on()
}

/// Which of [`WHO`] this thread is: threads of ours have a name in Rust, of the title's only the one it starts with, which
/// `bunt-loader` makes.
fn who() -> usize {
    match std::thread::current().name() {
        None => 0,
        Some("title-main") => 1,
        Some(_) => 2,
    }
}

/// A call into Windows over `bytes` bytes took `took`.
pub(crate) fn count(call: Call, bytes: usize, took: Duration) {
    if !counting() {
        return;
    }
    let who = WHO_AM_I.with(|w| w.get().unwrap_or_else(who));
    let [n, all, ns, longest] = &COUNTS[call as usize][who];
    n.fetch_add(1, Relaxed);
    all.fetch_add(bytes as u64, Relaxed);
    ns.fetch_add(took.as_nanos() as u64, Relaxed);
    // SAFETY: a plain query.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    longest.fetch_max((took.as_micros() as u64) << 32 | u64::from(thread), Relaxed);
}

/// The calls since the last time, in words.
fn said() -> String {
    let mut lines = Vec::new();
    for ((call, under), by) in CALLS.iter().zip(&COUNTS) {
        for (i, (who, counts)) in WHO.iter().zip(by).enumerate() {
            let outside = i == THREAD || on(HEAP) && *call == CALLS[Call::HeapCommit as usize].0;
            let under = if outside { "under none" } else { under };
            let [n, bytes, ns, longest] = counts.each_ref().map(|c| c.swap(0, Relaxed));
            if n != 0 {
                let (ms, longest_ms) = (ns as f64 / 1e6, (longest >> 32) as f64 / 1e3);
                lines.push(format!(
                    "{call}: {who} {n} times {under}, {:.1} MiB, {ms:.2} ms, longest {longest_ms:.2} ms (thread {})",
                    bytes as f64 / MIB as f64,
                    longest as u32
                ));
            }
        }
    }
    lines.join("; ")
}

/// Every ten seconds, where anything is counted: the calls, what stays, and how much of what was handed out was there.
pub(crate) fn report() {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let since = now.saturating_sub(SAID.load(Relaxed));
    if since < 10_000 || !counting() {
        return;
    }
    SAID.store(now, Relaxed);
    let calls = said();
    let [taken, missing] = STREAMED.taken.each_ref().map(|n| n.swap(0, Relaxed) * STREAMED.page as u64 / MIB);
    if calls.is_empty() && taken == 0 {
        return;
    }
    tracing::info!(
        seconds = since / 1000,
        calls,
        streamed_kept_mib = STREAMED.held() / MIB,
        streamed_bound_mib = BOUND[0].load(Relaxed) / MIB,
        streamed_handed_out_mib = taken,
        streamed_not_there_mib = missing,
        textures_kept_mib = TEXTURES.held() / MIB,
        textures_bound_mib = BOUND[1].load(Relaxed) / MIB,
        heap_kept_mib = WC_HEAP.held() / MIB,
        heap_bound_mib = BOUND[3].load(Relaxed) / MIB,
        "memory calls"
    );
}

pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        if let Err(error) = std::thread::Builder::new().name("bunt-give-back".into()).spawn(run) {
            tracing::error!(%error, "no thread to give memory back on: nothing stays (BUNT_KEEP_MEMORY)");
        }
    });
}

/// The thread rests for as long as it was in calls, but only once that comes to a millisecond: no sleep is much shorter,
/// and one behind every call held it to some 2,000 pieces a second, however small they were.
#[derive(Default)]
struct Pace(Duration);

impl Pace {
    /// After calls that took `took`: how long to rest now, if at all.
    fn rest(&mut self, took: Duration) -> Option<Duration> {
        self.0 += took;
        (self.0 >= Duration::from_millis(1)).then(|| std::mem::take(&mut self.0))
    }
}

/// What the thread looks after, by part.
static AREAS: [(&Area, usize); 3] = [(&STREAMED, 0), (&TEXTURES, 1), (&WC_HEAP, 3)];
static RUNS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The thread: at a low priority, but not in the call, where a thread that has no processor would keep Windows' lock.
fn run() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    // SAFETY: this thread's own priority.
    let priority = |p| unsafe { SetThreadPriority(GetCurrentThread(), p) };
    priority(THREAD_PRIORITY_BELOW_NORMAL);
    WHO_AM_I.set(Some(THREAD));
    let installed = crate::host::physical_ram();
    let mut pace = Pace::default();
    let mut has = BOUNDS.len();
    loop {
        has = level(installed, spare(crate::host::memory_headroom()), has);
        let bounds = look(has);
        RUNS.store(true, Relaxed);
        let looked = Instant::now();
        while looked.elapsed() < Duration::from_secs(1) {
            priority(THREAD_PRIORITY_NORMAL);
            let calls = AREAS.iter().map(|(area, part)| area.step(bounds[*part])).chain([free_piece()]);
            let took = calls.flatten().reduce(|a, b| a + b);
            priority(THREAD_PRIORITY_BELOW_NORMAL);
            if let Some(rest) = took.map_or(Some(Duration::from_millis(20)), |took| pace.rest(took)) {
                std::thread::sleep(rest);
            }
        }
    }
}

#[cfg(test)]
mod tests;
