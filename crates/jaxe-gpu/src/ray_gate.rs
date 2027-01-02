//! What a ray of ours into the title's own scene costs on this card: `JAXE_RAY_GATE=720`, `960`, `1440` or `all`.
//!
//! Path tracing stands or falls with that one number, so this measures it and changes nothing of the picture. Once a
//! frame, behind the title's own rays of mirrors ([`AFTER`]), where the card has the scene and all that belongs to it,
//! two programs run (`ray_gate/rays.hlsl`): one straight ray from the eye through each pixel, with the facing and the
//! base colour of what it meets; and from each of these places one ray more in a random direction, as most rays of a
//! path are. A picture of 1280 x 720, 1707 x 960 or 2560 x 1440 rays; with `all` the three take turns. The card's clock
//! stands before, between and behind the two.
//!
//! The log says every ten seconds what the last ten gave and, as its last line, all since the start: the mean and the
//! 99th percentile of each size, how many rays met something, and how large the scene is.
//!
//! **Whether they met the true scene.** A ray that meets another scene, or none, is fast and says nothing. So how far
//! each came is held against the picture. The title's rays of mirrors run once for each of three layers (car paint,
//! glass, water), at half the picture's size by default, and each begins with distances of its own: where a layer has no
//! pixel these say nothing. So the scene's depth is taken, which the same program asks whether a hit is in the picture,
//! and the layer's distances stand beside it. The log has the share within 2 and 10 percent, the middle of the ratios
//! and five pixels around the middle of the picture.
//!
//! **Whether the time can be true.** How far the rays came and how many triangles they looked at is counted. One picture
//! in [`TWICE`] sends its second rays twice more in a row: that has to take twice as long.
//!
//! `JAXE_RAY_GATE_REACH=8` ends the second rays after 8 m, `100` after 100 m, as for shade where things touch and for one
//! bounce. With `all` these two and no end take turns.
//!
//! `JAXE_RAY_GATE_SHOW=half` puts the colours over the right half of the picture, `all` over the whole, `bounce` those
//! of the second rays. Dark blue: nothing met. Magenta: a surface whose record has another layout. Yellow: one whose
//! texture was not found. Red: a ray that was cut. `apart` shows how the straight rays stand to the picture: green as
//! far, red nearer, blue farther.
//!
//! **Safe first.** These cards have hung in programs with rays. A ray looks at no more than 255 triangles that are not
//! solid and then ends, one without a length, a place or a direction is not sent, a slot of the view heap is read as a
//! texture only if the layer has made one there ([`crate::descriptor::host::SHIFT_TEXTURE`]), and no more than one
//! picture of rays is sent a frame. With less than a tenth of the view heap's own slots free it ends by itself: once
//! these are gone, draws are left out and the game goes down. (The first form of this lost 16 of them a frame.)
//!
//! Unset, nothing is made, kept or read.
//!
//! Where a hit's record, corners and texture are: the title's rays of mirrors as this repository has them, and for
//! plain index lists and the base texture Tequila v2.0.0 `shaders/pt/pt_scene.hlsli`, after larp-more-better 0.9.0
//! (both GPL-3.0-or-later).
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::s;

use crate::host::{Host, HostList, transition};
use crate::hostmem::Pool;

const SWITCH: &str = "JAXE_RAY_GATE";
const SHOW: &str = "JAXE_RAY_GATE_SHOW";
const REACH: &str = "JAXE_RAY_GATE_REACH";

/// The title's rays of mirrors: what ours need is bound for it.
pub(crate) const AFTER: &str = "6d7fe7745ab9c6d8";
/// Where its tables have that, as root parameter and dword: the structure of far things, the one of near things, the
/// camera, the distances of its layer, the scene's depth, the records of the triangles, the scene's numbers with the
/// near one's radius, and its constants.
pub(crate) const FAR: (u8, u32) = (1, 8);
pub(crate) const NEAR: (u8, u32) = (1, 32);
pub(crate) const CAMERA: (u8, u32) = (1, 48);
pub(crate) const DISTANCES: (u8, u32) = (1, 80);
pub(crate) const DEPTH: (u8, u32) = (0, 752);
pub(crate) const RECORDS: (u8, u32) = (0, 144);
pub(crate) const SCENE: (u8, u32) = (0, 200);
pub(crate) const SIZES_OF_LAYERS: (u8, u32) = (0, 1032);
/// The user data that says which layer a dispatch is for.
pub(crate) const LAYER: u32 = 6;
/// What of the camera and the scene's numbers is read.
pub(crate) const CAMERA_BYTES: u64 = 52;
pub(crate) const SCENE_BYTES: u64 = 1996;
const RECORD: u64 = 116;
/// A place of the title's materials that lies behind this is none.
const MATERIALS_MOST: u64 = 1 << 31;

