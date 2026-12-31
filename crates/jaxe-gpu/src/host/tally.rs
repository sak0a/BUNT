//! What the graphics and the compute queue of the host are told in a frame: `ExecuteCommandLists` calls, their lists,
//! waits and signals, whoever sends them, and what the title's submissions were made of. With a feature by turns
//! (`JAXE_TURNS=join-parts` or `async-passes`) each state has its own count, so one lap says how both go.
//!
//! Not in it: the copy queue and the queues the picture's own work has (`screen_light`, frame generation, the video).

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::joins::{Apart, REASONS};
use crate::queues::{COMPUTE, GRAPHICS};
use crate::turns::Feature;

const CALLS: usize = 0;
const LISTS: usize = 1;
const WAITS: usize = 2;
const SIGNALS: usize = 3;

/// What a submission of the title's is cut into: its lists up to the first wait, or the first group of them; a further
/// group of those, sent once prepared ([`super::sendprep`]); what stands behind a wait.
const FIRST: usize = 0;
const GROUPS: usize = 1;
const PARTS: usize = 2;

/// What made a call one of its own.
#[derive(Clone, Copy)]
pub(crate) enum Call {
    /// A submission, or what is left of one behind the calls below.
    Whole,
    /// A list of it ended at a value another queue has waited for.
    Write,
    /// Its uploads, or a part joined to the one ahead.
    Uploads,
    /// Work of the layer's sent by itself, and the relay's fetch.
    Layer,
    Fetch,
}

struct State {
    queues: [[AtomicU64; 4]; 2],
    calls: [[AtomicU64; 5]; 2],
    /// The copy queue's waits for each, for a buffer both write.
    copies: [AtomicU64; 2],
    cut: [[AtomicU64; 3]; 2],
    /// Parts looked at behind another, those joined, and why others were not.
    looked: AtomicU64,
    joined: AtomicU64,
    apart: [AtomicU64; REASONS.len()],
    /// The compute queue's waits for the graphics queue, and those of them for a joined flight.
    compute: [AtomicU64; 2],
    /// Waits of the CPU for flights to land, and their microseconds.
    settles: [AtomicU64; 2],
    frames: AtomicU64,
}

impl State {
    const fn new() -> Self {
        Self {
            queues: [const { [const { AtomicU64::new(0) }; 4] }; 2],
            calls: [const { [const { AtomicU64::new(0) }; 5] }; 2],
            copies: [const { AtomicU64::new(0) }; 2],
            cut: [const { [const { AtomicU64::new(0) }; 3] }; 2],
            looked: AtomicU64::new(0),
            joined: AtomicU64::new(0),
            apart: [const { AtomicU64::new(0) }; REASONS.len()],
            compute: [const { AtomicU64::new(0) }; 2],
            settles: [const { AtomicU64::new(0) }; 2],
            frames: AtomicU64::new(0),
        }
    }
}

/// While parts stay apart, and while they are joined. Or while the title has its own passes on its compute queues, and
/// while it has those asked for: a frame or two of the turn before are in each.
static STATES: [State; 2] = [const { State::new() }; 2];

fn passes_by_turns() -> bool {
    crate::turns::named(Feature::AsyncPasses)
}

fn state() -> &'static State {
    let second = if passes_by_turns() {
        crate::turns::state(Feature::AsyncPasses, false)
    } else {
        crate::queue::join::state()
    };
    &STATES[usize::from(second)]
}

fn told(queue: usize, what: usize, n: usize) {
    state().queues[queue][what].fetch_add(n as u64, Relaxed);
}

/// Host queue `queue` was given `lists` lists in one call, which is one of its own for `call`.
pub(crate) fn execute(queue: usize, lists: usize, call: Call) {
    told(queue, CALLS, 1);
    state().calls[queue][call as usize].fetch_add(1, Relaxed);
    told(queue, LISTS, lists);
    crate::frame_trace::tail::sent(queue, lists);
}

pub(super) fn wait(queue: usize) {
    told(queue, WAITS, 1);
    crate::frame_trace::tail::waits(queue);
}

/// The copy queue was told to wait for host queue `queue`.
pub(super) fn copies_wait(queue: usize) {
    state().copies[queue].fetch_add(1, Relaxed);
}

pub(super) fn signal(queue: usize) {
    told(queue, SIGNALS, 1);
}

/// A submission of the title's to host queue `queue` is cut into `head` groups of lists ahead of its first wait and
/// `parts` behind waits.
pub(crate) fn cut(queue: usize, head: usize, parts: usize) {
    let cut = &state().cut[queue];
    cut[FIRST].fetch_add(head.min(1) as u64, Relaxed);
    cut[GROUPS].fetch_add(head.saturating_sub(1) as u64, Relaxed);
    cut[PARTS].fetch_add(parts as u64, Relaxed);
}

