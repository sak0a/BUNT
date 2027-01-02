//! No draw of distant windows asks for more windows than there can be (`JAXE_WINDOW_GUARD`, on,
//! for every card).
//!
//! The lit windows of buildings far away are drawn by a few indirect draws. The title's processor
//! makes their records with no window in them, and each frame `CS_DistanceWindowEmissivesCulling`,
//! on the compute queue, lists the windows in view and adds their number. (That the records come
//! from the processor is Bedrock's reading, GPL-3.0-or-later.) Nothing checked what stood there
//! when the draw came. An RX 9070 XT was lost in these draws within a second of a load being
//! confirmed, with no other work open before them: to the card a foreign number is windows without
//! end, and Windows resets it.
//!
//! So ahead of each such draw, in its own list, one group of ours copies its record into the
//! list's scratch (`HostList::indirect_slot`) and the draw reads the copy. A record past the limits
//! is copied as a draw of nothing. Any other is copied as it is, so the picture is the same, also
//! where the record is one of a frame ago.
//!
//! **The limits** are [`MOST`] vertices in all, as those are what takes time, and of an indexed draw
//! no index behind the end of its buffer. The culling's lists would give a closer one, for they
//! hold so many windows and no more. But not every view of it is seen each time, and what an
//! element of them is has not been read. Nor is there a limit to where a draw begins: that takes no
//! time, and a title may keep a number of its own there. The end of a run says how many bytes the
//! lists have, the largest draw and the highest beginnings, to find closer ones by.
//!
//! **Which draws:** those of the two vertex programs. And any whose record lies in a small buffer
//! the culling writes ([`RECORDS`]), whatever its programs, with a limit no draw comes near
//! ([`OF_ANY`]), as another may have that memory in a later frame.
//!
//! **Without their culling they are not drawn** ([`leaves_out`]). A true number over foreign places
//! is as bad as a foreign number: a hundred thousand windows over the whole picture are seconds of
//! work for the card, and the record shows nothing of it. Where the list of windows, the table of
//! their places or the record may no longer be theirs, the title has stopped the culling. It runs in
//! every frame of play. And without it each record has no window in it, as the processor made it. So
//! a draw by the two vertex programs is left out while no culling was recorded in its frame or the
//! two before. (Lists are recorded side by side, so the culling of a frame can come behind its
//! draws: the first frame with a culling again may still be without windows.) Where no culling was
//! ever seen, as with programs of another version of the title, nothing is left out.
//!
//! What neither sees: a foreign record with small numbers, or foreign places, while the culling
//! runs. `JAXE_WINDOW_GUARD=records` has the look alone.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;

use crate::host::{HostList, host};
use crate::indirect::{Clamp, make_from, ordered_clamp};
use crate::pipeline::Windows;
use crate::pipeline::host::HostPipeline;

/// The kinds of calls up to this are draws: 0, and 1 with indices.
const INDEXED: u32 = 1;

/// The most vertices or indices of such a draw, all its instances together.
const MOST: u32 = 1 << 22;
/// Of one known by its record's place alone: the clamp's limit for any draw (`crate::indirect`).
const OF_ANY: u32 = 1 << 26;
/// The culling's views of so few bytes hold records and counts, no list of windows.
const RECORDS: u64 = 4096;
/// A call of more draws than this is none of these windows'.
const RECORDS_OF_A_CALL: u32 = 64;

