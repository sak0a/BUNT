//! What play still had to wait for: one line in every build that says how much
//! making pipelines ahead can still win.
//!
//! Counted from the world's first frame on, and apart for its first
//! [`ENTRY_FRAMES`] frames, in which the world comes up behind the loading
//! screen. A pipeline counts at the first draw or dispatch that asks for it. If
//! it is not made then, the line has how long that thread stood, and `stood_ms`
//! has the time in which any title thread did: waits side by side count once.
//! `translated` has the waits in which a shader was translated for the first time
//! on this PC (by any thread): no list of pipelines helps those.
//! How many are on the shipped list (`super::known`), whether that list
//! is made ahead in this run or not.

use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::blobs::Built;

const ENTRY_FRAMES: u64 = 600;
/// The longest waits named, and the shortest that is worth its name.
const NAMED: usize = 12;
const NAMED_FROM_US: u64 = 16_000;
/// Keys kept between two lines. More are counted and not told apart.
const KEPT: usize = 8192;

struct Wait {
    key: String,
    us: u64,
    built: Built,
    /// Shaders the cache had no translation of, meanwhile.
    translated: u64,
}

/// Counts of one stretch of the run.
#[derive(Default)]
struct Stretch {
    needed: u64,
    not_ready: u64,
    compiled: u64,
    translated: u64,
    waited_us: u64,
    over_100ms: u64,
    over_1s: u64,
    /// Of the shipped list: first needed, not ready then, and how long that took.
    on_list: [u64; 3],
    worst: Vec<Wait>,
    stood: Duration,
}

struct State {
    /// Asked for since the last line and made already: their keys.
    ready: [Vec<String>; 2],
    waits: [Vec<Wait>; 2],
    /// Threads that stand now, and since when the first of them does.
    standing: u32,
    since: Option<Instant>,
    total: [Stretch; 2],
    created: Vec<String>,
    created_on_list: u64,
    created_total: u64,
}

const fn stretch() -> Stretch {
    Stretch {
        needed: 0,
        not_ready: 0,
        compiled: 0,
        translated: 0,
        waited_us: 0,
        over_100ms: 0,
        over_1s: 0,
        on_list: [0; 3],
        worst: Vec::new(),
        stood: Duration::ZERO,
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    ready: [const { Vec::new() }; 2],
    waits: [const { Vec::new() }; 2],
    standing: 0,
    since: None,
    total: [const { stretch() }; 2],
    created: Vec::new(),
    created_on_list: 0,
    created_total: 0,
});
/// Something was counted since the last line.
static NEW: AtomicBool = AtomicBool::new(false);

/// 0 in the world's first frames, 1 after; `None` before it.
fn now() -> Option<usize> {
    let first = crate::capture::first_world_frame()?;
    Some(usize::from(
        crate::queue::presented().saturating_sub(first) >= ENTRY_FRAMES,
    ))
}

impl State {
    fn enter(&mut self, at: Instant) {
        if self.standing == 0 {
            self.since = Some(at);
        }
        self.standing += 1;
    }

    fn leave(&mut self, stretch: usize, at: Instant) {
        self.standing = self.standing.saturating_sub(1);
        if self.standing == 0
            && let Some(since) = self.since.take()
        {
            self.total[stretch].stood += at.saturating_duration_since(since);
        }
    }

    /// Works the keys since the last line into the counts.
    fn settle(&mut self, listed: impl Fn(&str) -> bool) {
        for (at, total) in self.total.iter_mut().enumerate() {
            for key in self.ready[at].drain(..) {
                total.on_list[0] += u64::from(listed(&key));
            }
            for wait in self.waits[at].drain(..) {
                if listed(&wait.key) {
                    total.on_list[0] += 1;
                    total.on_list[1] += 1;
                    total.on_list[2] += wait.us;
                }
                if wait.us >= NAMED_FROM_US {
                    total.worst.push(wait);
                }
            }
            total.worst.sort_by_key(|w| std::cmp::Reverse(w.us));
            total.worst.truncate(NAMED);
        }
        for key in self.created.drain(..) {
            self.created_on_list += u64::from(listed(&key));
        }
    }
}

/// A thread that stands for a pipeline ([`wait`]), until it is dropped.
pub(super) struct Standing<'a> {
    state: &'a Mutex<State>,
    stretch: usize,
    began: Instant,
    /// The pipeline, for the first to ask for it.
    first: Option<&'a str>,
    built: &'a dyn Fn() -> Built,
    /// The shader cache's misses when it began.
    misses: u64,
}

