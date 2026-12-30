//! What the making of texture objects' host copies costs the threads that ask
//! for them, counted in every build ([`report`]).
//!
//! A texture object gets its host copy at its first use (`super::Hosted`), on
//! the thread that uses it: one that records a list or writes a view, as a
//! rule. That making is a call into the graphics kernel. Two layers of the same
//! family found single ones of 5 to 59 ms in play (Tequila d87e27e3 and
//! 86202cf7 with a GeForce card, Clancy 3d93c85), each the longest frame of its
//! seconds. No such figure was taken on a Radeon card. The line says what there
//! is to win on the machine it is read on, with `JAXE_TEXTURE_SLAB` off too.
//!
//! A making is timed around the host's calls alone: not its fill from the
//! title's memory, nor a wait for the texture's own lock while another thread
//! makes it.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

/// What asked for a texture to be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum By {
    /// Its first use, by a list being recorded or a view being written.
    Use,
    /// The end of a write of the title's, for slots that waited for the
    /// texture. Under the lock of the table of textures unless
    /// `JAXE_TEXTURE_SLAB` is on.
    Statement,
    /// A submission, for a copy an earlier one's drain left to it. Under the
    /// same lock as [`By::Statement`].
    Submission,
    /// A texture the title placed in its memory (`crate::texheap`): not a
    /// texture object, but made on the title's streaming threads in the same
    /// frames.
    Placed,
}
const BYS: usize = By::Placed as usize + 1;

/// A making is counted as long from each of these on.
const LONG: [Duration; 3] = [
    Duration::from_millis(1),
    Duration::from_millis(4),
    Duration::from_millis(16),
];

/// What was made, by what a heap that is there could take of it
/// (`crate::texslab`): a texture nothing on the card writes, by its bytes, or
/// one that it does.
const KINDS: [&str; 5] = ["to_1_mib", "to_4_mib", "to_8_mib", "larger", "card_written"];

fn kind(bytes: u64, card_writes: bool) -> usize {
    match bytes {
        _ if card_writes => 4,
        0..=0x10_0000 => 0,
        0x10_0001..=0x40_0000 => 1,
        0x40_0001..=0x80_0000 => 2,
        _ => 3,
    }
}

/// Makings of one sort: how many, their bytes and time, those of [`LONG`], and
/// the longest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    made: u64,
    bytes: u64,
    us: u64,
    long: [u64; LONG.len()],
    longest_us: u64,
}

impl Tally {
    fn add(&mut self, bytes: u64, took: Duration) {
        let us = took.as_micros() as u64;
        self.made += 1;
        self.bytes += bytes;
        self.us += us;
        for (n, from) in self.long.iter_mut().zip(LONG) {
            *n += u64::from(took >= from);
        }
        self.longest_us = self.longest_us.max(us);
    }
}

impl std::fmt::Display for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [over_1, over_4, over_16] = self.long;
        write!(
            f,
            "{} made, {:.1} MB, {:.1} ms, {over_1} of 1 ms or more, {over_4} of 4, {over_16} of 16, longest {:.2} ms",
            self.made,
            self.bytes as f64 / 1e6,
            self.us as f64 / 1e3,
            self.longest_us as f64 / 1e3,
        )
    }
}

/// The makings of a stretch of the run.
#[derive(Clone, Debug, Default)]
struct Stretch {
    by: [Tally; BYS],
    /// Texture objects alone.
    kinds: [Tally; KINDS.len()],
    /// The texture object that took the longest: what asked for it, and its
    /// shape.
    longest: Option<(Duration, By, Shape)>,
    /// Waits for the lock of the table of textures: how many, their time and
    /// the longest.
    stood: [u64; 3],
}

/// Width, height, depth or slices, levels, format, flags; then bytes.
pub(super) type Shape = ([u64; 6], u64);

impl Stretch {
    fn made(&mut self, by: By, shape: Shape, card_writes: bool, took: Duration) {
        let bytes = shape.1;
        self.by[by as usize].add(bytes, took);
        if by == By::Placed {
            return;
        }
        self.kinds[kind(bytes, card_writes)].add(bytes, took);
        if self.longest.as_ref().is_none_or(|(most, ..)| took > *most) {
            self.longest = Some((took, by, shape));
        }
    }

    fn any(&self) -> bool {
        self.by.iter().any(|t| t.made != 0)
    }
}

/// Since the last line, and since the start.
static COUNTED: Mutex<Option<[Stretch; 2]>> = Mutex::new(None);

fn counted<R>(with: impl FnOnce(&mut [Stretch; 2]) -> R) -> R {
    with(
        COUNTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_default(),
    )
}

/// A texture of `shape`, which the card writes or does not, was made in `took`
/// for `by`.
pub(super) fn made(by: By, shape: Shape, card_writes: bool, took: Duration) {
    crate::freeze::worked(crate::freeze::Work::HostMemory, took);
    crate::frame_trace::tail::add(crate::frame_trace::tail::What::Made, 1);
    crate::frame_trace::tail::add(crate::frame_trace::tail::What::MakingUs, took.as_micros() as u64);
    counted(|stretches| {
        for s in stretches {
            s.made(by, shape, card_writes, took);
        }
    });
}

