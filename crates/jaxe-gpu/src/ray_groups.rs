//! `JAXE_RAY_GROUPS`: how many groups the programs that shade what rays hit are sent, and how many of them have a ray.
//!
//! The title sorts the rays of a pass by the material they hit. Then it launches each of its up to 361 programs for that
//! (`CS_RaytracingResolve` and others) once, for a rectangle of groups of 32 rays: a row for each material of the program's
//! that was hit, and every row as long as the one of the material with the most rays. The groups past a material's own rays
//! find nothing and leave. Tequila counted 455,700 groups in a frame of a hotel, at most 17,000 of them with rays
//! (aa-stdioh, test repo #178, GPL-3.0-or-later). Six passes sort their rays so ([`SORTERS`]): those of the screen probes,
//! the reflections' (two sets) and the light probes' (three).
//!
//! `count` counts. Ahead of the first launch of a set two small programs of ours add up its groups, and once a second a line
//! says what was sent for each kind. With `JAXE_CARD_TIMES` the launches of a set are one row of the sums.
//!
//! `1` cuts as well, where the count says that it brings something ([`LEAST`]). A long row becomes pieces of eight groups.
//! Each piece gets a place of its own in the tables of counts and starts, one that no row of the set names. So every ray
//! stays in the group it was in, with the same rays beside it, and the picture is the same. The idea is Coroq's (InternalEXE,
//! eee17cb2c) and aa-stdioh's, both GPL-3.0-or-later. Coroq took it out of its defaults a day later (ed3914d0e): it cut right
//! behind the pass that sorts, and more rays seemed to come to sets that were cut. Here a set is cut at the first launch that
//! reads it. Nothing of the set is changed if
//! - the sorting and the launches are not in one list of the title's,
//! - its tables are not the card's own memory, or not as they are known,
//! - there are too few free places for all pieces.
//!
//! Only programs on a list are cut ([`known`]). Which one stands at which place of a set is learnt from its launches.
//!
//! Off by default: neither was measured on a card.

mod known;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{PCSTR, s};

use crate::barriers::{
    ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, Global, SYNC_COMPUTE_SHADING,
    SYNC_EXECUTE_INDIRECT,
};
use crate::host::{HostList, host};

/// The program that sums up where the rays of each material will lie, and makes the rectangles:
/// `CS_GenerateShaderBinOffsets`.
const OFFSETS: &str = "8dd8d739047fe557";
/// Its numbers, in this root parameter: programs, rays of a group, whether there are two sets, places.
const NUMBERS: usize = 2;
/// A view by the root parameter of its table and its place in that.
type At = (usize, u64);

struct Tables {
    groups: At,
    starts: At,
    rows: At,
}

const SETS: [Tables; 2] = [
    Tables { groups: (1, 4), starts: (1, 7), rows: (1, 8) },
    Tables { groups: (1, 6), starts: (1, 5), rows: (1, 3) },
];

/// A pass that then lays rays there: the starts it reads, by which its set is known, and the counts it writes.
struct Sorts {
    kind: usize,
    starts: At,
    counts: At,
}

const fn sorts(kind: usize, starts: u64, counts: u64) -> Sorts {
    Sorts { kind, starts: (1, starts), counts: (1, counts) }
}

static SORTERS: [(&str, &[Sorts]); 5] = [
    ("0b66319d2ec8ee68", &[sorts(4, 4, 6)]),
    ("2781ba7ca7d68e34", &[sorts(5, 4, 6)]),
    ("52e4d3db5aca7758", &[sorts(3, 4, 6)]),
    ("f41afb810c1e29c6", &[sorts(1, 2, 6), sorts(2, 0, 4)]),
    ("ffdb43445541c981", &[sorts(0, 0, 3)]),
];