const SIZES: [(&str, [u32; 2]); 3] = [("720", [1280, 720]), ("960", [1707, 960]), ("1440", [2560, 1440])];

/// The sizes `said` asks for, by their places in [`SIZES`].
fn sizes(said: &str) -> Vec<usize> {
    match said.trim().to_ascii_lowercase().as_str() {
        "all" => (0..SIZES.len()).collect(),
        one => SIZES.iter().position(|(name, [w, h])| *name == one || format!("{w}x{h}") == one).into_iter().collect(),
    }
}

/// Where the second rays end, in metres.
const REACHES: [f32; 3] = [8.0, 100.0, 10000.0];

/// The places in [`REACHES`] that `said` asks for.
fn reaches(said: &str) -> Vec<usize> {
    match said.trim().to_ascii_lowercase().as_str() {
        "8" => vec![0],
        "100" => vec![1],
        "all" => vec![0, 1, 2],
        _ => vec![2],
    }
}

fn reached() -> &'static [usize] {
    static REACHED: OnceLock<Vec<usize>> = OnceLock::new();
    REACHED.get_or_init(|| reaches(&std::env::var(REACH).unwrap_or_default()))
}

fn asked() -> &'static [usize] {
    static ASKED: OnceLock<Vec<usize>> = OnceLock::new();
    ASKED.get_or_init(|| {
        let said = std::env::var(SWITCH).unwrap_or_default();
        let sizes = sizes(&said);
        match said.trim() {
            "" | "0" | "off" => {}
            said if sizes.is_empty() => tracing::warn!("ray gate: {SWITCH}={said} is none of 720, 960, 1440 and all, nothing is measured"),
            said => tracing::info!("ray gate: on ({SWITCH}={said}), this costs frames and is for measuring only"),
        }
        sizes
    })
}

pub(crate) fn on() -> bool {
    !asked().is_empty()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Show {
    Half,
    All,
    Bounce,
    Apart,
}

fn show_as(said: &str) -> Option<Show> {
    match said.trim().to_ascii_lowercase().as_str() {
        "half" | "1" => Some(Show::Half),
        "all" => Some(Show::All),
        "bounce" => Some(Show::Bounce),
        "apart" => Some(Show::Apart),
        _ => None,
    }
}

fn shown() -> Option<Show> {
    static SHOWN: OnceLock<Option<Show>> = OnceLock::new();
    *SHOWN.get_or_init(|| on().then(|| std::env::var(SHOW).ok()).flatten().and_then(|said| show_as(&said)))
}

static MATERIALS: AtomicUsize = AtomicUsize::new(0);

/// `at`: where the title keeps the address of its materials, for the build whose places the above are. None: another one.
pub fn title(at: Option<usize>) {
    if !on() {
        return;
    }
    if let Some(at) = at {
        MATERIALS.store(at, Relaxed);
    } else {
        tracing::warn!("ray gate: not for this game build (1.0.2.1 only), nothing is measured");
    }
}

/// The title's buffer that holds the slots of every material's textures.
pub(crate) fn materials() -> Option<u64> {
    let from = MATERIALS.load(Relaxed);
    let mut at = [0u8; 8];
    (from != 0 && crate::host::read_into(from as *const u8, &mut at))
        .then(|| u64::from_le_bytes(at))
        .filter(|&at| at != 0)
}

/// How many instances each top level has that the title built, by its name.
static TOPS: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);

pub(crate) fn top_built(at: u64, instances: u32) {
    if on() {
        TOPS.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(at, instances);
    }
}

/// How large the scene is: the instances of the near and of the far structure, all structures, and their triangles.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Extent {
    near: u32,
    far: u32,
    structures: u64,
    triangles: u64,
}

pub(crate) fn extent(near: Option<u64>, far: Option<u64>) -> Extent {
    let tops = TOPS.lock().unwrap_or_else(PoisonError::into_inner);
    let of = |at: Option<u64>| at.and_then(|at| tops.as_ref()?.get(&at).copied()).unwrap_or(0);
    let (structures, triangles) = crate::rt::triangles_kept();
    Extent { near: of(near), far: of(far), structures, triangles }
}

/// What the programs read, as addresses of the card.
#[derive(Clone, Copy)]
pub(crate) struct Inputs {
    /// The structures, each with its instances' copies.
    pub(crate) near: (u64, u64),
    pub(crate) far: (u64, u64),
    pub(crate) corners: u64,
    /// With their bytes.
    pub(crate) records: (u64, u64),
    pub(crate) materials: (u64, u64),
    pub(crate) camera: u64,
    pub(crate) scene: u64,
    pub(crate) slots: u64,
    /// The view heap's slots of the scene's depth and of the layer's distances, with the part of these that is filled.
    pub(crate) depth: Option<u32>,
    pub(crate) layer: Option<(u32, [u32; 2])>,
}

