//! `JAXE_STEADY_GLOW=1`: lamps whose glow goes smoothly from one frame to the next, with FSR.
//!
//! The filament of a car's lamp is smaller than a texel and some ten thousand times as bright as the street. Each
//! frame's jitter catches another part of it, and FSR leaves some of that in its picture: hardly to be seen in the lamp
//! itself. But the title's bloom, and the star of rays about a lamp, are made of that picture halved by a filter that
//! weighs each texel by one over its light ([`HALVES`]). For a lamp of a few texels a step of a seventh in the picture
//! is one of a half and more behind the filter, and the star pulses.
//!
//! So behind that filter each lamp's light is followed from frame to frame by the title's motion vectors, and its bright
//! texels are made a little brighter or darker for a smooth course (`steady_glow.hlsl`). What is not bright, or bright
//! far around as a sky, stays as it is, and so does FSR's picture. A lamp that is switched on or comes out from behind
//! something is at its new light within some twenty frames.
//!
//! The title halves the picture twice a frame: what it measures its exposure from, and the glow that is seen. Each has
//! its lamps followed by itself.
//!
//! Cause, way and numbers are hustler-amd's (Qempie, 2c18bfe3, `crates/hustler-pc/src/render/steady_glow.rs`,
//! GPL-3.0-or-later). There it is on for every card with FSR. Here the cells are buffers, and the halved picture is
//! changed where it lies.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};

use jaxe_shader::{ResourceType, RootType, UsedResource};
use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};
use windows::core::{PCSTR, s};

use crate::barriers;
use crate::host::{HostList, host};
use crate::hostmem::Pool;
use crate::reflection::{convert, table_texture};

#[cfg(test)]
mod tests;

pub(crate) fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_STEADY_GLOW").is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true"));
        if on {
            tracing::info!("the glow of lamps is kept steady behind FSR (JAXE_STEADY_GLOW)");
        }
        on
    })
}

/// The title's programs that halve the picture for its bloom: `CS_BloomDownsampleKaris`, `...WithOpticalMask` (the glow
/// that is seen) and `...TAAHistory`.
const HALVES: [&str; 3] = ["93cbd0fbe56c13e3", "84cab312955c0693", "78f54f95839e3adf"];
/// Of their table 1, in dwords: the picture, what is made of it, their constants.
const PICTURE: u32 = 8;
const HALF: u32 = 16;
const CONSTANTS: u32 = 32;

/// The side of a cell of FSR's picture whose motion is kept, and of the halved one the light is summed in.
const SEEN: u32 = 8;
const CELL: u32 = 4;
/// What is brighter is a lamp's, where the filter's weight is one over (one and the light).
const LIMIT: f32 = 3.0;
/// How much of the way to the light it has now a lamp goes each frame.
const FORGET: f32 = 0.12;
/// The most a lamp is made brighter or darker by.
const FARTHEST: f32 = 2.5;

const MOVES: usize = 0;
const GATHER: usize = 1;
const ACROSS: usize = 2;
const DOWN: usize = 3;
const FOLLOW: usize = 4;
const BACK: usize = 5;
const ENTRIES: [PCSTR; 6] = [s!("moves"), s!("gather"), s!("across"), s!("down"), s!("follow"), s!("back")];

/// `Settings` of the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct Settings {
    shown: [u32; 2],
    cells: [u32; 2],
    drawn: [u32; 2],
    scale: [f32; 2],
    limit: f32,
    forget: f32,
    farthest: f32,
    fresh: u32,
}

/// Which of the [`HALVES`] the program `hash` is.
pub(crate) fn halves(hash: &str) -> Option<usize> {
    HALVES.iter().position(|h| *h == hash)
}

/// The limit in what the filter gives out, by its constants: what it multiplies the colours by, and the light it weighs
/// with.
fn limit_behind(words: [f32; 8]) -> f32 {
    let [r, g, b, _, _, _, _, weighs] = words;
    let tint = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let sound = |v: f32| if v.is_finite() && (1e-4..1e4).contains(&v) { v } else { 1.0 };
    LIMIT * sound(tint) / sound(weighs)
}

/// Which pictures the halved ones belong to. All of it goes by the order of recording, which may not be that of running
/// by one frame.
#[derive(Default)]
struct Course {
    /// Of each of the [`HALVES`]: those so far, pictures whose halving is still to come (a frame has one of each), and
    /// whether what is known of its lamps is of no use.
    frames: [u32; HALVES.len()],
    due: [u32; HALVES.len()],
    fresh: [bool; HALVES.len()],
}

