//! What the streamed levels' upload memory costs by where it is: how long a copy out of it holds the graphics queue, and
//! how long the CPU writes it. For the question whether [`super::make_upload`] should take it in a GPU upload heap.
//!
//! The idea is Bedrock's (420813ba, `larp-gpu/src/cardup.rs`, GPL-3.0-or-later), which gives 37 us a MiB out of the PC's
//! memory and 4 out of the card's on an RTX 5070 Ti. It also says there what makes upload memory of two kinds: it may
//! lie in the card's memory as long as nothing was made in a GPU upload heap, and in the PC's after that. The game has
//! made such memory (the feed) before most of its levels come. So both are measured.
//!
//! By itself on a PC with a card, with the game closed. It takes some seconds and changes nothing. With
//! `CARGO_PROFILE_DEV_OPT_LEVEL=2`, or the detiling is that of a debug build:
//! `cargo test -p jaxe-gpu --lib streamed_levels_by_upload_memory -- --ignored --nocapture`

use std::time::Instant;

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_BC7_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, Result};

/// Bytes copied and written in one go, about.
const BYTES: usize = 64 << 20;
/// A source holds a little more: small levels are padded.
const SOURCE: usize = 72 << 20;
const TILE: usize = 64 << 10;
/// Side of the textures: BC7 with all their levels, as the streamed ones.
const SIDE: u32 = 2048;
const LEVELS: u16 = 12;
const TEXTURES: usize = 16;
/// Rounds of all copies, each second one backwards. The first is not counted.
const ROUNDS: usize = 10;

/// Where the bytes come from, in the order the memory is made ([`Bench::new`]).
const FROM: [&str; 4] = [
    "upload heap, made first",
    "GPU upload heap",
    "upload heap, made after one",
    "default heap (no upload)",
];
/// Where the CPU writes: the first three, and for what the work costs by itself ordinary memory.
const TO: [&str; 4] = [FROM[0], FROM[1], FROM[2], "ordinary memory"];

#[derive(Clone, Copy, PartialEq)]
enum What {
    Levels,
    Tiles,
    Rows,
}
const WHAT: [(What, &str); 3] = [
    (What::Levels, "whole BC7 levels, 4 MiB to 16 B"),
    (What::Tiles, "BC7 tiles of 64 KiB"),
    (What::Rows, "buffer pieces of 64 KiB"),
];

/// How often the card copies ahead of each round, so that its clocks are up.
const WARM: usize = 40;

/// A level's subresource, footprint, count of rows and bytes of a row.
type Level = (u32, D3D12_PLACED_SUBRESOURCE_FOOTPRINT, u32, u64);

struct Queue {
    queue: ID3D12CommandQueue,
    kind: D3D12_COMMAND_LIST_TYPE,
    /// Two times for each copy. None: no clock on this queue.
    clock: Option<(ID3D12QueryHeap, ID3D12Resource, u64)>,
}

struct Bench {
    device: ID3D12Device,
    sources: [ID3D12Resource; 4],
    textures: Vec<ID3D12Resource>,
    buffer: ID3D12Resource,
    levels: Vec<Level>,
    /// Bytes from one texture's levels to the next one's.
    texture_bytes: u64,
}

pub(crate) fn buffer(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    bytes: usize,
) -> Result<ID3D12Resource> {
    let state = match heap {
        D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
        _ => D3D12_RESOURCE_STATE_COMMON,
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    made(device, heap, &desc, state)
}

pub(crate) fn made(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    desc: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: heap,
        ..Default::default()
    };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe {
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut out)?
    };
    out.ok_or_else(windows::core::Error::empty)
}

fn texture_desc() -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(SIDE),
        Height: SIDE,
        DepthOrArraySize: 1,
        MipLevels: LEVELS,
        Format: DXGI_FORMAT_BC7_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    }
}