const KINDS: usize = 6;
/// What the launches are called, in the log and in the card's times.
static SAID: [&str; KINDS] = [
    "ray hits: screen probes",
    "ray hits: reflections",
    "ray hits: reflections, second set",
    "ray hits: light probes",
    "ray hits: light probes, first",
    "ray hits: light probes, see-through",
];
/// Sets of a kind told apart within a frame: the reflections' layers are sorted one after the other.
const TIMES: usize = 4;

/// The most programs of a set, as [`Words::may`] has them.
const PROGRAMS: usize = 512;
/// The most places: one is a number of 16 bits, and ours has a bit for each of so many. The title has 16,385 or one more.
const PLACES: u32 = 32 << 10;
/// The bytes of a program's launch.
const LAUNCH: u64 = 32;
const RAYS: u32 = 32;
/// Groups a set has to lose by the cut to be cut: below it, our programs and their barriers cost more than they save.
const LEAST: u32 = 16 << 10;
/// Where nothing is cut, one frame in so many is counted to see whether it is time.
const EVERY: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Count,
    Cut,
}

fn mode_of(value: Option<&str>) -> Mode {
    match value.map(str::trim) {
        Some("count") => Mode::Count,
        Some("1" | "on" | "true") => Mode::Cut,
        _ => Mode::Off,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let asked = mode_of(std::env::var("JAXE_RAY_GROUPS").ok().as_deref());
        // (Cards without the newer barriers: nobody asked for it there.)
        let mode = if crate::barriers::legacy::enabled() { Mode::Off } else { asked };
        if asked != Mode::Off {
            tracing::info!(?mode, "ray hits: the groups of their programs (JAXE_RAY_GROUPS)");
        }
        mode
    })
}

pub(crate) fn on() -> bool {
    mode() != Mode::Off
}

/// Bytes of the title's that a view names: where they are, where the card has them, how many, and whether the card alone
/// has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bytes {
    pub(crate) title: u64,
    pub(crate) gpu: u64,
    pub(crate) len: u64,
    pub(crate) own: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Set {
    groups: Bytes,
    starts: Bytes,
    rows: Bytes,
    counts: Option<Bytes>,
    places: u32,
    programs: u32,
    kind: Option<usize>,
    /// A launch of it was recorded: which set of its kind it is in the frame, and the programs it was cut for.
    begun: Option<(usize, Cut)>,
}

/// A bit for each of a set's programs.
type Cut = [u32; PROGRAMS / 32];

impl Set {
    /// Its tables, if they are of the sizes they have to have for its numbers.
    fn of([programs, rays, _, places]: [u32; 4], [groups, starts, rows]: [Bytes; 3]) -> Option<Self> {
        let known = rays == RAYS
            && (3..=PROGRAMS as u32).contains(&programs)
            && (4..=PLACES).contains(&places)
            && groups.len >= LAUNCH * u64::from(programs)
            && starts.len >= 4 * u64::from(places)
            && rows.len >= 2 * u64::from(places) * u64::from(programs)
            && [&groups, &starts, &rows].iter().all(|b| b.gpu.is_multiple_of(4));
        known.then_some(Set { groups, starts, rows, counts: None, places, programs, kind: None, begun: None })
    }

    /// Which of its programs is launched by the record at `launch`.
    fn program(&self, launch: u64) -> Option<usize> {
        let at = launch.checked_sub(self.groups.title).filter(|at| at.is_multiple_of(LAUNCH))? / LAUNCH;
        (at < u64::from(self.programs)).then_some(at as usize)
    }

    /// Where the card has all four tables, if it can count them.
    fn tables(&self) -> Result<[u64; 4], Left> {
        let counts = self.counts.ok_or(Left::NotSorted)?;
        if counts.len < 4 * u64::from(self.places) || !counts.gpu.is_multiple_of(4) {
            return Err(Left::NotKnown);
        }
        let all = [self.groups, counts, self.starts, self.rows];
        // (Of memory that the title has too, a copy is made and written back: what of it holds is another matter.)
        if all.iter().any(|b| !b.own) {
            return Err(Left::NotItsOwn);
        }
        Ok(all.map(|b| b.gpu))
    }
}

