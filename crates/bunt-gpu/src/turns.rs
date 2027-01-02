//! `BUNT_TURNS=<feature>`: one feature goes off and on by turns within one lap, so that a single drive says
//! what it gives a frame. Only in builds with the `bench` feature and with `BUNT_PERF_LOG=1`; off unless asked.
//!
//! Two laps of one build differ by 0.3 to 0.5 FPS, by where the traffic stands and what else the PC does. What
//! gives less than a hundredth is lost in that. A minute's street does not differ from itself: switched every
//! second or so, both states meet the same scene, and their difference is known to a few hundredths of a
//! millisecond. `BUNT_ROTATE` (`crate::frame_lab`) cycles through combinations in phases of seconds and reports
//! a mean for each; here the frames keep their order and their state, and
//! `.agents/skills/jaxe-performance/scripts/turns.py` judges them. See `docs/turns.md`.
//!
//! **The order.** `BUNT_TURNS=<feature>[,<frames>[,<guard>[,<seed>]]]`: turns of `frames` presents (32), the
//! first `guard` of each (8) counted for nothing, since frames prepared before the switch are still under way.
//! Four turns are a block, A B B A or B A A B (A: the feature is off), so that a street that grows heavier
//! weighs on both states alike. Which of the two is drawn by lot for each block, and where in the drive the
//! first begins; a rhythm of the scene can then not follow the turns, and the script may ask how often mere
//! chance gives what it found. The seed is in the log and in every row, to have the same turns again.
//!
//! **What can take part** is what [`Feature`] lists. A turn begins at a present, while recording threads, the
//! submitting thread and the card are at work on the frames after it. So each read of the choice has to be free:
//! both answers right at that moment, whatever the read before or on another thread said, and nothing kept that
//! only one of them keeps up. A choice read when a heap, a pipeline, a thread or a queue is made is not one of
//! those, nor is one read twice for the same work.
//!
//! After Mandy `crates/leonida-gpu/src/turns.rs` (a52ff6d8, by OreoFR: off, on, on, off, the first frames left
//! out), LarpCity `crates/larp-gpu/src/ab.rs` (what may be flipped, and orders that change) and
//! hustler-amd-steady `crates/hustler-pc/src/engine/trial.rs` (bd35684: one word read at each choice, on a cache
//! line of its own), all GPL-3.0-or-later. This is Jaxe's own code.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