impl Drop for Standing<'_> {
    fn drop(&mut self) {
        let ended = Instant::now();
        let us = ended.duration_since(self.began).as_micros() as u64;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.leave(self.stretch, ended);
        let Some(key) = self.first else { return };
        let built = (self.built)();
        let translated = crate::shader_cache::counts().1.saturating_sub(self.misses);
        let total = &mut state.total[self.stretch];
        total.needed += 1;
        total.not_ready += 1;
        total.compiled += u64::from(built == Built::Compiled);
        total.translated += u64::from(translated > 0);
        total.waited_us += us;
        total.over_100ms += u64::from(us >= 100_000);
        total.over_1s += u64::from(us >= 1_000_000);
        let waits = &mut state.waits[self.stretch];
        if waits.len() < KEPT {
            waits.push(Wait {
                key: key.to_owned(),
                us,
                built,
                translated,
            });
        }
        NEW.store(true, Relaxed);
    }
}

/// The calling title thread asks for a pipeline that is not made, the `first` to
/// do so: it stands until the answer is dropped. `None` before the world.
pub(super) fn wait<'a>(
    key: &'a str,
    first: bool,
    built: &'a dyn Fn() -> Built,
) -> Option<Standing<'a>> {
    let stretch = now()?;
    let began = Instant::now();
    STATE.lock().unwrap_or_else(|e| e.into_inner()).enter(began);
    Some(Standing {
        state: &STATE,
        stretch,
        began,
        first: first.then_some(key),
        built,
        misses: crate::shader_cache::counts().1,
    })
}

/// The first draw or dispatch with a pipeline that is made already.
pub(super) fn ready(key: &str) {
    let Some(stretch) = now() else { return };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.total[stretch].needed += 1;
    let ready = &mut state.ready[stretch];
    if ready.len() < KEPT {
        ready.push(key.to_owned());
    }
    NEW.store(true, Relaxed);
}

/// The title created a pipeline this run had not met.
pub(super) fn created(key: &str) {
    if now().is_none() {
        return;
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.created_total += 1;
    if state.created.len() < KEPT {
        state.created.push(key.to_owned());
    }
    NEW.store(true, Relaxed);
}

fn waits(worst: &[Wait], listed: impl Fn(&str) -> bool) -> String {
    let mut text = String::new();
    for wait in worst {
        let _ = write!(
            text,
            "{}{} {} ms{}{}{}",
            if text.is_empty() { "" } else { ", " },
            wait.key.get(..12).unwrap_or(&wait.key),
            wait.us / 1000,
            match wait.built {
                Built::Unknown => "",
                Built::Loaded => " loaded",
                Built::Compiled => " compiled",
            },
            if wait.translated > 0 {
                " translated"
            } else {
                ""
            },
            if listed(&wait.key) {
                " on the list"
            } else {
                ""
            }
        );
    }
    text
}

/// The line, on the thread that writes the cache: at most once a minute, and at
/// the end of the run (`last`), if there is anything new.
pub(super) fn say(last: bool) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if (!last && now < SAID.load(Relaxed) + 60_000) || !NEW.swap(false, Relaxed) {
        return;
    }
    SAID.store(now, Relaxed);
    let keys = super::known::keys();
    let listed = |key: &str| keys.contains(key);
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    state.settle(listed);
    let [entry, play] = &state.total;
    let ms = |us: u64| us / 1000;
    tracing::info!(
        needed = play.needed,
        not_ready = play.not_ready,
        compiled = play.compiled,
        translated = play.translated,
        stood_ms = play.stood.as_millis() as u64,
        waits_ms = ms(play.waited_us),
        over_100ms = play.over_100ms,
        over_1s = play.over_1s,
        on_list = play.on_list[0],
        on_list_not_ready = play.on_list[1],
        on_list_waits_ms = ms(play.on_list[2]),
        longest = %waits(&play.worst, listed),
        at_entry_needed = entry.needed,
        at_entry_not_ready = entry.not_ready,
        at_entry_stood_ms = entry.stood.as_millis() as u64,
        at_entry_on_list_not_ready = entry.on_list[1],
        at_entry_longest = %waits(&entry.worst, listed),
        created_in_world = state.created_total,
        created_on_list = state.created_on_list,
        list_made_ahead = super::known::enabled(),
        compiled_ahead = super::make::extra_compiled(),
        asked_at_bind = super::make::asked_at_bind(),
        "pipelines first needed in play: how many the title's threads had to wait for, and how many are on the list of \
         those known to be created only then"
    );
}

#[cfg(test)]
mod tests;