// (For Microsoft's compiler and Wine's, as `crate::indirect`'s. Its constants are six words.)
const SHADER: &str = r#"
cbuffer Call : register(b0) {
    uint kind;
    uint words;
    uint most;
    uint indices;
    // (Of the draw: its number in `window_trace`, and the first half of its program's hash.)
    uint number;
    uint program;
};
StructuredBuffer<uint> given : register(t0);
RWStructuredBuffer<uint> made : register(u0);
RWStructuredBuffer<uint> told : register(u1);
[numthreads(1, 1, 1)]
void main() {
    uint4 asked = uint4(given[0], given[1], given[2], given[3]);
    uint last = kind == 1u ? given[4] : 0u;
    bool none = asked.x == 0u || asked.y == 0u;
    // (x * y > most is y > most / x, which fits.)
    bool past = asked.x > most || asked.y > most / max(asked.x, 1u);
    if (kind == 1u) {
        past = past || asked.z > indices || asked.x > indices - min(asked.z, indices);
    }
    past = past && !none;
    made[0] = past ? 0u : asked.x;
    made[1] = past ? 0u : asked.y;
    for (uint i = 2; i < words; i++) {
        made[i] = given[i];
    }
    uint was;
    if (past) {
        InterlockedAdd(told[0], 1u, was);
        if (was == 0u) {
            told[2] = program;
            told[4] = asked.x;
            told[5] = asked.y;
            told[6] = asked.z;
            told[7] = asked.w;
            told[8] = last;
            told[9] = most;
            told[10] = kind + 1u;
        }
        if (was < 32u) {
            uint row = 16u + 8u * was;
            told[row + 1u] = asked.x;
            told[row + 2u] = asked.y;
            told[row + 3u] = asked.z;
            told[row + 4u] = asked.w;
            told[row + 5u] = last;
            told[row] = number;
        }
    } else if (!none) {
        InterlockedMax(told[1], asked.x * asked.y, was);
        InterlockedMax(told[11], asked.z, was);
        InterlockedMax(told[12], kind == 1u ? last : asked.w, was);
    }
}
"#;
const TOLD: usize = 16;
/// Behind them eight for each of the first draws left out: its number and its record.
const EACH: usize = 8;
const WORDS: usize = TOLD + EACH * super::window_trace::TOLD;

/// `JAXE_WINDOW_GUARD`: `0` is neither, `records` the look at the records alone, else both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chosen {
    Nothing,
    Records,
    Both,
}

fn asked(value: Option<&str>) -> Chosen {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on") => Chosen::Both,
        Some("records") => Chosen::Records,
        // (In this branch for tests off unless asked for. `wt/window-guard` has both on.)
        _ => Chosen::Nothing,
    }
}

fn chosen() -> Chosen {
    static CHOSEN: OnceLock<Chosen> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let chosen = asked(std::env::var("JAXE_WINDOW_GUARD").ok().as_deref());
        if chosen != Chosen::Nothing {
            tracing::info!(?chosen, "distant windows: looked at before they are drawn (JAXE_WINDOW_GUARD)");
        }
        chosen
    })
}

fn on() -> bool {
    chosen() != Chosen::Nothing
}

/// A view the culling writes through: where its bytes begin, and how many.
type Written = (u64, u64);

thread_local! {
    /// The views of the culling being bound on this thread; none for another program.
    static BINDS: RefCell<Option<Vec<Written>>> = const { RefCell::new(None) };
}

/// What the cullings recorded wrote through, for every list: the last small views, the most bytes
/// of the others that one culling was seen with, and the last one's frame.
struct Culled {
    records: [[AtomicU64; 2]; 8],
    next: AtomicUsize,
    lists: AtomicU64,
    frame: AtomicU64,
}

static CULLED: Culled = Culled::new();

/// The views of a compute pipeline are bound next, those of `p`.
#[inline(always)]
pub(super) fn binds(p: &HostPipeline) {
    if p.compute {
        let culls = p.stages.first().is_some_and(|s| s.shader.windows == Windows::Culled);
        if culls || BINDS.with_borrow(Option::is_some) {
            BINDS.set((culls && on()).then(Vec::new));
        }
    }
}

/// The program being bound writes `len` bytes from the title's `address` on: whether it is the culling.
#[inline(always)]
pub(super) fn writes(address: u64, len: u64) -> bool {
    BINDS.with_borrow_mut(|views| {
        if let Some(views) = views
            && len != 0
        {
            views.push((address, len));
            return true;
        }
        false
    })
}

