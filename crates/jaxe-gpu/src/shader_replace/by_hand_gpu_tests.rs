//! On a card: the program written by hand against the title's as translated, on the same made-up
//! probes, value by value, and what each takes. And the first against itself with its views handed
//! over in the two ways the layer has, which needs none of the title's files.
use super::*;
use crate::host::transition;
use jaxe_shader::emit::{self, SLOT_STRIDES, host::Host};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

#[path = "by_hand_room_tests.rs"]
mod room;
#[path = "by_hand_scene.rs"]
mod scene;

/// Descriptors in the heap: the title's slots end where the heap is seen as a whole.
const HEAP: u32 = 1_000_000;
const HEAP_VIEW: usize = 606_783;
const GRID: [u32; 2] = [40, 23];
const LAYERS: u32 = 3;
const PROBE_COUNT: u32 = GRID[0] * GRID[1] * LAYERS;
const CELL: u32 = 16;
const SCREEN: [u32; 2] = [GRID[0] * CELL, GRID[1] * CELL];
/// The tiles of 8 x 8 directions, 256 in a row.
const ATLAS: [u32; 2] = [2048, PROBE_COUNT.div_ceil(256) * 8];
/// The parts of a dispatch start here, as where the layer cuts a long one.
const FIRST: u32 = 100;

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
    fn unit(&mut self) -> f32 {
        (self.next() >> 8) as f32 / 16_777_216.0
    }
    fn one_in(&mut self, n: u32) -> bool {
        self.next().is_multiple_of(n)
    }
}

/// The halves of a float below 65,504, rounded down.
fn half(x: f32) -> u16 {
    let bits = x.to_bits();
    let (sign, power, digits) = (
        bits >> 16 & 0x8000,
        (bits >> 23 & 255) as i32 - 112,
        bits >> 13 & 0x3ff,
    );
    (sign
        | if power > 0 {
            (power as u32) << 10 | digits
        } else {
            0
        }) as u16
}

/// What a frame hands the program: the buffers and pictures by table and entry.
struct Scene {
    grid: Vec<u32>,
    exposure: Vec<u32>,
    view: Vec<u32>,
    past_exposure: Vec<u32>,
    heads: [Vec<u32>; 2],
    rules: Vec<u32>,
    light: [Vec<u16>; 2],
    reach: [Vec<u32>; 2],
    tone: u32,
    motion: Vec<u32>,
    glow: [Vec<u32>; 2],
    ages: Vec<u8>,
    means: Vec<u32>,
    notes: Vec<u32>,
}

fn scene(seed: u64) -> Scene {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let dark = seed % 4 == 3;
    let f = f32::to_bits;
    let mut grid = vec![0; 480];
    grid[449..452].copy_from_slice(&[GRID[0], GRID[1], CELL]);
    grid[453..455].copy_from_slice(&[f(1.0 / ATLAS[0] as f32), f(1.0 / ATLAS[1] as f32)]);
    let mut view = vec![0; 32];
    let ray = [1.1, 0.02, -0.03, 0.01, 0.62, 0.04, -0.02, 0.05, 0.98].map(f);
    view[4..13].copy_from_slice(&ray);
    view[19..21].copy_from_slice(&[f(1.0 / SCREEN[0] as f32), f(1.0 / SCREEN[1] as f32)]);
    let mut rules = vec![0; 4 * 40];
    let mut rule =
        |row: usize, words: [u32; 4]| rules[4 * row..4 * row + 4].copy_from_slice(&words);
    // The past counts but in one scene, and the light goes out packed in every second.
    rule(2, [u32::from(seed % 5 != 4), 0, 0, (seed % 2) as u32]);
    rule(3, [0, 0, f(0.96), 0]);
    rule(5, [0, f(0.25), 0, 0]);
    rule(7, [f(0.94), 0, 0, 0]);
    rule(8, [f(2.0), 0, 0, 0]);
    rule(16, [0, 0, 0, f(0.03)]);
    rule(21, [ray[0], ray[1], ray[2], 0]);
    rule(22, [ray[3], ray[4], ray[5], 0]);
    rule(23, [ray[6], ray[7], ray[8], 0]);
    rule(28, [0, 0, 24, 0]);
    // (At 4 every probe of light this uneven counts as wholly new, and the past glow is not read.)
    rule(29, [0, f(if seed % 2 == 1 { 0.7 } else { 4.0 }), 0, 0]);
    rule(30, [0, f(3.0), 0, 0]);
    rule(31, [0, LAYERS, 0, 0]);
    rule(33, [f(0.4), f(0.9), f(0.15), 0]);
    let mut heads = |shift: f32| {
        let mut words = Vec::new();
        for i in 0..PROBE_COUNT {
            let (x, y, layer) = (i % GRID[0], i / GRID[0] % GRID[1], i / (GRID[0] * GRID[1]));
            let pixel = [x * CELL + dice.next() % CELL, y * CELL + dice.next() % CELL];
            let flags = u32::from(!dice.one_in(4))
                | (dice.next() & 0b11110)
                | if layer + 1 < LAYERS && dice.one_in(2) {
                    32
                } else {
                    0
                };
            words.push(pixel[0] | pixel[1] << 13 | flags << 26);
            let near = 6.0 + 2.0 * (x as f32 * 0.4 + shift).sin() + (y as f32 * 0.3).cos();
            let far = near + layer as f32 * 0.4 * dice.unit() + 0.1 * dice.unit();
            words.push(f(if dice.one_in(20) {
                -1.0
            } else if dice.one_in(30) {
                far * 3.0
            } else {
                far
            }));
            // Facing the eye, more or less.
            let way = [
                110 + dice.next() % 36,
                110 + dice.next() % 36,
                10 + dice.next() % 60,
            ];
            words.push(way[0] | way[1] << 8 | way[2] << 16 | (dice.next() & 7) << 24);
        }
        words
    };
    let heads = [heads(0.0), heads(0.05)];
    let texels = (ATLAS[0] * ATLAS[1]) as usize;
    let mut light = || {
        (0..texels)
            .flat_map(|_| {
                let bright = if dark {
                    0.0
                } else if dice.one_in(200) {
                    60.0
                } else {
                    0.7
                };
                let each = [dice.unit(), dice.unit(), dice.unit()].map(|x| half(bright * x * x));
                [each[0], each[1], each[2], 0]
            })
            .collect::<Vec<u16>>()
    };
    let light = [light(), light()];
    let mut reach = || {
        (0..texels)
            .map(|_| f(0.05 + 30.0 * dice.unit() * dice.unit()))
            .collect::<Vec<u32>>()
    };
    let reach = [reach(), reach()];
    let motion = (0..SCREEN[0] * SCREEN[1])
        .map(|_| {
            u32::from(half(3.0 * dice.unit() - 1.5))
                | u32::from(half(2.0 * dice.unit() - 1.0)) << 16
        })
        .collect();
    let mut glow = || {
        (0..PROBE_COUNT)
            .map(|_| dice.next() & 0x07ff_ffff | (13 + dice.next() % 6) << 27)
            .collect::<Vec<u32>>()
    };
    let glow = [glow(), glow()];
    Scene {
        grid,
        exposure: vec![f(0.8), f(1.25), 0, 0],
        view,
        past_exposure: vec![f(0.9), 0, 0, 0],
        heads,
        rules,
        light,
        reach,
        tone: f(1.3),
        motion,
        glow,
        ages: (0..PROBE_COUNT)
            .map(|_| (1 + dice.next() % 24) as u8)
            .collect(),
        means: (0..PROBE_COUNT).map(|_| dice.next()).collect(),
        notes: (0..PROBE_COUNT).map(|_| dice.next()).collect(),
    }
}