/// What can go by turns. Each says why a change between any two reads of it is right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Feature {
    /// Nothing: both states are the same. What the script finds here is the error of the method.
    Same = 1,
    /// `BUNT_OVERLAP_OVERLAY`: read once a present; the panel is then prepared ahead or recorded in place.
    Overlay,
    /// `BUNT_SPLIT_PRESENT`: read once a present; that present's own lists are one or two.
    Present,
    /// `BUNT_WC_AVX2`: read once a copy; both ways write the same bytes before they return.
    Wc,
    /// `BUNT_EMPTY_GRIDS`: read once a draw or dispatch that has nothing to do, recorded or not.
    Empty,
    /// `BUNT_GROUP_TRANSITIONS`: read as barriers are noted and as two lists' are joined. Barriers noted under
    /// one answer and sent under the other stay two records in their order.
    Barriers,
    /// `BUNT_BARRIER_NARROW_SYNC`: read once a title `Barrier` call; wide or narrow, the call orders its work.
    NarrowSync,
    /// `BUNT_BARRIER_CROSS_DEDUP`: read once a title `Barrier` call. A texture barrier left out is told to the
    /// list like the others (`HostList::stated`), so the layouts known later are the same.
    CrossDedup,
    /// `BUNT_REFRESH_PAGES`: read once a write the submission makes; all gathered refreshes go first or those of
    /// the pages it meets. The pages' index lives and ends with the refreshes gathered.
    RefreshPages,
    /// `BUNT_UPLOAD_AHEAD`: read once a submission; its uploads go in one batch or two, in their order.
    UploadAhead,
    /// `BUNT_PERSISTENT_TABLES`: read once a top-level build; it reads a table kept on the card or one of its
    /// own. The kept one is never changed.
    PersistentTables,
    /// `BUNT_PLACED_ROWS`: the rows are kept in both states; read once a question for them, which is then
    /// answered from those or from the card. The same bytes, `check` compares them.
    PlacedRows,
    /// `BUNT_WINDOW_BARRIER`: one barrier ahead of a run of distant window draws, or one ahead of each. Read once a
    /// draw; under both the list knows whether such a barrier stands.
    WindowBarrier,
    /// `BUNT_BARRIER_GROUPS`: read once a legacy barrier call of the title's, whose transitions go in one call or in
    /// one each, in their order.
    BarrierGroups,
    /// `BUNT_RT_LIVE_PAGES`: read as the table of bottom levels is made again, from the pages that changed or from
    /// all of them. The pages are kept either way, so the table is the same. (`=0` keeps none and cannot change in
    /// a run; reading every page anew is what it does.)
    LivePages,
    /// `BUNT_RELAY_EACH`: read once a landing, which ends at the first fence signal or takes all the card has run.
    /// What is left stays first in the line.
    RelayEach,
    /// `BUNT_PIECES_IN_PLACE`: read once a piece; its bytes are read where they are or by the kernel.
    PiecesInPlace,
    /// `BUNT_EXPOSURE_WAIT`: read once a dispatch of the program that fills the exposure's histogram. Without the
    /// wait a card may show the fault it is there for (a white picture), which can last beyond the turn: this one is
    /// for what the wait costs, on a card that does not.
    ExposureWait,
    /// `BUNT_SKIP_TITLE_CLWB`: read once a write-back of the title's, whose loop over the cache lines then runs or
    /// not. It changes no byte.
    SkipClwb,
    /// `BUNT_FEED_CHANGED`: read once a write-back of the title's lasting data, which goes up whole or by the pieces
    /// written. The first write to a closed piece opens it under both, so what is closed is right for whichever
    /// comes next. (A pays for those faults too.)
    FeedChanged,
    /// `BUNT_UPLOAD_USED`: read once a write lock's close; the buffer goes up whole or as far as it is used. As
    /// above for what is closed.
    UploadUsed,
    /// `BUNT_UPLOAD_RANGES`: read once a write lock's close. Buffers keep an image of what went up in both states
    /// ([`named`]); after a close that sent all of one, the next compare sends all of it too.
    UploadRanges,
    /// `BUNT_TABLE_CHANGED`: read once a copy of the title's table. The hooks are in and its writers are noted in
    /// both states ([`table_by_turns`]).
    TableChanged,
    /// `BUNT_SLOT_SPREAD`: read once as ready view slots are taken off their queue, a part of them or all. The queue
    /// is the same in both states and judges alike which are ready: what B left, A gives back at its first ask.
    SlotSpread,
    /// `BUNT_HEAPS_APART`: read once a heap made. Either way the maker has the heap with its memory when the call
    /// returns, and nobody has it before, so nothing tells later which way it was made.
    HeapsApart,
    /// `BUNT_KEPT_ANSWERS`: read as a thread keeps an answer of the table of title buffers and as it looks for one.
    /// What B kept is right by the count of the table's changes whichever state asks; A only looks at fewer.
    KeptAnswers,
    /// `BUNT_FED_HEAP_BYTES`: read once a write into the title's graphics heap, which holds the 128 bytes it touches
    /// in both states and the 64 KiB around them only while this is off ([`named`], `crate::heapfeed`). So writes of
    /// two turns keep apart by what both hold.
    FedHeapBytes,
    /// `BUNT_FED_HEAP_PIECES`: read once a write into the title's graphics heap, which holds its range whole or one
    /// piece after the other. Both take the same locks, so writes of two turns keep apart.
    FedHeapPieces,
    /// `BUNT_JOIN_PARTS`: read as a submission begins and as each held part is sent (`crate::queue::join`). A part goes
    /// with the one ahead of it in that very call or as a submission of its own, in the same order: nothing waits for
    /// the next read.
    JoinParts,
    /// `BUNT_BATCH_SIGNALS`: read once a submission as it is sent. Each flight keeps the marks it was sent with.
    BatchSignals,
    /// `BUNT_CUT_USED_WRITES`: read as the title writes a value another queue has waited for, whose list ends there or
    /// goes on. Which ends are of use is learnt in both states ([`named`], `crate::queue::cuts`), and a list keeps the
    /// ends it was recorded with.
    UsedCuts,
    /// `BUNT_TABLE_COPIES`: read once a copy of one view, which is made or found to change nothing. Record and slot
    /// are the same behind both.
    TableCopies,
    /// `BUNT_ASYNC_PASSES`: read once a frame, right behind the title's call that hands one over. The title keeps the
    /// answer for the whole frame it prepares next, and those before it have a copy of theirs.
    AsyncPasses,
    /// `BUNT_TASK_COUNTS=1`: read once a task of the title's update that starts or ends. Both ways leave the same bytes
    /// in its table, one writes more of them.
    TaskCounts,
    /// `BUNT_WAIT_PREDICT=1`: read once a wait of the title's, before it looks. What its thread remembers of the waits
    /// before is kept up in both states.
    WaitPredict,
}