/// A dispatch of `p` was recorded.
#[inline(always)]
pub(super) fn after_dispatch(p: &HostPipeline) {
    if p.stages.first().is_some_and(|s| s.shader.windows == Windows::Culled) {
        BINDS.with_borrow(|views| {
            if let Some(views) = views {
                CULLED.ran(views, crate::frame::current());
            }
        });
    }
}

impl Culled {
    const fn new() -> Self {
        Self {
            records: [const { [const { AtomicU64::new(0) }; 2] }; 8],
            next: AtomicUsize::new(0),
            lists: AtomicU64::new(0),
            frame: AtomicU64::new(0),
        }
    }

    /// A culling was recorded that was seen to write through `views`: not through all it has, where
    /// its list had some of them ready.
    fn ran(&self, views: &[Written], frame: u64) {
        self.frame.fetch_max(frame, Relaxed);
        for &(from, len) in views.iter().filter(|v| v.1 <= RECORDS && !self.holds(v.0)) {
            let [start, end] = &self.records[self.next.fetch_add(1, Relaxed) % self.records.len()];
            // (Empty while it changes.)
            end.store(0, Relaxed);
            start.store(from, Relaxed);
            end.store(from + len, Relaxed);
        }
        self.lists.fetch_max(views.iter().map(|v| v.1).filter(|&len| len > RECORDS).sum(), Relaxed);
    }

    /// How many frames `frame` is behind the last culling; 0 where none was ever seen.
    fn behind(&self, frame: u64) -> u64 {
        match self.frame.load(Relaxed) {
            0 => 0,
            last => frame.saturating_sub(last),
        }
    }

    /// Whether a culling wrote the record at the title's `address`.
    #[inline(always)]
    fn holds(&self, address: u64) -> bool {
        self.records.iter().any(|[from, to]| (from.load(Relaxed)..to.load(Relaxed)).contains(&address))
    }
}

/// Whether an indirect call of `kind` with `p`, its record at the title's `address`, draws distant
/// windows.
#[inline(always)]
pub(super) fn takes(p: &HostPipeline, (kind, stride, max): (u32, u32, u32), address: u64) -> bool {
    kind <= INDEXED
        && (1..=RECORDS_OF_A_CALL).contains(&max)
        && stride.is_multiple_of(4)
        && (draws_windows(p) || CULLED.holds(address))
        && on()
}

#[inline(always)]
fn draws_windows(p: &HostPipeline) -> bool {
    p.stages.first().is_some_and(|s| s.shader.windows == Windows::Drawn)
}