/// Why a set stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Left {
    /// Its rays were sorted in another list.
    NotSorted,
    NotKnown,
    NotItsOwn,
}

/// What a list of the title's has of the sets so far.
#[derive(Default)]
pub(crate) struct OnList {
    sets: Vec<Set>,
    /// What the launch being recorded is called in the card's times.
    pub(crate) said: Option<&'static str>,
}

impl OnList {
    pub(crate) fn clear(&mut self) {
        self.sets.clear();
        self.said = None;
    }

    /// Behind a dispatch of `program`: what it leaves for the launches. `numbers` are the constants of root parameter
    /// [`NUMBERS`], `view` the bytes of a view of its tables.
    pub(crate) fn follow(
        &mut self,
        program: &str,
        numbers: impl FnOnce(usize) -> Option<[u32; 4]>,
        view: impl Fn(At) -> Option<Bytes>,
    ) {
        if program == OFFSETS {
            let Some(numbers) = numbers(NUMBERS) else { return };
            for set in &SETS[..if numbers[2] == 0 { 1 } else { 2 }] {
                let tables = [view(set.groups), view(set.starts), view(set.rows)];
                let [Some(groups), Some(starts), Some(rows)] = tables else { continue };
                // (The same tables again are another set.)
                self.sets.retain(|s| s.groups.title != groups.title && s.starts.title != starts.title);
                match Set::of(numbers, [groups, starts, rows]) {
                    Some(set) => {
                        state().made(set.groups.title, set.programs);
                        self.sets.push(set);
                    }
                    None => state().left[Left::NotKnown as usize] += 1,
                }
            }
            return;
        }
        let Ok(at) = SORTERS.binary_search_by(|(p, _)| (*p).cmp(program)) else { return };
        for sorts in SORTERS[at].1 {
            let (Some(starts), Some(counts)) = (view(sorts.starts), view(sorts.counts)) else { continue };
            let Some(set) = self.sets.iter_mut().find(|s| s.starts.title == starts.title) else { continue };
            (set.kind, set.counts) = (Some(sorts.kind), Some(counts));
            let mut state = state();
            state.sorted(set.groups.title, sorts.kind);
            if set.begun.is_some() {
                // Then the counts of a set that was cut are not what its rays are laid by.
                state.late += 1;
            }
        }
    }

    /// Ahead of a launch of `program` by the record at `launch`: what is to be recorded first.
    fn launched(&mut self, launch: u64, program: &str, frame: u64, cuts: bool) -> Option<Work> {
        self.said = None;
        let hash = u64::from_str_radix(program, 16).ok()?;
        let Some((set, at)) = self.sets.iter_mut().find_map(|s| s.program(launch).map(|at| (s, at))) else {
            self.said = state().elsewhere(launch);
            return None;
        };
        let mut state = state();
        let Some(kind) = set.kind else {
            if set.begun.replace((TIMES, [0; PROGRAMS / 32])).is_none() {
                state.left[Left::NotSorted as usize] += 1;
            }
            return None;
        };
        self.said = Some(SAID[kind]);
        if let Some((time, cut)) = set.begun {
            state.follow(kind, time, set.programs, at, hash);
            state.astray += u32::from(cut[at / 32] >> (at % 32) & 1 != 0 && !known::may_be_cut(hash));
            return None;
        }
        let time = state.time(kind, frame);
        set.begun = Some((time, [0; PROGRAMS / 32]));
        let tables = match set.tables() {
            Ok(tables) => tables,
            Err(why) => {
                state.left[why as usize] += 1;
                return None;
            }
        };
        if time >= TIMES {
            return None;
        }
        let row = kind * TIMES + time;
        let may = state.learnt[row].may(set.programs);
        state.follow(kind, time, set.programs, at, hash);
        // (If a set got rays behind its first launch, or a program was cut that may not be: nothing is cut any more.)
        let cuts = cuts && [state.late, state.astray] == [0; 2] && state.saves[row] >= LEAST;
        if cuts {
            set.begun = Some((time, may));
        }
        (cuts || mode() == Mode::Count || frame.is_multiple_of(EVERY)).then_some(Work {
            tables,
            places: set.places,
            programs: set.programs,
            row: row as u32,
            cuts,
            may,
        })
    }
}