impl Course {
    fn picture(&mut self, reset: bool) {
        self.due = self.due.map(|due| (due + 1).min(2));
        self.fresh = self.fresh.map(|fresh| fresh || reset);
    }

    /// The `of`th halving of the newest picture: whose turn it is of the two buffers of what is known, and whether the
    /// other one holds a frame before. None if that picture had its halving.
    fn halving(&mut self, of: usize) -> Option<(usize, bool)> {
        self.due[of] = self.due[of].checked_sub(1)?;
        let (turn, fresh) = (self.frames[of] as usize % 2, self.fresh[of] || self.frames[of] == 0);
        self.frames[of] = self.frames[of].wrapping_add(1).max(1);
        self.fresh[of] = false;
        Some((turn, fresh))
    }
}

/// For pictures of one size. (The lists that use its buffers and programs hold them.)
struct Steady {
    root: ID3D12RootSignature,
    programs: Vec<ID3D12PipelineState>,
    /// FSR's picture, and the half of it.
    shown: [u32; 2],
    halved: [u32; 2],
    seen: [u32; 2],
    cells: [u32; 2],
    moves: ID3D12Resource,
    light: ID3D12Resource,
    across: ID3D12Resource,
    blurred: ID3D12Resource,
    known: [[ID3D12Resource; 2]; HALVES.len()],
    course: Course,
}

static STEADY: Mutex<Option<Steady>> = Mutex::new(None);
static REFUSED: AtomicBool = AtomicBool::new(false);

/// Says of each halving of another kind once what it is.
fn tell(what: String) {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    let said = said.get_or_insert_default();
    if said.len() < 24 && !said.contains(&what) {
        tracing::info!("steady glow: {what}");
        said.insert(what);
    }
}

fn extent(texture: &ID3D12Resource) -> [u32; 2] {
    // SAFETY: a plain query of a live texture.
    let desc = unsafe { texture.GetDesc() };
    [desc.Width as u32, desc.Height]
}

/// What a view of a texture of this format is read as.
fn read_as(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R16G16_TYPELESS => DXGI_FORMAT_R16G16_FLOAT,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        other => other,
    }
}

/// Whether the card's shaders can read and write a view of `format` in place.
fn in_place(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: format, ..Default::default() };
    // SAFETY: the query fills the matching structure.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32)
    };
    asked.is_ok()
        && support.Support2.contains(D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD | D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE)
}