/// The clock's four stands, then the numbers of `sums`, for each picture of rays under way.
const STAMPS: usize = 4;
const SUMS: usize = 128;
/// Of these: the counts, the steps of the ratios to the picture's ways, and the five pixels (see `rays.hlsl`).
const COUNTS: usize = 26;
const STEPS: std::ops::Range<usize> = 32..96;
const PIXELS: usize = 96;
/// The bytes of a place in the buffer the processor reads, and where the sums begin in it. The card's own buffer of the
/// sums has as many places of half the size.
const PLACE: u64 = 1024;
const SUMS_AT: u64 = PLACE / 2;
/// The bytes of a pixel in `found`.
const PIXEL: u64 = 20;
/// One picture in so many has its second rays sent twice more, to try the clock.
const TWICE: u64 = 17;
const PLACES: u32 = 16;

struct Made {
    root: ID3D12RootSignature,
    straight: ID3D12PipelineState,
    bounce: ID3D12PipelineState,
    sums: ID3D12PipelineState,
    found: ID3D12Resource,
    counted: ID3D12Resource,
    clock: ID3D12QueryHeap,
    back: ID3D12Resource,
    told: *mut u8,
}
// SAFETY: D3D12 objects are free-threaded; `told` is a mapping that stands for the run, whose places have one user each.
unsafe impl Send for Made {}
// SAFETY: as above.
unsafe impl Sync for Made {}

static STRAIGHT: &[u8] = include_bytes!("ray_gate/straight.dxil");
static BOUNCE: &[u8] = include_bytes!("ray_gate/bounce.dxil");
static COUNT: &[u8] = include_bytes!("ray_gate/sums.dxil");

impl Made {
    /// For pictures of up to `rays`; `back` and its mapping hold [`PLACES`] places.
    fn new(device: &ID3D12Device, [found, counted, back]: [ID3D12Resource; 3]) -> windows::core::Result<Made> {
        // SAFETY: the programs live for the run, and each has the same root signature in it.
        let root: ID3D12RootSignature = unsafe { device.CreateRootSignature(0, STRAIGHT) }?;
        let program = |code: &[u8]| {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // SAFETY: lent for the call.
                pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            // SAFETY: root signature and code live through the call.
            unsafe { device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) }
        };
        let [straight, bounce, sums] = [program(STRAIGHT)?, program(BOUNCE)?, program(COUNT)?];
        let desc = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: PLACES * STAMPS as u32, NodeMask: 0 };
        let (mut clock, mut told) = (None, std::ptr::null_mut());
        // SAFETY: plain creation, and the mapping of a buffer the processor reads.
        unsafe {
            device.CreateQueryHeap(&desc, &mut clock)?;
            back.Map(0, None, Some(&mut told))?;
        }
        let clock = clock.ok_or_else(windows::core::Error::empty)?;
        Ok(Made { root, straight, bounce, sums, found, counted, clock, back, told: told.cast() })
    }

    /// Records both programs for a picture of `size` rays into `list`, whose view heap is the title's; what the clock
    /// and the sums say goes to `place`. `reach`: where the second rays end. `twice`: they are sent twice more.
    ///
    /// # Safety
    /// `list` is open, all of `inputs` stand until it has run, and nobody else has `place`.
    unsafe fn record(&self, list: &ID3D12GraphicsCommandList, inputs: &Inputs, size: [u32; 2], frame: u32, place: u32, (reach, twice): (f32, bool)) {
        let first = place * STAMPS as u32;
        let to = u64::from(place) * PLACE;
        let (written, read) = (D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE);
        let (layer, grid) = inputs.layer.unwrap_or((u32::MAX, [1, 1]));
        let settings = [
            size[0],
            size[1],
            frame,
            (inputs.records.1 / RECORD) as u32,
            inputs.materials.1.min(MATERIALS_MOST) as u32,
            inputs.depth.unwrap_or(u32::MAX),
            layer,
            reach.to_bits(),
            grid[0],
            grid[1],
            0,
            0,
        ];
        // SAFETY: the caller's; the buffers and programs of ours stand for the run, and a picture of rays fits `found`.
        unsafe {
            list.ResourceBarrier(&[crate::rt::uav_barrier()]);
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRoot32BitConstants(0, settings.len() as u32, settings.as_ptr().cast(), 0);
            let reads = [inputs.near.0, inputs.far.0, inputs.records.0, inputs.materials.0, inputs.camera, inputs.scene, inputs.slots];
            for (i, at) in (1..).zip(reads) {
                list.SetComputeRootShaderResourceView(i, at);
            }
            let sums = self.counted.GetGPUVirtualAddress() + to / 2;
            let writes = [self.found.GetGPUVirtualAddress(), inputs.corners, inputs.near.1, inputs.far.1, sums];
            for (i, at) in (8..).zip(writes) {
                list.SetComputeRootUnorderedAccessView(i, at);
            }
            let groups = size.map(|n| n.div_ceil(8));
            list.EndQuery(&self.clock, D3D12_QUERY_TYPE_TIMESTAMP, first);
            for (i, program, times) in [(1, &self.straight, 1), (2, &self.bounce, 1), (3, &self.bounce, 2 * u32::from(twice)), (4, &self.sums, 1)] {
                list.SetPipelineState(program);
                for _ in 0..times {
                    list.Dispatch(groups[0], groups[1], 1);
                    list.ResourceBarrier(&[crate::rt::uav_barrier()]);
                }
                if i < STAMPS as u32 {
                    list.EndQuery(&self.clock, D3D12_QUERY_TYPE_TIMESTAMP, first + i);
                }
            }
            list.ResourceBarrier(&[transition(&self.counted, written, read)]);
            list.CopyBufferRegion(&self.back, to + SUMS_AT, &self.counted, to / 2, SUMS as u64 * 4);
            list.ResourceBarrier(&[transition(&self.counted, read, written)]);
            list.ResolveQueryData(&self.clock, D3D12_QUERY_TYPE_TIMESTAMP, first, STAMPS as u32, &self.back, to);
        }
    }

    /// What the clock and the sums said in `place`.
    fn read(&self, place: u32) -> ([u64; STAMPS], [u32; SUMS]) {
        // SAFETY: inside the mapping; the card has written the place, or never will.
        unsafe {
            let at = self.told.add(place as usize * PLACE as usize);
            (at.cast::<[u64; STAMPS]>().read_volatile(), at.add(SUMS_AT as usize).cast::<[u32; SUMS]>().read_volatile())
        }
    }

    fn forget(&self, place: u32) {
        // SAFETY: as in `read`.
        unsafe { self.told.add(place as usize * PLACE as usize).cast::<[u64; STAMPS]>().write_volatile([0; STAMPS]) };
    }
}

