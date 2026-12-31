//! Memory nobody uses any more stays ours for a while, and goes back to Windows in small pieces on a thread of ours.
//!
//! Committing, giving back and discarding pages each take a lock of Windows' over the whole process, and as far as can be
//! told from outside the first touch of a page on any thread waits for it too. While streets load, the title's streaming
//! thread makes such a call for every chunk, under its pager's lock and ours. `JAXE_KEEP_MEMORY` (read once; off) takes them away from it, by parts:
//! - `arena`: streamed memory given back (`crate::pager`) stays committed for the next hand-out, up to a bound.
//! - `pages`: pages of loaded textures, which nothing reads once they are on the card (`crate::streamed::placed`), stay
//!   as they are up to a bound of their own.
//! - `reads`: read buffers of 256 KiB and more (`crate::mips::read_buffers`) are found again more often, and those that
//!   are too many are freed by the thread.
//! - `heap`: the write-combined heap's freed pages (`crate::wcdemand`) stay committed, and are committed outside its lock.
//!
//! `1` is all of them, `0` none; `arena=1024` keeps that many MiB in place of the bound. Set to anything, the calls are
//! counted and said every ten seconds.
//!
//! **What stays** is a set of pages by address ([`Set`]): committed, and nobody's. Whoever takes a range over takes its
//! pages out of the set first and commits only what is missing ([`Area::take`]). The thread takes the highest pages out
//! (the pager hands out the lowest free address first), at most [`PIECE`] at once, and calls Windows with no lock of ours
//! held; a hand-out that wants those very pages waits for that one call. After each call it rests as long as the call
//! took. **How much stays** goes by the PC's memory ([`bounds`]), looked at every second.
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
const MIB: u64 = 1 << 20;
const GIB: u64 = 1 << 30;

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the switch asks for: parts, and by part how many bytes stay in place of the bound.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    parts: u8,
    most: [Option<u64>; PARTS.len()],
}

/// What `value` asks for, and the words of it that say nothing.
fn parse(value: &str) -> (Asked, Vec<&str>) {
    let mut asked = Asked { parts: 0, most: [None; PARTS.len()] };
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
            _ => unknown.push(word),
        }
    }
    (asked, unknown)
}