impl Steady {
    fn new(shown: [u32; 2]) -> windows::core::Result<Steady> {
        let none = || windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY);
        let host = host().ok_or_else(none)?;
        let source = include_str!("steady_glow.hlsl");
        let codes = ENTRIES.iter().map(|entry| crate::host::compile(source, *entry, s!("cs_5_1"))).collect::<Result<Vec<_>, _>>()?;
        // SAFETY: programs of ours, all with the same root signature in them.
        let root: ID3D12RootSignature = unsafe { host.device.CreateRootSignature(0, &codes[0]) }?;
        let program = |code: &Vec<u8>| {
            let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                // SAFETY: lent for the call.
                pRootSignature: unsafe { std::mem::transmute_copy(&root) },
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            // SAFETY: root signature and code live through the call.
            unsafe { host.device.CreateComputePipelineState::<ID3D12PipelineState>(&desc) }
        };
        let programs = codes.iter().map(program).collect::<Result<_, _>>()?;
        let halved = shown.map(|n| (n / 2).max(1));
        let (seen, cells) = (shown.map(|n| n.div_ceil(SEEN)), halved.map(|n| n.div_ceil(CELL)));
        let buffer = |[w, h]: [u32; 2], bytes: u64| {
            host.uav_buffer(Pool::Bind, u64::from(w) * u64::from(h) * bytes).ok_or_else(none)
        };
        let pair = || Ok::<_, windows::core::Error>([buffer(cells, 16)?, buffer(cells, 16)?]);
        Ok(Steady {
            root: root.clone(),
            programs,
            shown,
            halved,
            seen,
            cells,
            moves: buffer(seen, 8)?,
            light: buffer(cells, 16)?,
            across: buffer(cells, 8)?,
            blurred: buffer(cells, 8)?,
            known: [pair()?, pair()?, pair()?],
            course: Course::default(),
        })
    }

    /// Records the passes `which` in their order, each behind the writes of those before it, with views of `read` (two
    /// textures that shaders read) and `half` (one they write).
    fn record(
        &self,
        list: &HostList,
        which: &[usize],
        read: [Option<&ID3D12Resource>; 2],
        half: Option<&ID3D12Resource>,
        known: [&ID3D12Resource; 2],
        settings: Settings,
    ) -> bool {
        let Some(device) = host().map(|h| &h.device) else { return false };
        let Ok((heap, slot)) = convert::views_slot(list, device) else { return false };
        list.keep(&heap);
        list.keep(&self.root);
        for texture in read.into_iter().chain([half]).flatten() {
            list.keep(texture);
        }
        let buffers = [&self.moves, &self.light, &self.across, &self.blurred, known[0], known[1]];
        for buffer in buffers {
            list.keep(buffer);
        }
        let cmd = &list.list;
        barriers::compute_uav_wait(list);
        // SAFETY: an open list; three views of a slot of this list's own; textures in the layouts their views need and
        // buffers that hold every cell, all kept until the list has run.
        unsafe {
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let at = convert::slot_offset(slot, step);
            let (mut cpu, mut gpu) = (heap.GetCPUDescriptorHandleForHeapStart(), heap.GetGPUDescriptorHandleForHeapStart());
            (cpu.ptr, gpu.ptr) = (cpu.ptr + at, gpu.ptr + at as u64);
            for texture in read {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: texture.map_or(DXGI_FORMAT_R16G16B16A16_FLOAT, |t| read_as(t.GetDesc().Format)),
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
                    },
                };
                device.CreateShaderResourceView(texture, Some(&desc), cpu);
                cpu.ptr += step;
            }
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: half.map_or(DXGI_FORMAT_R16G16B16A16_FLOAT, |t| read_as(t.GetDesc().Format)),
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            device.CreateUnorderedAccessView(half, None, Some(&desc), cpu);
            cmd.SetDescriptorHeaps(&[Some(heap)]);
            cmd.SetComputeRootSignature(&self.root);
            let words = (size_of::<Settings>() / 4) as u32;
            cmd.SetComputeRoot32BitConstants(0, words, std::ptr::from_ref(&settings).cast(), 0);
            cmd.SetComputeRootDescriptorTable(1, gpu);
            for (i, buffer) in (2..).zip(buffers) {
                cmd.SetComputeRootUnorderedAccessView(i, buffer.GetGPUVirtualAddress());
            }
            for &pass in which {
                list.keep(&self.programs[pass]);
                cmd.SetPipelineState(&self.programs[pass]);
                let [w, h] = if pass == BACK { settings.shown } else { settings.cells };
                cmd.Dispatch(w.div_ceil(8), h.div_ceil(8), 1);
                barriers::compute_uav_wait(list);
            }
        }
        true
    }

    /// How what FSR has just made moves.
    fn moved(&mut self, list: &HostList, output: &ID3D12Resource, motion: &ID3D12Resource, drawn: [u32; 2], scale: [f32; 2], reset: bool) {
        let settings = Settings {
            shown: self.shown,
            cells: self.seen,
            drawn,
            scale,
            limit: 1.0,
            forget: 0.0,
            farthest: 0.0,
            fresh: 0,
        };
        // FSR leaves its picture to be written by shaders.
        let [there, back] = barriers::around(output, [0; 6], barriers::LAYOUT_UNORDERED_ACCESS, barriers::ACCESS_SHADER_RESOURCE);
        barriers::record_textures(&list.list, &[there]);
        let known = &self.known[0];
        let recorded = self.record(list, &[MOVES], [Some(output), Some(motion)], None, [&known[0], &known[1]], settings);
        barriers::record_textures(&list.list, &[back]);
        if recorded {
            self.course.picture(reset);
        }
    }

    /// Changes what the `of`th of the title's filters has just made of FSR's picture.
    fn steady(&mut self, list: &HostList, of: usize, half: &ID3D12Resource, limit: f32) -> bool {
        let Some((turn, fresh)) = self.course.halving(of) else { return false };
        let settings = Settings {
            shown: self.halved,
            cells: self.cells,
            drawn: self.seen,
            scale: [1.0; 2],
            limit,
            forget: FORGET,
            farthest: FARTHEST.ln(),
            fresh: u32::from(fresh),
        };
        let known = [&self.known[of][turn], &self.known[of][1 - turn]];
        self.record(list, &[GATHER, ACROSS, DOWN, FOLLOW, BACK], [None; 2], Some(half), known, settings)
    }
}

