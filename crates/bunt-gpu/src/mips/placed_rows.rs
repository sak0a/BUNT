//! The first bytes of a loaded texture as the title placed them, for the one
//! title function that reads a texture's memory itself, with no layout
//! object (`tex_rows_u32_read_from_memory_q`, replaced in `apps/bunt-engine`
//! `mips.rs`): the rows its width field lets that function reach.
//!
//! [`super::memory_start`] rebuilds those bytes from the texture's host
//! image. A texture the hand-out could not put on the card whole (no console
//! layout known for its description, a description the host refuses, a level
//! not where the layout has it) has no image to rebuild them from, and the
//! title was stopped at the read (0x14404D956). Its rows are kept at the
//! hand-out, while the title's memory still holds them, and given instead.
//!
//! They are the very bytes the console's function reads, so they are right
//! for as long as nothing wrote the texture since its place. Only a resource
//! object lets the title's lists do that: the rows go for good when one is
//! made at the handle ([`Kept::forget`]), and with the handle.
//!
//! **`BUNT_PLACED_ROWS`** (read once; on). With `0` the bytes of any other
//! texture are read back from the card, on the title's worker, behind
//! everything sent to the graphics queue. LNX-xsp 3a76dd5c found that worker
//! holding the title's lock for such tables meanwhile (title+0x582DD), 15 to
//! 80 ms at a time, with the other workers at the lock and the main thread
//! behind them: all 31 long waits for the scene graph in one drive. So the
//! rows of every loaded texture are kept and given with no read-back. `check`
//! keeps them too, reads back, gives what was read and counts where the two
//! differ. The rows of textures that have an image are held to
//! [`LIMIT`] bytes, those placed first let go first: a read of them is a
//! read-back again.
//!
//! The title's other readers want a level as a plain image
//! ([`super::level_image`]), and wait for the card the same way. Of those the
//! colour ramp's comes in play, with each new ramp, and reads textures of four
//! bytes a texel alone. `all` keeps small ones of that format ([`is_table`])
//! whole, for [`WHOLE_LIMIT`] bytes beside the rows', and a level is unpacked
//! from there as the hand-out unpacked it for the card. It is not the default
//! until a drive has shown what it is worth. The views' readers ask
//! once a session each and the wind's once for each of its entries, for
//! textures of any size and format: those are read back as before, and told
//! with their size and time ([`read_back`]).
//!
//! Peers keep the rows of every loaded texture (Clancy 9149bb68, whose
//! 13-texel wide texture was stopped so; LNX-xsp 3a76dd5c, which gives them
//! first; all GPL-3.0-or-later). This is Jaxe's own code.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::turns::Feature;

/// The most bytes kept of textures that have an image (a texture's rows are
/// at most four bytes for each texel of its width: 8 KiB at 2048).
const LIMIT: usize = 32 << 20;
/// The largest placement kept whole ([`is_table`]), and the most bytes of
/// those that have an image.
const WHOLE: usize = 256 << 10;
const WHOLE_LIMIT: usize = 16 << 20;
const LIMITS: [usize; 2] = [LIMIT, WHOLE_LIMIT];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Only the rows that nothing could rebuild are kept.
    Unmade,
    /// All are kept, and small tables whole, read back as before and compared.
    Check,
    /// All are kept, and given with no read-back.
    First,
    /// Small tables are kept whole besides, and their levels given.
    All,
}

impl Mode {
    /// Whether the rows kept are given with no read-back.
    pub(super) fn gives_rows(self) -> bool {
        matches!(self, Mode::First | Mode::All)
    }

    /// Whether small tables are kept whole, for the readers of levels.
    pub(super) fn keeps_tables(self) -> bool {
        matches!(self, Mode::Check | Mode::All)
    }
}

fn parse(asked: Option<&str>) -> Mode {
    match asked.map(str::trim) {
        Some(v) if v == "0" || v.eq_ignore_ascii_case("off") => Mode::Unmade,
        Some(v) if v.eq_ignore_ascii_case("check") => Mode::Check,
        Some(v) if v.eq_ignore_ascii_case("all") => Mode::All,
        _ => Mode::First,
    }
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = match parse(std::env::var("BUNT_PLACED_ROWS").ok().as_deref()) {
            Mode::All => Mode::All,
            _ if crate::turns::named(Feature::PlacedRows) => Mode::First,
            asked => asked,
        };
        tracing::info!(
            ?mode,
            "loaded textures' rows for the title's reader (BUNT_PLACED_ROWS)"
        );
        mode
    })
}