/// The levels of one texture, as they lie in upload memory, and the bytes they take there.
fn levels(device: &ID3D12Device) -> (Vec<Level>, u64) {
    const N: usize = LEVELS as usize;
    let mut footprints = [D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(); N];
    let (mut rows, mut row_bytes, mut total) = ([0; N], [0; N], 0);
    // SAFETY: room for all of them.
    unsafe {
        device.GetCopyableFootprints(
            &texture_desc(),
            0,
            N as u32,
            0,
            Some(footprints.as_mut_ptr()),
            Some(rows.as_mut_ptr()),
            Some(row_bytes.as_mut_ptr()),
            Some(&mut total),
        );
    }
    let levels = (0..N)
        .map(|n| (n as u32, footprints[n], rows[n], row_bytes[n]))
        .collect();
    (levels, total.next_multiple_of(super::PLACEMENT))
}

pub(crate) fn moved(
    what: &ID3D12Resource,
    from: D3D12_RESOURCE_STATES,
    to: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: borrowed for the call, never let go.
                pResource: unsafe { std::mem::transmute_copy(what) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
        ..Default::default()
    }
}

impl Bench {
    fn new(device: &ID3D12Device) -> Result<Self> {
        let source = |heap| buffer(device, heap, SOURCE);
        // In this order: see above.
        let sources = [
            source(D3D12_HEAP_TYPE_UPLOAD)?,
            source(D3D12_HEAP_TYPE_GPU_UPLOAD)?,
            source(D3D12_HEAP_TYPE_UPLOAD)?,
            source(D3D12_HEAP_TYPE_DEFAULT)?,
        ];
        let texture = |_| {
            made(
                device,
                D3D12_HEAP_TYPE_DEFAULT,
                &texture_desc(),
                D3D12_RESOURCE_STATE_COMMON,
            )
        };
        let (levels, texture_bytes) = levels(device);
        Ok(Self {
            device: device.clone(),
            sources,
            textures: (0..TEXTURES).map(texture).collect::<Result<_>>()?,
            buffer: buffer(device, D3D12_HEAP_TYPE_DEFAULT, BYTES)?,
            levels,
            texture_bytes,
        })
    }

    /// The textures `what` goes to, and the bytes it copies.
    fn targets(&self, what: What) -> (&[ID3D12Resource], u64) {
        match what {
            What::Levels => {
                let n = (BYTES as u64 / self.texture_bytes) as usize + 1;
                let one: u64 = self.levels.iter().map(|l| u64::from(l.2) * l.3).sum();
                (
                    &self.textures[..n.min(TEXTURES)],
                    n.min(TEXTURES) as u64 * one,
                )
            }
            What::Tiles => (&self.textures, BYTES as u64),
            What::Rows => (&[], BYTES as u64),
        }
    }