/// What the switch asks for; none where it is not set.
fn asked() -> Option<Asked> {
    static ASKED: OnceLock<Option<Asked>> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let value = std::env::var("JAXE_KEEP_MEMORY").ok()?;
        let (asked, unknown) = parse(&value);
        tracing::info!(?asked, ?unknown, "memory nobody uses stays ours for a while (JAXE_KEEP_MEMORY: {})", PARTS.join(", "));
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
    /// Pages `a..b` are somebody's now; the runs of them that are not committed.
    fn take(&mut self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut missing: Vec<(usize, usize)> = Vec::new();
        for (w, bits) in words(a, b) {
            self.held -= (self.kept[w] & bits).count_ones() as usize;
            self.kept[w] &= !bits;
            let mut gone = bits & !self.there[w];
            while gone != 0 {
                let page = w * 64 + gone.trailing_zeros() as usize;
                gone &= gone - 1;
                match missing.last_mut() {
                    Some(run) if run.1 == page => run.1 += 1,
                    _ => missing.push((page, page + 1)),
                }
            }
        }
        missing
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
        let taken = [const { AtomicU64::new(0) }; 2];
        Area { page, set: Mutex::new(None), stepping: Mutex::new(()), gone: AtomicU64::new(0), give, taken }
    }

    /// The reservation is `[base, base + len)`, none of it committed.
    pub(crate) fn open(&self, base: usize, len: usize) {
        let _none_under_way = lock(&self.stepping);
        let n = (len / self.page).div_ceil(64).max(1);
        let (there, kept) = (vec![0; n], vec![0; n]);
        *lock(&self.set) = Some(Set { base, there, kept, held: 0, top: 0, leaving: (0, 0), left: self.gone.load(Relaxed) });
        // (Tests take the pieces themselves.)
        #[cfg(not(test))]
        start();
    }

    /// Whole pages of `[at, at + len)` that nobody holds any more stay as they are.
    pub(crate) fn keep(&self, at: usize, len: usize) {
        if let Some(s) = lock(&self.set).as_mut() {
            s.keep((at - s.base).div_ceil(self.page), ((at + len - s.base) / self.page).min(s.there.len() * 64));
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
            (s.base, s.take(a, b), if s.leaving.0 < b && a < s.leaving.1 { s.left } else { 0 })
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

    /// Bytes that are nobody's.
    pub(crate) fn held(&self) -> u64 {
        lock(&self.set).as_ref().map_or(0, |s| (s.held * self.page) as u64)
    }

    /// Gives one piece back where more than `bound` bytes stay; how long that took.
    pub(crate) fn step(&self, bound: u64) -> Option<Duration> {
        let _one = lock(&self.stepping);
        let (at, len) = {
            let mut set = lock(&self.set);
            let s = set.as_mut()?;
            let over = s.held.saturating_sub((bound / self.page as u64) as usize);
            let (a, b) = if over == 0 { None } else { s.highest(over.min(PIECE / self.page)) }?;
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
}

/// By part, how many bytes stay for the PC's `installed` memory, with `spare` of both its memory
/// and its commit limit free or kept here. A PC of 16 GiB (Windows tells a little less) gives most of it back as before.
/// (Coroq f6b88554 kept 2 GiB, then saw reads queue up and fewer objects drawn on a fast road, and none of it at 512 MiB.)
fn bounds(installed: Option<u64>, spare: Option<u64>) -> [u64; PARTS.len()] {
    let roomy = installed.is_some_and(|b| b > 20 * GIB);
    match spare.unwrap_or(0) {
        s if s < 4 * GIB => [0; 4],
        s if roomy && s >= 8 * GIB => [512 * MIB, 512 * MIB, 256 * MIB, 64 * MIB],
        _ => [256 * MIB, 0, 64 * MIB, 32 * MIB],
    }
}

/// What [`bounds`] goes by, of `free` memory and commit: what is kept here goes back as soon as it is wanted.
fn spare(free: Option<(u64, u64)>) -> Option<u64> {
    free.map(|(ram, commit)| ram.min(commit) + STREAMED.held() + TEXTURES.held() + WC_HEAP.held())
}

/// The bytes of read buffers that may lie idle, with `free` memory and commit and `idle` bytes now: none where `reads` is
/// not asked for.
pub(crate) fn idle_reads(free: Option<(u64, u64)>, idle: u64) -> Option<usize> {
    let of = || bounds(crate::host::physical_ram(), spare(free).map(|b| b + idle))[2];
    on(READS).then(|| asked().and_then(|a| a.most[2]).unwrap_or_else(of) as usize)
}

/// Read buffers nobody uses, each a reservation of its own, for the thread to free: address and length.
static BUFFERS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

/// The thread frees the committed reservation `[at, at + len)`; false where it has enough to do, or there is none.
pub(crate) fn free_later(at: usize, len: usize) -> bool {
    let mut buffers = lock(&BUFFERS);
    let waits = on(READS) && buffers.iter().map(|b| b.1).sum::<usize>() + len <= 64 << 20;
    if waits {
        buffers.push((at, len));
        #[cfg(not(test))]
        start();
    }
    waits
}

/// Gives a piece of the last buffer back, the buffer with its first piece; how long that took.
fn free_piece() -> Option<Duration> {
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, MEM_RELEASE, VirtualFree};
    let (at, len) = lock(&BUFFERS).pop()?;
    let began = Instant::now();
    let _call = crate::memcalls::call(crate::memcalls::Call::Release, len.min(PIECE));
    if len > PIECE {
        // SAFETY: a buffer nobody uses, handed over by its last owner. Only this thread takes any out.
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
const WHO: [&str; 3] = ["the title's threads", "ours", "the thread for it"];
/// By call and by thread: how many, bytes, nanoseconds, the longest's microseconds and thread (the low 32 bits).
static COUNTS: [[[AtomicU64; 4]; WHO.len()]; CALLS.len()] = [const { [const { [const { AtomicU64::new(0) }; 4] }; 3] }; CALLS.len()];
static BOUND: [AtomicU64; PARTS.len()] = [const { AtomicU64::new(0) }; PARTS.len()];

thread_local! {
    /// Which of [`WHO`] this thread is, where that is known.
    static WHO_AM_I: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

/// The switch is set, or long frames are traced.
pub(crate) fn counting() -> bool {
    asked().is_some() || crate::frame_trace::tail::on()
}

/// A call into Windows over `bytes` bytes took `took`.
pub(crate) fn count(call: Call, bytes: usize, took: Duration) {
    if !counting() {
        return;
    }
    // Threads of ours have a name in Rust, the title's have none there.
    let who = WHO_AM_I.with(|w| w.get().unwrap_or_else(|| usize::from(std::thread::current().name().is_some())));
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
            let outside = i == 2 || on(HEAP) && *call == CALLS[Call::HeapCommit as usize].0;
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

#[cfg_attr(test, allow(dead_code))]
fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        // Without it what stays has no bound, so that is said.
        if let Err(error) = std::thread::Builder::new().name("jaxe-give-back".into()).spawn(run) {
            tracing::error!(%error, "no thread to give memory back on: what is kept stays");
        }
    });
}

/// The thread: at a low priority, but not in the call, where a thread that has no processor would keep Windows' lock.
fn run() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_NORMAL,
    };
    // SAFETY: this thread's own priority.
    let priority = |p| unsafe { SetThreadPriority(GetCurrentThread(), p) };
    priority(THREAD_PRIORITY_BELOW_NORMAL);
    WHO_AM_I.set(Some(2));
    let installed = crate::host::physical_ram();
    let most = asked().map_or([None; PARTS.len()], |a| a.most);
    loop {
        let areas = [(&STREAMED, 0), (&TEXTURES, 1), (&WC_HEAP, 3)];
        let of = bounds(installed, spare(crate::host::memory_headroom()));
        let bound: [u64; PARTS.len()] = std::array::from_fn(|i| most[i].unwrap_or(of[i]));
        BOUND.iter().zip(bound).for_each(|(at, bytes)| at.store(bytes, Relaxed));
        let looked = Instant::now();
        while looked.elapsed() < Duration::from_secs(1) {
            let mut idle = true;
            for i in 0..=areas.len() {
                priority(THREAD_PRIORITY_NORMAL);
                let took = areas.get(i).map_or_else(free_piece, |(area, part)| area.step(bound[*part]));
                priority(THREAD_PRIORITY_BELOW_NORMAL);
                if let Some(took) = took {
                    idle = false;
                    std::thread::sleep(took);
                }
            }
            if idle {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

#[cfg(test)]
mod tests;
