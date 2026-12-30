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
//!
//! `kinds` tells graphics pipelines, their quad mask variants and compute ones
//! apart. `loaded`, `from_pack`, `no_blob` and `bad_blob` say where the blob was, and
//! where the time went ([`Took`]) in all, at the median and at the 95th
//! percentile. `frames` has the frames that stood longest for all their pipelines
//! together, as a hundred quick loads in one frame are a hitch too. `drawn_before` are those not
//! ready although an earlier run drew them, which its list should have prevented.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use super::blobs::{Built, PHASES, Phases};
use super::make::Pending;

const ENTRY_FRAMES: u64 = 600;
/// The longest waits named, and the shortest that is worth its name.
const NAMED: usize = 12;
const NAMED_FROM_US: u64 = 16_000;
/// Keys kept between two lines. More are counted and not told apart.
const KEPT: usize = 8192;

/// What kind of pipeline a draw or dispatch asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Graphics,
    Quad,
    Compute,
}
const KINDS: [&str; 3] = ["graphics", "quad mask", "compute"];

/// How long the making of a pipeline took and in which phases, in microseconds.
/// The rest of `us` is our own work: root signatures' text, names, bindings.
#[derive(Clone, Copy, Default)]
pub(super) struct Took {
    pub(super) us: u32,
    pub(super) phases: Phases,
}

/// Waits for pipelines made in the same way, each with where its time went.
#[derive(Default)]
struct Split(Vec<(u32, Took)>);

/// The median and the 95th percentile of `all`, in milliseconds.
fn middle_and_tail(all: impl Iterator<Item = u32>) -> String {
    let mut all: Vec<u32> = all.collect();
    all.sort_unstable();
    let at = |part: usize| {
        let us = all.get((all.len() * part).div_ceil(100).saturating_sub(1));
        us.map_or(0.0, |&us| f64::from(us) / 1e3)
    };
    format!("{:.1}/{:.1}", at(50), at(95))
}

impl Split {
    fn add(&mut self, waited_us: u64, took: Took) {
        // (An hour of play is a few thousand.)
        if self.0.len() < 2 * KEPT {
            self.0
                .push((u32::try_from(waited_us).unwrap_or(u32::MAX), took));
        }
    }

    /// The waits, and for each part all of it, the median and the 95th percentile
    /// in ms: "<n> waits 900 (3.2/9.8), queue ..., <phase> ..., rest ...".
    fn text(&self) -> String {
        let part = |name: &str, us: &dyn Fn(&(u32, Took)) -> u32| {
            let sum: u64 = self.0.iter().map(|w| u64::from(us(w))).sum();
            let spread = middle_and_tail(self.0.iter().map(us));
            format!("{name} {:.0} ({spread})", sum as f64 / 1e3)
        };
        let mut parts = vec![
            part("waits", &|w| w.0),
            part("queue", &|w| w.0.saturating_sub(w.1.us)),
        ];
        for (i, name) in PHASES.iter().enumerate() {
            parts.push(part(name, &|w| w.1.phases[i]));
        }
        parts.push(part("rest", &|w| {
            w.1.us
                .saturating_sub(w.1.phases.iter().fold(0, |a, b| a.saturating_add(*b)))
        }));
        format!("{} {}", self.0.len(), parts.join(", "))
    }
}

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
    /// By [`Kind`]: needed, not ready, compiled, and the waits' microseconds.
    kinds: [[u64; 4]; KINDS.len()],
    /// Loaded from a blob in its file, loaded from one in the pack, compiled with
    /// none, and compiled with one that the host refused or that was damaged.
    split: [Split; 4],
    /// Not ready though an earlier run drew it.
    drawn_before: u64,
}

struct State {
    /// Asked for since the last line and made already: their keys.
    ready: [Vec<String>; 2],
    waits: [Vec<Wait>; 2],
    /// Threads that stand now, and since when the first of them does.
    standing: u32,
    since: Option<(Instant, u64)>,
    /// What each frame since the last line stood, and for how many pipelines.
    frames: BTreeMap<u64, (u32, Duration)>,
    worst_frames: Vec<(u64, u32, Duration)>,
    /// Late pipelines in each frame that had any.
    late_in_frame: Vec<u32>,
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
        kinds: [[0; 4]; KINDS.len()],
        split: [const { Split(Vec::new()) }; 4],
        drawn_before: 0,
    }
}

/// What title threads count since the last line. They take it at a pipeline's first
/// draw, so nothing is worked out while it is held ([`State::take`]).
static STATE: Mutex<State> = Mutex::new(State::new());
/// What the lines before had, for [`say`] alone.
static SAID: Mutex<State> = Mutex::new(State::new());
/// Something was counted since the last line.
static NEW: AtomicBool = AtomicBool::new(false);