/// How the raw views and the constants are handed over.
#[derive(Clone, Copy)]
enum Shown {
    /// Each at a slot of its own, some from up to 12 bytes before their first.
    AtSlots,
    /// The constants by their place in the heap seen as a whole, every raw view on 16 bytes.
    InTheHeap,
}

struct Card {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
}

/// The five things the program writes, read back.
#[derive(PartialEq)]
struct Written {
    notes: Vec<u8>,
    glow: Vec<u8>,
    ages: Vec<u8>,
    light: Vec<u8>,
    packed: Vec<u8>,
}

impl Card {
    fn new(host: &Host) -> Self {
        let device = host.device.clone();
        // SAFETY: a plain queue of a live device.
        let queue =
            unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.unwrap();
        Self { device, queue }
    }

    fn resource(
        &self,
        kind: D3D12_HEAP_TYPE,
        desc: &D3D12_RESOURCE_DESC,
        state: D3D12_RESOURCE_STATES,
    ) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES {
            Type: kind,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: a committed resource owns its memory, and the out pointer is live.
        unsafe {
            self.device.CreateCommittedResource(
                &heap,
                D3D12_HEAP_FLAG_NONE,
                desc,
                state,
                None,
                &mut made,
            )
        }
        .unwrap();
        made.unwrap()
    }

    fn buffer(&self, kind: D3D12_HEAP_TYPE, size: usize) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: size as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: if kind == D3D12_HEAP_TYPE_DEFAULT {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            },
            ..Default::default()
        };
        let state = match kind {
            D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
            D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
            _ => D3D12_RESOURCE_STATE_COMMON,
        };
        self.resource(kind, &desc, state)
    }

    fn upload(&self, bytes: &[u8]) -> ID3D12Resource {
        let made = self.buffer(D3D12_HEAP_TYPE_UPLOAD, bytes.len().next_multiple_of(256));
        // SAFETY: the buffer holds the bytes and no list uses it yet.
        unsafe {
            let mut at = std::ptr::null_mut();
            made.Map(0, None, Some(&mut at)).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
            made.Unmap(0, None);
        }
        made
    }

    fn texture(
        &self,
        format: DXGI_FORMAT,
        [width, height]: [u32; 2],
        write: bool,
    ) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(width),
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Flags: if write {
                D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
            } else {
                D3D12_RESOURCE_FLAG_NONE
            },
            ..Default::default()
        };
        self.resource(
            D3D12_HEAP_TYPE_DEFAULT,
            &desc,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )
    }

    /// Runs what `record` puts on a list, to its end.
    fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList)) {
        // SAFETY: the list is closed before it is sent, and everything on it outlives the wait.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let memory: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind).unwrap();
            let list: ID3D12GraphicsCommandList = self
                .device
                .CreateCommandList(0, kind, &memory, None)
                .unwrap();
            record(&list);
            list.Close().unwrap();
            self.queue
                .ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            self.queue.Signal(&fence, 1).unwrap();
            let began = std::time::Instant::now();
            while fence.GetCompletedValue() < 1 {
                self.device.GetDeviceRemovedReason().unwrap();
                assert!(began.elapsed().as_secs() < 60, "the card does not end");
                std::thread::yield_now();
            }
            self.device.GetDeviceRemovedReason().unwrap();
        }
    }
}