/// And into `groups` more, which came later.
pub(crate) fn cut_further(queue: usize, groups: usize) {
    state().cut[queue][GROUPS].fetch_add(groups as u64, Relaxed);
}

/// A part that stood behind another was looked at.
pub(crate) fn looked(joined: Result<(), Apart>) {
    let s = state();
    s.looked.fetch_add(1, Relaxed);
    match joined {
        Ok(()) => &s.joined,
        Err(why) => &s.apart[why as usize],
    }
    .fetch_add(1, Relaxed);
}

/// The compute queue was told to wait for the graphics queue, for a flight that is `joined` or not.
pub(super) fn compute_waits(joined: bool) {
    let [all, for_joined] = &state().compute;
    all.fetch_add(1, Relaxed);
    for_joined.fetch_add(u64::from(joined), Relaxed);
}

/// The CPU waited `us` for flights to land.
pub(super) fn settled(us: u64) {
    let [n, sum] = &state().settles;
    n.fetch_add(1, Relaxed);
    sum.fetch_add(us, Relaxed);
}

/// Lists the compute queue was given so far, by state.
#[cfg(test)]
pub(crate) fn compute_lists_told() -> [u64; 2] {
    STATES.each_ref().map(|s| s.queues[COMPUTE][LISTS].load(Relaxed))
}

/// [`compute_waits`] so far, while parts are joined.
#[cfg(test)]
pub(crate) fn compute_waits_told() -> [u64; 2] {
    STATES[1].compute.each_ref().map(|c| c.load(Relaxed))
}

/// [`super::refreshes_lost`] since the last frame line.
static LOST: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

pub(super) fn lost(counts: [u64; 2]) {
    for (sum, n) in LOST.iter().zip(counts) {
        if n != 0 {
            sum.fetch_add(n, Relaxed);
        }
    }
}

#[cfg(test)]
pub(crate) fn lost_so_far() -> [u64; 2] {
    LOST.each_ref().map(|c| c.load(Relaxed))
}

/// Frames since [`cuts_line`] spoke last.
static CUT_FRAMES: AtomicU64 = AtomicU64::new(0);

/// A frame ended.
pub(crate) fn frame() {
    state().frames.fetch_add(1, Relaxed);
    CUT_FRAMES.fetch_add(1, Relaxed);
}

/// Where the title's lists ended at values they write ([`crate::queue::cuts`]), since this was asked last.
fn cuts_line() -> Option<String> {
    if !crate::queue::cuts::watched() {
        return None;
    }
    let frames = CUT_FRAMES.swap(0, Relaxed);
    let [ended, went_on, waits, gained] = crate::queue::cuts::taken().map(|n| n as f64 / frames.max(1) as f64);
    Some(format!(
        "the title's writes of values the other queue has waited for (JAXE_CUT_USED_WRITES), a frame over {frames} \
         frames: a list ended at {ended:.1} and went on at {went_on:.1}; of {waits:.1} waits for a write in the air \
         an end there was of use to {gained:.1}, or would have been"
    ))
}

