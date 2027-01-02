//! `JAXE_INDIRECT_GUARD=1`, in every build: an indirect dispatch whose record
//! asks for more groups than any picture needs is left out, and named once in
//! the log. `=2` looks at indirect draws and mesh dispatches as well. Off
//! unless asked for: what it costs is not measured.
//!
//! The title's programs write most of these records, and by far the most are
//! run as they stand in its memory: nothing bounds what a program writes that
//! reads memory the title has let go of. Three foreign words as a dispatch are
//! groups without end, and Windows resets a card that stands at one.
//!
//! Ahead of each such call one group of ours copies its records into the
//! list's scratch (`HostList::indirect_slot`), those past the limit as calls
//! of nothing, and the call reads the copy. The limits are the clamp's
//! ([`super::SOURCE`]): 2^20 groups, where the most known of the title are
//! 129,600 at 2160p, and every dispatch without a known bound went through it
//! above four million pixels until 9bb61a24; a draw of 2^23 vertices an
//! instance or 2^26 in all. Unlike the clamp it cuts no number down, and has
//! no budget for a list, so a call runs as the title made it or not at all.
//!
//! A call that is large and within those limits runs, and is named with the
//! largest it asked for: 2^17 groups, or 2^20 vertices. A foreign count need not
//! be past a limit to cost seconds: a million windows over the whole screen do.
//! Where the card's command reader goes past its caches, the barrier ahead of
//! the call writes them back, and what is told with them. So it should be in
//! memory even if the call then stops the card (not tried).
//!
//! The title's barrier ahead of the call orders the read of the record
//! (`crate::barriers` `Read::widen`), one of ours the call behind the copy
//! (`super::ordered_clamp`). Calls that go through the clamp already, in parts
//! or by another guard, stay there. Meshes that are drawn as triangles
//! (`crate::mesh_emu`) count their own.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::{Clamp, make_from, ordered_clamp, validate_layout};
use crate::host::{HostList, host};

/// A program has a row of these in the words the CPU has mapped, one among those
/// left out and one among the large: half its hash, the other half, how often,
/// its kind and one, its counts where it asked for most, and how much that was.
const WORDS: usize = 8;
/// Programs told apart of each; those past them are only counted, in the first
/// two words.
const ROWS: usize = 64;

/// The most groups of a dispatch, vertices or indices of an instance, and of a
/// draw.
const GROUPS: u32 = 1 << 20;
const OF_AN_INSTANCE: u32 = 1 << 23;
const OF_A_DRAW: u32 = 1 << 26;
/// From where a call is told of though it runs.
const LARGE_GROUPS: u32 = 1 << 17;
const LARGE_DRAW: u32 = 1 << 20;

// (For both compilers, as `super::SOURCE`.)
const SHADER: &str = r#"
cbuffer Call : register(b0) {
    uint kind;
    uint stride;
    uint records;
    uint counted;
    uint program_low;
    uint program_high;
};
StructuredBuffer<uint> given : register(t0);
StructuredBuffer<uint> count : register(t1);
RWStructuredBuffer<uint> made : register(u0);
RWStructuredBuffer<uint> told : register(u1);
static const uint GROUPS = 1u << 20;
static const uint OF_AN_INSTANCE = 1u << 23;
static const uint OF_A_DRAW = 1u << 26;
static const uint LARGE_GROUPS = 1u << 17;
static const uint LARGE_DRAW = 1u << 20;
static const uint ROWS = 64;
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint n = records;
    if (counted != 0) {
        n = min(n, count[0]);
    }
    if (id.x < n) {
        uint words = stride / 4u;
        uint at = id.x * words;
        bool draw = kind <= 1u;
        uint3 asked = uint3(given[at], given[at + 1u], draw ? 1u : given[at + 2u]);
        // A product past its limit without the product, which may not fit: n * m > L is m > L / n.
        bool none = asked.x == 0 || asked.y == 0 || asked.z == 0;
        uint x = max(asked.x, 1u);
        uint y = max(asked.y, 1u);
        bool past;
        if (draw) {
            past = x >= OF_AN_INSTANCE || y > OF_A_DRAW / x;
        } else {
            past = x > GROUPS || y > GROUPS / x;
            if (!past) {
                past = asked.z > GROUPS / (x * y);
            }
        }
        past = past && !none;
        made[at] = past ? 0u : asked.x;
        made[at + 1u] = past ? 0u : asked.y;
        for (uint i = 2; i < words; i++) {
            made[at + i] = past && !draw ? 0u : given[at + i];
        }
        uint much = past ? 0xffffffffu : asked.x * asked.y * asked.z;
        if (much > (draw ? LARGE_DRAW : LARGE_GROUPS)) {
            uint was;
            uint part = past ? 0u : 1u;
            InterlockedAdd(told[part], 1u, was);
            uint key = max(program_low, 1u);
            bool found = false;
            for (uint k = 0; k < ROWS && !found; k++) {
                uint row = 8u + 8u * (part * ROWS + (key % ROWS + k) % ROWS);
                uint had;
                InterlockedCompareExchange(told[row], 0u, key, had);
                if (had == 0u || had == key) {
                    found = true;
                    InterlockedAdd(told[row + 2u], 1u, was);
                    InterlockedMax(told[row + 7u], much, was);
                    if (much > was) {
                        told[row + 1u] = program_high;
                        told[row + 4u] = asked.x;
                        told[row + 5u] = asked.y;
                        told[row + 6u] = asked.z;
                        told[row + 3u] = kind + 1u;
                    }
                }
            }
        }
    }
}
"#;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Dispatches,
    All,
}

