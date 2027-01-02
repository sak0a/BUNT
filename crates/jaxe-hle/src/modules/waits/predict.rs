//! How long a thread looks before it sleeps, by its last waits for the same object: `JAXE_WAIT_PREDICT`.
//!
//! With `JAXE_WAIT_SPIN_US=50`, which our launchers send from 12 logical processors on, a thread of the title's asks
//! for 50 us before it sleeps. That saves the way through Windows where the object is there by then, and is a
//! processor taken from others where it is not. Looking never was worse for the mean than for the long frames.
//!
//! With `=1` a thread whose last three waits for an object each slept and took twice that time or more looks for 3 us
//! only. Every eighth such wait looks for all of it, and one that is short, found or anything else ends the habit. So
//! at the most one wait in four is found late that would have been found while looking. `=count` changes nothing and
//! tells what the habit would do: the wait's own length says it. In both, a line every 30 s, the frame's two threads
//! apart from all others.
//!
//! Only waits without an end and without calls in between, as most of the title's job workers' are. What a wait gives
//! back is Windows' own answer in every case; only how often it is asked before is another. A wait that
//! `JAXE_TITLE_PRIO_FLOOR` watches is left as it is. Without `JAXE_WAIT_SPIN_US` there is nothing to shorten.
//!
//! The rule is an outside agent's for this engine (its third research return, patch 12, GPL-3.0-or-later), whose
//! model says 0.07 ms a frame at 720p if 40 of 160 waits are long. Nobody has counted them.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, SetLastError};

/// How long one looks whose waits are long.
const SHORT_US: u32 = 3;
/// So many long waits make the habit, and so many short looks follow before one of all the time.
const HABIT: u8 = 3;
const LOOKS: u8 = 7;
/// Objects whose last waits a thread remembers.
const SLOTS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Asked {
    Nothing,
    Counted,
    Habit,
}

fn asked(value: Option<&str>) -> Asked {
    match value.map(str::trim) {
        Some("1") => Asked::Habit,
        Some("count") => Asked::Counted,
        _ => Asked::Nothing,
    }
}

fn mode() -> Asked {
    static ASKED: OnceLock<Asked> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = asked(std::env::var("JAXE_WAIT_PREDICT").ok().as_deref());
        if asked != Asked::Nothing {
            tracing::info!(?asked, "how long a thread looks before it sleeps (JAXE_WAIT_PREDICT)");
        }
        asked
    })
}

/// Whether waits that look for `spin_us` have a habit.
pub(super) fn on(spin_us: u32) -> bool {
    spin_us > SHORT_US && mode() != Asked::Nothing
}

/// What a wait came to.
#[derive(Clone, Copy)]
pub(super) struct Waited {
    pub(super) result: u32,
    /// It was not there while the thread looked.
    pub(super) slept: bool,
    /// From its begin to its end, if it came to what it waited for.
    pub(super) us: u32,
}

thread_local! {
    /// By object, how many long waits it had in a row: from [`HABIT`] on the looks are short, and the last of them
    /// is followed by one of all the time.
    static LAST: [Cell<(usize, u8)>; SLOTS] = const { [const { Cell::new((0, 0)) }; SLOTS] };
    static MINE: [Cell<u32>; 6] = const { [const { Cell::new(0) }; 6] };
}

/// A wait for `object`. `wait` is given how long to look.
pub(super) fn wait(object: usize, spin_us: u32, wait: impl FnOnce(u32) -> Waited) -> u32 {
    let shorter = mode() == Asked::Habit && jaxe_gpu::wait_predict(true);
    // (A handle's low two bits are nothing.)
    let slot = (object >> 2) % SLOTS;
    let (last, long) = LAST.with(|l| l[slot].get());
    let long = if last == object { long } else { 0 };
    let short = (HABIT..HABIT + LOOKS).contains(&long);
    let waited = wait(if short && shorter { SHORT_US } else { spin_us });
    // (A thread's own memory can be asked of Windows, which then sets the last error anew.)
    // SAFETY: the calling thread's own.
    let error = unsafe { GetLastError() };
    let next = match waited {
        Waited { result: 0, slept: true, us } if us >= 2 * spin_us => {
            if long == HABIT + LOOKS { HABIT } else { long + 1 }
        }
        _ => 0,
    };
    LAST.with(|l| l[slot].set((object, next)));
    note(short, spin_us, &waited);
    // SAFETY: as above.
    unsafe { SetLastError(error) };
    waited.result
}

const WAITS: usize = 0;
/// Found while looking.
const FOUND: usize = 1;
/// The habit asks for a short look.
const SHORT: usize = 2;
/// Of those, what came within the time of a long one, but not of a short one.
const MISSED: usize = 3;
/// Microseconds of looking that the habit saves.
const SAVED: usize = 4;
/// Of the waits above, those not told yet.
const UNTOLD: usize = 5;

/// Since the last line: of the frame's two threads, and of all others.
static ALL: [[AtomicU64; 5]; 2] = [const { [const { AtomicU64::new(0) }; 5] }; 2];
/// A thread tells its counts once it has so many waits, so that they cost nobody a line of memory.
const TOGETHER: u32 = 64;
const REPORT: Duration = Duration::from_secs(30);

fn note(short: bool, spin_us: u32, waited: &Waited) {
    // (A wait that gave none of it has no length.)
    let there = waited.result == 0;
    let missed = short && there && waited.us < spin_us && (waited.slept || waited.us > SHORT_US);
    let saved = if short && !missed && waited.slept { spin_us - SHORT_US } else { 0 };
    let add = [1, u32::from(!waited.slept), u32::from(short), u32::from(missed), saved, 1];
    MINE.with(|mine| {
        for (n, add) in mine.iter().zip(add) {
            n.set(n.get().saturating_add(add));
        }
        if mine[UNTOLD].get() >= TOGETHER {
            let all = &ALL[usize::from(!jaxe_gpu::freeze::leads_the_frame())];
            for (all, n) in all.iter().zip(mine) {
                all.fetch_add(u64::from(n.take()), Relaxed);
            }
            mine[UNTOLD].set(0);
            tell();
        }
    });
}

fn tell() {
    static SINCE: Mutex<Option<(Instant, u64)>> = Mutex::new(None);
    let Ok(mut since) = SINCE.try_lock() else { return };
    let now = (Instant::now(), jaxe_gpu::frame::current());
    let Some((at, frame)) = *since else {
        *since = Some(now);
        return;
    };
    if now.0 - at >= REPORT {
        *since = Some(now);
        let counts = ALL.each_ref().map(|of| of.each_ref().map(|n| n.swap(0, Relaxed)));
        tracing::info!("{}", line(mode(), &counts, now.1 - frame));
    }
}

fn line(asked: Asked, counts: &[[u64; 5]; 2], frames: u64) -> String {
    let a_frame = |n: u64| n as f64 / frames.max(1) as f64;
    let of = |who: &str, n: &[u64; 5]| {
        format!(
            "{who} {:.1}, found while looking {:.1}, short looks by habit {:.1}, of those too short {:.2}, looking saved {:.3} ms",
            a_frame(n[WAITS]), a_frame(n[FOUND]), a_frame(n[SHORT]), a_frame(n[MISSED]), a_frame(n[SAVED]) / 1e3
        )
    };
    format!(
        "waits without an end, a frame ({}): {}; {} (JAXE_WAIT_PREDICT)",
        if asked == Asked::Habit { "looks shortened" } else { "only counted" },
        of("update and render thread", &counts[0]),
        of("all others", &counts[1]),
    )
}

#[cfg(test)]
mod tests;