/// Behind FSR's dispatch on `list`: `output` is its picture of `shown` texels, left to be written by shaders, `motion` and
/// its `scale` to texels of the `drawn` ones are as FSR had them. `reset`: this frame does not follow the one before.
/// The list has other heaps and another program then.
pub(crate) fn upscaled(
    list: &HostList,
    output: &ID3D12Resource,
    motion: &ID3D12Resource,
    shown: [u32; 2],
    drawn: [u32; 2],
    scale: [f32; 2],
    reset: bool,
) {
    if !wanted() || REFUSED.load(Relaxed) || list.kind != crate::allocators::DIRECT || barriers::legacy::enabled() {
        return;
    }
    // SAFETY: plain queries of live textures.
    let [picture, vectors] = [output, motion].map(|t| unsafe { t.GetDesc() });
    let plain = |d: &D3D12_RESOURCE_DESC| {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
            && (d.DepthOrArraySize, d.SampleDesc.Count) == (1, 1)
            && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
    };
    let within = |[w, h]: [u32; 2], d: &D3D12_RESOURCE_DESC| w != 0 && h != 0 && u64::from(w) <= d.Width && h <= d.Height;
    if !plain(&picture) || !plain(&vectors) || extent(output) != shown || !within(drawn, &vectors) {
        return tell(format!("left as it is: FSR's picture {shown:?} of {:?}, motion {drawn:?} of {:?}", extent(output), extent(motion)));
    }
    let mut steady = STEADY.lock().unwrap_or_else(PoisonError::into_inner);
    if steady.as_ref().is_none_or(|s| s.shown != shown) {
        *steady = Steady::new(shown)
            .inspect_err(|error| {
                REFUSED.store(true, Relaxed);
                tracing::warn!(%error, "steady glow: not to be had, the glow of lamps stays the title's");
            })
            .ok();
    }
    if let Some(steady) = steady.as_mut() {
        crate::cardzones::own(list, "layer: steady glow, motion");
        steady.moved(list, output, motion, drawn, scale, reset);
    }
}

/// The program's table has at the places above what is looked for there.
fn has_views(used: &[UsedResource]) -> bool {
    [(PICTURE, ResourceType::Srv), (HALF, ResourceType::Uav), (CONSTANTS, ResourceType::Cbv)].into_iter().all(|(word, kind)| {
        used.iter().any(|u| (u.root, u.slot, u.table_offset_dwords, u.kind) == (RootType::Table, 1, word, kind))
    })
}

fn constants(table: u64) -> Option<[f32; 8]> {
    let crate::descriptor::View::Constant(at, bytes) = crate::descriptor::view(table.checked_add(u64::from(CONSTANTS) * 4)?)? else {
        return None;
    };
    let mut raw = [0u8; 32];
    (at != 0 && bytes >= 32 && crate::host::read_into(at as *const u8, &mut raw)).then(|| {
        std::array::from_fn(|i| f32::from_le_bytes(raw[4 * i..][..4].try_into().unwrap()))
    })
}

/// Behind the dispatch of the `of`th of the [`HALVES`] with its views in `table`: keeps the lamps steady in what it made
/// of FSR's picture. Whether it did: the list has other heaps and another program then.
pub(crate) fn halved(list: &HostList, of: usize, table: u64, used: &[UsedResource]) -> bool {
    if !wanted() || REFUSED.load(Relaxed) || list.kind != crate::allocators::DIRECT {
        return false;
    }
    let name = HALVES[of];
    if !has_views(used) {
        tell(format!("{name} has other views than known"));
        return false;
    }
    let (Some(picture), Some(half)) = (table_texture(table, PICTURE, false), table_texture(table, HALF, true)) else {
        tell(format!("{name} halves no whole texture of its own format"));
        return false;
    };
    // SAFETY: plain queries of live textures.
    let [from, to] = [&picture, &half].map(|t| unsafe { t.texture.GetDesc() });
    let words = constants(table);
    let limit = limit_behind(words.unwrap_or_default());
    let mut steady = STEADY.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(steady) = steady.as_mut() else { return false };
    let takes = extent(&picture.texture) == steady.shown
        && extent(&half.texture) == steady.halved
        && to.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        && (to.DepthOrArraySize, to.SampleDesc.Count) == (1, 1)
        && matches!(read_as(to.Format), DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R11G11B10_FLOAT | DXGI_FORMAT_R9G9B9E5_SHAREDEXP)
        && host().is_some_and(|h| in_place(&h.device, read_as(to.Format)));
    tell(format!(
        "{name} makes {:?} format {} of {:?} format {}: {}; its constants {words:?}, the limit {limit}",
        extent(&half.texture),
        to.Format.0,
        extent(&picture.texture),
        from.Format.0,
        if takes { "taken" } else { "left as it is" },
    ));
    if !takes {
        return false;
    }
    crate::cardzones::own(list, "layer: steady glow");
    steady.steady(list, of, &half.texture, limit)
}