fn plain(resource: &ID3D12Resource) -> D3D12_TEXTURE_COPY_LOCATION {
    D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer, which the location never releases.
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        ..Default::default()
    }
}

/// A buffer seen as a picture of rows on 256 bytes, and the bytes of a row.
fn rows(
    resource: &ID3D12Resource,
    format: DXGI_FORMAT,
    [width, height]: [u32; 2],
    texel: u32,
) -> (D3D12_TEXTURE_COPY_LOCATION, u32) {
    let pitch = (width * texel).next_multiple_of(256);
    let place = D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: as in `plain`.
        pResource: unsafe { std::mem::transmute_copy(resource) },
        Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
            PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: format,
                    Width: width,
                    Height: height,
                    Depth: 1,
                    RowPitch: pitch,
                },
            },
        },
    };
    (place, pitch)
}

fn bytes_of<T: Copy>(data: &[T]) -> &[u8] {
    // SAFETY: whole numbers and floats without padding.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast(), size_of_val(data)) }
}

struct Program {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    root_srvs: Vec<u8>,
}

impl Program {
    fn new(host: &Host, shader: &HostShader) -> Self {
        let (root, pipeline) = host.compute_pipeline(shader).unwrap();
        assert!(
            shader.root_cbvs.is_empty() && shader.root_uavs.is_empty(),
            "views this test does not bind"
        );
        let mut root_srvs = shader.root_srvs.clone();
        root_srvs.sort_unstable();
        root_srvs.dedup();
        Self {
            root,
            pipeline,
            root_srvs,
        }
    }
}

/// `scene` on the card, ready for any program of the interface.
struct Set {
    heap: ID3D12DescriptorHeap,
    lists: ID3D12Resource,
    shifts: ID3D12Resource,
    strides: ID3D12Resource,
    /// Buffers and pictures it writes, with their first contents and the bytes of a texel.
    out: Vec<(ID3D12Resource, ID3D12Resource, DXGI_FORMAT, u32)>,
    _kept: Vec<ID3D12Resource>,
}

/// The places of the lists of the two tables in the buffer of lists.
const LISTS: [usize; 2] = [16, 128];