/// Made on a thread of its own, as the driver takes its time for programs with rays.
static MADE: OnceLock<Option<Made>> = OnceLock::new();

fn made() -> Option<&'static Made> {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let make = || {
            let began = Instant::now();
            let made = make().unwrap_or_else(|why| {
                tracing::warn!("ray gate: nothing is measured: {why}");
                None
            });
            if made.is_some() {
                tracing::info!("ray gate: programs made in {:.1} s", began.elapsed().as_secs_f64());
            }
            let _ = MADE.set(made);
        };
        if std::thread::Builder::new().name("ray gate".into()).spawn(make).is_err() {
            let _ = MADE.set(None);
        }
    });
    MADE.get()?.as_ref()
}

fn make() -> Result<Option<Made>, String> {
    let Some(host) = crate::host::host() else { return Ok(None) };
    let rays = asked().iter().map(|&i| SIZES[i].1).map(|[w, h]| u64::from(w) * u64::from(h)).max().unwrap_or(1);
    let buffers = || {
        let found = host.uav_buffer(Pool::RayTracing, rays * PIXEL)?;
        let counted = host.uav_buffer(Pool::RayTracing, u64::from(PLACES) * PLACE / 2)?;
        Some([found, counted, host.read_back_buffer(Pool::RayTracing, u64::from(PLACES) * PLACE)?])
    };
    let buffers = buffers().ok_or("no memory for its buffers")?;
    Made::new(&host.device, buffers).map(Some).map_err(|e| format!("its programs cannot be made: {e}"))
}

/// The pictures of rays under way: a bit for each place.
static UNDER_WAY: AtomicU32 = AtomicU32::new(0);
/// The sums of each place when it was read last: the card adds to them for ever.
static BEFORE: Mutex<[[u32; SUMS]; PLACES as usize]> = Mutex::new([[0; SUMS]; PLACES as usize]);

fn take_place(places: &AtomicU32) -> Option<u32> {
    let taken = places.fetch_update(Relaxed, Relaxed, |bits| (bits.trailing_ones() < PLACES).then(|| bits | bits + 1));
    taken.ok().map(u32::trailing_ones)
}

/// A picture of rays on a list. Let go once the list has run, or never will.
struct Shot {
    made: &'static Made,
    place: u32,
    kind: Kind,
    twice: bool,
    tick: f64,
    extent: Extent,
}

/// The places of a picture's size and of its second rays' end.
type Kind = (usize, usize);