impl Mode {
    fn of(value: Option<&str>) -> Self {
        match value.map(str::trim) {
            Some("1") => Self::Dispatches,
            Some("2") => Self::All,
            _ => Self::Off,
        }
    }

    fn takes(self, kind: u32) -> bool {
        match self {
            Self::Off => false,
            Self::Dispatches => kind == DISPATCH,
            Self::All => true,
        }
    }
}

const DISPATCH: u32 = 2;

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| Mode::of(std::env::var("JAXE_INDIRECT_GUARD").ok().as_deref()))
}

/// Whether the calls of `kind` are looked at ahead of their execution.
pub(crate) fn takes(kind: u32) -> bool {
    mode().takes(kind)
}

struct Guard {
    shader: Clamp,
    /// Kept for its memory: the card writes it at `gpu`, the CPU reads `data`.
    _told: ID3D12Resource,
    gpu: u64,
    data: *const u32,
}
// SAFETY: D3D12 objects are free-threaded, and the mapping is only read.
unsafe impl Send for Guard {}
// SAFETY: as above.
unsafe impl Sync for Guard {}

impl Guard {
    /// The word at `at`, as the card has it now.
    fn read(&self, at: usize) -> u32 {
        assert!(at < WORDS * (1 + 2 * ROWS));
        // SAFETY: within the mapping, which lives as long as the process; the
        // card may raise a word meanwhile, and either value is one it had.
        unsafe { self.data.add(at).read_volatile() }
    }
}

static MADE: OnceLock<Option<Guard>> = OnceLock::new();
/// The calls looked at.
static LOOKED_AT: AtomicU64 = AtomicU64::new(0);

fn guard() -> Option<&'static Guard> {
    MADE.get_or_init(|| {
        let host = host()?;
        let shader = make_from(&host.device, SHADER)
            .map_err(|e| tracing::warn!(%e, "JAXE_INDIRECT_GUARD: not available, calls run as the title made them"))
            .ok()?;
        let bytes = 4 * (WORDS * (1 + 2 * ROWS)) as u64;
        let (told, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
        crate::host::name(&told, || "indirect calls left out or large".into());
        // SAFETY: a fresh mapping of that many bytes, and a live buffer.
        let gpu = unsafe {
            std::ptr::write_bytes(data, 0, bytes as usize);
            told.GetGPUVirtualAddress()
        };
        tracing::info!(mode = ?mode(), "indirect guard: calls past {GROUPS} groups or {OF_A_DRAW} vertices are left out (JAXE_INDIRECT_GUARD)");
        Some(Guard { shader, _told: told, gpu, data: data.cast() })
    })
    .as_ref()
}

/// Leaves the list's compute root signature and pipeline ours, and records nothing else: whether it
/// did ([`super::parts`]).
pub(super) fn bind(list: &HostList) -> bool {
    let Some(guard) = guard() else { return false };
    // SAFETY: an open list; our root signature and pipeline, which live as long as the process.
    unsafe {
        list.list.SetComputeRootSignature(&guard.shader.root);
        list.list.SetPipelineState(&guard.shader.pso);
    }
    true
}