/// The programs of a kind of set, and of its first, second .. in a frame: the reflections' layers have some of their own.
#[derive(Clone)]
struct Learnt {
    /// The program at each place, and in how many sets on end it was there.
    seen: Vec<(u64, u8)>,
    may: Cut,
}

/// The sets on end a program has to be at its place to be taken for the one that will be there in the next.
const SURE: u8 = 8;

impl Learnt {
    const fn new() -> Self {
        Self { seen: Vec::new(), may: [0; PROGRAMS / 32] }
    }

    /// The program `hash` is launched as number `at` of `programs`.
    fn learn(&mut self, programs: u32, at: usize, hash: u64) {
        if self.seen.len() != programs as usize {
            *self = Self { seen: vec![(0, 0); programs as usize], ..Self::new() };
        }
        let (before, times) = self.seen[at];
        let times = if before == hash { times.saturating_add(1) } else { 1 };
        self.seen[at] = (hash, times);
        let (word, bit) = (at / 32, 1 << (at % 32));
        self.may[word] =
            if times >= SURE && known::may_be_cut(hash) { self.may[word] | bit } else { self.may[word] & !bit };
    }

    /// Which of `programs` may be cut, by what was seen so far.
    fn may(&self, programs: u32) -> Cut {
        if self.seen.len() == programs as usize { self.may } else { [0; PROGRAMS / 32] }
    }
}

/// The groups of a set's programs, wherever it was made: for launches in other lists.
struct Made {
    groups: u64,
    programs: u32,
    kind: Option<usize>,
}

struct State {
    learnt: [Learnt; KINDS * TIMES],
    /// The last frame a set of each kind was launched in, and how many were in it.
    frames: [(u64, usize); KINDS],
    launches: [u32; KINDS],
    made: Vec<Made>,
    /// Groups the cut of a set takes away, as last counted.
    saves: [u32; KINDS * TIMES],
    /// What the card's sums were at the last line.
    told: [[u32; SUMS]; KINDS * TIMES],
    left: [u32; 3],
    /// Launches in another list than the one that made their set; sets that got rays behind their first launch; programs
    /// that were cut and are not on the list.
    elsewhere: u32,
    late: u32,
    astray: u32,
}

static STATE: Mutex<State> = Mutex::new(State::new());

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

impl State {
    const fn new() -> Self {
        Self {
            learnt: [const { Learnt::new() }; KINDS * TIMES],
            frames: [(u64::MAX, 0); KINDS],
            launches: [0; KINDS],
            made: Vec::new(),
            saves: [0; KINDS * TIMES],
            told: [[0; SUMS]; KINDS * TIMES],
            left: [0; 3],
            elsewhere: 0,
            late: 0,
            astray: 0,
        }
    }

    /// Which set of its kind one is whose launches begin in `frame`.
    fn time(&mut self, kind: usize, frame: u64) -> usize {
        let (last, sets) = &mut self.frames[kind];
        *sets = if *last == frame { *sets + 1 } else { 0 };
        *last = frame;
        *sets
    }

    fn follow(&mut self, kind: usize, time: usize, programs: u32, at: usize, hash: u64) {
        self.launches[kind] += 1;
        if time < TIMES {
            self.learnt[kind * TIMES + time].learn(programs, at, hash);
        }
    }

    fn made(&mut self, groups: u64, programs: u32) {
        self.made.retain(|m| m.groups != groups);
        if self.made.len() == 64 {
            self.made.remove(0);
        }
        self.made.push(Made { groups, programs, kind: None });
    }