impl Set {
    fn new(card: &Card, scene: &Scene, shown: Shown) -> Self {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: a heap of the largest size every card of tier 3 has, and views of resources that
        // live as long as the set, each inside its resource.
        let (heap, step, start) = unsafe {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: HEAP,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            };
            let heap: ID3D12DescriptorHeap = card.device.CreateDescriptorHeap(&desc).unwrap();
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            (
                heap,
                card.device.GetDescriptorHandleIncrementSize(kind) as usize,
                start,
            )
        };
        let slot = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: start + i * step,
        };
        let mut lists = vec![0u32; 256];
        let mut shifts = vec![0u32; HEAP as usize + 4];
        let mut kept = Vec::new();
        let mut next = 10;
        let mut srv = |resource: &ID3D12Resource,
                       format: DXGI_FORMAT,
                       elements: Option<(u64, u32)>,
                       slot: D3D12_CPU_DESCRIPTOR_HANDLE| {
            let raw = format == DXGI_FORMAT_R32_TYPELESS;
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                ViewDimension: if elements.is_some() {
                    D3D12_SRV_DIMENSION_BUFFER
                } else {
                    D3D12_SRV_DIMENSION_TEXTURE2D
                },
                Anonymous: match elements {
                    Some((first, count)) => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Buffer: D3D12_BUFFER_SRV {
                            FirstElement: first,
                            NumElements: count,
                            Flags: if raw {
                                D3D12_BUFFER_SRV_FLAG_RAW
                            } else {
                                D3D12_BUFFER_SRV_FLAG_NONE
                            },
                            ..Default::default()
                        },
                    },
                    None => D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                },
            };
            // SAFETY: as above.
            unsafe {
                card.device
                    .CreateShaderResourceView(resource, Some(&desc), slot)
            };
        };
        // Raw views, and the constants (1/16), each with bytes of another before them.
        let raws: [(usize, usize, &[u32]); 7] = [
            (0, 28, &scene.grid),
            (0, 23, &scene.exposure),
            (1, 3, &scene.view),
            (0, 38, &scene.past_exposure),
            (0, 35, &scene.heads[0]),
            (1, 4, &scene.heads[1]),
            (1, 16, &scene.rules),
        ];
        let mut whole: Vec<u32> = Vec::new();
        for (n, (table, entry, words)) in raws.into_iter().enumerate() {
            let constants = entry == 16;
            let early = match shown {
                Shown::AtSlots if !constants => n % 4,
                _ => 0,
            };
            whole.resize(whole.len().next_multiple_of(64) + 64, 0xdead_beef);
            let first = whole.len();
            whole.resize(first + early, 0xdead_beef);
            whole.extend(words);
            lists[LISTS[table] + entry] = if constants && matches!(shown, Shown::InTheHeap) {
                1 << 31 | (first / 4) as u32
            } else {
                shifts[next] = early as u32 * 4;
                next as u32
            };
            next += 1;
        }
        whole.resize(whole.len().next_multiple_of(64) + 64, 0xdead_beef);
        let all = card.upload(bytes_of(&whole));
        srv(
            &all,
            DXGI_FORMAT_R32_TYPELESS,
            Some((0, whole.len() as u32)),
            slot(HEAP_VIEW),
        );
        let mut first = 0;
        for (table, entry, words) in raws {
            first = (first as usize).next_multiple_of(64) as u64 + 64;
            let word = lists[LISTS[table] + entry];
            if word >> 31 == 0 {
                let early = shifts[word as usize] / 4;
                srv(
                    &all,
                    DXGI_FORMAT_R32_TYPELESS,
                    Some((first, words.len() as u32 + early)),
                    slot(word as usize),
                );
                first += u64::from(early);
            }
            first += words.len() as u64;
        }
        // The pictures it reads.
        let mut pictures = Vec::new();
        for (table, entry, format, size, texel, data) in [
            (
                1,
                8,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                ATLAS,
                8,
                bytes_of(&scene.light[0]),
            ),
            (
                1,
                7,
                DXGI_FORMAT_R16G16B16A16_FLOAT,
                ATLAS,
                8,
                bytes_of(&scene.light[1]),
            ),
            (
                1,
                6,
                DXGI_FORMAT_R32_FLOAT,
                ATLAS,
                4,
                bytes_of(&scene.reach[0]),
            ),
            (
                1,
                9,
                DXGI_FORMAT_R32_FLOAT,
                ATLAS,
                4,
                bytes_of(&scene.reach[1]),
            ),
            (
                0,
                80,
                DXGI_FORMAT_R32_FLOAT,
                [1, 1],
                4,
                bytes_of(std::slice::from_ref(&scene.tone)),
            ),
            (
                0,
                65,
                DXGI_FORMAT_R16G16_FLOAT,
                SCREEN,
                4,
                bytes_of(&scene.motion),
            ),
        ] {
            let texture = card.texture(format, size, false);
            let pitch = (size[0] * texel).next_multiple_of(256) as usize;
            let mut spread = vec![0; pitch * size[1] as usize];
            for (row, line) in data.chunks((size[0] * texel) as usize).enumerate() {
                spread[row * pitch..][..line.len()].copy_from_slice(line);
            }
            let from = card.upload(&spread);
            srv(&texture, format, None, slot(next));
            lists[LISTS[table] + entry] = next as u32;
            next += 1;
            pictures.push((texture, from, format, size, texel));
        }
        card.run(|list| {
            for (texture, from, format, size, texel) in &pictures {
                // SAFETY: the rows fit the buffer they were spread in.
                unsafe {
                    list.CopyTextureRegion(
                        &plain(texture),
                        0,
                        0,
                        0,
                        &rows(from, *format, *size, *texel).0,
                        None,
                    );
                    list.ResourceBarrier(&[transition(
                        texture,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )]);
                }
            }
        });
        kept.extend(pictures.into_iter().flat_map(|p| [p.0, p.1]));
        // The buffers with a format.
        for (entry, format, data) in [
            (0, DXGI_FORMAT_R32_UINT, bytes_of(&scene.glow[1])),
            (1, DXGI_FORMAT_R8_UINT, &scene.ages),
            (2, DXGI_FORMAT_R8G8B8A8_UINT, bytes_of(&scene.means)),
            (5, DXGI_FORMAT_R32_UINT, bytes_of(&scene.glow[0])),
        ] {
            let made = card.upload(data);
            srv(&made, format, Some((0, PROBE_COUNT)), slot(next));
            lists[LISTS[1] + entry] = next as u32;
            next += 1;
            kept.push(made);
        }
        // What it writes.
        let mut out = Vec::new();
        for (entry, format, texel) in [
            (10, DXGI_FORMAT_R8G8B8A8_UINT, 4),
            (11, DXGI_FORMAT_R32_UINT, 4),
            (12, DXGI_FORMAT_R8_UINT, 1),
        ] {
            let made = card.buffer(D3D12_HEAP_TYPE_DEFAULT, (PROBE_COUNT * texel) as usize);
            let old: Vec<u8> = if entry == 10 {
                bytes_of(&scene.notes).to_vec()
            } else {
                vec![0x5a; (PROBE_COUNT * texel) as usize]
            };
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        NumElements: PROBE_COUNT,
                        ..Default::default()
                    },
                },
            };
            // SAFETY: as above.
            unsafe {
                card.device
                    .CreateUnorderedAccessView(&made, None, Some(&desc), slot(next))
            };
            lists[LISTS[1] + entry] = next as u32;
            next += 1;
            out.push((made, card.upload(&old), format, texel));
        }
        for (entry, format, texel) in [
            (13, DXGI_FORMAT_R16G16B16A16_FLOAT, 8),
            (14, DXGI_FORMAT_R32_UINT, 4),
        ] {
            let made = card.texture(format, ATLAS, true);
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            // SAFETY: as above.
            unsafe {
                card.device
                    .CreateUnorderedAccessView(&made, None, Some(&desc), slot(next))
            };
            lists[LISTS[1] + entry] = next as u32;
            next += 1;
            let pitch = (ATLAS[0] * texel).next_multiple_of(256);
            out.push((
                made,
                card.upload(&vec![0x11; (pitch * ATLAS[1]) as usize]),
                format,
                texel,
            ));
        }
        kept.push(all);
        let zero = vec![0u32; HEAP as usize + 4];
        Self {
            heap,
            lists: card.upload(bytes_of(&lists)),
            shifts: card.upload(bytes_of(&shifts)),
            strides: card.upload(bytes_of(&zero)),
            out,
            _kept: kept,
        }
    }

    /// Binds what `program` reads.
    fn bind(&self, list: &ID3D12GraphicsCommandList, program: &Program) {
        let mut words = [0u32; 8];
        words[4] = LISTS[0] as u32 * 32;
        words[5] = LISTS[1] as u32 * 32;
        words[6] = FIRST;
        // SAFETY: a root constant of 8 dwords and one root view for each of the interface's.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&program.root);
            list.SetPipelineState(&program.pipeline);
            list.SetComputeRoot32BitConstants(0, 8, words.as_ptr().cast(), 0);
            for (n, &slot) in program.root_srvs.iter().enumerate() {
                let buffer = match slot {
                    SLOT_TABLES => &self.lists,
                    SLOT_SHIFTS => &self.shifts,
                    SLOT_STRIDES => &self.strides,
                    other => panic!("t{other} space1, which this test does not bind"),
                };
                list.SetComputeRootShaderResourceView(n as u32 + 1, buffer.GetGPUVirtualAddress());
            }
        }
    }

    /// Everything written by `program`, one launch over all probes but the first [`FIRST`].
    fn written(&self, card: &Card, program: &Program) -> Written {
        let back: Vec<_> = self
            .out
            .iter()
            .map(|(_, old, ..)| {
                // SAFETY: a live buffer.
                let size = unsafe { old.GetDesc() }.Width as usize;
                (card.buffer(D3D12_HEAP_TYPE_READBACK, size), size)
            })
            .collect();
        let (common, dest, from, uav) = (
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        );
        card.run(|list| {
            // SAFETY: copies of whole buffers and pictures between resources of the same size.
            unsafe {
                for (n, (made, old, format, texel)) in self.out.iter().enumerate() {
                    if n < 3 {
                        list.ResourceBarrier(&[transition(made, common, dest)]);
                        list.CopyBufferRegion(made, 0, old, 0, u64::from(PROBE_COUNT * texel));
                    } else {
                        list.CopyTextureRegion(
                            &plain(made),
                            0,
                            0,
                            0,
                            &rows(old, *format, ATLAS, *texel).0,
                            None,
                        );
                    }
                    list.ResourceBarrier(&[transition(made, dest, uav)]);
                }
                self.bind(list, program);
                list.Dispatch(PROBE_COUNT - FIRST, 1, 1);
                for (n, (made, _, format, texel)) in self.out.iter().enumerate() {
                    list.ResourceBarrier(&[transition(made, uav, from)]);
                    if n < 3 {
                        list.CopyBufferRegion(
                            &back[n].0,
                            0,
                            made,
                            0,
                            u64::from(PROBE_COUNT * texel),
                        );
                        list.ResourceBarrier(&[transition(made, from, common)]);
                    } else {
                        list.CopyTextureRegion(
                            &rows(&back[n].0, *format, ATLAS, *texel).0,
                            0,
                            0,
                            0,
                            &plain(made),
                            None,
                        );
                        list.ResourceBarrier(&[transition(made, from, dest)]);
                    }
                }
            }
        });
        let mut read = back.iter().map(|(buffer, size)| {
            // SAFETY: the card is done with the buffer, which holds `size` bytes.
            unsafe {
                let mut at = std::ptr::null_mut();
                buffer.Map(0, None, Some(&mut at)).unwrap();
                let bytes = std::slice::from_raw_parts(at.cast::<u8>(), *size).to_vec();
                buffer.Unmap(0, None);
                bytes
            }
        });
        let mut next = || read.next().unwrap();
        Written {
            notes: next(),
            glow: next(),
            ages: next(),
            light: next(),
            packed: next(),
        }
    }

    /// Milliseconds of the card for `n` launches of `program`, one after the other.
    fn times(&self, card: &Card, program: &Program, n: u32) -> f64 {
        let back = card.buffer(D3D12_HEAP_TYPE_READBACK, 256);
        // SAFETY: two queries of a heap of two, resolved into a buffer that holds them.
        unsafe {
            let desc = D3D12_QUERY_HEAP_DESC {
                Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                Count: 2,
                NodeMask: 0,
            };
            let mut heap: Option<ID3D12QueryHeap> = None;
            card.device.CreateQueryHeap(&desc, &mut heap).unwrap();
            let heap = heap.unwrap();
            let uav = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
            let state = |n: usize| {
                if n < 3 {
                    D3D12_RESOURCE_STATE_COMMON
                } else {
                    D3D12_RESOURCE_STATE_COPY_DEST
                }
            };
            card.run(|list| {
                for (k, (made, ..)) in self.out.iter().enumerate() {
                    list.ResourceBarrier(&[transition(made, state(k), uav)]);
                }
                self.bind(list, program);
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                let wait = D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                };
                for _ in 0..n {
                    list.Dispatch(PROBE_COUNT - FIRST, 1, 1);
                    list.ResourceBarrier(std::slice::from_ref(&wait));
                }
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                for (k, (made, ..)) in self.out.iter().enumerate() {
                    list.ResourceBarrier(&[transition(made, uav, state(k))]);
                }
            });
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).unwrap();
            let [from, to] = at.cast::<[u64; 2]>().read();
            back.Unmap(0, None);
            to.wrapping_sub(from) as f64 * 1000.0
                / card.queue.GetTimestampFrequency().unwrap() as f64
        }
    }
}