/// Records, in `list`, the copy of the records at `own` of a call of program
/// `hash` into the list's scratch, those past the limits as calls of nothing:
/// where the copy lies. Leaves the list's compute root signature and pipeline
/// ours. None, with nothing recorded, where there is no such copy to be had:
/// the call then runs on the title's own.
pub(crate) fn checked(
    list: &HostList,
    (own, offset): (&ID3D12Resource, u64),
    (kind, stride, records): (u32, u32, u32),
    count: Option<(&ID3D12Resource, u64)>,
    hash: &str,
) -> Option<(ID3D12Resource, u64)> {
    let groups = records.div_ceil(64);
    if groups == 0 || groups > super::PART {
        return None;
    }
    let bytes = validate_layout((kind, stride, records), offset, count.map(|(_, at)| at))?;
    let guard = guard()?;
    let (scratch, at) = list.indirect_slot(bytes)?;
    // SAFETY: live buffers, each place within its own.
    let [given, counter, made] = unsafe {
        let given = own.GetGPUVirtualAddress() + offset;
        [
            given,
            count.map_or(given, |(buffer, at)| buffer.GetGPUVirtualAddress() + at),
            scratch.GetGPUVirtualAddress() + at,
        ]
    };
    if [given, counter, made].iter().any(|at| !at.is_multiple_of(4)) {
        return None;
    }
    let program = u64::from_str_radix(hash, 16).unwrap_or(u64::MAX);
    let constants = [
        kind,
        stride,
        records,
        u32::from(count.is_some()),
        program as u32,
        (program >> 32) as u32,
    ];
    #[cfg(feature = "diagnostics")]
    list.note_op(|| "the counts of the next call looked at (ours)".to_owned());
    let recorded = ordered_clamp(list, &scratch, || {
        // SAFETY: an open list; our root signature and pipeline; the title's
        // records and count, which the caller's list holds, the list's scratch
        // and our words, which live as long as the process.
        unsafe {
            let l = &list.list;
            l.SetComputeRootSignature(&guard.shader.root);
            l.SetPipelineState(&guard.shader.pso);
            l.SetComputeRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, given);
            l.SetComputeRootShaderResourceView(2, counter);
            l.SetComputeRootUnorderedAccessView(3, made);
            l.SetComputeRootUnorderedAccessView(4, guard.gpu);
            l.Dispatch(groups, 1, 1);
        }
        true
    });
    LOOKED_AT.fetch_add(1, Relaxed);
    recorded.then_some((scratch, at))
}

/// The lines for the programs in `words` that `tell` wants, which has each one's
/// hash and whether it was left out.
fn lines(words: impl Fn(usize) -> u32, mut tell: impl FnMut((u64, bool)) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    for row in 0..2 * ROWS {
        let [low, high, times, kind, x, y, z, _] = std::array::from_fn(|word| words((1 + row) * WORDS + word));
        let out = row < ROWS;
        // (The kind is written last.)
        if kind == 0 || !tell((u64::from(high) << 32 | u64::from(low), out)) {
            continue;
        }
        let what = match kind - 1 {
            DISPATCH => format!("dispatch of {x} x {y} x {z} groups"),
            0 => format!("draw of {x} vertices, {y} instances,"),
            1 => format!("draw of {x} indices, {y} instances,"),
            _ => format!("mesh dispatch of {x} x {y} x {z} groups"),
        };
        let did = if out { "left out" } else { "let run" };
        lines.push(format!("indirect guard: {did} a {what} by program {high:08x}{low:08x}, {times} so far"));
    }
    lines
}

/// [`say`], at most once a second: from every submission.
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

/// Says what was left out or large since it was last asked, each program once; at
/// the `end` of a run, which the loss of the card is too, all of it with the
/// largest each asked for, and how many calls were looked at.
pub(crate) fn say(end: bool) {
    static SAID: Mutex<BTreeSet<(u64, bool)>> = Mutex::new(BTreeSet::new());
    // (Asks for none of its own: where no call was looked at, none was left out.)
    let Some(guard) = MADE.get().and_then(Option::as_ref) else {
        return;
    };
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    for line in lines(|at| guard.read(at), |program| said.insert(program) || end) {
        tracing::warn!("{line}");
    }
    if end {
        tracing::info!(
            "indirect guard, by the end of the run: {} indirect calls left out and {} large ones of {} looked at",
            guard.read(0),
            guard.read(1),
            LOOKED_AT.load(Relaxed)
        );
    }
}

#[cfg(test)]
mod tests;
