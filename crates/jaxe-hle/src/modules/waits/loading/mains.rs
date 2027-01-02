//! What the title's main thread waits for while it loads (`JAXE_LOAD_WAITS=1`, off).
//!
//! Its sleeps and its waits for one object are noted, with the title's functions on its stack.
//! Once the loading screen is gone, a line says for which of them the load stood how long.
//! Another says how long the title built its render phases, and what its creations of pipelines
//! took of the layer in that time (`jaxe_gpu::pipeline::creates`). Nothing is shortened or
//! changed. It needs no build with diagnostics, and a wait costs some microseconds more.
//!
//! The title draws its loading screen also while it waits for the player to press a button. That
//! is no load, and it lasts as long as the layer keeps the input back to make pipelines. So the
//! load is counted from the last look for a press ([`PRESS`]), and the time before it is told by
//! itself.
//!
//! What the functions do is not ours to know by itself: Tequila, virage and Coroq found that
//! [`PRESS`] looks for a press, enginehook and snap that [`ROOM`] gives one of the 32 records a
//! pipeline is created with, Bedrock that [`RENDER`] waits for the render thread, and Clancy what
//! [`JOBS`] are. Only the places are used here.
//!
//! A wait for several objects, in a lock of Windows' own or of the layer's is not seen and counts
//! as running.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use windows_sys::Win32::System::Diagnostics::Debug::{RtlCaptureStackBackTrace, RtlLookupFunctionEntry};

use jaxe_gpu::pipeline::creates::{self, Creates};

use super::{STREAMING, now_us};

/// Functions of the title, by where they begin.
const PRESS: u32 = 0x021b_7070;
const ROOM: u32 = 0x00f9_fbd0;
const RENDER: u32 = 0x023c_f6a0;
const JOBS: [u32; 2] = [0x0509_8940, 0x005d_f600];

/// So many of them are told of a wait, from the innermost.
const DEEP: usize = 6;
/// A shorter wait is only added up: its stack is not looked at.
const SHORT_US: u64 = 100;
/// So many are kept. A load has some ten thousand.
const KEPT: usize = 1 << 17;
/// So many different ones are told, the longest first.
const TOLD: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Wait {
    begin: u64,
    us: u64,
    /// The place in the title it was called from, and the functions; 0 where there are no more.
    from: u32,
    functions: [u32; DEEP],
    /// The layer kept the input back.
    held: bool,
}

static ON: AtomicBool = AtomicBool::new(false);
static WAITS: Mutex<Vec<Wait>> = Mutex::new(Vec::new());
/// A loading screen was told of: from then on only what is during one is kept.
static TOLD_ONE: AtomicBool = AtomicBool::new(false);

fn waits() -> MutexGuard<'static, Vec<Wait>> {
    WAITS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// When the title built its render phases, and its creations of pipelines meanwhile.
static PHASES: Mutex<Option<(u64, u64, Creates)>> = Mutex::new(None);

/// Whether the environment asks for it: read before the title is bound to its functions, as its
/// waits for an object pass here only then.
pub(in crate::modules::waits) fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var("JAXE_LOAD_WAITS").is_ok_and(|v| v.trim() == "1"))
}

pub(super) fn start() {
    creates::count();
    ON.store(true, Relaxed);
    tracing::info!("loading screen: what the title's main thread waits for is noted (JAXE_LOAD_WAITS)");
}

/// A loading screen begins. What was before the first one is kept: the wait for a press can be.
pub(super) fn begins() {
    if ON.load(Relaxed) && TOLD_ONE.load(Relaxed) {
        waits().clear();
    }
}

/// `build` is the title's routine that builds its render phases.
pub fn building_phases<T>(build: impl FnOnce() -> T) -> T {
    if !ON.load(Relaxed) {
        return build();
    }
    creates::take();
    let begin = now_us();
    let built = build();
    *PHASES.lock().unwrap_or_else(PoisonError::into_inner) = Some((begin, now_us(), creates::take()));
    built
}

/// A wait of this thread, noted when this is dropped.
pub(in crate::modules::waits) struct Noting(Option<u64>);

/// This thread waits from now on.
#[inline]
pub(in crate::modules::waits) fn notes() -> Noting {
    Noting((ON.load(Relaxed) && is_main()).then(now_us))
}

/// Whether this is the title's main thread (`jaxe_loader` names it).
fn is_main() -> bool {
    thread_local! {
        static MAIN: Cell<Option<bool>> = const { Cell::new(None) };
    }
    MAIN.get().unwrap_or_else(|| {
        let is = std::thread::current().name() == Some("title-main");
        MAIN.set(Some(is));
        is
    })
}

impl Drop for Noting {
    fn drop(&mut self) {
        let Some(begin) = self.0 else { return };
        if TOLD_ONE.load(Relaxed) && !super::stands() {
            return;
        }
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        // The title may ask for the error of the call this stood around.
        // SAFETY: this thread's own value.
        let error = unsafe { GetLastError() };
        let us = now_us().saturating_sub(begin);
        let (from, functions) = if us < SHORT_US { (0, [0; DEEP]) } else { stack() };
        let held = jaxe_gpu::pipeline::holding_input();
        let mut all = waits();
        if all.len() < KEPT {
            all.push(Wait { begin, us, from, functions, held });
        }
        drop(all);
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }
}