struct Guard {
    shader: Clamp,
    _told: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: D3D12 objects are free-threaded, and the mapping is only read.
unsafe impl Send for Guard {}
// SAFETY: as above.
unsafe impl Sync for Guard {}

impl Guard {
    fn read(&self) -> [u32; WORDS] {
        // SAFETY: the mapping of that many words, which lives as long as the process; the card may
        // write one meanwhile, and either value is one it had.
        std::array::from_fn(|at| unsafe { self.data.add(at).read_volatile() })
    }
}

static MADE: OnceLock<Option<Guard>> = OnceLock::new();
/// The draws looked at.
static DRAWS: AtomicU64 = AtomicU64::new(0);
/// The draws recorded two frames behind the last culling, and those more than that.
static BEHIND: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
/// A draw so many frames behind the last culling is left out.
const TOO_OLD: u64 = 3;

fn guard() -> Option<&'static Guard> {
    MADE.get_or_init(|| {
        let host = host()?;
        let shader = make_from(&host.device, SHADER)
            .map_err(|e| tracing::warn!(%e, "distant windows: their records cannot be looked at, and are drawn as they are"))
            .ok()?;
        let bytes = 4 * WORDS as u64;
        let (told, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
        crate::host::name(&told, || "distant windows left out".into());
        // SAFETY: a fresh mapping of that many bytes, and a live buffer.
        let gpu = unsafe {
            std::ptr::write_bytes(data, 0, bytes as usize);
            told.GetGPUVirtualAddress()
        };
        tracing::info!(most = MOST, "distant windows: a draw of more vertices than that is left out (JAXE_WINDOW_GUARD, 0 is off)");
        Some(Guard { shader, _told: told, gpu, data: data.cast() })
    })
    .as_ref()
}

/// Records, in `list`, the copy of the records at `own` of a `call` (kind, stride, how many) with
/// `p`, one of those [`takes`] told of, into the list's scratch: where it lies. `indices`: how many
/// the index buffer bound has, of indexed draws. Leaves the list's compute root signature and pipeline ours. None, with
/// nothing recorded, where no copy is to be had: the draw then reads the title's own.
pub(super) fn checked(
    list: &HostList,
    own: (&ID3D12Resource, u64),
    call: (u32, u32, u32),
    (indices, number): (u32, u32),
    p: &HostPipeline,
) -> Option<(ID3D12Resource, u64)> {
    let most = if draws_windows(p) { MOST } else { OF_ANY };
    looked_at(list, own, call, (most, indices, number), p.stages.first().map_or("", |s| &s.shader.hash))
}

/// [`checked`] with the most vertices given.
fn looked_at(
    list: &HostList,
    (own, offset): (&ID3D12Resource, u64),
    (kind, stride, max): (u32, u32, u32),
    (most, indices, number): (u32, u32, u32),
    hash: &str,
) -> Option<(ID3D12Resource, u64)> {
    let words = if kind == INDEXED { 5 } else { 4 };
    if stride < 4 * words {
        return None;
    }
    let guard = guard()?;
    let (scratch, at) = list.indirect_slot(u64::from(stride) * u64::from(max))?;
    // SAFETY: live buffers, each place within its own.
    let (given, made) = unsafe { (own.GetGPUVirtualAddress() + offset, scratch.GetGPUVirtualAddress() + at) };
    if !given.is_multiple_of(4) || !made.is_multiple_of(4) {
        return None;
    }
    let program = u64::from_str_radix(hash, 16).unwrap_or(u64::MAX);
    let constants = [kind, words, most, indices, number, (program >> 32) as u32];
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "the record of distant windows looked at (ours)".to_owned());
    let recorded = ordered_clamp(list, &scratch, || {
        // SAFETY: an open list; our root signature and pipeline; the title's record, which the
        // caller's list holds, the list's scratch, and our words, which live as long as the process.
        unsafe {
            let l = &list.list;
            l.SetComputeRootSignature(&guard.shader.root);
            l.SetPipelineState(&guard.shader.pso);
            l.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            // (The shader has no second one.)
            l.SetComputeRootShaderResourceView(2, given);
            l.SetComputeRootUnorderedAccessView(4, guard.gpu);
            for at in (0..u64::from(max)).map(|n| n * u64::from(stride)) {
                l.SetComputeRootShaderResourceView(1, given + at);
                l.SetComputeRootUnorderedAccessView(3, made + at);
                l.Dispatch(1, 1, 1);
            }
        }
        true
    });
    DRAWS.fetch_add(u64::from(max), Relaxed);
    recorded.then_some((scratch, at))
}

/// Whether an indirect draw with `p`, its record at the title's `address`, is one of distant windows
/// whose culling has stopped: then nothing of it is recorded.
#[inline(always)]
pub(super) fn leaves_out(p: &HostPipeline, address: u64) -> bool {
    draws_windows(p) && on() && without_culling(address) && chosen() == Chosen::Both
}