/// How a question for rows is answered. While `BUNT_TURNS=placed-rows` has it off they are read back though they
/// are kept.
pub(super) fn serving() -> Mode {
    let mode = mode();
    if crate::turns::on(Feature::PlacedRows, true) { mode } else { Mode::Unmade }
}

/// Whether a question for rows of a texture that has an image is answered from those kept.
#[cfg(test)]
pub(crate) fn served_now() -> bool {
    serving().gives_rows()
}

/// Whether a texture of description `desc` (`crate::resource::placed_desc_key`),
/// placed with `size` bytes, is kept whole: a small one of the format the
/// colour ramp reads (0x1C, eight bits a channel; the title's description of
/// it can be without a type or for sRGB).
fn is_table(desc: &[u32; 14], size: u64) -> bool {
    const TEXTURE_2D: u32 = 3;
    desc[0] == TEXTURE_2D && matches!(desc[8], 27..=29) && desc[9] == 1 && size <= WHOLE as u64
}

/// The bytes kept, by handle (a value never used twice: its generation),
/// under the handles' lock.
#[derive(Default)]
pub(super) struct Kept {
    rows: HashMap<u64, Rows>,
    /// Those of textures that have an image, the start of a placement each,
    /// then those of small ones whole.
    shelves: [Shelf; 2],
    placed: u64,
}

/// What shares one of [`LIMITS`].
#[derive(Default)]
struct Shelf {
    /// The handles by when they were placed, and the bytes of all.
    by_age: BTreeMap<u64, u64>,
    bytes: usize,
}

struct Rows {
    bytes: Arc<[u8]>,
    /// `bytes` are all of the placement, not only its start.
    whole: bool,
    /// Its shelf, and its place there; none: there is no image to rebuild
    /// `bytes` from, and they stay with the handle.
    on: Option<(usize, u64)>,
}

/// A placement's bytes as they are to be kept, copied with no lock held.
pub(super) struct Copied {
    bytes: Arc<[u8]>,
    whole: bool,
    shelf: usize,
}

/// What is kept of `placed`, the memory of a texture of description `desc`:
/// the first `len` bytes (all where it is shorter), or all of a small table
/// where `mode` wants those. `image`: the texture is on the card whole. Then
/// `mode` decides whether anything is kept; else the rows alone are, which
/// nothing could rebuild.
pub(super) fn copied(placed: &[u8], len: usize, desc: &[u32; 14], image: bool, mode: Mode) -> Option<Copied> {
    if image && mode == Mode::Unmade {
        return None;
    }
    let table = image && mode.keeps_tables() && is_table(desc, placed.len() as u64);
    let bytes = if table { placed } else { &placed[..len.min(placed.len())] };
    (!bytes.is_empty()).then(|| Copied {
        bytes: bytes.into(),
        whole: bytes.len() == placed.len(),
        shelf: usize::from(table),
    })
}

/// What [`Kept::get`] finds.
pub(super) struct Found {
    pub bytes: Arc<[u8]>,
    /// Nothing but these bytes can answer the reader.
    pub unmade: bool,
}

impl Kept {
    /// Keeps `copied`, of the memory `handle` was placed with. `image`: its
    /// texture is on the card whole, and the bytes can be rebuilt from there.
    pub(super) fn keep(&mut self, handle: u64, copied: Copied, image: bool) {
        self.forget(handle);
        let Copied { bytes, whole, shelf } = copied;
        let on = image.then(|| {
            self.placed += 1;
            let on = &mut self.shelves[shelf];
            on.by_age.insert(self.placed, handle);
            on.bytes += bytes.len();
            (shelf, self.placed)
        });
        self.rows.insert(handle, Rows { bytes, whole, on });
        while self.shelves[shelf].bytes > LIMITS[shelf]
            && let Some((_, &oldest)) = self.shelves[shelf].by_age.first_key_value()
        {
            self.forget(oldest);
            count([Count::LetGo, Count::WholeLetGo][shelf], 1);
        }
    }

    /// `handle` is released, or the title's lists may write its texture from
    /// here on.
    pub(super) fn forget(&mut self, handle: u64) {
        if let Some(rows) = self.rows.remove(&handle)
            && let Some((shelf, age)) = rows.on
        {
            self.shelves[shelf].by_age.remove(&age);
            self.shelves[shelf].bytes -= rows.bytes.len();
        }
    }