    /// Records `what` out of `from`, as `Host::texture_send` copies levels.
    ///
    /// # Safety
    /// An open list. The bench outlives its run.
    unsafe fn copy(&self, list: &ID3D12GraphicsCommandList, what: What, from: &ID3D12Resource) {
        let texture = |to: &ID3D12Resource,
                       sub: u32,
                       at: [u32; 2],
                       placed: D3D12_PLACED_SUBRESOURCE_FOOTPRINT| {
            // SAFETY: borrowed for the call, never let go.
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(to) },
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: sub,
                },
            };
            // SAFETY: the same.
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: unsafe { std::mem::transmute_copy(from) },
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: placed,
                },
            };
            // SAFETY: the caller's; the footprint lies in the source.
            unsafe { list.CopyTextureRegion(&to, at[0], at[1], 0, &from, None) };
        };
        match what {
            What::Levels => {
                for (n, to) in self.targets(what).0.iter().enumerate() {
                    for &(sub, mut placed, ..) in &self.levels {
                        placed.Offset += n as u64 * self.texture_bytes;
                        texture(to, sub, [0; 2], placed);
                    }
                }
            }
            What::Tiles => {
                // 64 rows of 64 blocks.
                const TEXELS: u32 = 256;
                let a_side = SIDE / TEXELS;
                for n in 0..(BYTES / TILE) as u32 {
                    let (to, tile) = (n / (a_side * a_side), n % (a_side * a_side));
                    let placed = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::from(n) * TILE as u64,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_BC7_UNORM,
                            Width: TEXELS,
                            Height: TEXELS,
                            Depth: 1,
                            RowPitch: 1024,
                        },
                    };
                    let at = [tile % a_side * TEXELS, tile / a_side * TEXELS];
                    texture(&self.textures[to as usize], 0, at, placed);
                }
            }
            What::Rows => {
                for at in (0..BYTES as u64).step_by(TILE) {
                    // SAFETY: the caller's; inside both.
                    unsafe { list.CopyBufferRegion(&self.buffer, at, from, at, TILE as u64) };
                }
            }
        }
    }

    /// The list that copies `what` out of `from`, `times` over, between the times `2 * slot` and the next. On the
    /// graphics queue the second is behind the barrier that lets shaders read, which is what the frame waits for.
    fn record(
        &self,
        on: &Queue,
        (what, from): (What, usize),
        times: usize,
        slot: u32,
    ) -> Result<Recorded> {
        // SAFETY: a new list, recorded and closed here. What it names is live as long as the bench.
        unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(on.kind)?;
            let list: ID3D12GraphicsCommandList = self
                .device
                .CreateCommandList(0, on.kind, &allocator, None)?;
            let graphics = on.kind == D3D12_COMMAND_LIST_TYPE_DIRECT;
            let mut to: Vec<&ID3D12Resource> = self.targets(what).0.iter().collect();
            if what == What::Rows {
                to.push(&self.buffer);
            }
            let all = |a, b| to.iter().map(|r| moved(r, a, b)).collect::<Vec<_>>();
            // On a copy queue they are promoted to it and fall back by themselves.
            if graphics {
                list.ResourceBarrier(&all(
                    D3D12_RESOURCE_STATE_COMMON,
                    D3D12_RESOURCE_STATE_COPY_DEST,
                ));
            }
            if let Some((heap, ..)) = &on.clock {
                list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * slot);
            }
            (0..times).for_each(|_| self.copy(&list, what, &self.sources[from]));
            if graphics {
                list.ResourceBarrier(&all(
                    D3D12_RESOURCE_STATE_COPY_DEST,
                    D3D12_RESOURCE_STATE_COMMON,
                ));
            }
            if let Some((heap, back, _)) = &on.clock {
                list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * slot + 1);
                let at = u64::from(2 * slot) * 8;
                list.ResolveQueryData(heap, D3D12_QUERY_TYPE_TIMESTAMP, 2 * slot, 2, back, at);
            }
            list.Close()?;
            Ok(Recorded {
                list: Some(list.cast()?),
                _allocator: allocator,
            })
        }
    }
}

struct Recorded {
    list: Option<ID3D12CommandList>,
    _allocator: ID3D12CommandAllocator,
}

impl Queue {
    fn new(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE, copies: u32) -> Result<Self> {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS3::default();
        // SAFETY: plain creations, and a question with its size.
        unsafe {
            let desc = D3D12_COMMAND_QUEUE_DESC {
                Type: kind,
                ..Default::default()
            };
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&desc)?;
            let (times, has) = if kind == D3D12_COMMAND_LIST_TYPE_COPY {
                let size = size_of_val(&options) as u32;
                let told = device.CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS3,
                    (&raw mut options).cast(),
                    size,
                );
                let has = told.is_ok() && options.CopyQueueTimestampQueriesSupported.as_bool();
                (D3D12_QUERY_HEAP_TYPE_COPY_QUEUE_TIMESTAMP, has)
            } else {
                (D3D12_QUERY_HEAP_TYPE_TIMESTAMP, true)
            };
            let clock = if has {
                let mut heap: Option<ID3D12QueryHeap> = None;
                let desc = D3D12_QUERY_HEAP_DESC {
                    Type: times,
                    Count: 2 * copies,
                    NodeMask: 0,
                };
                device.CreateQueryHeap(&desc, &mut heap)?;
                let back = buffer(device, D3D12_HEAP_TYPE_READBACK, 16 * copies as usize)?;
                Some((
                    heap.ok_or_else(windows::core::Error::empty)?,
                    back,
                    queue.GetTimestampFrequency()?,
                ))
            } else {
                None
            };
            Ok(Self { queue, kind, clock })
        }
    }

    /// Microseconds of copy `slot`. The card has run it.
    fn took(&self, slot: u32) -> Option<f64> {
        let (_, back, frequency) = self.clock.as_ref()?;
        let mut at = std::ptr::null_mut();
        // SAFETY: two times of the read-back buffer, mapped for the read.
        let [from, to] = unsafe {
            back.Map(0, None, Some(&mut at)).ok()?;
            let times = at.cast::<[u64; 2]>().add(slot as usize).read_volatile();
            back.Unmap(0, Some(&D3D12_RANGE::default()));
            times
        };
        assert!(to > from, "copy {slot} has no times: {from} to {to}");
        Some((to - from) as f64 * 1e6 / *frequency as f64)
    }
}