/// 0 in the world's first frames, 1 after; `None` before it.
fn now() -> Option<usize> {
    let first = crate::capture::first_world_frame()?;
    Some(usize::from(
        crate::queue::presented().saturating_sub(first) >= ENTRY_FRAMES,
    ))
}

impl Stretch {
    /// Adds what was counted after it.
    fn add(&mut self, new: Stretch) {
        for (sum, n) in [
            (&mut self.needed, new.needed),
            (&mut self.not_ready, new.not_ready),
            (&mut self.compiled, new.compiled),
            (&mut self.translated, new.translated),
            (&mut self.waited_us, new.waited_us),
            (&mut self.over_100ms, new.over_100ms),
            (&mut self.over_1s, new.over_1s),
            (&mut self.drawn_before, new.drawn_before),
        ] {
            *sum += n;
        }
        self.stood += new.stood;
        let sums = self.kinds.iter_mut().flatten();
        sums.zip(new.kinds.iter().flatten())
            .for_each(|(sum, n)| *sum += n);
        for (all, new) in self.split.iter_mut().zip(new.split) {
            all.0.extend(new.0);
            all.0.truncate(2 * KEPT);
        }
    }
}

impl State {
    const fn new() -> State {
        State {
            ready: [const { Vec::new() }; 2],
            waits: [const { Vec::new() }; 2],
            standing: 0,
            since: None,
            frames: BTreeMap::new(),
            worst_frames: Vec::new(),
            late_in_frame: Vec::new(),
            total: [const { stretch() }; 2],
            created: Vec::new(),
            created_on_list: 0,
            created_total: 0,
        }
    }

    /// Everything counted since the last time, in one exchange. The threads that
    /// stand go on standing.
    fn take(&mut self) -> State {
        let (standing, since) = (self.standing, self.since);
        std::mem::replace(
            self,
            State {
                standing,
                since,
                ..State::new()
            },
        )
    }

    /// Adds what [`State::take`] gave, for [`State::settle`] to work in.
    fn add(&mut self, new: State) {
        for (all, new) in self.ready.iter_mut().zip(new.ready) {
            all.extend(new);
        }
        for (all, new) in self.waits.iter_mut().zip(new.waits) {
            all.extend(new);
        }
        for (all, new) in self.total.iter_mut().zip(new.total) {
            all.add(new);
        }
        self.frames.extend(new.frames);
        self.created.extend(new.created);
        self.created_total += new.created_total;
    }

    fn enter(&mut self, at: Instant, frame: u64) {
        if self.standing == 0 {
            self.since = Some((at, frame));
        }
        self.standing += 1;
    }

    fn leave(&mut self, stretch: usize, at: Instant) {
        self.standing = self.standing.saturating_sub(1);
        if self.standing == 0
            && let Some((since, frame)) = self.since.take()
        {
            let stood = at.saturating_duration_since(since);
            self.total[stretch].stood += stood;
            self.frames.entry(frame).or_default().1 += stood;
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
        let frames = std::mem::take(&mut self.frames);
        self.late_in_frame
            .extend(frames.values().map(|f| f.0).filter(|&n| n > 0));
        self.worst_frames.extend(
            frames
                .into_iter()
                .map(|(frame, (n, stood))| (frame, n, stood)),
        );
        self.worst_frames.sort_by_key(|f| std::cmp::Reverse(f.2));
        self.worst_frames.truncate(NAMED);
    }
}

/// What the first to ask for a pipeline asked for.
struct Asked<'a> {
    key: &'a str,
    kind: Kind,
    /// How it was made in the end, what that took, and whether an earlier run drew it.
    made: Box<dyn Fn() -> (Built, Option<Took>, bool) + 'a>,
}

/// A thread that stands for a pipeline ([`wait`]), until it is dropped.
pub(super) struct Standing<'a> {
    state: &'a Mutex<State>,
    stretch: usize,
    frame: u64,
    began: Instant,
    first: Option<Asked<'a>>,
    /// The shader cache's misses when it began.
    misses: u64,
}