/// What the engine can tell of a feature in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tells {
    Nothing,
    /// The choice was read ([`on`]).
    Asked,
    /// Also that being on made a difference ([`acted`]).
    Acted,
}

struct Entry {
    feature: Feature,
    name: &'static str,
    tells: Tells,
}

const fn entry(feature: Feature, name: &'static str, tells: Tells) -> Entry {
    Entry { feature, name, tells }
}

/// By number, from [`Feature::Same`] on. The first five names are `BUNT_ROTATE`'s.
const FEATURES: [Entry; 35] = [
    entry(Feature::Same, "same", Tells::Nothing),
    entry(Feature::Overlay, "overlay", Tells::Acted),
    entry(Feature::Present, "present", Tells::Acted),
    entry(Feature::Wc, "wc", Tells::Acted),
    entry(Feature::Empty, "empty", Tells::Acted),
    entry(Feature::Barriers, "barriers", Tells::Acted),
    entry(Feature::NarrowSync, "narrow-sync", Tells::Asked),
    entry(Feature::CrossDedup, "cross-dedup", Tells::Asked),
    entry(Feature::RefreshPages, "refresh-pages", Tells::Asked),
    entry(Feature::UploadAhead, "upload-ahead", Tells::Asked),
    entry(Feature::PersistentTables, "persistent-tables", Tells::Asked),
    entry(Feature::PlacedRows, "placed-rows", Tells::Asked),
    entry(Feature::WindowBarrier, "window-barrier", Tells::Acted),
    entry(Feature::BarrierGroups, "barrier-groups", Tells::Asked),
    entry(Feature::LivePages, "live-pages", Tells::Asked),
    entry(Feature::RelayEach, "relay-each", Tells::Asked),
    entry(Feature::PiecesInPlace, "pieces-in-place", Tells::Asked),
    entry(Feature::ExposureWait, "exposure-wait", Tells::Asked),
    entry(Feature::SkipClwb, "skip-clwb", Tells::Asked),
    entry(Feature::FeedChanged, "feed-changed", Tells::Asked),
    entry(Feature::UploadUsed, "upload-used", Tells::Asked),
    entry(Feature::UploadRanges, "upload-ranges", Tells::Asked),
    entry(Feature::TableChanged, "table-changed", Tells::Asked),
    entry(Feature::SlotSpread, "slot-spread", Tells::Acted),
    entry(Feature::HeapsApart, "heaps-apart", Tells::Acted),
    entry(Feature::KeptAnswers, "kept-answers", Tells::Asked),
    entry(Feature::FedHeapBytes, "fed-heap-bytes", Tells::Asked),
    entry(Feature::FedHeapPieces, "fed-heap-pieces", Tells::Asked),
    entry(Feature::JoinParts, "join-parts", Tells::Acted),
    entry(Feature::BatchSignals, "batch-signals", Tells::Acted),
    entry(Feature::UsedCuts, "used-cuts", Tells::Acted),
    entry(Feature::TableCopies, "table-copies", Tells::Acted),
    entry(Feature::AsyncPasses, "async-passes", Tells::Acted),
    entry(Feature::TaskCounts, "task-counts", Tells::Asked),
    entry(Feature::WaitPredict, "wait-predict", Tells::Asked),
];