/// Whether a draw of distant windows recorded now has no culling. Says when that begins and ends.
fn without_culling(address: u64) -> bool {
    static LINES: AtomicU32 = AtomicU32::new(0);
    /// The frame it began in; 0 while the culling runs.
    static STOPPED: AtomicU64 = AtomicU64::new(0);
    let now = crate::frame::current();
    let behind = CULLED.behind(now);
    if behind < TOO_OLD {
        if behind + 1 == TOO_OLD {
            BEHIND[0].fetch_add(1, Relaxed);
        }
        if STOPPED.load(Relaxed) != 0 {
            let stopped = STOPPED.swap(0, Relaxed);
            if stopped != 0 && LINES.load(Relaxed) <= LINES_SAID {
                tracing::info!(stopped, frame = now, so_far = BEHIND[1].load(Relaxed), "distant windows: their culling runs again");
            }
        }
        return false;
    }
    BEHIND[1].fetch_add(1, Relaxed);
    if STOPPED.swap(now, Relaxed) == 0 && LINES.fetch_add(1, Relaxed) < LINES_SAID {
        let mut bytes = [0u8; 20];
        let record = crate::host::read_into(address as *const u8, &mut bytes)
            .then(|| std::array::from_fn::<u32, 5, _>(|i| u32::from_le_bytes(bytes[4 * i..][..4].try_into().unwrap())));
        tracing::warn!(
            frame = now,
            culled_in = CULLED.frame.load(Relaxed),
            left_out = chosen() == Chosen::Both,
            written_by_it = CULLED.holds(address),
            ?record,
            "distant windows: drawn without their culling"
        );
    }
    true
}

/// Times the culling stops that are told.
const LINES_SAID: u32 = 8;

/// The line for a draw left out, if `words` have one.
fn refused(words: &[u32]) -> Option<String> {
    let &[times, _, program, _, x, y, z, w, last, most, kind, ..] = words else { return None };
    let rest = match kind {
        0 => return None,
        1 => format!("{x} vertices, {y} instances, from vertex {z} and instance {w} on"),
        _ => format!("{x} indices, {y} instances, from index {z} and instance {last} on, {} added to each", w as i32),
    };
    Some(format!("distant windows: left out a draw of {rest}, of program {program:08x}: more than {most} vertices, {times} so far"))
}

/// Says the first draw left out, at most once a second: from every submission.
pub(crate) fn say_soon() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if MADE.get().is_none() {
        return;
    }
    let now = crate::host::now_ms();
    if now >= NEXT.load(Relaxed) {
        NEXT.store(now + 1_000, Relaxed);
        say(false);
    }
}

/// The first draw left out, once, and at the `end` of a run, which the loss of the card is too, how
/// many there were and the largest that was drawn.
pub(crate) fn say(end: bool) {
    static SAID: Mutex<bool> = Mutex::new(false);
    if end {
        super::window_trace::say_end();
    }
    let Some(guard) = MADE.get().and_then(Option::as_ref) else {
        return;
    };
    let words = guard.read();
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !*said && let Some(line) = refused(&words) {
        *said = true;
        tracing::warn!(culled_in = CULLED.frame.load(Relaxed), frame = crate::frame::current(), "{line}");
    }
    static TOLD_OF: Mutex<[bool; super::window_trace::TOLD]> = Mutex::new([false; super::window_trace::TOLD]);
    let mut told_of = TOLD_OF.lock().unwrap_or_else(PoisonError::into_inner);
    for (row, told) in words[TOLD..].chunks_exact(EACH).zip(told_of.iter_mut()) {
        // (The number is written last.)
        if row[0] != 0 && !*told {
            *told = true;
            tracing::warn!("{}", super::window_trace::line(row[0], std::array::from_fn(|i| row[1 + i])));
        }
    }
    if end {
        tracing::info!(
            left_out = words[0],
            draws = DRAWS.load(Relaxed),
            most_drawn = words[1],
            most = MOST,
            lists = CULLED.lists.load(Relaxed),
            from_vertex = words[11],
            from_instance = words[12],
            without_culling = BEHIND[1].load(Relaxed),
            two_frames_behind = BEHIND[0].load(Relaxed),
            culled_in = CULLED.frame.load(Relaxed),
            frame = crate::frame::current(),
            "distant windows, by the end of the run"
        );
    }
}

#[cfg(test)]
mod tests;