/// The least, the middle and the most.
fn spread(mut of: Vec<f64>) -> Option<[f64; 3]> {
    of.sort_by(f64::total_cmp);
    Some([*of.first()?, of[of.len() / 2], *of.last()?])
}

fn line(name: &str, of: Option<[f64; 3]>) -> String {
    match of {
        // (us a MiB is s a TiB.)
        Some([least, middle, most]) => {
            let speed = 1e6 / 1024.0 / middle;
            format!("  {name:<28} {middle:>9.2} {least:>9.2} {most:>9.2} {speed:>9.1}")
        }
        None => format!("  {name:<28} {:>9}", "no clock"),
    }
}

/// Memory of the test's own that a thread writes a part of.
#[derive(Clone, Copy)]
struct Mapped(*mut u8);
// SAFETY: live for the whole test; each thread has a part of its own.
unsafe impl Send for Mapped {}
unsafe impl Sync for Mapped {}

/// How the layer's CPU side meets the memory.
#[derive(Clone, Copy, PartialEq)]
enum Cpu {
    /// Rows made elsewhere, as BC7 levels' are: `cached_rows`.
    Rows,
    /// The same by the four texture threads.
    RowsByFour,
    /// Detiled into it, as all others are.
    Detiled,
    /// Read again, as `piece_hash` and `tight` do. (1 MiB: it is slow.)
    Read,
}
const CPU: [(Cpu, &str); 4] = [
    (Cpu::Rows, "rows written, one thread"),
    (Cpu::RowsByFour, "rows written, four threads"),
    (Cpu::Detiled, "BC7 detiled into it"),
    (Cpu::Read, "read again"),
];

/// Microseconds a MiB of `how` at `to`. `levels` are those of one texture, `texture_bytes` long.
fn cpu((levels, texture_bytes): (&[Level], u64), how: Cpu, rows: &[u8], to: Mapped) -> f64 {
    let fence = || {
        // SAFETY: part of every x86-64.
        #[cfg(target_arch = "x86_64")]
        unsafe {
            std::arch::x86_64::_mm_sfence()
        };
    };
    let write = &|from: usize, len: usize| {
        let to = to;
        for at in (from..from + len).step_by(4 << 20) {
            // SAFETY: inside both, `from` and `len` on 4 MiB.
            unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr().add(at), to.0.add(at), 4 << 20) };
        }
        fence();
    };
    let (began, bytes) = match how {
        Cpu::Rows => {
            let began = Instant::now();
            write(0, BYTES);
            (began, BYTES)
        }
        Cpu::RowsByFour => {
            let began = Instant::now();
            std::thread::scope(|s| {
                (0..4).for_each(|n| drop(s.spawn(move || write(n * BYTES / 4, BYTES / 4))))
            });
            (began, BYTES)
        }
        Cpu::Detiled => {
            let layout =
                crate::resource::placed_layout(&super::BC7_HANDLE_KEY).expect("a layout for BC7");
            assert!(layout.size as usize <= rows.len());
            let n = BYTES as u64 / texture_bytes;
            let parts: Vec<Vec<crate::texture::Part>> = (0..n)
                .map(|n| {
                    let part = |&(mip, mut footprint, rows, _): &Level| {
                        footprint.Offset += n * texture_bytes;
                        crate::texture::Part {
                            mip,
                            slice: 0,
                            footprint,
                            rows,
                        }
                    };
                    levels.iter().map(part).collect()
                })
                .collect();
            let began = Instant::now();
            for parts in &parts {
                assert!(crate::texture::detile_into(&layout, rows, to.0, parts));
            }
            fence();
            (began, (n * texture_bytes) as usize)
        }
        Cpu::Read => {
            const LEN: usize = 1 << 20;
            let mut out = vec![1u8; LEN];
            let began = Instant::now();
            // SAFETY: inside both.
            unsafe { std::ptr::copy_nonoverlapping(to.0, out.as_mut_ptr(), LEN) };
            std::hint::black_box(&out);
            (began, LEN)
        }
    };
    began.elapsed().as_secs_f64() * 1e6 / (bytes as f64 / f64::from(1 << 20))
}

