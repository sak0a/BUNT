//! Names every freeze and counts it (`JAXE_FREEZE=0` turns it off).
//!
//! The frame trace ([`crate::frame_trace`]) sees the layer's own work: a
//! submission, a pipeline, a residency wait, a Present. The title's own
//! waits and work, the memory manager and the graphics driver are in none of
//! its signals, and in the five seconds after an event it writes nothing.
//!
//! A frame of [`FREEZE_US`] and more is a freeze, or of as many milliseconds
//! as `JAXE_FREEZE_MS` says ([`Bounds`]). While one is under way a
//! thread of ours looks at the process every few milliseconds ([`Watcher`]):
//! what each of the title's frame threads ([`Role`]) has noted
//! ([`crate::stall::doing`]) and what the scheduler says it waits for
//! ([`system`]), and, a few times, where it stands ([`stacks`]). At its end
//! [`judge`] names the cause by what held for most of it. Every freeze is
//! counted under one cause; a line says each one (a burst is cut, the counts
//! are not), and one line per cause says count, total, longest and when.
//!
//! What it costs: an ordinary frame, two atomic stores and the notes of a
//! few long calls. The watcher sleeps until the frame under way would be a
//! long one, some 20 to 40 wakes a second that look at one number. Only in a
//! freeze does it ask the system, at most some tenth of one processor.
//!
//! The lines carry numbers, fixed words, thread names and `module+offset`:
//! no path, no window title, no address of anything else.

mod card;
mod judge;
pub(crate) mod samples;
mod stacks;
mod standing;
pub(crate) mod stuck;
mod system;

use card::{Flights, Still};
use standing::{Stood, Who};

pub(crate) use judge::KEYS;
use judge::{CAUSES, Cause, Facts, Look, NAMES, STATE_NAMES, STATES, Seen, State};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use crate::host::now_us;
use crate::stall::Doing;

/// The least interval between two presents that is a freeze, as the line
/// `hitch totals` counts them.
const FREEZE_US: u32 = 100_000;

/// What is a freeze, and when a frame under way is looked at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Bounds {
    freeze_us: u32,
    /// A frame is looked at from here on, or from half more than the frames
    /// before it took, but in time for every freeze.
    arm_us: u64,
    arm_most_us: u64,
    /// Between two looks, and to the first one, at least.
    look_us: u64,
    wait_us: u64,
    /// Stacks are read at these ages of the freeze.
    stacks_at_us: [u64; 4],
    /// Freezes whose stacks are written, a run.
    stacks_most: u32,
    /// No thread beside the frame's is begun after so much of one look.
    stacks_us: u64,
}

const USUAL: Bounds = Bounds {
    freeze_us: FREEZE_US,
    arm_us: 50_000,
    arm_most_us: 85_000,
    look_us: 15_000,
    wait_us: 5_000,
    stacks_at_us: [90_000, 200_000, 500_000, 1_000_000],
    stacks_most: STACKS_MOST,
    stacks_us: standing::MOST_US,
};

/// Shorter ones cannot be asked for: a usual frame of a slow scene takes as
/// long, and the looks would be at every one.
const LEAST_MS: u32 = 35;

impl Bounds {
    /// Shorter freezes than usual are asked for: the card is asked about too ([`card`]).
    fn close(&self) -> bool {
        self.freeze_us < FREEZE_US
    }

    /// `JAXE_FREEZE_MS`: from 35 to 99, else as usual. For frames that are
    /// held for one moment only: the looks begin at two thirds of it, while
    /// what holds the frame still stands, and come every 10 ms.
    fn of(value: Option<&str>) -> Self {
        let Some(ms) = value.and_then(|v| v.trim().parse::<u32>().ok()) else { return USUAL };
        let freeze_us = ms.max(LEAST_MS).saturating_mul(1000);
        if freeze_us >= FREEZE_US {
            return USUAL;
        }
        let arm_us = u64::from(freeze_us) * 2 / 3;
        Self {
            freeze_us,
            arm_us,
            arm_most_us: u64::from(freeze_us) * 9 / 10,
            look_us: 10_000,
            wait_us: 2_000,
            // Where it stands, and whether it stands there still.
            stacks_at_us: [arm_us, arm_us + 20_000, 200_000, 500_000],
            // (More of them are freezes, those of a load too.)
            stacks_most: 200,
            ..USUAL
        }
    }

    /// From what age a frame is looked at.
    fn arm(&self, typical: u64) -> u64 {
        (typical * 3 / 2).clamp(self.arm_us, self.arm_most_us)
    }
}

fn bounds() -> &'static Bounds {
    static BOUNDS: OnceLock<Bounds> = OnceLock::new();
    BOUNDS.get_or_init(|| {
        let bounds = Bounds::of(std::env::var("JAXE_FREEZE_MS").ok().as_deref());
        if bounds != USUAL && on() {
            tracing::info!(
                from_ms = bounds.freeze_us / 1000,
                looked_at_from_ms = bounds.arm_us / 1000,
                "freezes: shorter ones are named too (JAXE_FREEZE_MS)"
            );
        }
        bounds
    })
}

/// The least interval between two presents that is named and counted.
pub(crate) fn least_us() -> u32 {
    bounds().freeze_us
}

/// Between two questions about the whole process, at least; and this many
/// times what one costs.
const PROCESS_US: u64 = 100_000;
const PROCESS_SHARE: u64 = 10;
/// Freezes whose stacks are written, a run.
const STACKS_MOST: u32 = 60;

/// How many freezes get stacks by `JAXE_FREEZE_STACKS`: none unless it is `1`. A stack is read
/// with its thread suspended for that moment, which no player's game should meet unasked.
fn stacks_asked(value: Option<&str>, most: u32) -> u32 {
    if value.is_some_and(|v| v.trim() == "1") { most } else { 0 }
}

#[test]
fn threads_are_suspended_for_their_stacks_only_when_asked() {
    for value in [None, Some(""), Some("0"), Some("on")] {
        assert_eq!(stacks_asked(value, STACKS_MOST), 0, "{value:?}");
    }
    assert_eq!(stacks_asked(Some(" 1 "), STACKS_MOST), STACKS_MOST);
}
/// Work this short is not kept.
const WORK_US: u64 = 2_000;
/// A frame reset is told as the cause of long frames that begin this long
/// after its own frame and have no measured one, for what it threw away is
/// made at first use.
const AFTER_RESET_US: u64 = 500_000;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("JAXE_FREEZE").map_or(true, |v| v.trim() != "0")
            && tracing::enabled!(tracing::Level::INFO)
    })
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ------------------------------------------------------ the frame threads

/// The threads the title's frame goes through, each waiting for the next.
#[derive(Clone, Copy)]
#[repr(usize)]
pub enum Role {
    /// Runs the game's tick.
    Update = 0,
    /// Begins the frame's rendering.
    Render,
    /// Presents, and runs what the render thread posts.
    Submit,
    /// Waits for the frame events: a thread of the title's of its own in
    /// some builds.
    Events,
    /// Hands command lists to a queue, where that is another thread.
    Queues,
}

/// The last is no part of the frame: the thread that worked most beside it.
pub(crate) const ROLES: [&str; KEYS + 1] = ["update", "render", "submit", "events", "queues", "worker"];
static THREADS: [AtomicU32; KEYS] = [const { AtomicU32::new(0) }; KEYS];

/// The calling thread has this part in the frame.
pub fn i_am(role: Role) {
    if matches!(role, Role::Update) && on() {
        TICK_AT.store(now_us().max(1), Relaxed);
    }
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let at = &THREADS[role as usize];
    if at.load(Relaxed) != me {
        at.store(me, Relaxed);
    }
}

/// When the title's in-game tick last began: its loading screens' frames have
/// none (`crate::reflex`). 0: not yet.
static TICK_AT: AtomicU64 = AtomicU64::new(0);

/// How long before `now` it began; none: not yet.
pub(crate) fn tick_ago_us(now: u64) -> Option<u64> {
    let at = TICK_AT.load(Relaxed);
    (at != 0).then(|| now.saturating_sub(at))
}

/// Whether the calling thread has a part in the frame ([`i_am`]).
pub(crate) fn in_the_frame() -> bool {
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    THREADS.iter().any(|t| t.load(Relaxed) == me)
}

/// Whether the calling thread is one of the two whose work makes the frame: the title's update or
/// its render thread.
pub fn leads_the_frame() -> bool {
    // SAFETY: a plain query.
    let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    [Role::Update, Role::Render].iter().any(|r| THREADS[*r as usize].load(Relaxed) == me)
}

/// The part `thread` has in the frame, its first.
#[inline]
pub(crate) fn role_of(thread: u32) -> Option<usize> {
    THREADS.iter().position(|t| t.load(Relaxed) == thread)
}

/// The frame threads, each once, under its first role.
pub(crate) fn threads() -> [u32; KEYS] {
    let mut ids = THREADS.each_ref().map(|t| t.load(Relaxed));
    for i in 1..KEYS {
        if ids[..i].contains(&ids[i]) {
            ids[i] = 0;
        }
    }
    ids
}

