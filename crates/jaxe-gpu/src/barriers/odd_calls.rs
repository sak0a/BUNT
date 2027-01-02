//! Calls of the title's whose entries of one texture were not taken in their order until 2027.01.02.1. Whether the title
//! makes any is not known. With `JAXE_LIGHTING_MONITOR=1`, which the lighting test sets and nobody's play, they are
//! counted, and the first of each kind are written down whole.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{Read, Texture, follows, ranges_overlap};

const KINDS: [&str; 2] = [
    "an entry repeats or goes on from one that another changed in between (it was left out)",
    "a texture is stated in a layout that a later entry of a part changes (the part was taken for unchanged)",
];
/// Since the last line: entries of each kind, pairs of entries one of which goes on from the other and that go to the card as two, and calls read.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Calls of each kind that are written down.
const SAID: u64 = 12;

fn entry(t: &Texture) -> String {
    let [mip, mips, slice, slices, ..] = t.sub;
    let part = if mips == 0 { format!("{mip:#x}") } else { format!("mips {mip}+{mips} slices {slice}+{slices}") };
    format!("{part}: layout {}>{} sync {:#x}>{:#x}", t.layout[0], t.layout[1], t.sync[0], t.sync[1])
}

/// How many statements of `read` name a texture in a layout that another entry changes a part of.
pub(super) fn stated_ahead(read: &Read) -> usize {
    let changes = |&(at, sub, layout, _): &(usize, [u32; 6], u32, bool)| {
        read.says.iter().any(|s| s.0 == at && s.2 != layout && ranges_overlap(s.1, sub))
    };
    read.noop_says.iter().filter(|s| changes(s)).count()
}

/// `read` is a call of the title's as it goes to the card.
pub(super) fn look(read: &Read) {
    if !follows::on() {
        return;
    }
    COUNTS[2].fetch_add(u64::from(read.apart), Relaxed);
    COUNTS[3].fetch_add(1, Relaxed);
    for (kind, n) in [read.over_another as usize, stated_ahead(read)].into_iter().enumerate() {
        if n == 0 {
            continue;
        }
        static TIMES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        COUNTS[kind].fetch_add(n as u64, Relaxed);
        if TIMES[kind].fetch_add(1, Relaxed) < SAID {
            let entries: Vec<_> = read.textures.iter().zip(&read.says).map(|(t, s)| format!("texture {} {}", s.0, entry(t))).collect();
            let stated: Vec<_> = read.noop_says.iter().map(|s| format!("texture {} {:x?} stays {}", s.0, &s.1[..4], s.2)).collect();
            let shapes: Vec<_> = read.copies.iter().map(|c| c.shape()).collect();
            tracing::info!(?shapes, ?entries, ?stated, "barriers: {}", KINDS[kind]);
        }
    }
}

/// Once a second.
pub(crate) fn second() {
    let [over, stated, apart, calls] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if calls != 0 {
        tracing::info!(
            calls,
            over,
            stated,
            apart,
            "barriers: texture entries of the title's that were not taken in their order before, and pairs that go as two, since the last line"
        );
    }
}