impl Drop for Shot {
    fn drop(&mut self) {
        let (stamps, sums) = self.made.read(self.place);
        let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
        let before = &mut before[self.place as usize];
        if let Some(ms) = spans(stamps, self.tick) {
            // The pixels are written anew each time.
            let new: [u32; SUMS] = std::array::from_fn(|i| if i < PIXELS { sums[i].wrapping_sub(before[i]) } else { sums[i] });
            *before = sums;
            landed(self.kind, ms, self.twice, new, self.extent);
        }
        UNDER_WAY.fetch_and(!(1 << self.place), Relaxed);
    }
}

/// Between the clock's stands, in milliseconds. None if the card never came by.
fn spans(stamps: [u64; STAMPS], tick: f64) -> Option<[f64; STAMPS - 1]> {
    let is_whole = stamps[0] != 0 && stamps.is_sorted();
    is_whole.then(|| std::array::from_fn(|i| (stamps[i + 1] - stamps[i]) as f64 * tick))
}

/// Times in steps of 10 microseconds up to 80 ms, all longer ones in the last.
#[derive(Clone)]
struct Times {
    steps: Box<[u32; 8000]>,
    count: u32,
    sum: f64,
}

impl Times {
    fn new() -> Times {
        Times { steps: Box::new([0; 8000]), count: 0, sum: 0.0 }
    }

    fn add(&mut self, ms: f64) {
        self.steps[((ms * 100.0) as usize).min(7999)] += 1;
        self.count += 1;
        self.sum += ms;
    }

    fn mean(&self) -> f64 {
        self.sum / f64::from(self.count.max(1))
    }

    /// As much or less took `share` of them.
    fn within(&self, share: f64) -> f64 {
        let wanted = (f64::from(self.count) * share).ceil().max(1.0) as u32;
        let mut seen = 0;
        let at = self.steps.iter().position(|n| {
            seen += n;
            seen >= wanted
        });
        at.map_or(0.0, |at| (at + 1) as f64 / 100.0)
    }
}

/// What the pictures of one kind gave.
#[derive(Clone)]
struct Tally {
    straight: Times,
    bounce: Times,
    /// The time of the second rays sent twice more, as a multiple of the same picture's single time: their sum, and how
    /// many.
    twice: (f64, u32),
    sums: [u64; PIXELS],
}

impl Tally {
    fn new() -> Tally {
        Tally { straight: Times::new(), bounce: Times::new(), twice: (0.0, 0), sums: [0; PIXELS] }
    }

    fn add(&mut self, [straight, bounce, again]: [f64; STAMPS - 1], twice: bool, sums: &[u32; SUMS]) {
        self.straight.add(straight);
        self.bounce.add(bounce);
        if twice && bounce > 0.0 {
            self.twice = (self.twice.0 + again / bounce, self.twice.1 + 1);
        }
        self.sums.iter_mut().zip(sums).for_each(|(sum, n)| *sum += u64::from(*n));
    }

    /// The middle one of the ratios to the picture's ways, none without any.
    fn ratio(&self) -> Option<f64> {
        let steps = &self.sums[STEPS];
        let half = steps.iter().sum::<u64>().div_ceil(2);
        let mut seen = 0;
        let at = steps.iter().position(|n| {
            seen += n;
            seen >= half && half != 0
        })?;
        Some(2f64.powf((at as f64 + 0.5) / 16.0 - 2.0))
    }

    fn told(&self, (size, reach): Kind) -> String {
        let [w, h] = SIZES[size].1;
        let rays = f64::from(w) * f64::from(h) * f64::from(self.straight.count);
        let of = |part: u64, whole: f64| if whole > 0.0 { 100.0 * part as f64 / whole } else { 0.0 };
        let [
            met, far, cut, colour, layout, texture, again, cut_again, asked, same, near_to, asked_layer, same_layer, in_1, in_8, in_100, in_500,
            next_1, next_8, next_100, next_500, looked, looked_16, looked_again, looked_again_16, missed,
        ] = std::array::from_fn::<u64, COUNTS, _>(|i| self.sums[i]);
        let (m, n) = (met as f64, again as f64);
        let until = if REACHES[reach] < 10000.0 { format!(" up to {} m", REACHES[reach]) } else { String::new() };
        let twice = match self.twice {
            (_, 0) => "not tried".to_owned(),
            (sum, count) => format!("{:.2}", sum / f64::from(count)),
        };
        format!(
            "{w} x {h}: straight {:.2} ms, p99 {:.2}; bounce{until} {:.2} ms, p99 {:.2} ({} frames), twice the bounce takes {twice} times as long. \
             Met {:.1} %, {:.1} % of them far, cut {:.2} %; colour {:.1} %, other layout {:.1} %, no texture {:.1} %; bounces met {:.1} %, cut {:.2} %. \
             Against the scene's depth: within 2 % {:.1} %, within 10 % {:.1} %, middle ratio {}, {:.1} % of the rays missed what the picture has; \
             against the layer's distances within 2 % {:.1} % of the {:.1} % that have one. \
             Ways under 1, 8, 100, 500 m: {:.1}, {:.1}, {:.1}, {:.1} %, of bounces {:.1}, {:.1}, {:.1}, {:.1} %. \
             Looked at a triangle that is not solid {:.1} %, at 16 and more {:.1} %, bounces {:.1} and {:.1} %",
            self.straight.mean(),
            self.straight.within(0.99),
            self.bounce.mean(),
            self.bounce.within(0.99),
            self.straight.count,
            of(met, rays),
            of(far, m),
            of(cut, rays),
            of(colour, m),
            of(layout, m),
            of(texture, m),
            of(again, m),
            of(cut_again, m),
            of(same, asked as f64),
            of(near_to, asked as f64),
            self.ratio().map_or("none".to_owned(), |ratio| format!("{ratio:.2}")),
            of(missed, rays),
            of(same_layer, asked_layer as f64),
            of(asked_layer, m),
            of(in_1, m),
            of(in_8, m),
            of(in_100, m),
            of(in_500, m),
            of(next_1, n),
            of(next_8, n),
            of(next_100, n),
            of(next_500, n),
            of(looked, rays),
            of(looked_16, rays),
            of(looked_again, m),
            of(looked_again_16, m),
        )
    }
}

