//! The programs on a device of this test's own, over a small scene with all that the title's has: two structures, a
//! leaf with holes, glass, plain and packed lists of corners, places in a texture of both kinds.
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::core::Interface;

use super::*;

const SIZE: [u32; 2] = [60, 36];
const SLOT_COUNT: u32 = 16;
const RADIUS: f32 = 20.0;

struct Card {
    device: ID3D12Device5,
    queue: ID3D12CommandQueue,
    slots: ID3D12DescriptorHeap,
}

impl Card {
    fn buffer(&self, bytes: u64, heap: D3D12_HEAP_TYPE, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        };
        self.made(&desc, heap, state)
    }

    fn made(&self, desc: &D3D12_RESOURCE_DESC, heap: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
        let mut made: Option<ID3D12Resource> = None;
        // SAFETY: plain creation.
        unsafe { self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) }.unwrap();
        made.unwrap()
    }

    /// On the card, for shaders to write.
    fn own(&self, bytes: u64, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
        self.buffer(bytes, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, state)
    }

    fn filled<T: Copy>(&self, values: &[T]) -> ID3D12Resource {
        let bytes = size_of_val(values);
        let buffer = self.buffer(bytes as u64, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ);
        let mut at = std::ptr::null_mut();
        // SAFETY: a mapped buffer of these bytes.
        unsafe {
            buffer.Map(0, None, Some(&mut at)).unwrap();
            std::ptr::copy_nonoverlapping(values.as_ptr().cast::<u8>(), at.cast(), bytes);
        }
        buffer
    }

    fn run(&self, record: impl FnOnce(&ID3D12GraphicsCommandList4)) {
        // SAFETY: a list of this test's own, waited for before anything it names goes.
        unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
            let list: ID3D12GraphicsCommandList4 =
                self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
            record(&list);
            list.Close().unwrap();
            self.queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
            let fence: ID3D12Fence = self.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            self.queue.Signal(&fence, 1).unwrap();
            let event = CreateEventW(None, false, false, None).unwrap();
            fence.SetEventOnCompletion(1, event).unwrap();
            WaitForSingleObject(event, INFINITE);
            self.device.GetDeviceRemovedReason().expect("the device is removed");
        }
    }

    fn slot(&self, index: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        // SAFETY: plain queries.
        unsafe {
            let step = self.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            let start = self.slots.GetCPUDescriptorHandleForHeapStart();
            D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + (index * step) as usize }
        }
    }

    /// A view of a whole buffer: raw, or of numbers of `format`.
    fn show_buffer(&self, index: u32, buffer: &ID3D12Resource, format: Option<DXGI_FORMAT>) {
        // SAFETY: a live buffer and a slot of the heap.
        unsafe {
            let bytes = buffer.GetDesc().Width as u32;
            let (format, each, flags) = match format {
                None => (DXGI_FORMAT_R32_TYPELESS, 4, D3D12_BUFFER_SRV_FLAG_RAW),
                Some(format) => (format, 2, D3D12_BUFFER_SRV_FLAG_NONE),
            };
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV { NumElements: bytes / each, Flags: flags, ..Default::default() },
                },
            };
            self.device.CreateShaderResourceView(buffer, Some(&desc), self.slot(index));
        }
    }

    /// A texture of `words`, four bytes a texel, and a view of it at `index`.
    fn texture(&self, index: u32, [w, h]: [u32; 2], format: DXGI_FORMAT, words: &[u32]) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(w),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        let texture = self.made(&desc, D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_STATE_COPY_DEST);
        let pitch = (w * 4).next_multiple_of(256);
        let mut rows = vec![0u32; (pitch / 4 * h) as usize];
        for y in 0..h {
            let (to, from) = ((y * pitch / 4) as usize, (y * w) as usize);
            rows[to..to + w as usize].copy_from_slice(&words[from..from + w as usize]);
        }
        let from = self.filled(&rows);
        self.run(|list| {
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: w, Height: h, Depth: 1, RowPitch: pitch },
            };
            // SAFETY: lent for the call.
            let lent = |r: &ID3D12Resource| unsafe { std::mem::transmute_copy(r) };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: lent(&texture),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: lent(&from),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
            };
            // SAFETY: an open list; the rows lie as the footprint says.
            unsafe {
                list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                let read = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
                list.ResourceBarrier(&[transition(&texture, D3D12_RESOURCE_STATE_COPY_DEST, read)]);
            }
        });
        // SAFETY: a live texture and a slot of the heap.
        unsafe { self.device.CreateShaderResourceView(&texture, None, self.slot(index)) };
        texture
    }

    fn structure(&self, inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> ID3D12Resource {
        let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        // SAFETY: the inputs stand for the call and until the build is done.
        unsafe { self.device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes) };
        let built = self.own(sizes.ResultDataMaxSizeInBytes, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE);
        let scratch = self.own(sizes.ScratchDataSizeInBytes, D3D12_RESOURCE_STATE_COMMON);
        self.run(|list| {
            // SAFETY: an open list and live buffers of the sizes asked for.
            unsafe {
                let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                    DestAccelerationStructureData: built.GetGPUVirtualAddress(),
                    Inputs: inputs,
                    SourceAccelerationStructureData: 0,
                    ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
                };
                list.BuildRaytracingAccelerationStructure(&desc, None);
            }
        });
        built
    }

    fn quad(&self, corners: &ID3D12Resource, solid: bool) -> ID3D12Resource {
        let flags = if solid { D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE } else { D3D12_RAYTRACING_GEOMETRY_FLAG_NONE };
        let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
            Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
            Flags: flags,
            Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
                Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                    VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                    VertexCount: 6,
                    VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE {
                        // SAFETY: a live buffer.
                        StartAddress: unsafe { corners.GetGPUVirtualAddress() },
                        StrideInBytes: 12,
                    },
                    ..Default::default()
                },
            },
        };
        self.structure(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL,
            NumDescs: 1,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry },
            ..Default::default()
        })
    }

    /// Of `things`: the structure, its number with the title's mark for what has holes, and its record.
    fn scene(&self, things: &[(&ID3D12Resource, u32, u32)]) -> ID3D12Resource {
        let all: Vec<_> = things
            .iter()
            .map(|&(structure, id, record)| D3D12_RAYTRACING_INSTANCE_DESC {
                Transform: [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
                _bitfield1: id | 0xff << 24,
                _bitfield2: record,
                // SAFETY: a live buffer.
                AccelerationStructure: unsafe { structure.GetGPUVirtualAddress() },
            })
            .collect();
        let all = self.filled(&all);
        self.structure(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
            NumDescs: things.len() as u32,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            // SAFETY: a live buffer.
            Anonymous: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: unsafe { all.GetGPUVirtualAddress() } },
            ..Default::default()
        })
    }
}