/// How far two results are apart: values, those that differ, those more than one step apart, and
/// the most steps.
#[derive(Default, Debug)]
struct Apart {
    values: u64,
    differ: u64,
    further: u64,
    most: u64,
}

impl Apart {
    fn add(&mut self, a: i64, b: i64) {
        let steps = a.abs_diff(b);
        self.values += 1;
        self.differ += u64::from(steps > 0);
        self.further += u64::from(steps > 1);
        self.most = self.most.max(steps);
    }

    /// Halves, as their place on the line of all halves.
    fn halves(&mut self, a: &[u8], b: &[u8]) {
        let place = |h: &[u8]| {
            let h = i64::from(u16::from_le_bytes([h[0], h[1]]));
            if h & 0x8000 != 0 { -(h & 0x7fff) } else { h }
        };
        a.chunks(2)
            .zip(b.chunks(2))
            .for_each(|(a, b)| self.add(place(a), place(b)));
    }

    /// Three numbers of nine bits with one power of two: in steps of the larger power.
    fn shared(&mut self, a: &[u8], b: &[u8]) {
        for (a, b) in a.chunks(4).zip(b.chunks(4)) {
            let [a, b] = [a, b].map(|w| u32::from_le_bytes(w.try_into().unwrap()));
            let power = (a >> 27).max(b >> 27);
            for k in 0..3 {
                let [x, y] = [a, b].map(|w| {
                    f64::from(w >> (9 * k) & 511) * 2f64.powi((w >> 27) as i32 - power as i32)
                });
                self.add(0, (x - y).abs().ceil() as i64);
            }
        }
    }