#[test]
#[ignore = "measures a card on Windows, by itself with the game closed"]
fn streamed_levels_by_upload_memory() {
    // SAFETY: a device of the test's own on the adapter the game takes.
    let device = match unsafe { crate::host::create_host_device() } {
        Ok((device, _)) => device,
        Err(e) => return println!("nothing measured: no D3D12 device ({e})"),
    };
    match crate::rebar::upload_support(&device) {
        Some(true) => {}
        told => {
            return println!(
                "nothing measured: this card, its driver or this Windows has no GPU upload heaps ({told:?}). They need \
                 Resizable BAR and Windows 11 24H2 or the Agility SDK"
            );
        }
    }
    measure(&device).unwrap();
}

fn measure(device: &ID3D12Device) -> Result<()> {
    let name = adapter_name(device);
    let bench = Bench::new(device)?;
    let copies = (WHAT.len() * FROM.len()) as u32;
    let queues = [
        (
            Queue::new(device, D3D12_COMMAND_LIST_TYPE_DIRECT, copies + 1)?,
            "graphics queue",
        ),
        (
            Queue::new(device, D3D12_COMMAND_LIST_TYPE_COPY, copies)?,
            "copy queue",
        ),
    ];
    // Bytes no two of which are alike in a row.
    let mut lot = 1u64;
    let mut rows = Vec::with_capacity(SOURCE);
    while rows.len() < SOURCE {
        lot = lot
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        rows.extend_from_slice(&(lot ^ lot >> 29).to_le_bytes());
    }
    let mut ordinary = rows.clone();
    let mut mapped = [Mapped(ordinary.as_mut_ptr()); TO.len()];
    for (to, source) in mapped.iter_mut().zip(&bench.sources[..3]) {
        let mut at = std::ptr::null_mut();
        // SAFETY: upload memory, mapped until the end. Written whole once, which brings its pages.
        unsafe {
            source.Map(0, Some(&D3D12_RANGE::default()), Some(&mut at))?;
            std::ptr::copy_nonoverlapping(rows.as_ptr(), at.cast(), SOURCE);
        }
        to.0 = at.cast();
    }

    // Each copy by its queue, what and from where. Recorded once, run once a round.
    let slot = |what: usize, from: usize| (what * FROM.len() + from) as u32;
    let mut lists = Vec::new();
    for (what, (kind, _)) in WHAT.iter().enumerate() {
        for (on, (queue, _)) in queues.iter().enumerate() {
            for from in 0..FROM.len() {
                lists.push((on, bench.record(queue, (*kind, from), 1, slot(what, from))?));
            }
        }
    }
    let warm = bench.record(&queues[0].0, (What::Rows, 3), WARM, copies)?;
    // SAFETY: a plain creation.
    let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? };
    let mut value = 0;
    // By queue and slot, and by how and where the CPU goes.
    let mut card = vec![Vec::new(); 2 * copies as usize];
    let mut host = vec![Vec::new(); CPU.len() * TO.len()];
    for round in 0..ROUNDS {
        for (n, (how, _)) in CPU.iter().enumerate() {
            for turn in 0..TO.len() {
                let to = (round + turn) % TO.len();
                let us = cpu(
                    (&bench.levels, bench.texture_bytes),
                    *how,
                    &rows,
                    mapped[to],
                );
                if round != 0 {
                    host[n * TO.len() + to].push(us);
                }
            }
        }
        // SAFETY: closed lists the card is done with; all they name is live. One runs at a time, over both queues.
        unsafe {
            let graphics = &queues[0].0.queue;
            graphics.ExecuteCommandLists(&[warm.list.clone()]);
            value += 1;
            graphics.Signal(&fence, value)?;
            let order: Vec<usize> = match round % 2 {
                0 => (0..lists.len()).collect(),
                _ => (0..lists.len()).rev().collect(),
            };
            for n in order {
                let (on, list) = &lists[n];
                let queue = &queues[*on].0.queue;
                queue.Wait(&fence, value)?;
                queue.ExecuteCommandLists(&[list.list.clone()]);
                value += 1;
                queue.Signal(&fence, value)?;
            }
            wait(&fence, value)?;
            device.GetDeviceRemovedReason()?;
        }
        if round == 0 {
            continue;
        }
        for (on, (queue, _)) in queues.iter().enumerate() {
            for (what, (kind, _)) in WHAT.iter().enumerate() {
                let mib = bench.targets(*kind).1 as f64 / f64::from(1 << 20);
                for from in 0..FROM.len() {
                    let slot = slot(what, from);
                    if let Some(us) = queue.took(slot) {
                        card[on * copies as usize + slot as usize].push(us / mib);
                    }
                }
            }
        }
    }

    println!(
        "\nupload memory of streamed levels, {} rounds of 64 MiB each, on {name}",
        ROUNDS - 1
    );
    println!(
        "  {:<28} {:>9} {:>9} {:>9} {:>9}",
        "", "us a MiB", "least", "most", "GiB/s"
    );
    for (on, (_, queue)) in queues.iter().enumerate() {
        for (what, (_, kind)) in WHAT.iter().enumerate() {
            println!("{queue}: {kind}");
            let of: Vec<_> = (0..FROM.len())
                .map(|from| {
                    spread(std::mem::take(
                        &mut card[on * copies as usize + slot(what, from) as usize],
                    ))
                })
                .collect();
            for (name, of) in FROM.iter().zip(&of) {
                println!("{}", line(name, *of));
            }
            if let [Some(before), Some(card), Some(after), _] = of[..] {
                let times = |a: [f64; 3]| a[1] / card[1];
                println!(
                    "  the GPU upload heap is {:.1} and {:.1} times as fast as the two",
                    times(before),
                    times(after)
                );
            }
        }
    }
    for (n, (_, how)) in CPU.iter().enumerate() {
        println!("CPU: {how}");
        for (to, name) in TO.iter().enumerate() {
            println!(
                "{}",
                line(name, spread(std::mem::take(&mut host[n * TO.len() + to])))
            );
        }
    }
    Ok(())
}