// --------------------------------------------------------- long own work

/// A stretch of work that a title thread may have to stand through.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Work {
    Save,
    File,
    /// The store of decoded streaming data writes, on a thread of its own.
    /// What it leaves Windows to write can hold everybody's reads.
    Store,
    Upscaler,
    SwapChain,
    TitleMemory,
    HostMemory,
    Texture,
    DriverSleep,
}

const WORKS: [Work; 9] = [
    Work::Save,
    Work::File,
    Work::Store,
    Work::Upscaler,
    Work::SwapChain,
    Work::TitleMemory,
    Work::HostMemory,
    Work::Texture,
    Work::DriverSleep,
];

impl Work {
    fn doing(self) -> Doing {
        match self {
            Work::Save => Doing::Save,
            Work::File | Work::Store => Doing::File,
            Work::Upscaler => Doing::Upscaler,
            Work::SwapChain => Doing::SwapChain,
            Work::TitleMemory => Doing::TitleMemory,
            Work::HostMemory => Doing::HostMemory,
            Work::Texture => Doing::TextureWait,
            Work::DriverSleep => Doing::DriverSleep,
        }
    }
}

impl Work {
    fn name(self) -> &'static str {
        match self {
            Work::Store => "store",
            _ => Cause::of(self.doing()).expect("every work has a cause").name(),
        }
    }
}

/// Work under way ([`work`]).
#[must_use]
pub struct Under {
    what: Work,
    since: u64,
    noted: Option<crate::stall::Noted>,
    /// Counted among the calls for memory where it is one.
    call: Option<crate::memcalls::Calling>,
}

/// This thread does `what` until what this returns is dropped: noted for the
/// looks, and kept with its times where it took [`WORK_US`] or more. For
/// calls into the system or the driver, not for a loop's body: two readings
/// of the clock and a few stores.
pub fn work(what: Work, argument: u64) -> Under {
    Under {
        what,
        since: now_us(),
        noted: Some(crate::stall::doing(what.doing(), argument)),
        call: (what == Work::HostMemory).then(|| crate::memcalls::call(crate::memcalls::Call::Heap, argument as usize)),
    }
}

impl Drop for Under {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        // The title may ask for the error of the call this stood around, and
        // anything below, a look at thread-local memory too, can change it.
        // SAFETY: a plain query of this thread's own state.
        let error = unsafe { GetLastError() };
        let until = now_us();
        if until.saturating_sub(self.since) >= WORK_US {
            // SAFETY: a plain query.
            let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
            keep(Done { what: self.what, thread, since: self.since, until });
        }
        drop((self.call.take(), self.noted.take()));
        // SAFETY: as above.
        unsafe { SetLastError(error) };
    }
}

/// What `thread` stands in now, as the watcher would see it.
pub fn at_work(thread: u32) -> Option<Work> {
    let doing = crate::stall::noted_of(thread).0;
    WORKS.into_iter().find(|w| w.doing() == doing)
}