    /// The bytes kept for `handle`, if they answer a reader of `len` bytes:
    /// that many, or all the title placed. Never a part of what was asked
    /// for while the title's memory held more.
    pub(super) fn get(&self, handle: u64, len: usize) -> Option<Found> {
        let rows = self.rows.get(&handle)?;
        (rows.whole || rows.bytes.len() >= len).then(|| Found {
            bytes: rows.bytes.clone(),
            unmade: rows.on.is_none(),
        })
    }

    /// All the bytes `handle` was placed with, if they are kept and its
    /// texture is on the card whole.
    pub(super) fn placement(&self, handle: u64) -> Option<Arc<[u8]>> {
        let rows = self.rows.get(&handle)?;
        (rows.whole && rows.on.is_some()).then(|| rows.bytes.clone())
    }

    /// How many are kept, and the bytes of those that have an image: of rows,
    /// and of those kept whole.
    pub(super) fn held(&self) -> (usize, [usize; 2]) {
        (self.rows.len(), self.shelves.each_ref().map(|s| s.bytes))
    }
}

/// Who asks for a level's plain image ([`super::level_image`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Reader {
    /// The rebuild of a placement's start ([`super::memory_start`]).
    Rows = 0,
    /// One of the title's eight views for its processor.
    View,
    /// The colour ramp.
    Ramp,
    /// The wind's block caches.
    Wind,
}
const READERS: usize = Reader::Wind as usize + 1;
/// By [`Reader`]: levels read back from the card, the microseconds the
/// readers stood for them, and the longest.
static READ_BACK: [[AtomicU64; 3]; READERS] = [const { [const { AtomicU64::new(0) }; 3] }; READERS];

/// `reader` stood for `took` while a level (`what`: its number, size, format
/// and bytes) was read back from the card. The first ones are told one by one:
/// what they read is known from nowhere else.
pub(super) fn read_back(reader: Reader, took: Duration, what: std::fmt::Arguments) {
    const TOLD: u64 = 24;
    let us = took.as_micros() as u64;
    let [n, sum, longest] = &READ_BACK[reader as usize];
    sum.fetch_add(us, Relaxed);
    longest.fetch_max(us, Relaxed);
    if n.fetch_add(1, Relaxed) < TOLD {
        tracing::info!(
            ?reader,
            ms = %format!("{:.1}", us as f64 / 1e3),
            "a loaded texture's level was read back from the card: {what}"
        );
    }
}

/// Since the start, in every build ([`report`]).
#[derive(Clone, Copy)]
#[repr(usize)]
enum Count {
    /// Rows let go for [`LIMIT`].
    LetGo,
    /// Reads answered with no read-back; of them, those of a texture with no
    /// image, and those that found the card behind.
    Served,
    ServedUnmade,
    ServedBehind,
    /// How long the card took to pass what had been sent when they asked:
    /// what a read-back would have waited at least, to the submission.
    BehindUs,
    LongestBehindUs,
    /// Reads answered (or not) by a rebuild, and how long the reader stood.
    Rebuilt,
    RebuiltUs,
    LongestRebuiltUs,
    /// `check`: rebuilds and levels that are the bytes kept, and that differ.
    Same,
    Different,
    /// Levels unpacked from a placement kept whole, with no read-back, and
    /// placements let go for [`WHOLE_LIMIT`].
    Levels,
    WholeLetGo,
}
const COUNTS: usize = Count::WholeLetGo as usize + 1;
static COUNTED: [AtomicU64; COUNTS] = [const { AtomicU64::new(0) }; COUNTS];

fn count(what: Count, n: u64) {
    COUNTED[what as usize].fetch_add(n, Relaxed);
}

fn time(all: Count, longest: Count, took: Duration) {
    let us = took.as_micros() as u64;
    count(all, us);
    COUNTED[longest as usize].fetch_max(us, Relaxed);
}

/// Reads answered while the card was behind: the last submission started
/// then, and when.
static BEHIND: Mutex<Vec<(u64, Instant)>> = Mutex::new(Vec::new());
static WAITED: AtomicUsize = AtomicUsize::new(0);

/// A read was answered with no read-back. `sent`: the texture's upload had
/// gone to the card, so a rebuild would have asked the card for it.
pub(super) fn served(unmade: bool, sent: bool) {
    count(Count::Served, 1);
    if unmade {
        count(Count::ServedUnmade, 1);
    } else {
        ahead_of_the_card(sent);
    }
}

/// A level was unpacked from a placement kept whole. `sent`: as for [`served`].
pub(super) fn level_given(sent: bool) {
    count(Count::Levels, 1);
    ahead_of_the_card(sent);
}