    fn sorted(&mut self, groups: u64, kind: usize) {
        if let Some(made) = self.made.iter_mut().find(|m| m.groups == groups) {
            made.kind = Some(kind);
        }
    }

    /// A launch no set of its own list is for: one of a set made in another list, or none of these at all.
    fn elsewhere(&mut self, launch: u64) -> Option<&'static str> {
        let made = self.made.iter().find(|m| {
            launch.checked_sub(m.groups).is_some_and(|at| at.is_multiple_of(LAUNCH) && at / LAUNCH < u64::from(m.programs))
        })?;
        self.elsewhere += 1;
        made.kind.map(|kind| SAID[kind])
    }
}

/// The sums of a kind and time, as `cut.hlsl` has them: sets, launches with groups, groups sent by the title, groups with
/// rays, groups behind the cut (or as they would be), rows, sets not as they are known, sets with too few free places.
const SUMS: usize = 8;

/// The words ours begins with that are emptied behind a set (`FREE` of `cut.hlsl`).
const EMPTIED: u32 = 3_088;
/// The bytes of ours for one set, its free places with them (`MOST`), and for how many at once: those of one queue run one
/// after the other.
const OURS: u64 = (4 * EMPTIED as u64 + 4 * 16_384).next_multiple_of(256);
const AT_ONCE: u32 = 4;

struct Work {
    /// Where the card has the groups, counts, starts and rows.
    tables: [u64; 4],
    places: u32,
    programs: u32,
    row: u32,
    cuts: bool,
    may: Cut,
}

const WORDS: usize = 4 + PROGRAMS / 32;

struct Programs {
    root: ID3D12RootSignature,
    look: ID3D12PipelineState,
    find: ID3D12PipelineState,
    cut: ID3D12PipelineState,
    tell: ID3D12PipelineState,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Programs {}
// SAFETY: as above.
unsafe impl Sync for Programs {}

impl Programs {
    fn make(device: &ID3D12Device, source: &str) -> windows::core::Result<Self> {
        let uav = |register| crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, register);
        let words = crate::host::root_param_constants(0, WORDS as u32);
        let root =
            crate::host::root_signature_from_params(device, &[words, uav(0), uav(1), uav(2), uav(3), uav(4), uav(5)])?;
        let program = |entry: PCSTR| {
            let code = crate::host::compile(source, entry, s!("cs_5_1"))?;
            // SAFETY: the code and the root signature live through the call.
            unsafe {
                device.CreateComputePipelineState::<ID3D12PipelineState>(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
            }
        };
        let [look, find, cut, tell] = [program(s!("look"))?, program(s!("find"))?, program(s!("cut"))?, program(s!("tell"))?];
        Ok(Self { root, look, find, cut, tell })
    }

    /// Records the count of a set, and its cut. What `barrier` is given stands between our programs, and behind them.
    ///
    /// # Safety
    /// An open list of compute or graphics; the tables, `ours` (empty but for the free places) and `told` are there.
    unsafe fn record(
        &self,
        list: &ID3D12GraphicsCommandList,
        work: &Work,
        [ours, told]: [u64; 2],
        barrier: impl Fn(Global),
    ) {
        let mut words = [work.places, work.programs, work.row * SUMS as u32, u32::from(work.cuts)].to_vec();
        words.extend(work.may);
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRoot32BitConstants(0, WORDS as u32, words.as_ptr().cast(), 0);
            for (n, at) in work.tables.into_iter().chain([ours, told]).enumerate() {
                list.SetComputeRootUnorderedAccessView(1 + n as u32, at);
            }
            let run = |program: &ID3D12PipelineState, groups| {
                list.SetPipelineState(program);
                list.Dispatch(groups, 1, 1);
            };
            barrier(BEFORE);
            run(&self.look, work.programs);
            if work.cuts {
                barrier(BETWEEN);
                run(&self.find, work.places.div_ceil(32 * 64));
                barrier(BETWEEN);
                run(&self.cut, work.programs);
                barrier(BEHIND);
            } else {
                barrier(BETWEEN);
            }
            run(&self.tell, EMPTIED.div_ceil(64));
        }
    }
}