    fn whole(&mut self, a: &[u8], b: &[u8]) {
        a.iter()
            .zip(b)
            .for_each(|(&a, &b)| self.add(a.into(), b.into()));
    }
}

fn apart(a: &Written, b: &Written) -> [(&'static str, Apart); 5] {
    let mut of = [
        "probe's notes",
        "probe's light",
        "probe's age",
        "light",
        "light, packed",
    ]
    .map(|n| (n, Apart::default()));
    // (A note holds two numbers of four bits in its second byte.)
    let nibbles = |n: &[u8]| {
        n.iter()
            .enumerate()
            .flat_map(|(k, &b)| if k % 4 == 1 { [b & 15, b >> 4] } else { [b, 0] })
            .collect::<Vec<u8>>()
    };
    of[0].1.whole(&nibbles(&a.notes), &nibbles(&b.notes));
    of[1].1.shared(&a.glow, &b.glow);
    of[2].1.whole(&a.ages, &b.ages);
    of[3].1.halves(&a.light, &b.light);
    of[4].1.shared(&a.packed, &b.packed);
    of
}

fn pack() -> PathBuf {
    PathBuf::from(
        std::env::var_os("JAXE_SHADER_REPLACE")
            .expect("JAXE_SHADER_REPLACE, a built target/shader-replace"),
    )
}

fn ours() -> File {
    room::built(PROBES)
}

fn settle() {
    emit::set_host_amd(true);
    emit::set_host_rdna(true);
    emit::set_host_max_wave(64);
    emit::set_host_native_16bit(true);
    emit::set_view_heap_limit(999_999);
    emit::set_view_title_limit(606_782);
}

/// The fewest and most lanes a program asks for, from its container.
fn lanes(dxil: &[u8]) -> [u32; 2] {
    let container = Container::parse(dxil).unwrap();
    let info = container.part(FourCC::PSV0).unwrap().data;
    [20, 24].map(|at| u32::from_le_bytes(info[at..at + 4].try_into().unwrap()))
}

/// Halves are counted along the line of all halves, zero crossed, and colours of one power by the
/// larger power's step.
#[test]
fn distances_are_steps_of_the_last_bit() {
    let bytes = |h: &[u16]| h.iter().flat_map(|h| h.to_le_bytes()).collect::<Vec<u8>>();
    let mut halves = Apart::default();
    halves.halves(
        &bytes(&[0x3c00, 0x3bff, 0x0001, 0x7000]),
        &bytes(&[0x3c00, 0x3c00, 0x8001, 0x7003]),
    );
    assert_eq!(
        (halves.values, halves.differ, halves.further, halves.most),
        (4, 3, 2, 3)
    );
    // 256 at one power is 128 at the next: the same light. One more in the smaller is half a step.
    let colour = |power: u32, r: u32, g: u32| (power << 27 | g << 9 | r).to_le_bytes();
    let mut shared = Apart::default();
    shared.shared(&colour(20, 256, 7), &colour(21, 128, 4));
    assert_eq!(
        (shared.values, shared.differ, shared.further, shared.most),
        (3, 1, 0, 1)
    );
}

/// The runtime does not look inside a container, so ours must hold where Microsoft's validator
/// does: as built and with the marks moved.
#[test]
#[ignore = "requires JAXE_SHADER_REPLACE, a built target/shader-replace, and JAXE_DXIL, the dxil.dll of its dxc or a newer one"]
fn the_built_file_is_valid_with_its_marks_moved_and_nothing_else_changed() {
    let mut validator =
        emit::validator::Validator::load(emit::validator::Validator::default_path().as_deref())
            .unwrap();
    for hash in [PROBES, scene::lamps::HASH] {
        let built = room::built(hash).bytes;
        let (free, marks) = precise::without_marks(&built).unwrap();
        println!("{hash}: {marks} marks moved, {} bytes", built.len());
        assert!(marks > 500 && free.len() == built.len());
        for (name, bytes) in [("as built", &built), ("marks moved", &free)] {
            let mut signed = bytes.clone();
            validator
                .validate(&mut signed)
                .unwrap_or_else(|e| panic!("{hash}, {name}: {e}"));
            assert!(
                signed == *bytes,
                "{hash}, {name}: the digest is the validator's own"
            );
        }
    }
}

/// The result does not hang on how the layer hands the views over: at slots of their own, begun
/// early, or by their place in the heap. Nor on the marks but for the last bit. And it does hang on
/// what is in them: each input changed alone changes it.
#[test]
#[ignore = "requires a D3D12 device and JAXE_SHADER_REPLACE, a built target/shader-replace"]
fn the_program_written_by_hand_reads_each_view_where_the_layer_puts_it() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let file = ours();
    let strict = Program::new(&host, &translation(file.bytes.clone()));
    let free = Program::new(
        &host,
        &translation(precise::without_marks(&file.bytes).unwrap().0),
    );
    for seed in 0..5 {
        let base = scene(seed);
        let set = Set::new(&card, &base, Shown::AtSlots);
        let written = set.written(&card, &strict);
        assert!(
            written == set.written(&card, &strict),
            "scene {seed}: twice the same"
        );
        assert!(
            written == Set::new(&card, &base, Shown::InTheHeap).written(&card, &strict),
            "scene {seed}: by place in the heap"
        );
        // The probes before the first group stay as they were, the others are written.
        let old: &[u8] = bytes_of(&base.notes);
        let first = FIRST as usize * 4;
        assert!(
            written.notes[..first] == old[..first]
                && written.ages[..FIRST as usize].iter().all(|&a| a == 0x5a)
        );
        assert!(
            written.ages[FIRST as usize..]
                .iter()
                .filter(|&&a| a != 0x5a)
                .count()
                > PROBE_COUNT as usize * 8 / 10
        );
        let packed = seed % 2 == 1;
        assert_eq!(written.light.iter().any(|&b| b != 0x11), !packed);
        assert_eq!(written.packed.iter().any(|&b| b != 0x11), packed);
        println!(
            "scene {seed}, with the marks and without: {:?}",
            apart(&written, &set.written(&card, &free))
        );
        assert!(set.times(&card, &strict, 2) > 0.0);
        assert!(
            written == set.written(&card, &strict),
            "scene {seed}: after the launches that are timed"
        );
    }
    let base = scene(1);
    let written = Set::new(&card, &base, Shown::AtSlots).written(&card, &strict);
    let mut same = Vec::new();
    let mut change = |name: &str, change: &dyn Fn(&mut Scene)| {
        let mut other = scene(1);
        change(&mut other);
        if Set::new(&card, &other, Shown::AtSlots).written(&card, &strict) == written {
            same.push(name.to_owned());
        }
    };
    let bit = |words: &mut Vec<u32>, at: usize| words[at] ^= 1 << 22;
    change("grid", &|s| s.grid[451] = 32);
    change("exposure", &|s| bit(&mut s.exposure, 0));
    change("view", &|s| bit(&mut s.view, 4));
    change("past exposure", &|s| bit(&mut s.past_exposure, 0));
    change("heads", &|s| {
        s.heads[0]
            .iter_mut()
            .skip(1)
            .step_by(3)
            .for_each(|w| *w ^= 1 << 21)
    });
    change("past heads", &|s| {
        s.heads[1]
            .iter_mut()
            .skip(1)
            .step_by(3)
            .for_each(|w| *w ^= 1 << 21)
    });
    for row in [
        2 * 4,
        3 * 4 + 2,
        5 * 4 + 1,
        7 * 4,
        8 * 4,
        16 * 4 + 3,
        21 * 4,
        22 * 4 + 1,
        23 * 4 + 2,
        28 * 4 + 2,
        29 * 4 + 1,
        30 * 4 + 1,
        31 * 4 + 1,
        33 * 4,
    ] {
        change(&format!("rule word {row}"), &|s| match row {
            8 => s.rules[row] = 0,
            114 => s.rules[row] = 3,
            125 => s.rules[row] = 1,
            _ => s.rules[row] ^= 1 << 22,
        });
    }
    change("light", &|s| {
        s.light[0].iter_mut().for_each(|h| *h ^= 1 << 9)
    });
    change("past light", &|s| {
        s.light[1].iter_mut().for_each(|h| *h ^= 1 << 9)
    });
    change("reach", &|s| s.reach[0].iter_mut().for_each(|w| *w = 0));
    change("past reach", &|s| {
        s.reach[1].iter_mut().for_each(|w| *w = 0)
    });
    change("tone", &|s| s.tone ^= 1 << 22);
    change("motion", &|s| s.motion.fill(u32::from(half(20.0))));
    change("glow", &|s| {
        s.glow[0].iter_mut().for_each(|w| *w ^= 1 << 26)
    });
    change("past glow", &|s| {
        s.glow[1].iter_mut().for_each(|w| *w ^= 1 << 26)
    });
    change("ages", &|s| s.ages.fill(1));
    change("means", &|s| s.means.iter_mut().for_each(|w| *w ^= 0xff));
    change("notes", &|s| s.notes.iter_mut().for_each(|w| *w ^= 0xff));
    assert!(same.is_empty(), "changed and not seen: {same:?}");
}