fn ahead_of_the_card(sent: bool) {
    if sent {
        let started = crate::host::started();
        if started > crate::host::finished() {
            count(Count::ServedBehind, 1);
            behind(started);
        }
    }
}

fn behind(started: u64) {
    let mut behind = BEHIND.lock().unwrap_or_else(|e| e.into_inner());
    behind.push((started, Instant::now()));
    WAITED.store(behind.len(), Relaxed);
}

/// At each submission: the reads whose submission the card has now passed.
pub(super) fn settle() {
    if WAITED.load(Relaxed) != 0 {
        settle_at(crate::host::finished());
    }
}

fn settle_at(finished: u64) {
    let mut behind = BEHIND.lock().unwrap_or_else(|e| e.into_inner());
    behind.retain(|&(started, since)| {
        let passed = started <= finished;
        if passed {
            time(Count::BehindUs, Count::LongestBehindUs, since.elapsed());
        }
        !passed
    });
    WAITED.store(behind.len(), Relaxed);
}

/// Whether the card can be asked for the bytes of `handle`'s texture: always, but for a test's
/// texture that no device made.
#[inline]
pub(super) fn card_has(handle: u64) -> bool {
    #[cfg(test)]
    return !tests::no_device_made(handle);
    #[cfg(not(test))]
    {
        let _ = handle;
        true
    }
}

/// The reader's bytes were rebuilt, or could not be, in `took`.
pub(super) fn rebuilt(took: Duration) {
    #[cfg(test)]
    tests::REBUILDS.set(tests::REBUILDS.get() + 1);
    count(Count::Rebuilt, 1);
    time(Count::RebuiltUs, Count::LongestRebuiltUs, took);
}

/// `check`: what was kept, against what was rebuilt.
pub(super) fn compared(handle: u64, kept: &[u8], rebuilt: &[u8]) -> bool {
    let n = kept.len().min(rebuilt.len());
    let same = kept[..n] == rebuilt[..n];
    count(if same { Count::Same } else { Count::Different }, 1);
    if !same {
        let at = (0..n).find(|&i| kept[i] != rebuilt[i]);
        tracing::warn!(
            handle = format_args!("{handle:#x}"),
            bytes = n,
            first = at,
            "a loaded texture's rows read back differ from those the title placed"
        );
    }
    same
}

/// The counts, where any changed since the last line.
pub(super) fn report((kept, [bytes, whole_bytes]): (usize, [usize; 2])) {
    static LAST: Mutex<([u64; COUNTS], u64)> = Mutex::new(([0; COUNTS], 0));
    let now: [u64; COUNTS] = std::array::from_fn(|i| COUNTED[i].load(Relaxed));
    let read = READ_BACK.each_ref().map(|of| of.each_ref().map(|n| n.load(Relaxed)));
    let changed = (now, read.iter().map(|r| r[0]).sum());
    if std::mem::replace(&mut *LAST.lock().unwrap_or_else(|e| e.into_inner()), changed) == changed {
        return;
    }
    // Of the readers of levels, not of the rows: how many, and the time of all and the longest.
    let of = |reader: Reader| {
        let [n, us, longest] = read[reader as usize];
        format!("{n} {:.1} {:.1}", us as f64 / 1e3, longest as f64 / 1e3)
    };
    let n = |c: Count| now[c as usize];
    let ms = |c: Count| n(c) as f64 / 1e3;
    tracing::info!(
        mode = ?mode(),
        served = n(Count::Served),
        served_unmade = n(Count::ServedUnmade),
        card_behind = n(Count::ServedBehind),
        card_behind_ms = ms(Count::BehindUs),
        longest_behind_ms = ms(Count::LongestBehindUs),
        rebuilt = n(Count::Rebuilt),
        rebuilt_ms = ms(Count::RebuiltUs),
        longest_rebuilt_ms = ms(Count::LongestRebuiltUs),
        same = n(Count::Same),
        different = n(Count::Different),
        kept,
        kept_kb = bytes >> 10,
        let_go = n(Count::LetGo),
        levels = n(Count::Levels),
        whole_kb = whole_bytes >> 10,
        whole_let_go = n(Count::WholeLetGo),
        views_read = of(Reader::View).as_str(),
        ramps_read = of(Reader::Ramp).as_str(),
        winds_read = of(Reader::Wind).as_str(),
        "loaded textures' rows, since the start"
    );
}

#[cfg(test)]
mod tests;