/// The title has waited for what it wrote to these tables, but for reads alone: of its programs, and of the launches.
const READS: u32 = ACCESS_SHADER_RESOURCE | ACCESS_INDIRECT_ARGUMENT;
const BEFORE: Global = Global {
    sync: [SYNC_COMPUTE_SHADING | SYNC_EXECUTE_INDIRECT, SYNC_COMPUTE_SHADING],
    access: [ACCESS_UNORDERED_ACCESS | READS, ACCESS_UNORDERED_ACCESS],
};
const BETWEEN: Global = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
/// (And for the last of our own.)
const BEHIND: Global = Global {
    sync: [SYNC_COMPUTE_SHADING, SYNC_COMPUTE_SHADING | SYNC_EXECUTE_INDIRECT],
    access: [ACCESS_UNORDERED_ACCESS, ACCESS_UNORDERED_ACCESS | READS],
};

const SOURCE: &str = include_str!("ray_groups/cut.hlsl");
static LAYER: &str = "layer: groups of the ray hits";

struct Ours {
    programs: Programs,
    _ours: ID3D12Resource,
    _told: ID3D12Resource,
    ours: u64,
    told: u64,
    sums: *const u32,
}
// SAFETY: D3D12 objects are free-threaded, and the mapping is only read.
unsafe impl Send for Ours {}
// SAFETY: as above.
unsafe impl Sync for Ours {}

static OURS_MADE: OnceLock<Option<Ours>> = OnceLock::new();

fn ours() -> Option<&'static Ours> {
    OURS_MADE
        .get_or_init(|| {
            let host = host()?;
            let programs = Programs::make(&host.device, SOURCE)
                .inspect_err(|e| tracing::warn!(error = %e, "ray hits: no programs to count their groups"))
                .ok()?;
            // (Two queues, graphics and compute, each with sets of its own.)
            let ours = host.uav_buffer(crate::hostmem::Pool::Bind, OURS * u64::from(2 * AT_ONCE))?;
            let bytes = (4 * SUMS * KINDS * TIMES) as u64;
            let (told, data) = host.shared_buffer(crate::hostmem::Pool::Bind, bytes)?;
            crate::host::name(&ours, || "ray hits: places of the sets".into());
            crate::host::name(&told, || "ray hits: sums of the sets".into());
            // SAFETY: a fresh mapping of that many bytes, and live buffers.
            unsafe {
                std::ptr::write_bytes(data, 0, bytes as usize);
                let (at, told_at) = (ours.GetGPUVirtualAddress(), told.GetGPUVirtualAddress());
                Some(Ours { programs, _ours: ours, _told: told, ours: at, told: told_at, sums: data.cast() })
            }
        })
        .as_ref()
}

/// Ahead of a dispatch of `program` by the title's record at `launch`. True if our programs were recorded: the list's
/// compute root signature and pipeline are ours then.
pub(crate) fn launch(list: &HostList, on_list: &mut OnList, launch: u64, program: &str) -> bool {
    let Some(work) = on_list.launched(launch, program, crate::frame::current(), mode() == Mode::Cut) else {
        return false;
    };
    let Some(ours) = ours() else { return false };
    static NEXT: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
    let queue = usize::from(list.kind == crate::allocators::COMPUTE);
    let turn = NEXT[queue].fetch_add(1, Relaxed) % AT_ONCE + queue as u32 * AT_ONCE;
    crate::cardzones::own(list, LAYER);
    #[cfg(feature = "diagnostics")]
    list.note_op(|| format!("the groups of a set of ray hits counted (ours), cut: {}", work.cuts));
    let at = [ours.ours + OURS * u64::from(turn), ours.told];
    // SAFETY: an open list. The title's dispatches on it hold its tables until it is reset, ours live as long as the
    // process, and the record empties its part of them behind itself.
    unsafe { ours.programs.record(&list.list, &work, at, |global| crate::barriers::ours(list, global)) };
    list.note_gpu_work();
    true
}