/// A storage worker is in a read until what this returns is dropped.
#[must_use]
pub struct Reading(#[allow(dead_code)] (crate::stall::Noted, crate::titlewaits::Counts));

pub fn storage_read() -> Reading {
    Reading((crate::stall::doing(Doing::StorageRead, 0), crate::titlewaits::reads()))
}

/// Work already timed by its caller, which ends now.
pub(crate) fn worked(what: Work, took: Duration) {
    let us = took.as_micros() as u64;
    if us >= WORK_US {
        let until = now_us();
        // SAFETY: a plain query.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        keep(Done { what, thread, since: until.saturating_sub(us), until });
    }
}

#[derive(Clone, Copy, Debug)]
struct Done {
    what: Work,
    thread: u32,
    since: u64,
    until: u64,
}

const DONE: usize = 256;
static WORKED: Mutex<std::collections::VecDeque<Done>> =
    Mutex::new(std::collections::VecDeque::new());

fn keep(done: Done) {
    if !on() {
        return;
    }
    let mut all = held(&WORKED);
    if all.len() == DONE {
        all.pop_front();
    }
    all.push_back(done);
}

/// The time in `[begin, end)` that `spans` cover, each moment once.
fn covered(spans: &mut [(u64, u64)], begin: u64, end: u64) -> u64 {
    spans.sort_unstable();
    let (mut through, mut total) = (begin, 0);
    for &(a, b) in spans.iter() {
        let until = b.min(end);
        total += until.saturating_sub(through.max(a));
        through = through.max(until);
    }
    total
}

/// By cause, the time the frame threads (`keys`) spent in timed work within
/// `[begin, end)`; and in words the work of every thread there, longest
/// first, that of others marked `*`.
fn work_in(all: &[Done], keys: &[u32; KEYS], begin: u64, end: u64) -> ([u64; CAUSES], String) {
    let mut by = [0; CAUSES];
    let mut said: Vec<(u64, String)> = Vec::new();
    for what in WORKS {
        let cause = Cause::of(what.doing()).expect("every work has a cause");
        for ours in [true, false] {
            let mut spans: Vec<_> = all
                .iter()
                .filter(|d| {
                    d.what == what
                        && d.until > begin
                        && d.since < end
                        && keys.contains(&d.thread) == ours
                })
                .map(|d| (d.since, d.until))
                .collect();
            let us = covered(&mut spans, begin, end);
            if ours {
                by[cause as usize] += us;
            }
            if us >= 1000 {
                let other = if ours { "" } else { "*" };
                said.push((us, format!("{}{other} {}", what.name(), us / 1000)));
            }
        }
    }
    said.sort_by_key(|(us, _)| std::cmp::Reverse(*us));
    let words: Vec<String> = said.into_iter().map(|(_, s)| s).collect();
    (by, words.join(", "))
}

/// The timed work of every thread in `[begin, end)`, as [`work_in`] words it.
pub(crate) fn worked_in(begin: u64, end: u64) -> String {
    let all: Vec<Done> = held(&WORKED).iter().copied().collect();
    work_in(&all, &threads(), begin, end).1
}

// ------------------------------------------------------- the frame reset

/// When the title's last frame reset began (0: none), and who asked for it.
static RESET_AT: AtomicU64 = AtomicU64::new(0);
/// When the frame it was in was presented (0: none, or not yet).
static RESET_DONE: AtomicU64 = AtomicU64::new(0);
static RESET_BY: AtomicU32 = AtomicU32::new(0);
/// The layer asked for a reset ([`reset_asked`]) at this time.
static RESET_ASKED: AtomicU64 = AtomicU64::new(0);
const RESET_WHO: [&str; 3] = ["the title", "the upscaler's settings", "after a load"];

/// Whether the reset that began `at` (0: none) belongs to the frame after the
/// present that ended at `since`. One that follows it at once can begin in the
/// same microsecond.
fn in_frame(at: u64, since: u64) -> bool {
    at != 0 && at >= since
}

/// How long before `end` the reset began, if it did in the frame from `begin`
/// to `end`, or else whether that frame came soon after the one it was in,
/// which was `done` then (0: none).
fn beside_reset(at: u64, done: u64, begin: u64, end: u64) -> (Option<u64>, bool) {
    if in_frame(at, begin) && at <= end {
        return (Some(end - at), false);
    }
    (None, done != 0 && done <= end && begin < done + AFTER_RESET_US)
}

/// The layer asks the title for its frame reset after a load.
pub fn reset_asked() {
    RESET_ASKED.store(now_us().max(1), Relaxed);
}

/// The title's frame reset begins; `upscaler`: it takes up another choice of
/// the upscaler's.
pub(crate) fn reset_begins(upscaler: bool) {
    let now = now_us().max(1);
    let asked = RESET_ASKED.swap(0, Relaxed);
    let who = if upscaler {
        1
    } else if asked != 0 && now.saturating_sub(asked) < 5_000_000 {
        2
    } else {
        0
    };
    RESET_BY.store(who, Relaxed);
    RESET_AT.store(now, Relaxed);
}

// ------------------------------------------------- the presenting thread

/// When the title's last present ended (0: none yet).
static PRESENT_AT: AtomicU64 = AtomicU64::new(0);
/// The submissions as they were then: begun and landed.
static PRESENT_FLIGHTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// What frames take of late, freezes left out.
static TYPICAL_US: AtomicU64 = AtomicU64::new(0);

/// A freeze as the presenting thread saw it.
#[derive(Clone, Copy, Debug, Default)]
struct Ended {
    /// The present before it ([`PRESENT_AT`]), which names its episode.
    since: u64,
    interval_us: u64,
    end: u64,
    frame: u64,
    signal: Option<(&'static str, u64)>,
    gpu_busy_us: Option<u64>,
    drew: Drew,
    /// The submissions at the present before it, and at its end.
    flights: [Flights; 2],
    /// The last in-game tick before the freeze's end.
    tick: u64,
}

/// Draws of the frame that ended, and the most of the two before it: the
/// picture that stood on the screen meanwhile, which says where the player
/// was (one more, for a draw can count for the frame beside its own).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Drew {
    now: u64,
    before: u64,
}

/// Draws counted at the last present, then those of the last two frames.
#[derive(Default)]
struct Draws([AtomicU64; 3]);

impl Draws {
    /// By the presenting thread alone.
    fn frame(&self, drawn: u64) -> Drew {
        let [all, last, older] = &self.0;
        let now = drawn.saturating_sub(all.swap(drawn, Relaxed));
        let was = last.swap(now, Relaxed);
        Drew { now, before: was.max(older.swap(was, Relaxed)) }
    }
}

static DRAWS: Draws = Draws([const { AtomicU64::new(0) }; 3]);

static ENDED: Mutex<Vec<Ended>> = Mutex::new(Vec::new());

/// The title's present returned `interval` after the one before (`None`: the
/// first), with what the frame trace says of it and the draws of the run so far.
pub(crate) fn presented(
    interval: Option<u32>,
    signal: Option<(&'static str, u64)>,
    gpu_busy_us: Option<u64>,
    drawn: u64,
) {
    if !on() {
        return;
    }
    let end = now_us().max(1);
    let drew = DRAWS.frame(drawn);
    let since = PRESENT_AT.load(Relaxed);
    let flights = [last_flights(), Flights::now()];
    if in_frame(RESET_AT.load(Relaxed), since) {
        RESET_DONE.store(end, Relaxed);
    }
    if let Some(us) = interval {
        if us >= least_us() {
            let mut ended = held(&ENDED);
            // (The watcher takes them at its next wake.)
            if ended.len() < 64 {
                ended.push(Ended {
                    since,
                    interval_us: us.into(),
                    end,
                    frame: crate::frame::current(),
                    signal,
                    gpu_busy_us,
                    drew,
                    flights,
                    tick: TICK_AT.load(Relaxed),
                });
            } else {
                MISSED.fetch_add(1, Relaxed);
            }
        } else {
            let was = TYPICAL_US.load(Relaxed);
            let now = if was == 0 { us.into() } else { (was * 15 + u64::from(us)) / 16 };
            TYPICAL_US.store(now, Relaxed);
        }
    }
    let [begun, landed] = &PRESENT_FLIGHTS;
    begun.store(flights[1].begun, Relaxed);
    landed.store(flights[1].landed, Relaxed);
    PRESENT_AT.store(end, Relaxed);
    static BEGUN: std::sync::Once = std::sync::Once::new();
    BEGUN.call_once(|| {
        let stacks = std::env::var("JAXE_FREEZE_STACKS").ok();
        *held(&WATCHER) = Some(Watcher {
            native: !crate::host::on_wine(),
            stacks_left: stacks_asked(stacks.as_deref(), bounds().stacks_most),
            ..Watcher::new(*bounds())
        });
        let _ = std::thread::Builder::new()
            .name("jaxe-freeze".into())
            .spawn(watch)
            .map_err(|e| tracing::warn!(error = %e, "freeze: no watcher; freezes are not named"));
    });
}

fn last_flights() -> Flights {
    let [begun, landed] = PRESENT_FLIGHTS.each_ref().map(|n| n.load(Relaxed));
    Flights { begun, landed }
}

/// Freezes the watcher had no room for.
static MISSED: AtomicU64 = AtomicU64::new(0);

// ------------------------------------------------------------ the watcher

/// What was gathered of the frame under way.
#[derive(Default)]
struct Episode {
    begin: u64,
    looks_us: [u64; CAUSES],
    looks: u32,
    /// Per frame thread, how often each state was seen.
    states: [[u32; STATES]; KEYS],
    /// The most other threads that waited for a page at one look, and the
    /// most that could run and had no processor: one of them can hold what a
    /// frame's thread waits for.
    paging: u32,
    ready: u32,
    keys: [u32; KEYS],
    late_us: u64,
    last_look: u64,
    /// The frame threads, open while it lasts.
    kept: Vec<system::Kept>,
    /// The process at the first look and at the last question, with the times.
    first: Option<(u64, system::Process)>,
    last: Option<(u64, system::Process)>,
    memory: Option<system::Memory>,
    /// The submissions from look to look.
    still: Still,
    stacks: Vec<Stood>,
    stacks_taken: usize,
}

/// The last question about the whole process, whichever freeze it was for,
/// and what it cost. All of them together keep to one part in
/// [`PROCESS_SHARE`] of the time, also where every frame is a freeze.
#[derive(Default)]
struct Asked {
    at: u64,
    cost_us: u64,
}

impl Asked {
    fn may(&self, now: u64) -> bool {
        now.saturating_sub(self.at) >= self.cost_us * PROCESS_SHARE
    }
}

/// The watcher, held through each of its steps. [`finish`] takes its place at
/// the session's end.
static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);

struct Watcher {
    bounds: Bounds,
    asker: system::Asker,
    asked: Asked,
    stacks: stacks::Stacks,
    card: card::Asker,
    episode: Episode,
    ledger: Ledger,
    /// The system is asked and stacks are read (not under Wine).
    native: bool,
    stacks_left: u32,
}

fn watch() {
    // Before the title's threads: with every processor taken it would see
    // nothing of the freeze that comes of it. It works for a moment at a time.
    // SAFETY: this thread's own priority.
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let mut asked = 0;
    let mut slept_at = now_us();
    loop {
        let now = now_us();
        let last = PRESENT_AT.load(Relaxed);
        let late = now.saturating_sub(slept_at + asked);
        let step = held(&WATCHER).as_mut().map(|w| w.step(now, last, late));
        asked = step.unwrap_or(1_000_000).max(1_000);
        slept_at = now_us();
        std::thread::sleep(Duration::from_micros(asked));
    }
}

impl Watcher {
    /// One that asks the system nothing and reads no stack.
    fn new(bounds: Bounds) -> Self {
        Self {
            bounds,
            asker: system::Asker::default(),
            asked: Asked::default(),
            stacks: stacks::Stacks::new(),
            card: card::Asker::default(),
            episode: Episode::default(),
            ledger: Ledger::new(),
            native: false,
            stacks_left: 0,
        }
    }

    /// One wake at `now`, `late` microseconds after the time asked for; the
    /// time to sleep.
    fn step(&mut self, now: u64, last: u64, late: u64) -> u64 {
        // Overslept by more than a scheduler's tick or two.
        let late = if late >= 30_000 { late } else { 0 };
        self.episode.late_us += late;
        if self.ended(last, late) {
            self.ledger.report(now);
        }
        let age = now.saturating_sub(last);
        let typical = TYPICAL_US.load(Relaxed);
        let arm = self.bounds.arm(typical);
        if age < arm {
            // (Not where a frame takes longer than most: it may be held already.)
            if self.native && self.bounds.close() && age < typical {
                self.card.between(now);
            }
            // (A frame that ends meanwhile moves the goal.)
            return (arm - age).max(self.bounds.wait_us);
        }
        if self.episode.looks == 0 {
            self.episode.keys = threads();
            self.episode.still.look(last, last_flights());
            if self.native {
                let keys = self.episode.keys;
                self.episode.kept = keys.into_iter().filter_map(system::Kept::open).collect();
            }
        }
        let frame: Vec<_> = self.episode.kept.iter().filter_map(system::Kept::now).collect();
        // Without an answer about one thread, the whole process each time.
        let e = &self.episode;
        let apart = e.last.as_ref().map_or(u64::MAX, |(at, _)| now.saturating_sub(*at));
        let stacks = self.stacks_due(age);
        let whole = self.native
            && self.asked.may(now)
            && (apart >= PROCESS_US || frame.is_empty() || stacks);
        if !self.native || !frame.is_empty() {
            self.look(now, age, &frame);
            if whole {
                self.ask(now);
                if stacks {
                    self.stacks_in_the_kernel(age);
                }
            }
        } else if whole {
            self.ask(now);
            let all = self.episode.last.as_ref().map(|(_, process)| process.threads.clone());
            self.look(now, age, &all.unwrap_or_default());
            if stacks {
                self.stacks_in_the_kernel(age);
            }
        } else {
            return self.bounds.look_us;
        }
        let cost = if whole { self.asked.cost_us } else { 0 };
        let pace = match age {
            0..2_000_000 => self.bounds.look_us,
            2_000_000..10_000_000 => 100_000,
            _ => 1_000_000,
        };
        pace.max(cost)
    }

    /// Names what ended with the present at `last`, if there was one since the
    /// step before.
    fn ended(&mut self, last: u64, late: u64) -> bool {
        let other = self.episode.begin != last;
        if other {
            let done = std::mem::take(&mut self.episode);
            self.episode.begin = last;
            self.finish(done, late);
        }
        other
    }

    /// The whole process as it stands.
    fn ask(&mut self, now: u64) {
        let began = now_us();
        let process = self.asker.process();
        let e = &mut self.episode;
        if let Some(process) = process {
            if e.first.is_none() {
                e.first = Some((now, process.clone()));
                e.memory = system::memory();
            }
            e.paging = e.paging.max(others(&process, &e.keys, State::PageIn));
            e.ready = e.ready.max(others(&process, &e.keys, State::Ready));
            e.last = Some((now, process));
        }
        self.asked = Asked { at: now, cost_us: now_us().saturating_sub(began) };
    }

    /// One look: `threads` are the frame's as the system has them, and may be
    /// more; none where it was not asked.
    fn look(&mut self, now: u64, age: u64, threads: &[system::Thread]) {
        let e = &mut self.episode;
        let mut look = Look {
            storage: crate::stall::count_of(Doing::StorageRead),
            ..Look::default()
        };
        for (key, &id) in look.keys.iter_mut().zip(&e.keys) {
            let (doing, place) = crate::stall::noted_of(id);
            *key = Seen { state: State::Unknown, doing, place };
        }
        for t in threads {
            if let Some(i) = e.keys.iter().position(|&k| k == t.id) {
                look.keys[i].state = t.state;
                e.states[i][t.state as usize] += 1;
            }
        }
        // A look stands for the time since the one before; the first for one
        // pace, as what was before it is not known.
        let since = if e.last_look == 0 { self.bounds.look_us } else { now.saturating_sub(e.last_look) };
        e.looks_us[judge::at_look(&look) as usize] += since;
        e.last_look = now;
        e.looks += 1;
        e.still.look(now, Flights::now());
        if !self.stacks_due(age) {
            return;
        }
        let e = &mut self.episode;
        e.stacks_taken += 1;
        let (worker, began) = (e.busiest().worker, now_us());
        let mut read = |id, who, state, noted| {
            let from = now_us();
            let frames = self.stacks.of(id);
            let at_us = age + (from - began);
            if !frames.is_empty() {
                e.stacks.push(Stood { at_us, took_us: now_us() - from, who, state, noted, frames });
            }
        };
        for (i, &id) in e.keys.iter().enumerate() {
            let key = look.keys[i];
            read(id, Who::Role(i), key.state, standing::noted(key.doing, key.place));
        }
        // What the title may wait for, where one thread stands out.
        if let Some((id, 50..)) = worker {
            read(id, Who::Role(KEYS), State::Unknown, None);
        }
        // And what holds everybody: a call for memory, on whichever thread.
        for (id, noted) in standing::of_noted(crate::stall::busy(), &e.keys) {
            if now_us() - began >= self.bounds.stacks_us {
                break;
            }
            read(id, Who::Thread(id), State::Unknown, Some(noted));
        }
    }

    /// Whether stacks are read at the look at this `age`.
    fn stacks_due(&self, age: u64) -> bool {
        let next = self.bounds.stacks_at_us.get(self.episode.stacks_taken);
        self.stacks_left > 0 && self.native && next.is_some_and(|&at| age >= at)
    }

    /// The stacks of the threads that the answer just given ([`Self::ask`]), to a question at
    /// this `age`, has inside the kernel.
    fn stacks_in_the_kernel(&mut self, age: u64) {
        let age = age + self.asked.cost_us;
        let e = &mut self.episode;
        let Some((_, process)) = &e.last else { return };
        // SAFETY: a plain query.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let mut read = e.keys.to_vec();
        read.push(me);
        read.extend(e.stacks.iter().filter_map(|s| match s.who {
            Who::Thread(id) => Some(id),
            Who::Role(_) => None,
        }));
        let began = now_us();
        for (id, state) in standing::in_the_kernel(process, &read) {
            let from = now_us();
            if from - began >= self.bounds.stacks_us {
                break;
            }
            let frames = self.stacks.of(id);
            let call = frames.first().and_then(|&at| stacks::call(at));
            if !frames.is_empty() && standing::tells(state, call) {
                let (at_us, took_us) = (age + (from - began), now_us() - from);
                e.stacks.push(Stood { at_us, took_us, who: Who::Thread(id), state, noted: None, frames });
            }
        }
    }

    /// The frame of `e` has ended: if it was a freeze it is named, and with
    /// it any other that began and ended in this one sleep.
    fn finish(&mut self, mut e: Episode, late: u64) {
        let ended = std::mem::take(&mut *held(&ENDED));
        // The figures to the end of a freeze that was looked at, where the
        // questions before it leave room for one.
        let now = now_us();
        if e.first.is_some()
            && self.asked.may(now)
            && ended.iter().any(|f| f.since == e.begin)
        {
            std::mem::swap(&mut self.episode, &mut e);
            self.ask(now);
            std::mem::swap(&mut self.episode, &mut e);
        }
        // The card again, after the freeze and before the next one.
        let before = self.card.before.take();
        let after = (before.is_some() && !ended.is_empty()).then(|| self.card.ask()).flatten();
        let card = before.as_ref().zip(after.as_ref());
        let unseen = Episode { late_us: late, ..Episode::default() };
        for f in ended {
            let own = e.begin == f.since;
            self.name(&f, if own { &e } else { &unseen }, card);
        }
        self.card.before = after.or(before);
    }

    fn name(&mut self, f: &Ended, e: &Episode, card: Option<(&card::Count, &card::Count)>) {
        let begin = f.end.saturating_sub(f.interval_us);
        let keys = if e.looks == 0 { threads() } else { e.keys };
        let (work_us, words) = {
            let all = held(&WORKED);
            let all: Vec<Done> = all.iter().copied().collect();
            work_in(&all, &keys, begin, f.end)
        };
        let busiest = e.busiest();
        let (at, done) = (RESET_AT.load(Relaxed), RESET_DONE.load(Relaxed));
        let (reset_us, after_reset) = beside_reset(at, done, begin, f.end);
        let reset = reset_us.is_some() || after_reset;
        let facts = Facts {
            interval_us: f.interval_us,
            reset_us,
            after_reset,
            work_us,
            signal: f.signal.and_then(|(name, us)| Some((Cause::of_signal(name)?, us))),
            looks_us: e.looks_us,
            late_us: e.late_us,
            gpu_busy_us: f.gpu_busy_us,
            worker_pct: busiest.worker.map_or(0, |(_, pct)| pct),
        };
        let (cause, share) = judge::judge(&facts);
        let phase = phase(f.drew.before);
        if self.ledger.count(cause, f, phase) {
            self.say(f, e, (cause, share), phase, &words, &busiest, reset);
            if self.bounds.close() {
                self.say_card(f, e, card);
            }
            self.say_stacks(f, e);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn say(
        &mut self,
        f: &Ended,
        e: &Episode,
        (cause, share): (Cause, u32),
        phase: &str,
        words: &str,
        busiest: &Busiest,
        reset: bool,
    ) {
        let looks = tally(&e.looks_us, &NAMES);
        let threads = ROLES
            .iter()
            .zip(&e.states)
            .filter(|(_, s)| s.iter().any(|&n| n > 0))
            .map(|(role, s)| format!("{role}: {}", tally(&s.map(u64::from), &STATE_NAMES)))
            .collect::<Vec<_>>()
            .join("; ");
        let faults = e.first.as_ref().zip(e.last.as_ref()).map(|((_, first), (_, last))| {
            (
                last.hard_faults.wrapping_sub(first.hard_faults),
                last.faults.wrapping_sub(first.faults),
            )
        });
        let worker = busiest.worker.map_or_else(String::new, |(id, pct)| {
            format!("{} {pct}", crate::overlay::threads::plain_label(id))
        });
        let before = e.memory;
        let after = before.and_then(|_| system::memory());
        let vram = crate::cardmem::figures();
        tracing::info!(
            frame = f.frame,
            cause = %cause.name(),
            interval_us = f.interval_us,
            share_pct = share,
            at_s = at_s(f.end),
            phase = %phase,
            draws = f.drew.now,
            draws_before = f.drew.before,
            tick_ago_ms = (f.tick != 0).then(|| f.end.saturating_sub(f.tick) / 1000),
            looks = e.looks,
            looked = looks.as_str(),
            threads = threads.as_str(),
            work_ms = words,
            worker_pct = worker.as_str(),
            process_pct = busiest.process,
            paging_threads = e.paging,
            ready_threads = e.ready,
            hard_faults = faults.map(|f| f.0),
            page_faults = faults.map(|f| f.1),
            commit_mib = after.map(|m| m.commit),
            commit_change_mib = after.zip(before).map(|(a, b)| a.commit as i64 - b.commit as i64),
            commit_limit_mib = after.map(|m| m.commit_limit),
            available_mib = after.map(|m| m.available),
            vram_mib = vram.map(|f| f.used >> 20),
            vram_budget_mib = vram.map(|f| f.budget >> 20),
            gpu_busy_us = f.gpu_busy_us,
            watcher_late_us = e.late_us,
            reset_by = reset.then(|| RESET_WHO[RESET_BY.load(Relaxed) as usize]),
            "freeze"
        );
    }

    /// Whether the card stood, and with whose work it was busy.
    fn say_card(&self, f: &Ended, e: &Episode, card: Option<(&card::Count, &card::Count)>) {
        let mut still = e.still;
        // (Without a look there is no more to tell than what the ends say.)
        if e.looks == 0 {
            still.look(f.end.saturating_sub(f.interval_us), f.flights[0]);
        }
        still.look(f.end, f.flights[1]);
        let [before, after] = f.flights;
        let ran = card.map(|(was, now)| now.since(was));
        let change = |of: fn(&card::Count) -> u64| card.map(|(was, now)| of(now) as i64 - of(was) as i64);
        let now = card.map(|(_, now)| now);
        tracing::info!(
            frame = f.frame,
            begun = after.begun.saturating_sub(before.begun),
            landed = after.landed.saturating_sub(before.landed),
            flying_before = before.flying(),
            flying_after = after.flying(),
            none_begun_ms = still.none_begun / 1000,
            dry_ms = still.dry / 1000,
            stuck_ms = still.stuck / 1000,
            window_ms = ran.map(|r| r.window),
            engine_ms = ran.map(|r| r.all),
            engine_ours_ms = ran.map(|r| r.ours),
            engine_system_ms = ran.map(|r| r.system),
            card_mib = now.map(|c| c.local.used),
            card_change_mib = change(|c| c.local.used),
            budget_mib = now.map(|c| c.local.budget),
            budget_change_mib = change(|c| c.local.budget),
            demoted_mib = now.map(|c| c.local.demoted),
            demoted_change_mib = change(|c| c.local.demoted),
            shared_mib = now.map(|c| c.shared.used),
            shared_change_mib = change(|c| c.shared.used),
            asking_us = now.map(|_| self.card.cost_us),
            "freeze card"
        );
    }

    fn say_stacks(&mut self, f: &Ended, e: &Episode) {
        if e.stacks.is_empty() {
            return;
        }
        self.stacks_left = self.stacks_left.saturating_sub(1);
        for (s, until) in standing::merged(&e.stacks) {
            let mut stack = String::new();
            for (i, pc) in s.frames.iter().enumerate() {
                let _ = write!(stack, "{}{}", if i == 0 { "" } else { " < " }, stacks::place(*pc));
            }
            let thread = match s.who {
                Who::Role(role) => ROLES[role].to_owned(),
                Who::Thread(id) => crate::overlay::threads::plain_label(id),
            };
            tracing::info!(
                frame = f.frame,
                at_ms = s.at_us / 1000,
                to_ms = until / 1000,
                thread = thread.as_str(),
                state = %STATE_NAMES[s.state as usize],
                noted = s.noted,
                call = s.frames.first().and_then(|&at| stacks::call(at)),
                took_us = s.took_us,
                stack = stack.as_str(),
                "freeze stack"
            );
        }
    }
}

/// Seconds since the engine started at `us` of [`now_us`]'s clock.
fn at_s(us: u64) -> u64 {
    let ago = Duration::from_micros(now_us().saturating_sub(us));
    crate::session::elapsed().saturating_sub(ago).as_secs()
}

/// Where the title was: only `play` is what a player calls a freeze.
fn phase(drew_before: u64) -> &'static str {
    if crate::capture::first_world_frame().is_none() {
        "start"
    } else if !crate::frame::foreground() {
        "background"
    } else {
        behind(crate::frame::phase(), drew_before)
    }
}

/// The input poll calls it loading while there is no player. He can be there
/// long before the loading screen goes, so a picture without a world is one
/// too, unless the title is paused.
fn behind(polled: &'static str, drew_before: u64) -> &'static str {
    if polled == "play" && drew_before < crate::capture::WORLD_DRAWS {
        "loading"
    } else {
        polled
    }
}

/// The three largest parts by name, in percent of all.
fn tally<const N: usize>(parts: &[u64; N], names: &[&str; N]) -> String {
    let all: u64 = parts.iter().sum();
    let mut sorted: Vec<(u64, &str)> = parts.iter().copied().zip(names.iter().copied()).collect();
    sorted.sort_by_key(|&(n, _)| std::cmp::Reverse(n));
    sorted
        .iter()
        .take(3)
        .filter(|(n, _)| *n > 0)
        .map(|(n, name)| format!("{name} {}", n * 100 / all.max(1)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// How many threads that are none of the frame's stand so.
fn others(process: &system::Process, keys: &[u32; KEYS], state: State) -> u32 {
    let of = |t: &&system::Thread| t.state == state && !keys.contains(&t.id);
    process.threads.iter().filter(of).count() as u32
}

/// Processor time from the first look on, in percent of one processor.
#[derive(Default, Debug, PartialEq, Eq)]
struct Busiest {
    /// The thread that is none of the frame's and used most.
    worker: Option<(u32, u32)>,
    process: Option<u32>,
}

impl Episode {
    fn busiest(&self) -> Busiest {
        let (Some((from, first)), Some((to, last))) = (&self.first, &self.last) else {
            return Busiest::default();
        };
        let us = to.saturating_sub(*from);
        // Windows counts it in ticks of up to 16 ms.
        if us < 40_000 {
            return Busiest::default();
        }
        let before: std::collections::HashMap<u32, u64> =
            first.threads.iter().map(|t| (t.id, t.cpu)).collect();
        // Times are in 100 ns.
        let percent = |cpu: u64| (cpu * 10 / us) as u32;
        let (mut all, mut most) = (0, None);
        for t in &last.threads {
            // One that began meanwhile used all it has.
            let cpu = t.cpu.saturating_sub(before.get(&t.id).copied().unwrap_or(0));
            all += cpu;
            if !self.keys.contains(&t.id) && cpu > most.map_or(0, |(_, most)| most) {
                most = Some((t.id, cpu));
            }
        }
        Busiest {
            worker: most.map(|(id, cpu)| (id, percent(cpu).min(100))),
            process: Some(percent(all)),
        }
    }
}

// ------------------------------------------------------------- the counts

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Row {
    count: u64,
    total_us: u64,
    longest_us: u64,
    longest_frame: u64,
    longest_at_s: u64,
    first_at_s: u64,
    last_at_s: u64,
    in_play: u64,
    in_play_us: u64,
    /// Behind a loading screen, or before the first world.
    loading: u64,
    loading_us: u64,
}

/// The run's freezes by cause, shared with [`finish`].
static ROWS: Mutex<[Row; CAUSES]> = Mutex::new(
    [Row {
        count: 0,
        total_us: 0,
        longest_us: 0,
        longest_frame: 0,
        longest_at_s: 0,
        first_at_s: 0,
        last_at_s: 0,
        in_play: 0,
        in_play_us: 0,
        loading: 0,
        loading_us: 0,
    }; CAUSES],
);
static CHANGED: AtomicBool = AtomicBool::new(false);

/// How many lines of single freezes may still be written: a burst, then one
/// every five seconds.
struct Ledger {
    lines: u64,
    refilled: u64,
    reported: u64,
}

const LINES: u64 = 20;
const REFILL_US: u64 = 5_000_000;
const REPORT_US: u64 = 60_000_000;

impl Ledger {
    fn new() -> Self {
        Ledger { lines: LINES, refilled: 0, reported: 0 }
    }

    /// Counts a freeze; whether a line of its own may say it.
    fn count(&mut self, cause: Cause, f: &Ended, phase: &str) -> bool {
        let interval = f.interval_us;
        let at_s = at_s(f.end);
        {
            let row = &mut held(&ROWS)[cause as usize];
            if row.count == 0 {
                row.first_at_s = at_s;
            }
            row.count += 1;
            row.total_us += interval;
            row.last_at_s = at_s;
            if interval > row.longest_us {
                (row.longest_us, row.longest_frame, row.longest_at_s) = (interval, f.frame, at_s);
            }
            match phase {
                "play" => {
                    row.in_play += 1;
                    row.in_play_us += interval;
                }
                "loading" | "start" => {
                    row.loading += 1;
                    row.loading_us += interval;
                }
                _ => {}
            }
        }
        CHANGED.store(true, Relaxed);
        let more = f.end.saturating_sub(self.refilled) / REFILL_US;
        if more > 0 {
            self.lines = (self.lines + more).min(LINES);
            self.refilled = f.end;
        }
        let may = self.lines > 0 || interval >= 500_000;
        self.lines = self.lines.saturating_sub(1);
        may
    }

    /// The counts, once a minute where they changed.
    fn report(&mut self, now: u64) {
        if now.saturating_sub(self.reported) >= REPORT_US && CHANGED.swap(false, Relaxed)
        {
            self.reported = now;
            say_totals();
        }
    }
}

fn say_totals() {
    let rows = *held(&ROWS);
    let missed = MISSED.load(Relaxed);
    if missed > 0 {
        tracing::info!(count = missed, "freezes not named: too many at once");
    }
    let mut order: Vec<usize> = (0..CAUSES).filter(|&i| rows[i].count > 0).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(rows[i].total_us));
    for i in order {
        let r = &rows[i];
        tracing::info!(
            cause = %NAMES[i],
            count = r.count,
            total_ms = r.total_us / 1000,
            longest_ms = r.longest_us / 1000,
            longest_frame = r.longest_frame,
            longest_at_s = r.longest_at_s,
            first_at_s = r.first_at_s,
            last_at_s = r.last_at_s,
            in_play = r.in_play,
            in_play_ms = r.in_play_us / 1000,
            loading = r.loading,
            loading_ms = r.loading_us / 1000,
            "freeze totals"
        );
    }
}

/// The session ends: the freeze that ended last, then the counts as they stand.
///
/// After a long one the watcher sleeps for up to a second, and it may be in the
/// middle of telling one: who leaves then would take it along. So it is told
/// here, after the step under way, which is waited for no longer than
/// [`LEAVE_MOST`].
pub(crate) fn finish() {
    use std::sync::TryLockError;
    const LEAVE_MOST: Duration = Duration::from_secs(1);
    if !on() {
        return;
    }
    let until = std::time::Instant::now() + LEAVE_MOST;
    let mut watcher = loop {
        match WATCHER.try_lock() {
            Ok(w) => break Some(w),
            Err(TryLockError::Poisoned(w)) => break Some(w.into_inner()),
            Err(TryLockError::WouldBlock) if std::time::Instant::now() >= until => break None,
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(1)),
        }
    };
    if let Some(w) = watcher.as_deref_mut().and_then(Option::as_mut) {
        w.ended(PRESENT_AT.load(Relaxed), 0);
    }
    drop(watcher);
    if CHANGED.swap(false, Relaxed) {
        say_totals();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// For the tests that take or give [`ENDED`].
    static ENDS: Mutex<()> = Mutex::new(());

    fn done(what: Work, thread: u32, since: u64, until: u64) -> Done {
        Done { what, thread, since, until }
    }

    #[test]
    fn work_is_counted_once_within_the_freeze_and_others_are_marked() {
        let keys = [7, 8, 0, 0, 0];
        let all = [
            // Two frame threads at once, one from before the freeze.
            done(Work::File, 7, 50_000, 150_000),
            done(Work::File, 8, 120_000, 200_000),
            // A worker writes the save behind their backs.
            done(Work::Save, 99, 100_000, 600_000),
            // The store of streamed data in the middle of it.
            done(Work::Store, 98, 150_000, 200_000),
            done(Work::HostMemory, 7, 700_000, 800_000),
        ];
        let (by, words) = work_in(&all, &keys, 100_000, 400_000);
        assert_eq!(by[Cause::File as usize], 100_000);
        assert_eq!(by[Cause::Save as usize], 0);
        assert_eq!(by[Cause::HostMemory as usize], 0);
        assert_eq!(words, "save* 300, file 100, store* 50");
    }

    #[test]
    fn a_frame_is_looked_at_in_time_for_every_freeze() {
        assert_eq!(USUAL.arm(0), 50_000);
        assert_eq!(USUAL.arm(21_000), 50_000);
        // At 15 frames a second a usual frame is left alone.
        assert!(USUAL.arm(66_667) > 66_667);
        assert!(USUAL.arm(200_000) < u64::from(FREEZE_US));
    }

    #[test]
    fn shorter_freezes_are_told_only_when_asked_and_looked_at_in_their_middle() {
        for usual in [None, Some(""), Some("x"), Some("-45"), Some("100"), Some("5000"), Some("4294967295")] {
            assert_eq!(Bounds::of(usual), USUAL, "{usual:?}");
        }
        let from = |ms| Bounds::of(Some(ms));
        assert_eq!((from(" 45 ").freeze_us, from("0").freeze_us, from("99").freeze_us), (45_000, 35_000, 99_000));
        let b = from("45");
        // Frames of 14 ms, with one in a thousand over 30.
        assert_eq!((b.arm(14_000), b.stacks_at_us[..2].to_vec()), (30_000, vec![30_000, 50_000]));
        // Any freeze is looked at before its end, however slow the scene.
        for ms in ["0", "35", "45", "60", "99"] {
            let b = from(ms);
            assert!(b.arm(1_000_000) + b.wait_us < u64::from(b.freeze_us), "{b:?}");
            assert!(b.stacks_at_us.is_sorted() && b.arm_us <= b.arm_most_us, "{b:?}");
        }
    }

    /// A frame of 70 ms among those of 14 is over before it is much looked at, unless asked for.
    #[test]
    fn a_frame_of_seventy_milliseconds_is_looked_at_from_its_middle() {
        let _ends = held(&ENDS);
        let looks = |bounds: Bounds| {
            let mut w = Watcher::new(bounds);
            let last = 1_000_000;
            let (mut now, mut at) = (last + 1_000, Vec::new());
            while now < last + 70_000 {
                let before = w.episode.looks;
                let sleep = w.step(now, last, 0);
                if w.episode.looks > before {
                    at.push((now - last) / 1000);
                }
                now += sleep;
            }
            at
        };
        assert_eq!(looks(USUAL), [50, 65]);
        assert_eq!(looks(Bounds::of(Some("45"))), [30, 40, 50, 60]);
    }

    #[test]
    fn other_threads_are_counted_by_how_they_stand() {
        use system::{Process, Thread};
        let states = [State::Ready, State::Ready, State::Ready, State::PageIn, State::Running];
        let process = Process {
            threads: (0..).zip(states).map(|(i, state)| Thread { id: 10 + i, state, ..Thread::default() }).collect(),
            ..Process::default()
        };
        // The first is the frame's.
        let keys = [10, 0, 0, 0, 0];
        assert_eq!(others(&process, &keys, State::Ready), 2);
        assert_eq!(others(&process, &keys, State::PageIn), 1);
        assert_eq!(others(&process, &keys, State::KernelLock), 0);
    }

    #[test]
    fn the_busiest_other_thread_is_told_with_its_share() {
        use system::{Process, Thread};
        let at = |cpu: [u64; 3]| Process {
            threads: (0..3)
                .map(|i| Thread { id: 10 + i, cpu: cpu[i as usize], state: State::Waiting, ..Thread::default() })
                .collect(),
            ..Process::default()
        };
        // Of 200 ms, 160 of a frame thread, 100 and 20 of others.
        let mut e = Episode {
            keys: [10, 0, 0, 0, 0],
            first: Some((60_000, at([5, 5, 5]))),
            last: Some((260_000, at([1_600_005, 200_005, 1_000_005]))),
            ..Episode::default()
        };
        assert_eq!(e.busiest(), Busiest { worker: Some((12, 50)), process: Some(140) });
        // Two looks closer than some ticks of the system's say nothing.
        e.last = Some((90_000, at([1_600_005, 200_005, 1_000_005])));
        assert_eq!(e.busiest(), Busiest::default());
    }

    /// A freeze while the loading screen stands is not one in play, whether or
    /// not the player exists. The first pictures of the world are.
    #[test]
    fn a_freeze_is_told_by_the_picture_that_stood_meanwhile() {
        let draws = Draws::default();
        let mut all = 0;
        let mut frame = |n: u64| {
            all += n;
            draws.frame(all)
        };
        frame(0);
        frame(22);
        assert_eq!(frame(10), Drew { now: 10, before: 22 });
        assert_eq!(behind("play", 22), "loading");
        // The freeze that ends with the first picture of the world.
        assert_eq!(frame(2_400), Drew { now: 2_400, before: 22 });
        assert_eq!(frame(2_500), Drew { now: 2_500, before: 2_400 });
        assert_eq!(behind("play", 2_400), "play");
        // A frame whose draws counted for the one before it.
        frame(2_500);
        assert_eq!(frame(0), Drew { now: 0, before: 2_500 });
        assert_eq!(frame(5_000).before, 2_500);
        // What the poll knows stays: a paused map draws little too.
        assert_eq!(behind("paused", 22), "paused");
        assert_eq!(behind("loading", 2_400), "loading");
    }

    /// A fast processor begins the reset in the microsecond in which the
    /// present before it ended.
    #[test]
    fn a_reset_belongs_to_the_frame_it_began_in_to_the_microsecond() {
        assert!(in_frame(500, 500) && in_frame(501, 500) && !in_frame(499, 500));
        assert!(!in_frame(0, 0), "no reset yet, and no present");
        assert_eq!(beside_reset(500, 0, 500, 900), (Some(400), false));
        assert_eq!(beside_reset(901, 0, 500, 900), (None, false));
        assert_eq!(beside_reset(0, 0, 0, 900), (None, false));
        // It began just before the interval that the present tells of.
        assert_eq!(beside_reset(499, 900, 500, 900), (None, true));
        let late = 900 + AFTER_RESET_US;
        assert_eq!(beside_reset(499, 900, late - 1, late + 9), (None, true));
        assert_eq!(beside_reset(499, 900, late, late + 9), (None, false));
    }

    #[test]
    fn a_burst_of_lines_is_cut_but_not_the_counts_nor_a_severe_one() {
        let mut ledger = Ledger::new();
        let at = |ms: u64, interval_us| Ended {
            end: 10_000_000 + ms * 1000,
            interval_us,
            ..Ended::default()
        };
        let before = held(&ROWS)[Cause::TitleIdle as usize];
        let mut said = 0;
        for i in 0..100 {
            said += u32::from(ledger.count(Cause::TitleIdle, &at(i * 100, 100_000), "play"));
        }
        assert!((20..=24).contains(&said), "{said}");
        assert!(ledger.count(Cause::TitleIdle, &at(10_000, 700_000), "loading"));
        assert!(!ledger.count(Cause::TitleIdle, &at(10_100, 100_000), "play"));
        assert!(ledger.count(Cause::TitleIdle, &at(16_000, 100_000), "play"));
        ledger.count(Cause::TitleIdle, &at(16_100, 200_000), "start");
        ledger.count(Cause::TitleIdle, &at(16_400, 300_000), "paused");
        let row = held(&ROWS)[Cause::TitleIdle as usize];
        assert_eq!(row.count - before.count, 105);
        assert_eq!(row.in_play - before.in_play, 102);
        assert_eq!(row.loading - before.loading, 2);
        assert_eq!(row.loading_us - before.loading_us, 900_000);
        assert_eq!(row.longest_us, 700_000);
    }

    /// Holds the frame under way until the watcher, where there is one, has
    /// looked at it, `least` at the shortest: how soon it wakes is the
    /// machine's to say.
    fn stand(least: Duration) {
        std::thread::sleep(least);
        if !on() {
            return;
        }
        let until = std::time::Instant::now() + Duration::from_secs(20);
        while held(&WATCHER).as_ref().is_none_or(|w| w.episode.looks == 0 || w.episode.begin != PRESENT_AT.load(Relaxed)) {
            assert!(std::time::Instant::now() < until, "the watcher does not look");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The watcher as it runs on Windows, on real threads: the system is
    /// asked, a frame thread is stopped for its stack and goes on.
    #[test]
    fn a_long_frame_is_looked_at_with_the_system_and_the_stacks() {
        let _ends = held(&ENDS);
        let turns = AtomicU64::new(0);
        let stop = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                i_am(Role::Update);
                while !stop.load(Relaxed) {
                    turns.fetch_add(1, Relaxed);
                    std::hint::spin_loop();
                }
            });
            while turns.load(Relaxed) == 0 {
                std::thread::yield_now();
            }
            let mut w = Watcher { native: true, stacks_left: STACKS_MOST, ..Watcher::new(USUAL) };
            let last = now_us().max(1);
            // Not yet long: it sleeps until it would be.
            let asked = w.step(last + 10_000, last, 0);
            assert!((39_000..=80_000).contains(&asked), "{asked}");
            assert_eq!(w.episode.looks, 0);
            for age in [95_000, 1_900_000] {
                assert!(w.step(last + age, last, 0) >= USUAL.look_us);
            }
            let e = &w.episode;
            assert_eq!((e.looks, e.stacks_taken), (2, 2));
            assert_eq!(e.states[Role::Update as usize].iter().sum::<u32>(), 2);
            assert!(e.first.is_some() && e.last.is_some());
            let update = e.stacks.iter().filter(|s| s.who == Who::Role(Role::Update as usize));
            for s in update.clone() {
                assert!(!s.frames.is_empty());
            }
            assert_eq!(update.count(), 2, "its stack at both ages");
            // The next present ends it, and it was no freeze.
            w.step(last + 1_930_000, last + 1_920_000, 0);
            assert_eq!(w.episode.looks, 0);
            let (went_on, until) = (turns.load(Relaxed), std::time::Instant::now() + Duration::from_secs(20));
            while turns.load(Relaxed) == went_on {
                assert!(std::time::Instant::now() < until, "the thread stands still");
                std::thread::yield_now();
            }
            stop.store(true, Relaxed);
        });
    }

    /// A thread of nobody's frame stands in a call for memory: its stack is told with its name,
    /// what it noted, the call into the kernel it stands in and how long it stood there. One that
    /// noted nothing is not read.
    #[test]
    fn a_thread_in_a_call_for_memory_is_told_with_the_call() {
        const HERE: &str = "freeze::tests::a_thread_in_a_call_for_memory_is_told_with_the_call";
        if std::env::var_os("JAXE_TEST_KERNEL_CALL").is_none() {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "--nocapture", HERE])
                .envs([("JAXE_TEST_KERNEL_CALL", "1"), ("JAXE_LOG", "info"), ("NO_COLOR", "1")]);
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{log}");
            let of = |thread: &str| -> Vec<&str> {
                let thread = format!("thread=\"{thread}\"");
                log.lines().filter(|l| l.contains("freeze stack") && l.contains(&thread)).collect()
            };
            let told = of("makes a heap");
            assert_eq!(told.len(), 1, "{log}");
            let ms = |key: &str| -> u64 {
                told[0].split(key).nth(1).unwrap().split(' ').next().unwrap().parse().unwrap()
            };
            // Read at the first look, and there still at the one 20 ms later.
            assert!(ms(" at_ms=") >= 30 && ms(" to_ms=") >= 50, "{log}");
            assert!(told[0].contains("noted=\"host_memory\" call=\"Nt"), "{log}");
            assert!(told[0].contains("stack=\"ntdll"), "{log}");
            assert_eq!(of("update").len(), 1, "{log}");
            assert!(of("waits by itself").is_empty(), "{log}");
            return;
        }
        jaxe_core::logging::init();
        let up: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
        std::thread::scope(|s| {
            let stands = |n: usize, name: &str, begin: fn() -> Option<Under>| {
                let up = &up[n];
                let run = move || {
                    let _at = begin();
                    // SAFETY: a plain query.
                    up.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Relaxed);
                    // (Not for good, should this test fail.)
                    std::thread::park_timeout(Duration::from_secs(20));
                };
                std::thread::Builder::new().name(name.into()).spawn_scoped(s, run).unwrap()
            };
            let threads = [
                stands(0, "the title", || {
                    i_am(Role::Update);
                    None
                }),
                stands(1, "makes a heap", || Some(work(Work::HostMemory, 128 << 20))),
                stands(2, "waits by itself", || None),
            ];
            // Until each has gone to sleep in the kernel, where it is read.
            let mut stacks = stacks::Stacks::new();
            for id in &up {
                while !stacks.of(id.load(Relaxed)).first().is_some_and(|&at| {
                    stacks::call(at).is_some_and(|call| call.starts_with("NtWait"))
                }) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            while now_us() < 100_000 {
                std::thread::yield_now();
            }
            // (On a busy machine one thread alone can take longer than all are given.)
            let bounds = Bounds { stacks_us: u64::MAX, ..Bounds::of(Some("45")) };
            let mut w = Watcher { native: true, stacks_left: 9, ..Watcher::new(bounds) };
            let end = now_us();
            let last = end - 70_000;
            for age in [30_000, 40_000, 50_000, 60_000] {
                w.step(last + age, last, 0);
                // (Under Wine each look needs an answer about the whole process.)
                w.asked = Asked::default();
            }
            held(&ENDED).push(Ended { since: last, interval_us: 70_000, end, ..Ended::default() });
            w.step(end + 1_000, end, 0);
            threads.iter().for_each(|t| t.thread().unpark());
        });
        jaxe_core::logging::flush();
    }

    /// What the system says of the frame threads names a freeze that no mark
    /// and no signal of the trace's covers.
    #[test]
    fn looks_name_what_nothing_of_ours_was_in() {
        use system::Thread;
        let mut w = Watcher {
            episode: Episode { begin: 1, ..Episode::default() },
            ..Watcher::new(USUAL)
        };
        w.episode.keys = [71, 72, 73, 0, 0];
        w.episode.looks = 1;
        for i in 1..=20u64 {
            let paging = i > 4;
            let t = |id, state| Thread { id, cpu: i * 100, state, ..Thread::default() };
            let threads = [
                t(71, if paging { State::PageIn } else { State::Running }),
                t(72, State::Waiting),
                t(73, State::Waiting),
                // None of the frame's: it runs all the while and names nothing.
                t(500, State::Running),
            ];
            w.look(50_000 + i * 15_000, i * 15_000, &threads);
        }
        let e = &w.episode;
        assert_eq!(e.looks_us[Cause::TitleCpu as usize], 60_000);
        assert_eq!(e.looks_us[Cause::Paging as usize], 240_000);
        let facts = Facts { interval_us: 350_000, looks_us: e.looks_us, ..Facts::default() };
        assert_eq!(judge::judge(&facts), (Cause::Paging, 68));
        assert_eq!(tally(&e.states[0].map(u64::from), &STATE_NAMES), "page_in 80, run 20");
    }

    /// Every frame a freeze, at ten a second, and a question that takes 12 ms:
    /// they still take no more than their tenth.
    #[test]
    fn questions_about_the_process_keep_to_their_share_over_all_freezes() {
        let mut asked = Asked::default();
        let (mut spent, mut now) = (0, 1_000_000);
        let end = now + 10_000_000;
        while now < end {
            // One look in the middle of the frame and the end of it.
            for _ in 0..2 {
                now += 50_000;
                if asked.may(now) {
                    asked = Asked { at: now, cost_us: 12_000 };
                    spent += asked.cost_us;
                }
            }
        }
        assert!((800_000..=1_000_000).contains(&spent), "{spent} us in ten seconds");
    }

    /// The end of a freeze asks only where its share allows it.
    #[test]
    fn the_end_of_a_freeze_does_not_ask_outside_the_share() {
        let _ends = held(&ENDS);
        let first = || Some((1, system::Process::default()));
        for (cost_us, asks) in [(10_000_000, false), (0, true)] {
            let mut w = Watcher {
                asked: Asked { at: now_us(), cost_us },
                native: true,
                ..Watcher::new(USUAL)
            };
            // Far from any present of another test.
            let since = u64::MAX - cost_us;
            held(&ENDED).push(Ended {
                since,
                interval_us: 100_000,
                end: now_us(),
                ..Ended::default()
            });
            let e = Episode { begin: since, looks: 1, first: first(), last: first(), ..Episode::default() };
            let before = w.asked.at;
            w.finish(e, 0);
            assert_eq!(w.asked.at != before || w.asked.cost_us != cost_us, asks);
        }
    }

    /// The error a title asks for after its file call is the call's.
    #[test]
    fn long_work_leaves_the_error_code_alone() {
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        for ms in [0, 5] {
            let at = work(Work::File, 0);
            std::thread::sleep(Duration::from_millis(ms));
            // SAFETY: plain calls on this thread's own state.
            unsafe { SetLastError(1234) };
            drop(at);
            // SAFETY: as above.
            assert_eq!(unsafe { GetLastError() }, 1234, "after {ms} ms");
        }
        // SAFETY: a plain query.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        if on() {
            assert!(held(&WORKED).iter().any(|d| d.thread == me && d.what == Work::File));
        }
    }

    /// A save holds the last frame for 70 ms: named with `JAXE_FREEZE_MS=45`, though the session
    /// ends before the watcher wakes, and no freeze without.
    #[test]
    fn a_short_freeze_is_named_where_it_is_asked_for() {
        const CHILD: &str = "JAXE_TEST_SHORT_FREEZE";
        let ms = Duration::from_millis;
        if std::env::var_os(CHILD).is_some() {
            jaxe_core::logging::init();
            i_am(Role::Update);
            presented(None, None, None, 0);
            // (The freeze is the last frame: the session ends with it.)
            for frame in 1..=6 {
                let began = std::time::Instant::now();
                let mut us = 16_000;
                if frame == 6 {
                    let _at = work(Work::Save, 0);
                    // (Told as 70 where it is to be no freeze: a busy machine makes it longer.)
                    us = 70_000;
                    if least_us() < us {
                        stand(ms(70));
                        us = began.elapsed().as_micros() as u32;
                    } else {
                        std::thread::sleep(ms(70));
                    }
                } else {
                    std::thread::sleep(ms(16));
                }
                presented(Some(us), None, None, frame * 20);
            }
            finish();
            jaxe_core::logging::flush();
            return;
        }
        let run = |ms: Option<&str>| {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args(["--exact", "--nocapture", "freeze::tests::a_short_freeze_is_named_where_it_is_asked_for"])
                .envs([(CHILD, "1"), ("JAXE_LOG", "info"), ("NO_COLOR", "1")])
                .env_remove("JAXE_FREEZE");
            match ms {
                Some(ms) => child.env("JAXE_FREEZE_MS", ms),
                None => child.env_remove("JAXE_FREEZE_MS"),
            };
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{log}");
            log
        };
        let log = run(Some("45"));
        let named: Vec<_> = log.lines().filter(|l| l.contains("freeze: freeze frame=")).collect();
        assert_eq!(named.len(), 1, "{log}");
        assert!(named[0].contains("cause=save") && !named[0].contains("looks=0 "), "{log}");
        assert!(log.contains("freeze totals cause=save count=1 ") && log.contains("from_ms=45"), "{log}");
        // Nothing was sent to the card, which had nothing.
        let card = log.lines().find(|l| l.contains("freeze: freeze card frame=")).expect(&log);
        assert!(card.contains(" begun=0 landed=0 flying_before=0 flying_after=0 none_begun_ms="), "{card}");
        let ms = |key: &str| -> u64 {
            card.split(key).nth(1).unwrap().split([' ', '\n']).next().unwrap().parse().unwrap()
        };
        assert!(ms(" none_begun_ms=") >= 65 && ms(" dry_ms=") >= 65 && ms(" stuck_ms=") == 0, "{card}");
        for usual in [None, Some("100")] {
            assert!(!run(usual).contains("freeze"), "{usual:?}");
        }
    }

    /// The whole way: frames are presented, one takes long while a thread of
    /// the title's stands in a known place, and the log names it.
    #[test]
    fn each_freeze_is_named_and_counted_also_in_the_cooldown_of_the_trace() {
        const CHILD: &str = "JAXE_TEST_FREEZE";
        let ms = Duration::from_millis;
        if std::env::var_os(CHILD).is_some() {
            jaxe_core::logging::init();
            i_am(Role::Submit);
            i_am(Role::Render);
            i_am(Role::Update);
            let drawn = AtomicU64::new(500);
            let frames = |n: u32| {
                for _ in 0..n {
                    std::thread::sleep(ms(16));
                    presented(Some(16_000), None, None, drawn.fetch_add(20, Relaxed));
                }
            };
            presented(None, None, None, drawn.fetch_add(20, Relaxed));
            frames(5);
            let freeze = |what: Option<Work>, signal| {
                let began = std::time::Instant::now();
                match what {
                    Some(what) => {
                        let _at = work(what, 0);
                        stand(ms(180));
                    }
                    None => stand(ms(180)),
                }
                let us = began.elapsed().as_micros() as u32;
                presented(Some(us), signal, None, drawn.fetch_add(20, Relaxed));
            };
            freeze(Some(Work::Save), Some(("unexplained", 0)));
            frames(2);
            freeze(Some(Work::File), Some(("unexplained", 0)));
            frames(2);
            freeze(None, Some(("compilation", 170_000)));
            frames(2);
            reset_asked();
            reset_begins(false);
            freeze(None, Some(("unexplained", 0)));
            // What it threw away is made in the frames after it.
            frames(1);
            freeze(None, Some(("unexplained", 0)));
            // But a save that stands there is the save.
            frames(1);
            freeze(Some(Work::Save), Some(("unexplained", 0)));
            frames(2);
            finish();
            jaxe_core::logging::flush();
            return;
        }
        let run = |setting: Option<&str>| {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child
                .args([
                    "--exact",
                    "--nocapture",
                    "freeze::tests::each_freeze_is_named_and_counted_also_in_the_cooldown_of_the_trace",
                ])
                .env(CHILD, "1")
                .env("JAXE_LOG", "info")
                .env("NO_COLOR", "1")
                .env_remove("JAXE_FREEZE");
            if let Some(v) = setting {
                child.env("JAXE_FREEZE", v);
            }
            let out = child.output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr).into_owned();
            assert!(out.status.success(), "{log}");
            log
        };
        let log = run(None);
        let lines: Vec<_> = log.lines().filter(|l| l.contains("freeze: freeze frame=")).collect();
        let causes: Vec<_> = lines
            .iter()
            .map(|l| l.split("cause=").nth(1).unwrap().split(' ').next().unwrap())
            .collect();
        assert_eq!(
            causes,
            ["save", "file", "compilation", "frame_reset", "frame_reset", "save"],
            "{log}"
        );
        assert!(lines[0].contains("phase=start") && lines[0].contains("save 1"), "{}", lines[0]);
        assert!(lines[3].contains("reset_by=\"after a load\""), "{}", lines[3]);
        assert!(lines[1].contains(" draws=20 draws_before=20 tick_ago_ms="), "{}", lines[1]);
        // While it lasted it was looked at.
        assert!(!lines[0].contains("looks=0 "), "{}", lines[0]);
        assert!(lines[4].contains("share_pct=0 "), "{}", lines[4]);
        assert!(lines[5].contains("reset_by=\"after a load\""), "{}", lines[5]);
        for (cause, count) in [("save", 2), ("file", 1), ("compilation", 1), ("frame_reset", 2)] {
            assert!(
                log.lines().any(|l| {
                    l.contains(&format!("freeze totals cause={cause} count={count} total_ms="))
                        && l.contains(&format!("in_play=0 in_play_ms=0 loading={count} "))
                }),
                "{cause}: {log}"
            );
        }
        assert!(!run(Some("0")).contains("freeze"));
    }
}
