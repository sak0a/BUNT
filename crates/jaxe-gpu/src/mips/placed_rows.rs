//! The first bytes of a loaded texture as the title placed them, for the one
//! title function that reads a texture's memory itself, with no layout
//! object (`tex_rows_u32_read_from_memory_q`, replaced in `apps/jaxe`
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
//! **`JAXE_PLACED_ROWS`** (read once; off). For any other texture the bytes
//! are read back from the card, on the title's worker, behind everything
//! sent to the graphics queue. LNX-xsp 3a76dd5c found that worker holding
//! the title's lock for such tables meanwhile (title+0x582DD), 15 to 80 ms
//! at a time, with the other workers at the lock and the main thread behind
//! them: all 31 long waits for the scene graph in one drive. `1` keeps the
//! rows of every loaded texture and gives them with no read-back. `check`
//! keeps them too, reads back as before, gives what was read and counts
//! where the two differ. The rows of textures that have an image are held to
//! [`LIMIT`] bytes, those placed first let go first: a read of them is a
//! read-back again.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Only the rows that nothing could rebuild are kept.
    Unmade,
    /// All are kept, read back as before and compared.
    Check,
    /// All are kept, and given with no read-back.
    First,
}

fn parse(asked: Option<&str>) -> Mode {
    match asked.map(str::trim) {
        Some(v) if v == "1" || v.eq_ignore_ascii_case("on") => Mode::First,
        Some(v) if v.eq_ignore_ascii_case("check") => Mode::Check,
        _ => Mode::Unmade,
    }
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = if crate::turns::named(Feature::PlacedRows) {
            Mode::First
        } else {
            parse(std::env::var("JAXE_PLACED_ROWS").ok().as_deref())
        };
        tracing::info!(
            ?mode,
            "loaded textures' rows for the title's reader (JAXE_PLACED_ROWS)"
        );
        mode
    })
}

/// How a question for rows is answered. While `JAXE_TURNS=placed-rows` has it off they are read back though they
/// are kept.
pub(super) fn serving() -> Mode {
    let mode = mode();
    if crate::turns::on(Feature::PlacedRows, true) { mode } else { Mode::Unmade }
}

/// Whether a question for rows of a texture that has an image is answered from those kept.
#[cfg(test)]
pub(crate) fn served_now() -> bool {
    serving() == Mode::First
}

/// The rows kept, by handle (a value never used twice: its generation), under
/// the handles' lock.
#[derive(Default)]
pub(super) struct Kept {
    rows: HashMap<u64, Rows>,
    /// The handles whose texture has an image, by when they were placed, and
    /// the bytes of their rows.
    by_age: BTreeMap<u64, u64>,
    bytes: usize,
    placed: u64,
}

struct Rows {
    bytes: Arc<[u8]>,
    /// `bytes` are all of the placement, not only its start.
    whole: bool,
    /// Its place in [`Kept::by_age`]; none: there is no image to rebuild
    /// `bytes` from, and they stay with the handle.
    age: Option<u64>,
}

/// What [`Kept::get`] finds.
pub(super) struct Found {
    pub bytes: Arc<[u8]>,
    /// Nothing but these bytes can answer the reader.
    pub unmade: bool,
}

impl Kept {
    /// Keeps the first `len` bytes of `placed`, the memory `handle` was
    /// placed with (all of it where it is shorter). `image`: its texture is
    /// on the card whole, and the bytes can be rebuilt from there.
    pub(super) fn keep(&mut self, handle: u64, placed: &[u8], len: usize, image: bool) {
        let bytes = &placed[..len.min(placed.len())];
        if bytes.is_empty() {
            return;
        }
        self.forget(handle);
        let age = image.then(|| {
            self.placed += 1;
            self.by_age.insert(self.placed, handle);
            self.bytes += bytes.len();
            self.placed
        });
        self.rows.insert(
            handle,
            Rows {
                bytes: bytes.into(),
                whole: bytes.len() == placed.len(),
                age,
            },
        );
        while self.bytes > LIMIT
            && let Some((_, oldest)) = self.by_age.first_key_value()
        {
            let oldest = *oldest;
            self.forget(oldest);
            count(Count::LetGo, 1);
        }
    }

    /// `handle` is released, or the title's lists may write its texture from
    /// here on.
    pub(super) fn forget(&mut self, handle: u64) {
        if let Some(rows) = self.rows.remove(&handle)
            && let Some(age) = rows.age
        {
            self.by_age.remove(&age);
            self.bytes -= rows.bytes.len();
        }
    }

    /// The bytes kept for `handle`, if they answer a reader of `len` bytes:
    /// that many, or all the title placed. Never a part of what was asked
    /// for while the title's memory held more.
    pub(super) fn get(&self, handle: u64, len: usize) -> Option<Found> {
        let rows = self.rows.get(&handle)?;
        (rows.whole || rows.bytes.len() >= len).then(|| Found {
            bytes: rows.bytes.clone(),
            unmade: rows.age.is_none(),
        })
    }

    /// How many are kept, and the bytes of those that have an image.
    pub(super) fn held(&self) -> (usize, usize) {
        (self.rows.len(), self.bytes)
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
    /// `check`: rebuilds that are the bytes kept, and that differ.
    Same,
    Different,
}
const COUNTS: usize = Count::Different as usize + 1;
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
    } else if sent {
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
pub(super) fn report((kept, bytes): (usize, usize)) {
    static LAST: Mutex<[u64; COUNTS]> = Mutex::new([0; COUNTS]);
    let now: [u64; COUNTS] = std::array::from_fn(|i| COUNTED[i].load(Relaxed));
    if std::mem::replace(&mut *LAST.lock().unwrap_or_else(|e| e.into_inner()), now) == now {
        return;
    }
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
        "loaded textures' rows, since the start"
    );
}

#[cfg(test)]
mod tests;