/// The five pixels: ours, the scene's and the layer's way, in metres.
fn pixels(sums: &[u32; SUMS]) -> String {
    let way = |at: usize| f32::from_bits(sums[at]);
    let one = |(i, name): (usize, &str)| format!("{name} {:.2} / {:.2} / {:.2}", way(PIXELS + 3 * i), way(PIXELS + 3 * i + 1), way(PIXELS + 3 * i + 2));
    ["middle", "left", "right", "above", "below"].into_iter().enumerate().map(one).collect::<Vec<_>>().join(", ")
}

const KINDS: usize = SIZES.len() * REACHES.len();

struct Told {
    since: Instant,
    last: [Tally; KINDS],
    all: [Tally; KINDS],
}

static TOLD: Mutex<Option<Told>> = Mutex::new(None);
const EVERY: Duration = Duration::from_secs(10);

fn landed((size, reach): Kind, ms: [f64; STAMPS - 1], twice: bool, sums: [u32; SUMS], extent: Extent) {
    let mut told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    let new = || std::array::from_fn(|_| Tally::new());
    let told = told.get_or_insert_with(|| Told { since: Instant::now(), last: new(), all: new() });
    for tally in [&mut told.last, &mut told.all] {
        tally[size * REACHES.len() + reach].add(ms, twice, &sums);
    }
    if told.since.elapsed() < EVERY {
        return;
    }
    let lines = |tallies: &[Tally]| {
        let any = tallies.iter().enumerate().filter(|(_, t)| t.straight.count != 0);
        any.map(|(kind, t)| t.told((kind / REACHES.len(), kind % REACHES.len()))).collect::<Vec<_>>()
    };
    for line in lines(&told.last) {
        tracing::info!("ray gate, last {} s: {line}", told.since.elapsed().as_secs());
    }
    tracing::info!("ray gate, five pixels, ours / the scene's depth / the layer's distance in m: {}", pixels(&sums));
    let Extent { near, far, structures, triangles } = extent;
    tracing::info!(
        "ray gate, since the start: {}. The scene: {near} things near, {far} far, {structures} structures of {triangles} triangles. \
         Of the view heap's {} own slots at least {} were free",
        lines(&told.all).join(" | "),
        FREE[1].load(Relaxed),
        FREE[0].swap(u32::MAX, Relaxed)
    );
    (told.since, told.last) = (Instant::now(), new());
}

/// A view of a texture in words: the size of its first level, its format, and which level of the texture that is.
pub(crate) fn texture_told(view: &crate::descriptor::View, texture: &ID3D12Resource) -> String {
    use crate::descriptor::View;
    // SAFETY: a plain query of a live texture.
    let desc = unsafe { texture.GetDesc() };
    let (format, level) = match view {
        View::Shader(_, Some(words)) => (words[0], words[4]),
        View::Placed(false, _, words) => (words[0], words[4]),
        _ => (0, 0),
    };
    let [w, h] = [desc.Width as u32, desc.Height].map(|n| (n >> level.min(31)).max(1));
    format!("{w} x {h}, format {} read as {format}, level {level} of {}", desc.Format.0, desc.MipLevels)
}

