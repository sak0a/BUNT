//! Which of the title's places for contexts are taken: whether a sixth recording thread fits beside async compute.
//!
//! Each recording thread draws with one context and has a second one for the title's compute queues. Every context has
//! a number by which its lists are known: 0 to 4 those that draw, 5 to 10 the others, each from a mask of its own, and
//! both look into one table of eleven. It also has one of twelve places in what the title keeps for each texture, from
//! a third mask, and so has the render thread's. A sixth thread would draw with number 5, which is a compute queue's
//! now. So what is asked here: which numbers and places are taken, by whom, if ever more are, and whether a context
//! that draws uses that table at all.
//!
//! Only with `BUNT_RECORD_TIMES=1`, and only read. Where the numbers and places lie: hustler-amd-steady (7e0bb6f),
//! larpmore (`async_lend.rs`) and Coroq (`slots.rs`), all GPL-3.0-or-later.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use bunt_game::hooks::Contexts;

static TITLE: OnceLock<(Contexts, usize)> = OnceLock::new();

/// Numbers there can be: eight threads' and six for the compute queues, if they were apart.
const NUMBERS: usize = 16;

/// A context's number and place.
type Seat = (u8, u32);

/// Of one thread: what it draws with, and its second context.
type Pair = (Seat, Option<Seat>);

/// The threads' contexts, each once.
static PAIRS: Mutex<Vec<Pair>> = Mutex::new(Vec::new());
/// By number, drawing and for the compute queues: jobs whose thread has it, and those in which its entry changed.
static JOBS: [[[AtomicU32; 2]; 2]; NUMBERS] = [const { [const { [const { AtomicU32::new(0) }; 2] }; 2] }; NUMBERS];
/// What was free in every frame: numbers for drawing, for the compute queues, and places.
static FREE: [AtomicU32; 3] = [const { AtomicU32::new(u32::MAX) }; 3];

thread_local! {
    static MINE: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

pub(super) fn install(contexts: Contexts, base: usize) {
    let _ = TITLE.set((contexts, base));
}

/// # Safety
/// An aligned or unaligned `T` of the title's, mapped for good or alive during this call.
unsafe fn read<T: Copy>(at: usize) -> T {
    // SAFETY: the caller's.
    unsafe { (at as *const T).read_unaligned() }
}

/// The entry of each of a thread's two contexts in the table of last lists, as a job begins.
pub(crate) struct Before([Option<(usize, u64)>; 2]);

/// A recording thread begins a job with these two contexts (0: none).
///
/// # Safety
/// The title's own, alive for the job.
pub(crate) unsafe fn begins(draws: usize, second: usize) -> Before {
    let none = Before([None; 2]);
    let Some((t, base)) = TITLE.get().filter(|_| super::wanted() && draws != 0) else { return none };
    // SAFETY: the caller's.
    let seat = |context: usize| unsafe { (read::<u8>(context + t.number_at), read::<u32>(context + t.place_at)) };
    let pair: Pair = (seat(draws), (second != 0).then(|| seat(second)));
    if MINE.replace((draws, second)) != (draws, second) {
        let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
    let entry = |number: u8| {
        let at = base + t.last_lists + usize::from(number) * 8;
        // SAFETY: an entry of the title's table.
        (usize::from(number) < t.numbers).then(|| (usize::from(number), unsafe { read::<u64>(at) }))
    };
    Before([entry(pair.0.0), pair.1.and_then(|s| entry(s.0))])
}

/// That job is recorded.
pub(crate) fn ends(before: Before) {
    let Some((t, base)) = TITLE.get() else { return };
    for (which, (number, was)) in before.0.into_iter().enumerate().filter_map(|(which, b)| Some((which, b?))) {
        // SAFETY: an entry of the title's table.
        let now = unsafe { read::<u64>(base + t.last_lists + number * 8) };
        JOBS[number][which][0].fetch_add(1, Relaxed);
        JOBS[number][which][1].fetch_add(u32::from(now != was), Relaxed);
    }
}

/// A frame begins.
pub(super) fn looks() {
    let Some((t, base)) = TITLE.get() else { return };
    // SAFETY: three masks of the title's.
    let free = unsafe {
        [
            read::<u8>(base + t.drawing_free).into(),
            read::<u8>(base + t.second_free).into(),
            read::<u16>(base + t.places_free).into(),
        ]
    };
    for (all, free) in FREE.iter().zip::<[u32; 3]>(free) {
        all.fetch_and(free, Relaxed);
    }
}

fn bits(of: u32, from: usize) -> String {
    let said: Vec<_> = (0..32).filter(|i| of >> i & 1 != 0).map(|i| (from + i).to_string()).collect();
    if said.is_empty() { "none".into() } else { said.join(" ") }
}

/// What there is to say, if it is not what was said last.
pub(super) fn says() -> Option<String> {
    static SAID: Mutex<String> = Mutex::new(String::new());
    let (t, base) = TITLE.get()?;
    let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if pairs.is_empty() {
        return None;
    }
    pairs.sort_unstable();
    let seat = |s: &Seat| format!("{} in place {}", s.0, s.1 as i32);
    let each = |of: &dyn Fn(&Pair) -> Option<String>| {
        let said: Vec<_> = pairs.iter().filter_map(of).collect();
        if said.is_empty() { "none".into() } else { said.join(", ") }
    };
    let changed = |which: usize| {
        let of = JOBS.iter().enumerate().filter_map(|(number, jobs)| {
            let [jobs, changed] = jobs[which].each_ref().map(|n| n.load(Relaxed));
            // (Full tens, so that the line is not another one each time.)
            (jobs > 0).then(|| format!("{number}: {} %", (u64::from(changed) * 10).div_ceil(jobs.into()) * 10))
        });
        let of: Vec<_> = of.collect();
        if of.is_empty() { "none".into() } else { of.join(", ") }
    };
    let [drawing, second, places] = FREE.each_ref().map(|f| f.load(Relaxed));
    let kept =
        crate::subrender::home(t.pages_kept).map_or((base + t.pages_kept, crate::subrender::BUILT), |at| (at, 8));
    // SAFETY: the title's table by rank, of as many entries, or ours in its place.
    let kept = (0..kept.1).map(|rank| unsafe { read::<u32>(kept.0 + rank * 4) }).take_while(|&n| n != 0);
    let line = format!(
        "contexts by number: those that draw {}; those for compute queues {}. Free in every frame: numbers {} and {}, places {}. Jobs in \
         which a number's entry in the table of last lists changed: drawing {}; for compute queues {}. Pages kept for the oldest jobs: {}",
        each(&|p| Some(seat(&p.0))),
        each(&|p| p.1.as_ref().map(seat)),
        bits(drawing & 0xFF, 0),
        bits(second & 0xFF, t.second_from),
        bits(places & 0xFFFF, 0),
        changed(0),
        changed(1),
        kept.map(|n| n.to_string()).collect::<Vec<_>>().join(" "),
    );
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    (*said != line).then(|| {
        said.clone_from(&line);
        line
    })
}

#[cfg(test)]
#[path = "contexts_tests.rs"]
mod tests;