/// Beside the frame line, for whoever asked about the parts or the card's times.
pub(super) fn line() {
    let [refreshes, writes] = LOST.each_ref().map(|c| c.swap(0, Relaxed));
    if writes != 0 {
        tracing::info!(
            refreshes,
            writes,
            "shader writes declared with no refresh ahead of them, and refreshes behind them in the same submission \
             that leave those bytes alone: what the title wrote there may be a submission late (since the last frame line)"
        );
    }
    if let Some(line) = cuts_line() {
        tracing::info!("{line}");
    }
    let passes = passes_by_turns();
    if !passes && !crate::queue::join::asked() && !crate::cardzones::times() {
        return;
    }
    let names = if passes {
        ["the title's own passes beside the drawing", "the passes of JAXE_ASYNC_PASSES beside the drawing"]
    } else {
        ["parts apart (JAXE_JOIN_PARTS)", "parts joined (JAXE_JOIN_PARTS)"]
    };
    for (s, name) in STATES.iter().zip(names) {
        let frames = s.frames.swap(0, Relaxed);
        let take = |c: &AtomicU64| c.swap(0, Relaxed) as f64 / frames.max(1) as f64;
        let [graphics, compute] = [GRAPHICS, COMPUTE].map(|q| {
            let [calls, lists, waits, signals] = s.queues[q].each_ref().map(take);
            let [first, groups, parts] = s.cut[q].each_ref().map(take);
            let [whole, write, uploads, layer, fetch] = s.calls[q].each_ref().map(take);
            let copies = take(&s.copies[q]);
            format!(
                "{calls:.1} ExecuteCommandLists with {lists:.1} lists, {waits:.1} waits, {signals:.1} signals (of the \
                 title's {first:.1} first parts, {groups:.1} further groups of them, {parts:.1} parts behind waits; the \
                 calls are {whole:.1} submissions or their last, {write:.1} up to a value another queue has waited for, \
                 {uploads:.1} uploads of one, {layer:.1} of the layer's alone, {fetch:.1} fetches; the copy queue was put \
                 behind it {copies:.1} times)"
            )
        });
        let (looked, joined) = (take(&s.looked), take(&s.joined));
        let [behind, behind_joined] = s.compute.each_ref().map(take);
        let [settles, settled_us] = s.settles.each_ref().map(take);
        let apart: Vec<String> = s
            .apart
            .iter()
            .map(take)
            .zip(REASONS)
            .filter(|(n, _)| *n > 0.0)
            .map(|(n, why)| format!("{n:.1} {why}"))
            .collect();
        if frames == 0 {
            continue;
        }
        tracing::info!(
            "host queues with {name}, a frame over {frames} frames: graphics {graphics}; \
             compute {compute}, {behind:.1} of its waits for graphics and {behind_joined:.1} of those for a joined \
             submission; {settles:.1} settles of {:.2} ms in all; {looked:.1} parts behind another looked at, {joined:.1} sent with it, the others: {}",
            settled_us / 1e3,
            if apart.is_empty() { "none".into() } else { apart.join(", ") },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cardzones::{WAIT_COPY, WAIT_PAGING, WAIT_TEXTURES, behind, layer, layer_close, layers_sent, sending, sent_at};
    use crate::host::{Host, HostList, stand_in, test_card};
    use windows::core::Interface;

    /// The count of ends is over the frames since it was told last, with the card's times and without.
    #[test]
    fn the_ends_are_told_by_the_frames_since_they_were_told_last() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0"), ("JAXE_CUT_USED_WRITES", "1")]) {
            return;
        }
        for frames in [4, 2] {
            (0..frames).for_each(|_| frame());
            (0..2 * frames).for_each(|_| assert!(crate::queue::cuts::ends(0x10_0000, 8)));
            let line = cuts_line().unwrap();
            assert!(line.contains(&format!("a frame over {frames} frames: a list ended at 2.0 and")), "{line}");
        }
    }

    #[test]
    fn nothing_is_told_of_the_ends_unless_asked() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "0")]) {
            return;
        }
        frame();
        assert_eq!(cuts_line(), None);
    }

    fn ahead(host: &Host) -> HostList {
        let list = host.new_list().unwrap();
        layer(&list.list, true, "layer: a test's");
        layer_close(&list.list);
        list
    }

    /// A list of the layer's that waits for the call of its submission's lists has ahead of it what the queue was
    /// told up to that call; one that goes by itself what it was told up to then.
    #[test]
    fn a_list_sent_ahead_stands_behind_the_waits_told_before_its_call() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "1")]) {
            return;
        }
        let host = stand_in::install();
        let _gathered = ahead(host);
        behind(GRAPHICS, WAIT_COPY);
        sending(host, GRAPHICS);
        let flight = crate::cardzones::sent_as(sent_at());
        let layers = layers_sent(0, GRAPHICS);
        assert_eq!(layers.iter().map(|l| l.sent()).collect::<Vec<_>>(), [flight]);
        assert_eq!(flight.1, WAIT_COPY);

        let alone = ahead(host);
        crate::host::stream_copy::behind_textures();
        host.layer_execute(&[Some(alone.list.cast().unwrap())]);
        let _gathered = ahead(host);
        sending(host, GRAPHICS);
        let next = crate::cardzones::sent_as(sent_at());
        let sent: Vec<_> = layers_sent(0, GRAPHICS).iter().map(|l| l.sent()).collect();
        assert_eq!((sent[0].1, sent[1]), (WAIT_TEXTURES, next));
        assert!(sent[0].0 > flight.0 && next.0 > sent[0].0 && next.1 == 0);
    }

    /// A call that waits for the memory of a texture says so, once for each queue.
    #[test]
    fn a_call_behind_a_textures_memory_says_so_once() {
        if test_card::apart_with(&[("JAXE_CARD_TIMES", "1")]) {
            return;
        }
        let host = stand_in::install();
        let texture = stand_in::picture(windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM, 4, 4);
        crate::paging::pend(texture, stand_in::slow_fence(), 1);
        for stood_behind in [WAIT_PAGING, 0] {
            let list = ahead(host);
            host.layer_execute(&[Some(list.list.cast().unwrap())]);
            assert_eq!(layers_sent(0, GRAPHICS)[0].sent().1, stood_behind);
        }
        assert_eq!(state().queues[GRAPHICS][WAITS].load(Relaxed), 1);
    }
}