/// The sizes of a layer, from its two rows of the title's constants: the grid of its rays and the picture's.
pub(crate) fn grid(rows: [[u32; 2]; 2]) -> Option<[[u32; 2]; 2]> {
    let sizes = rows.map(|row| row.map(f32::from_bits));
    let is_sound = |n: &f32| (1.0..=16384.0).contains(n);
    sizes.iter().flatten().all(is_sound).then(|| sizes.map(|row| row.map(|n| n as u32)))
}

static SEEN: AtomicU32 = AtomicU32::new(0);

pub(crate) fn is_seen(layer: u32) -> bool {
    SEEN.load(Relaxed) & 1 << layer.min(31) != 0
}

/// Says of each layer once what it is and what its rays begin with.
pub(crate) fn layer_seen(layer: u32, what: impl FnOnce() -> String) {
    let bit = 1 << layer.min(31);
    if SEEN.fetch_or(bit, Relaxed) & bit == 0 {
        let name = ["car paint and wet ground", "glass", "water"].get(layer as usize).unwrap_or(&"not known");
        tracing::info!("ray gate: the title's layer {layer} ({name}): {}", what());
    }
}

static ENDED: AtomicBool = AtomicBool::new(false);
/// The fewest free slots of the view heap since the log said it last, and how many there are.
static FREE: [AtomicU32; 2] = [AtomicU32::new(u32::MAX), AtomicU32::new(0)];

/// Whether the view heap has room for our views, with `free` of `all` slots. Once it has not, nothing is sent any more.
pub(crate) fn has_room([free, all]: [u32; 2]) -> bool {
    FREE[0].fetch_min(free, Relaxed);
    FREE[1].store(all, Relaxed);
    if free >= all / 10 {
        return true;
    }
    if !ENDED.swap(true, Relaxed) {
        tracing::warn!("ray gate: ended by itself, only {free} of the view heap's {all} own slots are free. What was measured before stands");
    }
    false
}

/// Whether a picture of rays is due on a list now: one a frame, once its programs stand.
pub(crate) fn due() -> bool {
    static LAST: AtomicU64 = AtomicU64::new(u64::MAX);
    if !on() || ENDED.load(Relaxed) || MATERIALS.load(Relaxed) == 0 || made().is_none() {
        return false;
    }
    let now = crate::frame::current();
    LAST.swap(now, Relaxed) != now
}

/// A frame without rays of ours, for `missing` is not bound for the title's. Each once.
pub(crate) fn without(missing: &'static str) {
    static SAID: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    if !said.contains(&missing) {
        said.push(missing);
        tracing::warn!("ray gate: a frame without rays of ours, missing: {missing} (said once)");
    }
}

/// Sends this frame's picture of rays. `list` has another compute program and root signature then.
pub(crate) fn send(list: &HostList, inputs: &Inputs, extent: Extent) -> bool {
    let (Some(host), Some(made)) = (crate::host::host(), made()) else { return false };
    let queue = if list.kind == crate::allocators::DIRECT { crate::queues::GRAPHICS } else { crate::queues::COMPUTE };
    static TICKS: [OnceLock<Option<f64>>; 2] = [const { OnceLock::new() }; 2];
    let tick = TICKS[queue].get_or_init(|| host.queue_clock(queue).map(|(_, a_second)| 1000.0 / a_second as f64));
    let Some(tick) = *tick else { return false };
    let Some(place) = take_place(&UNDER_WAY) else { return false };
    let frame = crate::frame::current();
    let turn = frame as usize;
    let size = asked()[turn % asked().len()];
    let reach = reached()[turn / asked().len() % reached().len()];
    // (A number that has no part in the turns above, so each kind gets its share.)
    let twice = SENT.fetch_add(1, Relaxed) % TWICE == 0;
    made.forget(place);
    crate::cardzones::own(list, "layer: ray gate");
    list.note_gpu_work();
    // SAFETY: the list is open, holds what the inputs name, and the place is this picture's until the list has run.
    unsafe { made.record(&list.list, inputs, SIZES[size].1, frame as u32, place, (REACHES[reach], twice)) };
    list.hold(Box::new(Shot { made, place, kind: (size, reach), twice, tick, extent }));
    if NEWEST.swap(size as u32 + 1, Relaxed) == 0 {
        let Inputs { records, materials, depth, .. } = inputs;
        tracing::info!(
            "ray gate: the first rays are sent on queue {queue}: {} records, {} bytes of materials, the scene's depth {}",
            records.1 / RECORD,
            materials.1,
            if depth.is_some() { "is there" } else { "is missing, so nothing tells whether the rays met the true scene" }
        );
    }
    true
}

static SENT: AtomicU64 = AtomicU64::new(0);

/// The size of the newest picture of rays and one, 0 before the first.
static NEWEST: AtomicU32 = AtomicU32::new(0);