/// A thread stood `took` at the lock of the table of textures.
pub(super) fn stood(took: Duration) {
    let us = took.as_micros() as u64;
    counted(|stretches| {
        for s in stretches {
            s.stood[0] += 1;
            s.stood[1] += us;
            s.stood[2] = s.stood[2].max(us);
        }
    });
}

/// The least time between two lines, ms: a stretch short enough to tell a
/// drive from the load before it.
const EVERY: u64 = 10_000;

/// The line, where any was made since the last one and it is due; at the
/// session's end (`last`) in any case.
pub(super) fn report(last: bool) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    let since = now - SAID.load(Relaxed);
    if since < EVERY && !last {
        return;
    }
    let [stretch, all] = counted(|s| {
        if !s[0].any() && !last {
            return None;
        }
        let stretch = std::mem::take(&mut s[0]);
        Some([stretch, s[1].clone()])
    })
    .unwrap_or_default();
    if !all.any() {
        return;
    }
    SAID.store(now, Relaxed);
    let longest = stretch
        .longest
        .as_ref()
        .map_or_else(String::new, |(took, by, (d, bytes))| {
            let [width, height, layers, levels, format, flags] = *d;
            format!(
                "{:.2} ms at {by:?}: {width}x{height}x{layers} levels {levels} format {format} flags {flags:#x}, {} KiB",
                took.as_secs_f64() * 1e3,
                bytes >> 10
            )
        });
    let kinds = |s: &Stretch| {
        KINDS
            .iter()
            .zip(&s.kinds)
            .filter(|(_, t)| t.made != 0)
            .map(|(name, t)| format!("{name}: {t}"))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let [stood, stood_us, longest_stood_us] = stretch.stood;
    let of = |s: &Stretch, by: By| s.by[by as usize].to_string();
    tracing::info!(
        seconds = since / 1000,
        at_first_use = of(&stretch, By::Use),
        at_a_writes_end = of(&stretch, By::Statement),
        at_a_submission = of(&stretch, By::Submission),
        kinds = kinds(&stretch),
        longest,
        table_waits = stood,
        table_waits_ms = stood_us as f64 / 1e3,
        longest_table_wait_ms = longest_stood_us as f64 / 1e3,
        placed_by_the_title = of(&stretch, By::Placed),
        slab = crate::texslab::summary(),
        start_at_first_use = of(&all, By::Use),
        start_at_a_writes_end = of(&all, By::Statement),
        start_at_a_submission = of(&all, By::Submission),
        start_kinds = kinds(&all),
        start_longest_table_wait_ms = all.stood[2] as f64 / 1e3,
        start_placed_by_the_title = of(&all, By::Placed),
        "texture objects made on the threads that asked"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const TABLE: Shape = ([256, 1, 1, 1, 2, 0], 64 << 10);
    const PICTURE: Shape = ([2048, 2048, 1, 12, 98, 0], 5_592_064);
    const TARGET: Shape = ([1920, 1080, 1, 1, 26, 1], 8_847_360);

    fn ms(ms: f64) -> Duration {
        Duration::from_secs_f64(ms / 1e3)
    }

    #[test]
    fn a_making_counts_as_long_from_each_limit_on() {
        let mut t = Tally::default();
        for took in [0.2, 0.999, 1.0, 3.9, 4.0, 15.0, 16.0, 59.0] {
            t.add(1 << 20, ms(took));
        }
        assert_eq!((t.made, t.bytes), (8, 8 << 20));
        assert_eq!(t.long, [6, 4, 2]);
        assert_eq!(t.longest_us, 59_000);
        assert_eq!(
            t.us,
            200 + 999 + 1000 + 3900 + 4000 + 15_000 + 16_000 + 59_000
        );
    }

    #[test]
    fn the_longest_is_named_with_its_shape_and_what_asked_for_it() {
        let mut s = Stretch::default();
        s.made(By::Use, TABLE, false, ms(0.1));
        s.made(By::Statement, PICTURE, false, ms(38.0));
        s.made(By::Use, TARGET, true, ms(9.0));
        // The title's own placements are no texture objects: counted apart.
        s.made(By::Placed, PICTURE, false, ms(50.0));
        assert_eq!(s.longest, Some((ms(38.0), By::Statement, PICTURE)));
        assert_eq!(s.by.map(|t| t.made), [2, 1, 0, 1]);
        assert_eq!(s.kinds.map(|t| t.made), [1, 0, 1, 0, 1]);
        assert_eq!(s.kinds[2].long, [1, 1, 1]);
        assert_eq!(s.kinds[4].longest_us, 9_000);
    }

    #[test]
    fn kinds_go_by_bytes_but_for_what_the_card_writes() {
        let of = |bytes| KINDS[kind(bytes, false)];
        assert_eq!(of(64 << 10), "to_1_mib");
        assert_eq!(of(1 << 20), "to_1_mib");
        assert_eq!(of((1 << 20) + 1), "to_4_mib");
        assert_eq!(of(4 << 20), "to_4_mib");
        assert_eq!(of((4 << 20) + 1), "to_8_mib");
        assert_eq!(of(8 << 20), "to_8_mib");
        assert_eq!(of((8 << 20) + 1), "larger");
        assert_eq!(KINDS[kind(64 << 10, true)], "card_written");
    }
}