/// The title's program as translated, and the one written by hand, on the same scenes: the same
/// values, or one step beside in a few. With what each takes, by turns.
///
/// Limits set before the first run on a card, from Coroq's own comparison on a Radeon (5 of 65,536
/// points one step beside): of the values written at most one in 1,000 differs, one in 10,000 by
/// more than a step. The title's is translated by the switches of this process: for the times of
/// play give it the launcher's `JAXE_SHADER_OPT` (`release/jaxe.ps1`).
#[test]
#[ignore = "requires JAXE_TEST_SHADER_CACHE, JAXE_SHADER_REPLACE and a D3D12 device"]
fn the_program_written_by_hand_gives_what_the_titles_gives() {
    settle();
    let cache = std::fs::read(std::env::var_os("JAXE_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = cache
        .strip_prefix(b"VICPSHD1")
        .expect("created-shaders.bin");
    let title = loop {
        let (size, rest) = records
            .split_first_chunk::<4>()
            .expect("the program is not in JAXE_TEST_SHADER_CACHE");
        let (input, next) = rest.split_at(u32::from_le_bytes(*size) as usize);
        if &blake3::hash(input).to_hex()[..16] == PROBES {
            break emit::translate(input).unwrap();
        }
        records = next;
    };
    // The one thing nobody could see without the title's file: that it hands over what ours was
    // written against.
    assert!(
        fits(PROBES, &title),
        "the translation's interface: {}",
        interface(&title)
    );
    let mut replaced = title.clone();
    replaced.dxil = code(&ours());
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let (before, after) = (Program::new(&host, &title), Program::new(&host, &replaced));
    println!(
        "lanes, fewest and most: the title's {:?}, written by hand {:?}",
        lanes(&title.dxil),
        lanes(&replaced.dxil)
    );
    let mut total = Apart::default();
    let mut sets = Vec::new();
    for seed in 0..20 {
        let set = Set::new(&card, &scene(seed), Shown::AtSlots);
        let (a, b) = (set.written(&card, &before), set.written(&card, &after));
        assert!(
            a == set.written(&card, &before),
            "scene {seed}: the title's program does not give itself again"
        );
        for (name, of) in apart(&a, &b) {
            // The light goes to one of two pictures, by turns.
            if name
                == if seed % 2 == 1 {
                    "light"
                } else {
                    "light, packed"
                }
            {
                assert_eq!(of.differ, 0, "scene {seed}, {name}: written by one of them");
                continue;
            }
            println!("scene {seed}, {name}: {of:?}");
            total.values += of.values;
            total.differ += of.differ;
            total.further += of.further;
            total.most = total.most.max(of.most);
        }
        sets.push(set);
        sets.truncate(3);
    }
    println!("all: {total:?}");
    // 200 launches each, three turns, after one that warms the card up.
    for turn in 0..4 {
        let times: Vec<[f64; 2]> = sets
            .iter()
            .map(|s| [s.times(&card, &before, 200), s.times(&card, &after, 200)])
            .collect();
        let mean = |k: usize| times.iter().map(|t| t[k]).sum::<f64>() / (200 * times.len()) as f64;
        println!(
            "turn {turn}: the title's {:.4} ms a launch, written by hand {:.4} ms",
            mean(0),
            mean(1)
        );
    }
    assert!(total.differ * 1_000 <= total.values, "{total:?}");
    assert!(total.further * 10_000 <= total.values, "{total:?}");
}