const OVER: &str = r#"
#define ROOT "RootConstants(num32BitConstants = 4, b0), SRV(t0)"
cbuffer Settings : register(b0) { uint2 Size; uint Word; float From; };
ByteAddressBuffer Found : register(t0);
[RootSignature(ROOT)]
void corner(uint id : SV_VertexID, out float4 at : SV_Position, out float2 uv : TEXCOORD)
{
    uv = float2(id << 1 & 2, id & 2);
    at = float4(uv * float2(2.0f, -2.0f) + float2(-1.0f, 1.0f), 0.0f, 1.0f);
}
[RootSignature(ROOT)]
float4 shade(float4 at : SV_Position, float2 uv : TEXCOORD) : SV_Target
{
    if (uv.x < From) discard;
    const uint2 pixel = min(uint2(uv * float2(Size)), Size - 1u);
    const uint word = Found.Load(20u * (pixel.y * Size.x + pixel.x) + Word), met = word >> 24u;
    if ((met & 16u) != 0u) return float4(1.0f, 0.0f, 0.0f, 1.0f);
    if ((met & 3u) == 0u) return float4(0.05f, 0.05f, 0.3f, 1.0f);
    if ((met & 3u) == 2u) return float4(1.0f, 0.0f, 1.0f, 1.0f);
    if ((met & 3u) == 3u) return float4(1.0f, 1.0f, 0.0f, 1.0f);
    const float3 kept = float3(word & 255u, word >> 8u & 255u, word >> 16u & 255u) / 255.0f;
    return float4(pow(kept * kept, 1.0f / 2.2f), 1.0f);
}
"#;

fn over(device: &ID3D12Device, format: DXGI_FORMAT) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let code = |entry, profile| crate::host::compile(OVER, entry, profile);
    let (corner, shade) = (code(s!("corner"), s!("vs_5_1"))?, code(s!("shade"), s!("ps_5_1"))?);
    let program = |code: &Vec<u8>| D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() };
    // SAFETY: the programs and the root signature live through the calls.
    unsafe {
        let root: ID3D12RootSignature = device.CreateRootSignature(0, &corner)?;
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            VS: program(&corner),
            PS: program(&shade),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        desc.RTVFormats[0] = format;
        desc.BlendState.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        let pso = device.CreateGraphicsPipelineState(&desc)?;
        Ok((root, pso))
    }
}

/// Whether [`show`] has something to put over the picture.
pub(crate) fn showing() -> bool {
    shown().is_some() && NEWEST.load(Relaxed) != 0
}

/// The newest picture of rays over `back`, which is a render target of `width` x `height`. `list` is one of the layer's.
pub(crate) fn show(host: &Host, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource, format: DXGI_FORMAT, width: u32, height: u32) {
    static PROGRAMS: Mutex<Vec<(DXGI_FORMAT, Option<(ID3D12RootSignature, ID3D12PipelineState)>)>> = Mutex::new(Vec::new());
    let (Some(shown), Some(made), size @ 1..) = (shown(), made(), NEWEST.load(Relaxed)) else { return };
    let mut programs = PROGRAMS.lock().unwrap_or_else(PoisonError::into_inner);
    if !programs.iter().any(|p| p.0 == format) {
        let program = over(&host.device, format).inspect_err(|e| tracing::warn!("ray gate: its colours cannot be shown: {e}"));
        programs.push((format, program.ok()));
    }
    let Some((root, pso)) = programs.iter().find(|p| p.0 == format).and_then(|p| p.1.as_ref()) else { return };
    let [w, h] = SIZES[size as usize - 1].1;
    let word = match shown {
        Show::Apart => 4,
        Show::Bounce => 12,
        Show::Half | Show::All => 8,
    };
    let from = if shown == Show::Half { 0.5f32 } else { 0.0 };
    let target = host.rtv(0, Some(back), None);
    // SAFETY: an open list of ours; the programs and the buffer stand for the run, and the picture is as said.
    unsafe {
        list.ResourceBarrier(&[crate::rt::uav_barrier()]);
        list.SetGraphicsRootSignature(root);
        list.SetPipelineState(pso);
        list.SetGraphicsRoot32BitConstants(0, 4, [w, h, word, from.to_bits()].as_ptr().cast(), 0);
        list.SetGraphicsRootShaderResourceView(1, made.found.GetGPUVirtualAddress());
        list.OMSetRenderTargets(1, Some(&target), false, None);
        list.RSSetViewports(&[D3D12_VIEWPORT { Width: width as f32, Height: height as f32, MaxDepth: 1.0, ..Default::default() }]);
        list.RSSetScissorRects(&[windows::Win32::Foundation::RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 }]);
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(4));
        list.DrawInstanced(3, 1, 0, 0);
    }
}

#[cfg(test)]
mod tests;