impl Drop for Standing<'_> {
    fn drop(&mut self) {
        let ended = Instant::now();
        let us = ended.duration_since(self.began).as_micros() as u64;
        let first = self.first.take().map(|asked| {
            let made = (asked.made)();
            (asked, made)
        });
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.leave(self.stretch, ended);
        let Some((asked, (built, took, drawn_before))) = first else {
            return;
        };
        let translated = crate::shader_cache::counts().1.saturating_sub(self.misses);
        let compiled = u64::from(matches!(built, Built::Compiled | Built::Replaced));
        let total = &mut state.total[self.stretch];
        total.needed += 1;
        total.not_ready += 1;
        total.compiled += compiled;
        total.translated += u64::from(translated > 0);
        total.waited_us += us;
        total.over_100ms += u64::from(us >= 100_000);
        total.over_1s += u64::from(us >= 1_000_000);
        total.drawn_before += u64::from(drawn_before);
        let kind = &mut total.kinds[asked.kind as usize];
        for (sum, n) in kind.iter_mut().zip([1, 1, compiled, us]) {
            *sum += n;
        }
        if let Some(took) = took {
            match built {
                Built::Unknown => {}
                Built::Loaded => total.split[0].add(us, took),
                Built::Packed => total.split[1].add(us, took),
                Built::Compiled => total.split[2].add(us, took),
                Built::Replaced => total.split[3].add(us, took),
            }
        }
        state.frames.entry(self.frame).or_default().0 += 1;
        let waits = &mut state.waits[self.stretch];
        if waits.len() < KEPT {
            waits.push(Wait {
                key: asked.key.to_owned(),
                us,
                built,
                translated,
            });
        }
        NEW.store(true, Relaxed);
    }
}

/// The calling title thread asks for `p`, which is not made, in `frame` and as
/// the `first` to do so: it stands until the answer is dropped. `None` before the
/// world.
pub(super) fn wait(p: &Pending, frame: u64, first: bool) -> Option<Standing<'_>> {
    let stretch = now()?;
    let began = Instant::now();
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .enter(began, frame);
    Some(Standing {
        state: &STATE,
        stretch,
        frame,
        began,
        first: first.then(|| Asked {
            key: p.key(),
            kind: p.kind(),
            made: Box::new(|| (p.built(), p.took(), super::make::listed_as_drawn(p.key()))),
        }),
        misses: crate::shader_cache::counts().1,
    })
}

/// The first draw or dispatch with a pipeline that is made already.
pub(super) fn ready(p: &Pending) {
    let Some(stretch) = now() else { return };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let total = &mut state.total[stretch];
    total.needed += 1;
    total.kinds[p.kind() as usize][0] += 1;
    let ready = &mut state.ready[stretch];
    if ready.len() < KEPT {
        ready.push(p.key().to_owned());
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
                Built::Packed => " loaded from the pack",
                Built::Compiled => " compiled",
                Built::Replaced => " compiled for a bad blob",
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

fn kinds(counts: &[[u64; 4]; KINDS.len()]) -> String {
    let each: Vec<_> = KINDS
        .iter()
        .zip(counts)
        .map(|(kind, [needed, not_ready, compiled, us])| {
            format!(
                "{kind} {needed} needed, {not_ready} not ready, {compiled} compiled, {} ms",
                us / 1000
            )
        })
        .collect();
    each.join("; ")
}

fn frames(worst: &[(u64, u32, Duration)], late: &[u32]) -> String {
    let mut each: Vec<_> = worst
        .iter()
        .map(|(frame, n, stood)| format!("{frame}: {n} in {} ms", stood.as_millis()))
        .collect();
    let mut late = late.to_vec();
    late.sort_unstable();
    if let Some(most) = late.last() {
        let at = |part: usize| late[(late.len() * part).div_ceil(100) - 1];
        each.push(format!(
            "in all {} frames, late in one: median {}, p95 {}, most {most}",
            late.len(),
            at(50),
            at(95)
        ));
    }
    each.join(", ")
}

/// The line, on the thread that writes the cache: at most once a minute, and at
/// the end of the run (`last`), if there is anything new.
pub(super) fn say(last: bool) {
    static AT: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if (!last && now < AT.load(Relaxed) + 60_000) || !NEW.swap(false, Relaxed) {
        return;
    }
    AT.store(now, Relaxed);
    let keys = super::known::keys();
    let listed = |key: &str| keys.contains(key);
    let mut state = SAID.lock().unwrap_or_else(|e| e.into_inner());
    let new = STATE.lock().unwrap_or_else(|e| e.into_inner()).take();
    state.add(new);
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
        kinds = %kinds(&play.kinds),
        loaded = %play.split[0].text(),
        from_pack = %play.split[1].text(),
        no_blob = %play.split[2].text(),
        bad_blob = %play.split[3].text(),
        frames = %frames(&state.worst_frames, &state.late_in_frame),
        drawn_before = play.drawn_before,
        at_entry_needed = entry.needed,
        at_entry_not_ready = entry.not_ready,
        at_entry_stood_ms = entry.stood.as_millis() as u64,
        at_entry_on_list_not_ready = entry.on_list[1],
        at_entry_longest = %waits(&entry.worst, listed),
        at_entry_kinds = %kinds(&entry.kinds),
        at_entry_loaded = %entry.split[0].text(),
        at_entry_from_pack = %entry.split[1].text(),
        at_entry_drawn_before = entry.drawn_before,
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