/// Two triangles from `x` to `y` at the depth `z`, their front towards less depth, or more.
fn quad([left, right]: [f32; 2], [low, high]: [f32; 2], z: f32, back: bool) -> [[f32; 3]; 6] {
    let [a, b, c, d] = [[left, high, z], [right, high, z], [right, low, z], [left, low, z]];
    if back { [a, c, b, a, d, c] } else { [a, b, c, a, c, d] }
}

/// A record of a triangle's, by its words.
fn record(words: &[(usize, u32)]) -> [u32; 29] {
    let mut all = [0; 29];
    words.iter().for_each(|&(at, word)| all[at / 4] = word);
    all
}

/// The places in a texture of a quad's four corners as the title keeps them: pairs of floats, or of 16 bits with a scale.
fn vertices(floats: bool) -> Vec<u32> {
    const AT: usize = 128;
    let places = [[0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let (kind, stride) = if floats { (2, 8) } else { (1, 4) };
    let mut words = vec![0u32; AT / 4];
    words[3] = kind | (stride / 4) << 5 | (AT as u32 / 4) << 9;
    words[31] = 2.0f32.to_bits();
    for [u, v] in places {
        if floats {
            words.extend([u.to_bits(), v.to_bits()]);
        } else {
            let half = |x: f32| (x / 2.0 * 32767.0).round() as u32;
            words.push(half(u) | half(v) << 16);
        }
    }
    words
}

#[test]
#[ignore = "isolated D3D12 ray tracing device"]
fn the_rays_meet_what_stands_there_with_its_colour() {
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: plain creation of a device, a queue and a heap of this test's own.
    let card = unsafe {
        D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device).expect("a D3D12 device");
        let device: ID3D12Device5 = device.unwrap().cast().unwrap();
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
        let bytes = size_of_val(&options) as u32;
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS5, (&raw mut options).cast(), bytes).unwrap();
        assert!(options.RaytracingTier.0 >= D3D12_RAYTRACING_TIER_1_1.0, "ray queries");
        let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
        let slots = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: SLOT_COUNT,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        Card { device, queue, slots }
    };
    over(&card.device.cast().unwrap(), DXGI_FORMAT_R10G10B10A2_UNORM).expect("the program that shows it");

    // Near: a wall on the left, a leaf with holes in its left half before the upper part of it, glass before all of it,
    // and two walls behind the eye. Far: ground, in the lower half of the picture. The rest is sky.
    let quads = [
        quad([-5.0, 0.0], [-5.0, 5.0], 5.0, false),
        quad([-3.0, 0.0], [0.0, 3.0], 3.0, false),
        quad([-2.0, 0.0], [-2.0, 2.0], 2.0, false),
        quad([-5000.0, 0.0], [-5000.0, 5000.0], -10.0, true),
        quad([0.0, 5000.0], [-5000.0, 5000.0], -10.0, true),
        quad([-100.0, 100.0], [-100.0, 0.0], 100.0, false),
    ];
    let corners = quads.map(|q| card.filled(&q));
    let [wall, leaf, glass, behind, beside, ground] = std::array::from_fn(|i| card.quad(&corners[i], ![1, 2].contains(&i)));
    let near = card.scene(&[(&wall, 1, 0), (&leaf, 0x80_0002, 1), (&glass, 3, 2), (&behind, 4, 3), (&beside, 6, 5)]);
    // (More bits than a record's number has.)
    let far = card.scene(&[(&ground, 5, 0x4004)]);

    // Slots of the heap. Of the packed list and of one kind of vertices the view begins early.
    const PLAIN: u32 = 1;
    const PACKED: u32 = 2;
    const FLOATS: u32 = 3;
    const SHORTS: u32 = 4;
    const GREEN: u32 = 5;
    const RED: u32 = 6;
    const BLUE: u32 = 7;
    const AWAY: u32 = 8;
    const LAYER_AWAY: u32 = 9;
    const GRID: [u32; 2] = [SIZE[0] / 2, SIZE[1] / 2];
    let plain = card.filled(&[0u16, 1, 2, 0, 2, 3, 0, 0]);
    card.show_buffer(PLAIN, &plain, Some(DXGI_FORMAT_R16_UINT));
    // Two blocks of corners: the second triangle's begin at the fourth number.
    let mut packed = vec![0xdead_beefu32, 2, 2, 0];
    packed.extend([0, 0, 0, 0, 0, 3, 0, 0]);
    packed.extend([1 << 7 | 2 << 14, 1 << 7 | 2 << 14 | 1 << 21]);
    packed.extend([1 << 16, 2, 3 << 16 | 2]);
    let packed = card.filled(&packed);
    card.show_buffer(PACKED, &packed, None);
    let floats = card.filled(&vertices(true));
    card.show_buffer(FLOATS, &floats, None);
    let shorts = card.filled(&[vec![0xdead_beef; 2], vertices(false)].concat());
    card.show_buffer(SHORTS, &shorts, None);
    let green = card.texture(GREEN, [4, 4], DXGI_FORMAT_R8G8B8A8_UNORM, &[0xff00_ff00; 16]);
    let holes: Vec<u32> = (0..64 * 64).map(|i| if i % 64 < 32 { 0x0000_00ff } else { 0xff00_00ff }).collect();
    let red = card.texture(RED, [64, 64], DXGI_FORMAT_R8G8B8A8_UNORM, &holes);
    let blue = card.texture(BLUE, [4, 4], DXGI_FORMAT_R8G8B8A8_UNORM, &[0xffff_0000; 16]);

    // What each pixel has to show.
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Seen {
        Sky,
        Wall,
        Leaf,
        Ground,
    }
    let at = |x: u32, y: u32| ((x as f32 + 0.5) / SIZE[0] as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / SIZE[1] as f32 * 2.0);
    let seen = |x, y| match at(x, y) {
        (x, y) if x < 0.0 && y > 0.0 => Seen::Leaf,
        (x, _) if x < 0.0 => Seen::Wall,
        (_, y) if y < 0.0 => Seen::Ground,
        _ => Seen::Sky,
    };
    let pixels: Vec<(u32, u32)> = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))).collect();
    let depth = |s| match s {
        Seen::Sky => 1e9f32,
        Seen::Wall => 5.0,
        Seen::Leaf => 3.0,
        Seen::Ground => 100.0,
    };
    // The scene's as the card keeps it, with the two numbers of the camera below.
    let depths: Vec<u32> = pixels.iter().map(|&(x, y)| (1.0 - 0.1 / depth(seen(x, y))).to_bits()).collect();
    let away = card.texture(AWAY, SIZE, DXGI_FORMAT_R32_FLOAT, &depths);
    // The layer's: half as many pixels each way in a texture of the full size. What lies around them is another picture.
    let layers: Vec<u32> =
        pixels.iter().map(|&(x, y)| if x < GRID[0] && y < GRID[1] { depth(seen(2 * x, 2 * y)) } else { 77.0 }.to_bits()).collect();
    let layer = card.texture(LAYER_AWAY, SIZE, DXGI_FORMAT_R32_FLOAT, &layers);

    let mut slots = vec![0u32; SLOT_COUNT as usize];
    (slots[PACKED as usize], slots[SHORTS as usize]) = (4, 8);
    for texture in [GREEN, RED, BLUE] {
        slots[texture as usize] = crate::descriptor::host::SHIFT_TEXTURE;
    }
    let slots = card.filled(&slots);
    let materials = card.filled(&[0, 0, 0, 0, GREEN, 0, 0, 0, RED, 0, 0, 0, BLUE, 0, 0, 0, AWAY, 0]);
    let one = 1.0f32.to_bits();
    let records = card.filled(&[
        record(&[(12, PLAIN), (16, FLOATS), (64, 16)]),
        record(&[(12, PACKED), (16, SHORTS), (24, 0x8000_0000), (52, RED), (64, 32), (68, one), (72, one)]),
        record(&[(0, 0x200)]),
        // A texture that the layer has not made as one: no colour, and it is not read.
        record(&[(12, PLAIN), (16, FLOATS), (64, 64)]),
        // Corners the other way round, in a list of their own.
        record(&[(4, 0x40), (12, PLAIN), (16, SHORTS), (64, 48)]),
        // A texture where the vertices should be.
        record(&[(12, PLAIN), (16, BLUE), (64, 16)]),
    ]);
    let mut camera = [0f32; 21];
    (camera[2], camera[4], camera[8], camera[12]) = (0.1, 1.0, 1.0, 1.0);
    let camera = card.filled(&camera);
    let mut scene = vec![0f32; 512];
    scene[1992 / 4] = RADIUS;
    let scene = card.filled(&scene);
    // The layer's copies, one behind the other, and for each instance its place.
    let mut copies = vec![0u32; 4];
    let places = quads.map(|q| {
        let at = copies.len() as u32 * 4;
        copies.extend([1, 0, 2]);
        copies.extend(q.iter().flatten().map(|v| v.to_bits()));
        at
    });
    let sources = [card.filled(&copies), card.filled(&places[..5]), card.filled(&places[5..])];
    let written = sources.each_ref().map(|from| {
        // SAFETY: a plain query.
        let bytes = unsafe { from.GetDesc() }.Width;
        let to = card.own(bytes, D3D12_RESOURCE_STATE_COPY_DEST);
        // SAFETY: an open list and two live buffers of as many bytes.
        card.run(|list| unsafe { list.CopyBufferRegion(&to, 0, from, 0, bytes) });
        to
    });

    let bytes = u64::from(SIZE[0] * SIZE[1]) * PIXEL;
    let back = |bytes| card.buffer(bytes, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
    let common = D3D12_RESOURCE_STATE_COMMON;
    let buffers = [card.own(bytes, common), card.own(u64::from(PLACES) * PLACE / 2, common), back(u64::from(PLACES) * PLACE)];
    let made = Made::new(&card.device.cast().unwrap(), buffers).expect("the programs");
    // SAFETY: plain queries of live buffers.
    let gpu = |r: &ID3D12Resource| unsafe { r.GetGPUVirtualAddress() };
    let sized = |r: &ID3D12Resource| (gpu(r), unsafe { r.GetDesc() }.Width);
    let inputs = Inputs {
        near: (gpu(&near), gpu(&written[1])),
        far: (gpu(&far), gpu(&written[2])),
        corners: gpu(&written[0]),
        records: sized(&records),
        materials: sized(&materials),
        camera: gpu(&camera),
        scene: gpu(&scene),
        slots: gpu(&slots),
        depth: Some(AWAY),
        layer: Some((LAYER_AWAY, GRID)),
    };
    let told = back(bytes);
    let mut first = None;
    // The second time the bounces end after 8 m, before the walls behind the eye, and are sent twice more.
    for (turn, reach) in [(0u32, 10000.0), (1, 8.0)] {
        made.forget(3);
        card.run(|list| {
            // SAFETY: an open list; everything named stands until it has run, and the place is this test's.
            unsafe {
                list.SetDescriptorHeaps(&[Some(card.slots.clone())]);
                made.record(&list.cast().unwrap(), &inputs, SIZE, turn, 3, (reach, turn == 1));
                list.ResourceBarrier(&[transition(&made.found, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                list.CopyBufferRegion(&told, 0, &made.found, 0, bytes);
            }
        });
        let (stamps, sums) = made.read(3);
        assert!(spans(stamps, 1.0).is_some(), "{stamps:?}");
        let mut found = vec![[0u32; 5]; pixels.len()];
        // SAFETY: a read-back buffer of these bytes, whose copy is done.
        unsafe {
            let mut at = std::ptr::null_mut();
            told.Map(0, None, Some(&mut at)).unwrap();
            std::ptr::copy_nonoverlapping(at.cast::<[u32; 5]>(), found.as_mut_ptr(), pixels.len());
            told.Unmap(0, None);
        }
        let (mut of, mut holes) = ([0u32; 4], 0);
        for (&(x, y), f) in pixels.iter().zip(&found) {
            let (cx, cy) = at(x, y);
            let mut want = seen(x, y);
            // The left half of the leaf is holes: the wall shows through. (Its middle is between two texels.)
            if want == Seen::Leaf && cx < -0.5 {
                want = Seen::Wall;
                holes += 1;
            }
            of[want as usize] += 1;
            let colour = [0, (COLOUR) << 24 | 255 << 8, COLOUR << 24 | 255, (COLOUR | IN_FAR) << 24 | 255 << 16][want as usize];
            // (Without the count of triangles looked at.)
            assert_eq!(f[2] & 0x1fff_ffff, colour, "{x} {y} {want:?}: {f:08x?}");
            if want != Seen::Sky {
                let way = depth(want) * (cx * cx + cy * cy + 1.0).sqrt();
                let t = f32::from_bits(f[0]);
                assert!((t - way).abs() < 1e-3 * way, "{x} {y} {want:?}: {t} for {way}");
                // And against the picture: where the leaf has holes it is farther.
                let apart = if want == Seen::Wall && seen(x, y) == Seen::Leaf { 0xff_0000 } else { 0xff00 };
                assert_eq!(f[1], COLOUR << 24 | apart, "{x} {y}: {:08x}", f[1]);
            } else {
                assert_eq!(f[3], 0, "no bounce from nothing");
            }
            // From the ground, outside of the near sphere, nothing is met. Behind the eye stand two walls without colour.
            if want == Seen::Ground {
                assert_eq!(f[3], 0);
            } else if f[3] & 3 << 24 != 0 {
                assert_eq!(f[3] & 0x1fff_ffff, NO_TEXTURE << 24);
                assert!(f32::from_bits(f[4]) > depth(want) + 9.0, "the walls stand 10 m behind the eye");
            }
        }
        assert!(of.iter().all(|n| *n > 50) && holes > 50, "{of:?} {holes}");
        let met = of[1] + of[2] + of[3];
        let again = found.iter().filter(|f| f[3] & 3 << 24 != 0).count() as u32;
        if turn == 0 {
            assert!(again > (of[1] + of[2]) * 9 / 10, "{again} of {of:?}");
        } else {
            assert_eq!(again, 0, "all end before the walls");
            assert!(stamps[3] > stamps[2], "{stamps:?}");
        }
        // Glass stands before the whole left half, and before the part of it with the leaf that too is looked at.
        let left = of[1] + of[2];
        let mut want = vec![met, of[3], 0, met, 0, 0, again, 0, met, met - holes, met - holes, met, met - holes];
        let within_8 = found.iter().filter(|f| f[2] != 0 && f32::from_bits(f[0]) < 8.0).count() as u32;
        want.extend([0, within_8, left, met]);
        let before = first.unwrap_or([0; SUMS]);
        let new: [u32; SUMS] = std::array::from_fn(|i| sums[i].wrapping_sub(before[i]));
        assert_eq!(new[..want.len()], want, "turn {turn}");
        assert_eq!((new[21], new[22], new[25]), (left, 0, 0), "turn {turn}");
        // As far as the picture, and five thirds of it through the holes.
        let steps = &new[STEPS];
        assert_eq!((steps[31] + steps[32], steps[43]), (met - holes, holes), "{steps:?}");
        let middle = [PIXELS, PIXELS + 1, PIXELS + 2].map(|i| f32::from_bits(sums[i]));
        let (cx, cy) = at(SIZE[0] / 2, SIZE[1] / 2);
        let way = 100.0 * (cx * cx + cy * cy + 1.0).sqrt();
        assert!(middle.iter().all(|m| (m - way).abs() < 0.01 * way), "{middle:?} {way}");
        first = Some(sums);
    }
    drop((near, far, green, red, blue, away, layer));
}

/// As the programs have them.
const COLOUR: u32 = 1;
const NO_TEXTURE: u32 = 3;
const IN_FAR: u32 = 8;