const FRAMES: u32 = 32;
const GUARD: u32 = 8;
/// The frames in flight at most, three, and a deferred present: a turn never counts one sent before it.
const LEAST_GUARD: u32 = 4;
const LEAST_COUNTED: u32 = 8;
const MOST_FRAMES: u32 = 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    feature: Feature,
    frames: u32,
    guard: u32,
    seed: u32,
    /// Frames ahead of the first turn.
    offset: u32,
}

/// Where a frame lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    turn: u64,
    on: bool,
    guard: bool,
}

/// A number drawn from `seed` for `what` (splitmix64).
fn lot(seed: u32, what: u64) -> u64 {
    let mut z = (u64::from(seed) << 32 | 0x5EED).wrapping_add(what.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ z >> 31
}

impl Plan {
    fn new(feature: Feature, frames: u32, guard: u32, seed: u32) -> Plan {
        // (At least one: the frame before the first present counted has no turn yet.)
        let offset = 1 + (lot(seed, u64::MAX) % u64::from(4 * frames)) as u32;
        Plan {
            feature,
            frames,
            guard,
            seed,
            offset,
        }
    }

    /// `text` as `BUNT_TURNS` has it, `seed` where it names none. None: not to be done.
    fn parse(text: &str, seed: u32) -> Option<Plan> {
        let mut parts = text.split(',').map(str::trim);
        let name = parts.next()?;
        let feature = FEATURES.iter().find(|e| e.name.eq_ignore_ascii_case(name))?.feature;
        let mut number = |usual: u32| match parts.next() {
            Some(text) => text.parse().ok(),
            None => Some(usual),
        };
        let (frames, guard, seed) = (number(FRAMES)?, number(GUARD)?, number(seed)?);
        let fits = guard >= LEAST_GUARD && (guard.checked_add(LEAST_COUNTED)?..=MOST_FRAMES).contains(&frames);
        (fits && parts.next().is_none()).then(|| Plan::new(feature, frames, guard, seed))
    }

    /// Of frame `n`, counted from the first one; none ahead of the first turn.
    fn place(&self, n: u64) -> Option<Place> {
        let at = n.checked_sub(u64::from(self.offset))?;
        let (turn, within) = (at / u64::from(self.frames), at % u64::from(self.frames));
        let turned = lot(self.seed, turn / 4) & 1 != 0;
        Some(Place {
            turn,
            on: matches!(turn % 4, 1 | 2) != turned,
            guard: within < u64::from(self.guard),
        })
    }

    fn text(&self) -> String {
        let e = &FEATURES[self.feature as usize - 1];
        format!(
            "feature={} frames={} guard={} offset={} seed={} tells={}",
            e.name,
            self.frames,
            self.guard,
            self.offset,
            self.seed,
            match e.tells {
                Tells::Nothing => "nothing",
                Tells::Asked => "asked",
                Tells::Acted => "acted",
            }
        )
    }
}

fn plan() -> Option<&'static Plan> {
    static ASKED: OnceLock<Option<Plan>> = OnceLock::new();
    ASKED
        .get_or_init(|| {
            let text = std::env::var("BUNT_TURNS").ok().filter(|v| !v.trim().is_empty())?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64);
            let Some(plan) = Plan::parse(&text, lot(now as u32, now >> 32) as u32) else {
                tracing::warn!(
                    "BUNT_TURNS={text:?} is not done: it is <feature>[,<frames>[,<guard frames>[,<seed>]]], the feature one of {:?}. \
                     docs/turns.md says why others cannot take part",
                    FEATURES.map(|e| e.name)
                );
                return None;
            };
            if !crate::perflog::on() {
                tracing::warn!("BUNT_TURNS is not done: nothing would write the frames down (BUNT_PERF_LOG=1)");
                return None;
            }
            if std::env::var_os("BUNT_ROTATE").is_some() {
                tracing::warn!("BUNT_TURNS is not done: BUNT_ROTATE switches too");
                return None;
            }
            tracing::info!(
                "by turns: {} (BUNT_TURNS; its own switch does not count now). A is off, B is on",
                plan.text()
            );
            Some(plan)
        })
        .as_ref()
}