/// Where the title called from, and its functions on this thread's stack. (The layer's own frames
/// above them are left out.)
fn stack() -> (u32, [u32; DEEP]) {
    let [base, size] = jaxe_gpu::titlewaits::title();
    let (mut frames, mut from, mut out) = ([std::ptr::null_mut(); 28], 0, [0; DEEP]);
    // SAFETY: fills at most so many return addresses.
    let n = unsafe { RtlCaptureStackBackTrace(1, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) };
    let of_title = frames[..usize::from(n)]
        .iter()
        .filter_map(|&f| (f as usize).checked_sub(base).filter(|&at| base != 0 && at < size));
    for (to, at) in out.iter_mut().zip(of_title) {
        if from == 0 {
            from = at as u32;
        }
        let mut image = 0;
        // SAFETY: looks the address up in the function tables Windows has, of code that is mapped.
        let entry = unsafe { RtlLookupFunctionEntry((base + at) as u64, &mut image, std::ptr::null_mut()) };
        // SAFETY: an entry of the table, whose places are offsets from `image`.
        *to = unsafe { entry.as_ref() }.map_or(at as u32, |e| (image as usize + e.BeginAddress as usize - base) as u32);
    }
    (from, out)
}

/// What a wait was for, as far as it is known.
fn group(w: &Wait) -> usize {
    let has = |f: u32| w.functions.contains(&f);
    if has(ROOM) {
        0
    } else if has(RENDER) {
        1
    } else if JOBS.iter().any(|&f| has(f)) {
        2
    } else if STREAMING.contains(&(w.from as usize)) {
        3
    } else {
        4
    }
}

/// The waits of a loading screen that stood in `stood` (microseconds), added up.
#[derive(Debug, Default, PartialEq, Eq)]
struct Load {
    /// Until the press, and the part of it in which the layer kept the input back.
    press: u64,
    held: u64,
    /// From then on.
    load: u64,
    /// By [`group`].
    groups: [u64; 5],
    /// By the functions, the longest first: microseconds and how many.
    most: Vec<([u32; DEEP], u64, u32)>,
}

fn add_up(all: &[Wait], stood: [u64; 2]) -> Load {
    let mut out = Load::default();
    let mut from = stood[0];
    for w in all.iter().filter(|w| w.functions.contains(&PRESS) && w.begin <= stood[1]) {
        out.press += w.us;
        out.held += if w.held { w.us } else { 0 };
        from = from.max(w.begin + w.us);
    }
    out.load = stood[1].saturating_sub(from);
    let mut by: HashMap<[u32; DEEP], (u64, u32)> = HashMap::new();
    for w in all.iter().filter(|w| (from..=stood[1]).contains(&w.begin)) {
        let us = w.us.min(stood[1] - w.begin);
        out.groups[group(w)] += us;
        let sum = by.entry(w.functions).or_default();
        *sum = (sum.0 + us, sum.1 + 1);
    }
    out.most = by.into_iter().map(|(f, (us, n))| (f, us, n)).collect();
    out.most.sort_by_key(|&(f, us, _)| (std::cmp::Reverse(us), f));
    out.most.truncate(TOLD);
    out
}

/// Says what the loading screen that is gone stood for.
pub(super) fn say(stood: [u64; 2]) {
    if !ON.load(Relaxed) {
        return;
    }
    TOLD_ONE.store(true, Relaxed);
    let all = std::mem::take(&mut *waits());
    let phases = PHASES.lock().unwrap_or_else(PoisonError::into_inner).take();
    let sums = add_up(&all, stood);
    let ms = |us: u64| us / 1000;
    let [pipelines, render, jobs, streaming, other] = sums.groups.map(ms);
    let mut most = String::new();
    for (functions, us, n) in &sums.most {
        use std::fmt::Write;
        let names: Vec<_> = functions.iter().filter(|&&f| f != 0).map(|f| format!("{f:#x}")).collect();
        let name = if names.is_empty() { "each under 0.1 ms".to_owned() } else { names.join(" < ") };
        let _ = write!(most, "\n  {} ms in {n}: {name}", ms(*us));
    }
    tracing::info!(
        press_ms = ms(sums.press),
        input_held_ms = ms(sums.held),
        load_ms = ms(sums.load),
        ran_ms = ms(sums.load.saturating_sub(sums.groups.iter().sum())),
        pipelines_ms = pipelines,
        render_ms = render,
        jobs_ms = jobs,
        streaming_ms = streaming,
        other_ms = other,
        left_out = all.len() == KEPT,
        "loading screen: what the title's main thread waited for (JAXE_LOAD_WAITS)"
    );
    tracing::info!("loading screen: its longest waits from the press on, by the title's functions (JAXE_LOAD_WAITS):{most}");
    let Some((begin, end, creates)) = phases else { return };
    tracing::info!(
        ms = ms(end - begin),
        // (From the begin of the load. A press ends it from the pause menu too, but is not seen there.)
        after_ms = ms(begin.saturating_sub(stood[1].saturating_sub(sums.load))),
        waited_for_room_ms = ms(all.iter().filter(|w| group(w) == 0 && (begin..end).contains(&w.begin)).map(|w| w.us).sum()),
        created = creates.created,
        busy_ms = creates.busy.as_millis() as u64,
        sum_ms = creates.sum.as_millis() as u64,
        longest_us = creates.longest.as_micros() as u64,
        at_once = creates.at_once,
        "loading screen: the title built its render phases, and what the pipelines it created took of the layer (JAXE_LOAD_WAITS)"
    );
}

#[cfg(test)]
mod tests;