/// What the card told of the first sets of a kind.
#[cfg(test)]
pub(crate) fn told_of(kind: usize) -> [u32; SUMS] {
    let ours = ours().expect("made");
    // SAFETY: within the mapping.
    std::array::from_fn(|n| unsafe { ours.sums.add(kind * TIMES * SUMS + n).read_volatile() })
}

/// Once a second, with the frames since the last time: the line, and what the next sets are cut by.
pub(crate) fn second(frames: f64) {
    if !on() {
        return;
    }
    let sums = OURS_MADE.get().and_then(Option::as_ref);
    let told = std::array::from_fn(|row| {
        // SAFETY: within the mapping, which lives as long as the process. The card may add to a sum meanwhile.
        std::array::from_fn(|n| sums.map_or(0, |ours| unsafe { ours.sums.add(row * SUMS + n).read_volatile() }))
    });
    static SAID_OFF: AtomicU64 = AtomicU64::new(0);
    let line = state().line(told, frames.max(1.0));
    // (In a menu there is nothing to say. Once, so that a log shows that it ran.)
    if let Some(line) = line.or_else(|| (SAID_OFF.fetch_add(1, Relaxed) == 0).then(|| "none sorted yet".to_owned())) {
        tracing::info!("ray hits, per frame (JAXE_RAY_GROUPS): {line}");
    }
}

impl State {
    fn line(&mut self, told: [[u32; SUMS]; KINDS * TIMES], frames: f64) -> Option<String> {
        use std::fmt::Write;
        let (mut line, mut all) = (String::new(), [0_u64; SUMS]);
        for (kind, name) in SAID.iter().enumerate() {
            let launches = std::mem::take(&mut self.launches[kind]);
            for time in 0..TIMES {
                let row = kind * TIMES + time;
                let before = std::mem::replace(&mut self.told[row], told[row]);
                let new: [u32; SUMS] = std::array::from_fn(|n| told[row][n].wrapping_sub(before[n]));
                let [sets, with_groups, sent, with_rays, after, rows, wrong, no_room] = new;
                if sets == 0 {
                    continue;
                }
                self.saves[row] = sent.saturating_sub(after) / sets;
                all.iter_mut().zip(new).for_each(|(all, n)| *all += u64::from(n));
                let of = |n: u32| f64::from(n) / f64::from(sets);
                let _ = write!(
                    line,
                    "{name} {}: {sets} sets counted, each {:.0} launches with groups, {:.0} rows, {:.0} groups, {:.0} with \
                     rays, {:.0} once cut ({wrong} not as known, {no_room} without room); ",
                    time + 1,
                    of(with_groups),
                    of(rows),
                    of(sent),
                    of(with_rays),
                    of(after),
                );
            }
            if launches != 0 {
                let _ = write!(line, "{name}: {:.0} launches a frame; ", f64::from(launches) / frames);
            }
        }
        let [not_sorted, not_known, not_own] = std::mem::take(&mut self.left);
        let elsewhere = std::mem::take(&mut self.elsewhere);
        if line.is_empty() && [not_sorted, not_known, not_own, elsewhere] == [0; 4] {
            return None;
        }
        let _ = write!(
            line,
            "in all {} groups counted, {} with rays, {} once cut; left alone: {not_sorted} sets sorted in another list, \
             {not_known} of other sizes, {not_own} not in the card's own memory, {elsewhere} launches of a set of another \
             list; since the start {} sets got rays behind their first launch, {} programs off the list were cut",
            all[2], all[3], all[4], self.late, self.astray,
        );
        Some(line)
    }
}