/// On a cache line of its own: the word is read at every choice and nothing written may lie beside it.
#[repr(align(128))]
struct Apart<T>(T);

/// The feature that goes by turns, times two, and whether it is on now. 0: none, every choice is the usual one.
static NOW: Apart<AtomicU32> = Apart(AtomicU32::new(0));
/// Whether this frame read the choice, and whether being on made a difference.
static SEEN: Apart<[AtomicBool; 2]> = Apart([const { AtomicBool::new(false) }; 2]);

/// (A store only where it changes something, and the same in both states: counting would cost the state that
/// reads more.)
#[inline(always)]
fn seen(what: usize) {
    if !SEEN.0[what].load(Relaxed) {
        SEEN.0[what].store(true, Relaxed);
    }
}

/// Whether `feature` is on now: as its turn has it, or else `usual`. Without the `bench` feature `usual`, with no
/// code beside it.
#[inline(always)]
pub(crate) fn on(feature: Feature, usual: bool) -> bool {
    if !cfg!(feature = "bench") {
        return usual;
    }
    let now = NOW.0.load(Relaxed);
    if now >> 1 != feature as u32 {
        return usual;
    }
    seen(0);
    now & 1 != 0
}

/// [`on`] for a count kept for each state: the frame is not marked as one that asked. Read at every present and by
/// whatever is counted, it would say so of all frames, and a lap in which the engine never came to the choice would
/// pass for one that did.
#[inline]
pub(crate) fn state(feature: Feature, usual: bool) -> bool {
    match NOW.0.load(Relaxed) {
        now if cfg!(feature = "bench") && now >> 1 == feature as u32 => now & 1 != 0,
        _ => usual,
    }
}

/// [`on`] for one of `BUNT_ROTATE`'s names.
#[inline]
pub(crate) fn option(name: &str, usual: bool) -> bool {
    if !cfg!(feature = "bench") || NOW.0.load(Relaxed) == 0 {
        return usual;
    }
    match FEATURES.iter().find(|e| e.name == name) {
        Some(e) => on(e.feature, usual),
        None => usual,
    }
}

/// The feature called `name` was on and made a difference.
#[inline]
pub(crate) fn acted(name: &str) {
    if cfg!(feature = "bench")
        && let Some(at) = ((NOW.0.load(Relaxed) >> 1) as usize).checked_sub(1)
        && FEATURES[at].name == name
    {
        seen(1);
    }
}

/// Whether `feature` goes by turns in this run: for what has to be there in both states.
pub(crate) fn named(feature: Feature) -> bool {
    cfg!(feature = "bench") && plan().is_some_and(|p| p.feature == feature)
}

/// [`on`] for `BUNT_SKIP_TITLE_CLWB`, which lives in the app.
pub fn skip_clwb(usual: bool) -> bool {
    on(Feature::SkipClwb, usual)
}

/// [`on`] for `BUNT_WAIT_PREDICT`, which lives in `bunt-hle`.
pub fn wait_predict(usual: bool) -> bool {
    on(Feature::WaitPredict, usual)
}

/// [`on`] for `BUNT_TASK_COUNTS`, which lives in `bunt-hle`.
pub fn task_counts(usual: bool) -> bool {
    on(Feature::TaskCounts, usual)
}

/// [`on`] for `BUNT_TABLE_CHANGED`, which lives in the app.
pub fn table_changed(usual: bool) -> bool {
    on(Feature::TableChanged, usual)
}

/// [`named`] for it: its hooks have to be placed.
pub fn table_by_turns() -> bool {
    named(Feature::TableChanged)
}