pub(crate) fn wait(fence: &ID3D12Fence, value: u64) -> Result<()> {
    // SAFETY: an event of its own.
    unsafe {
        let event = CreateEventW(None, false, false, None)?;
        fence.SetEventOnCompletion(value, event)?;
        let done = WaitForSingleObject(event, 20_000);
        CloseHandle(event)?;
        assert_eq!(
            done, WAIT_OBJECT_0,
            "the card has not run the copies in 20 s"
        );
    }
    Ok(())
}

/// The card and its driver's version.
pub(crate) fn adapter_name(device: &ID3D12Device) -> String {
    use windows::Win32::Graphics::Dxgi::*;
    // SAFETY: plain questions.
    let told = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|f| f.EnumAdapterByLuid::<IDXGIAdapter1>(device.GetAdapterLuid()))
            .and_then(|a| {
                Ok((
                    a.GetDesc1()?,
                    a.CheckInterfaceSupport(&IDXGIDevice::IID)
                        .unwrap_or_default(),
                ))
            })
    };
    told.map_or_else(
        |e| format!("a card without a name ({e})"),
        |(desc, driver)| {
            let name = String::from_utf16_lossy(&desc.Description);
            let part = |by: u32| driver >> by & 0xffff;
            format!(
                "{}, driver {}.{}.{}.{}",
                name.trim_end_matches('\0'),
                part(48),
                part(32),
                part(16),
                part(0)
            )
        },
    )
}

#[test]
fn a_spread_is_the_least_the_middle_and_the_most() {
    assert_eq!(spread(vec![9.0, 1.0, 5.0]), Some([1.0, 5.0, 9.0]));
    assert_eq!(spread(Vec::new()), None);
    // 40 us a MiB are 24.4 GiB a second.
    assert!(line("x", spread(vec![40.0])).ends_with("24.4"));
    assert!(line("x", None).ends_with("no clock"));
}