/// [`on`] for `BUNT_ASYNC_PASSES`, which lives in the app.
pub fn async_passes(usual: bool) -> bool {
    on(Feature::AsyncPasses, usual)
}

/// Whether anything does.
pub(crate) fn asked() -> bool {
    cfg!(feature = "bench") && plan().is_some()
}

/// A frame as it is written down.
struct Noted {
    place: Option<Place>,
    asked: bool,
    acted: bool,
    draws: u64,
}

impl Noted {
    /// `-` ahead of the first turn; else the turn and its state, a small letter for a frame that does not count,
    /// and `.` where the choice was read, `+` where it made a difference.
    fn push(&self, text: &mut String) {
        use std::fmt::Write as _;
        let Some(p) = self.place else {
            text.push('-');
            return;
        };
        let state = match (p.on, p.guard) {
            (false, false) => 'A',
            (true, false) => 'B',
            (false, true) => 'a',
            (true, true) => 'b',
        };
        let _ = write!(text, "{}{state}", p.turn);
        if self.acted {
            text.push('+');
        } else if self.asked {
            text.push('.');
        }
    }
}

#[derive(Default)]
struct Run {
    frame: u64,
    drawn: u64,
    noted: Vec<Noted>,
}

static RUN: Mutex<Run> = Mutex::new(Run {
    frame: 0,
    drawn: 0,
    noted: Vec::new(),
});

impl Run {
    /// A frame ended at a present. The state from here on.
    fn next(&mut self, plan: &Plan, [asked, acted]: [bool; 2], drawn: u64) -> u32 {
        // (Rows that nobody takes, where the log could not be made.)
        if self.noted.len() > 1 << 20 {
            self.noted.clear();
        }
        self.noted.push(Noted {
            place: plan.place(self.frame),
            asked,
            acted,
            draws: drawn.saturating_sub(self.drawn),
        });
        self.drawn = drawn;
        self.frame += 1;
        plan.place(self.frame)
            .map_or(0, |p| (plan.feature as u32) << 1 | u32::from(p.on))
    }

    /// What [`COLUMNS`] name, of the `intervals` of a row. A row whose frames are not all known says so, and the
    /// script refuses it.
    fn row(&mut self, plan: &Plan, intervals: usize) -> String {
        let noted = std::mem::take(&mut self.noted);
        let mut text = format!(",{},", plan.text());
        if noted.len() != intervals {
            text.push_str("?,?");
            return text;
        }
        for (i, n) in noted.iter().enumerate() {
            if i != 0 {
                text.push(' ');
            }
            n.push(&mut text);
        }
        text.push(',');
        for (i, n) in noted.iter().enumerate() {
            use std::fmt::Write as _;
            let _ = write!(text, "{}{}", if i == 0 { "" } else { " " }, n.draws);
        }
        text
    }
}

/// A present came back, an interval after the one before (`crate::host`'s `Meter`): the frame is written down
/// and the next begins in the state of its turn.
#[inline]
pub(crate) fn frame() {
    if !cfg!(feature = "bench") {
        return;
    }
    let Some(plan) = plan() else { return };
    let seen = SEEN.0.each_ref().map(|s| s.swap(false, Relaxed));
    let mut run = RUN.lock().unwrap_or_else(|e| e.into_inner());
    NOW.0.store(run.next(plan, seen, crate::draw::drawn()), Relaxed);
}

const COLUMNS: &str = ",turn_plan,turn,turn_draws";

/// The performance log's columns of the turns, behind its others. Empty without turns.
pub(crate) fn columns() -> &'static str {
    if asked() { COLUMNS } else { "" }
}

/// Their cells for a row of `intervals`.
pub(crate) fn row(intervals: usize) -> String {
    if !cfg!(feature = "bench") {
        return String::new();
    }
    plan().map_or_else(String::new, |plan| {
        RUN.lock().unwrap_or_else(|e| e.into_inner()).row(plan, intervals)
    })
}

#[cfg(test)]
mod tests;
