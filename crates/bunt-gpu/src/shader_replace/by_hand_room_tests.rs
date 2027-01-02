//! A made-up scene ([`scene`]) on a card, for any program of a table 0 and a table 1, and the
//! comparisons made with it.
use super::scene::{Form, Kind, Place, Scene, Shape, blurs, hits, lamps, reflections};
use super::*;

/// The places of the lists of the two tables in the buffer of lists, which holds 1,024 of each.
const TABLES: [usize; 2] = [16, 1040];

fn format(form: Form) -> DXGI_FORMAT {
    match form {
        Form::Rgba8 => DXGI_FORMAT_R8G8B8A8_UNORM,
        Form::R8 => DXGI_FORMAT_R8_UNORM,
        Form::R8Uint => DXGI_FORMAT_R8_UINT,
        Form::Rg8Uint => DXGI_FORMAT_R8G8_UINT,
        Form::R32Float => DXGI_FORMAT_R32_FLOAT,
        Form::R32Uint => DXGI_FORMAT_R32_UINT,
        Form::Rg32Uint => DXGI_FORMAT_R32G32_UINT,
        Form::Rgba32Uint => DXGI_FORMAT_R32G32B32A32_UINT,
        Form::Rg16Float => DXGI_FORMAT_R16G16_FLOAT,
        Form::Rgba16Float => DXGI_FORMAT_R16G16B16A16_FLOAT,
        Form::Rgba32Float => DXGI_FORMAT_R32G32B32A32_FLOAT,
    }
}

/// What a program writes: the resource, its first contents, and of a picture its form and size.
struct Out {
    made: ID3D12Resource,
    old: ID3D12Resource,
    bytes: usize,
    picture: Option<(Form, [u32; 2])>,
}

impl Out {
    /// The state between launches: a buffer goes back to it by itself.
    fn rest(&self) -> D3D12_RESOURCE_STATES {
        match self.picture {
            Some(_) => D3D12_RESOURCE_STATE_COPY_DEST,
            None => D3D12_RESOURCE_STATE_COMMON,
        }
    }
}

pub(super) struct Room {
    heap: ID3D12DescriptorHeap,
    lists: ID3D12Resource,
    shifts: ID3D12Resource,
    strides: ID3D12Resource,
    out: Vec<Out>,
    groups: [u32; 3],
    number: u32,
    _kept: Vec<ID3D12Resource>,
}

/// A program and the dwords of user data its interface asks for.
pub(super) struct Guest {
    program: Program,
    words: Vec<u32>,
    /// Where the scene's constant goes.
    number: Option<usize>,
}

impl Guest {
    pub(super) fn new(host: &Host, shader: &HostShader) -> Self {
        let mut words = vec![0; shader.user_data_dwords() as usize];
        let mut number = None;
        for word in &shader.user_data {
            words[word.index as usize] = match (word.root, word.slot) {
                (RootType::Table, table @ 0..2) => TABLES[table as usize] as u32 * 32,
                (RootType::Other(USER_GROUP_BASE), _) => 0,
                (RootType::Constants, _) if word.dword == 0 && number.is_none() => {
                    number = Some(word.index as usize);
                    0
                }
                other => panic!("user data this test does not hand over: {other:?}"),
            };
        }
        Self {
            program: Program::new(host, shader),
            words,
            number,
        }
    }
}

fn rows_of(size: [u32; 3], texel: u32) -> (usize, usize) {
    let line = (size[0] * texel) as usize;
    (line, line.next_multiple_of(256))
}

/// The slices of a picture one after the other, each row on 256 bytes and each slice on 512.
fn spread(size: [u32; 3], texel: u32, data: &[u8]) -> (Vec<u8>, usize) {
    let (line, pitch) = rows_of(size, texel);
    let slice = (pitch * size[1] as usize).next_multiple_of(512);
    let mut out = vec![0; slice * size[2] as usize];
    for (n, row) in data.chunks(line).enumerate() {
        let (z, y) = (n / size[1] as usize, n % size[1] as usize);
        out[z * slice + y * pitch..][..line].copy_from_slice(row);
    }
    (out, slice)
}

impl Room {
    pub(super) fn new(card: &Card, scene: &Scene, shown: Shown) -> Self {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: a heap of the largest size every card of tier 3 has.
        let (heap, step, start) = unsafe {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: HEAP,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            };
            let heap: ID3D12DescriptorHeap = card.device.CreateDescriptorHeap(&desc).unwrap();
            let start = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            let step = card.device.GetDescriptorHandleIncrementSize(kind) as usize;
            (heap, step, start)
        };
        let at = |slot: usize| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: start + slot * step,
        };
        let mut lists = vec![0u32; 2048 + 16];
        let mut shifts = vec![0u32; HEAP as usize + 4];
        let (mut kept, mut out) = (Vec::new(), Vec::new());
        // Raw bytes all lie in one buffer, each with bytes of another before them.
        let mut whole: Vec<u32> = Vec::new();
        let mut firsts = Vec::new();
        for (n, view) in scene.views.iter().enumerate() {
            let (words, constants) = match &view.kind {
                Kind::Raw(words) => (words, false),
                Kind::Constants(words) => (words, true),
                _ => continue,
            };
            let early = match shown {
                Shown::AtSlots if !constants => n % 4,
                _ => 0,
            };
            whole.resize(whole.len().next_multiple_of(64) + 64, 0xdead_beef);
            firsts.push((whole.len(), early));
            whole.resize(whole.len() + early, 0xdead_beef);
            whole.extend(words);
        }
        whole.resize(whole.len().next_multiple_of(64) + 64, 0xdead_beef);
        let all = card.upload(bytes_of(&whole));
        let buffer = |made: &ID3D12Resource, format, first: usize, count: usize, slot: usize| {
            let raw = format == DXGI_FORMAT_R32_TYPELESS;
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: first as u64,
                        NumElements: count as u32,
                        Flags: if raw {
                            D3D12_BUFFER_SRV_FLAG_RAW
                        } else {
                            D3D12_BUFFER_SRV_FLAG_NONE
                        },
                        ..Default::default()
                    },
                },
            };
            // SAFETY: a view inside its resource, which lives as long as the room.
            unsafe {
                card.device
                    .CreateShaderResourceView(made, Some(&desc), at(slot))
            };
        };
        buffer(&all, DXGI_FORMAT_R32_TYPELESS, 0, whole.len(), HEAP_VIEW);
        let mut firsts = firsts.into_iter();
        let mut uploads = Vec::new();
        for (n, view) in scene.views.iter().enumerate() {
            // Those of the tables stand from slot 10 on, those the program picks where it looks.
            let slot = match view.place {
                Place::List(..) => 10 + n,
                Place::Heap(slot) => slot as usize,
            };
            let mut word = slot as u32;
            match &view.kind {
                Kind::Raw(words) => {
                    let (first, early) = firsts.next().unwrap();
                    let count = words.len() + early;
                    buffer(&all, DXGI_FORMAT_R32_TYPELESS, first, count, slot);
                    shifts[slot] = early as u32 * 4;
                }
                Kind::Constants(words) => {
                    let (first, _) = firsts.next().unwrap();
                    buffer(&all, DXGI_FORMAT_R32_TYPELESS, first, words.len(), slot);
                    if matches!(shown, Shown::InTheHeap) {
                        word = 1 << 31 | (first / 4) as u32;
                    }
                }
                Kind::Typed(form, data) => {
                    let made = card.upload(data);
                    let count = data.len() / form.bytes() as usize;
                    buffer(&made, format(*form), 0, count, slot);
                    kept.push(made);
                }
                Kind::Picture(shape, form, size, data) => {
                    let made = picture(card, *shape, format(*form), *size, false);
                    let (data, slice) = spread(*size, form.bytes(), data);
                    // SAFETY: a view of a whole picture that lives as long as the room.
                    unsafe {
                        card.device.CreateShaderResourceView(
                            &made,
                            Some(&view_of(*shape, format(*form), *size)),
                            at(slot),
                        )
                    };
                    uploads.push((made, card.upload(&data), *shape, *form, *size, slice));
                }
                Kind::WrittenRaw { .. } | Kind::WrittenTyped(..) => {
                    let (old, form) = match &view.kind {
                        Kind::WrittenTyped(form, old) => (old, Some(*form)),
                        Kind::WrittenRaw { old, typed } => (old, typed.then_some(Form::R32Uint)),
                        _ => unreachable!(),
                    };
                    let bytes = old.len() * 4;
                    let made = card.buffer(D3D12_HEAP_TYPE_DEFAULT, bytes);
                    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                        Format: form.map_or(DXGI_FORMAT_R32_TYPELESS, format),
                        ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                        Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                            Buffer: D3D12_BUFFER_UAV {
                                NumElements: bytes as u32 / form.map_or(4, Form::bytes),
                                Flags: if form.is_some() {
                                    D3D12_BUFFER_UAV_FLAG_NONE
                                } else {
                                    D3D12_BUFFER_UAV_FLAG_RAW
                                },
                                ..Default::default()
                            },
                        },
                    };
                    // SAFETY: as above.
                    unsafe {
                        card.device
                            .CreateUnorderedAccessView(&made, None, Some(&desc), at(slot))
                    };
                    out.push(Out {
                        made,
                        old: card.upload(bytes_of(old)),
                        bytes,
                        picture: None,
                    });
                }
                Kind::WrittenPicture(form, size) => {
                    let flat = [size[0], size[1], 1];
                    let made = picture(card, Shape::Flat, format(*form), flat, true);
                    let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                        Format: format(*form),
                        ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                        ..Default::default()
                    };
                    // SAFETY: as above.
                    unsafe {
                        card.device
                            .CreateUnorderedAccessView(&made, None, Some(&desc), at(slot))
                    };
                    let bytes = rows_of(flat, form.bytes()).1 * size[1] as usize;
                    out.push(Out {
                        made,
                        old: card.upload(&vec![0x11; bytes]),
                        bytes,
                        picture: Some((*form, *size)),
                    });
                }
            }
            if let Place::List(table, entry) = view.place {
                lists[TABLES[table] + entry] = word;
            }
        }
        card.run(|list| {
            for (made, from, shape, form, size, slice) in &uploads {
                for part in 0..size[2] {
                    // A layer is a part of its own, a slice a depth in the one there is.
                    let (layer, depth) = match shape {
                        Shape::Volume => (0, part),
                        _ => (part, 0),
                    };
                    let mut to = plain(made);
                    to.Anonymous.SubresourceIndex = layer;
                    let mut place = rows(from, format(*form), [size[0], size[1]], form.bytes()).0;
                    // SAFETY: the field `rows` set.
                    let foot = unsafe { &mut place.Anonymous.PlacedFootprint };
                    foot.Offset = u64::from(part) * *slice as u64;
                    // SAFETY: the slices lie in the buffer as `spread` put them.
                    unsafe { list.CopyTextureRegion(&to, 0, 0, depth, &place, None) };
                }
                // SAFETY: a live picture.
                unsafe {
                    list.ResourceBarrier(&[transition(
                        made,
                        D3D12_RESOURCE_STATE_COPY_DEST,
                        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
                    )])
                };
            }
        });
        kept.extend(uploads.into_iter().flat_map(|u| [u.0, u.1]));
        kept.push(all);
        Self {
            heap,
            lists: card.upload(bytes_of(&lists)),
            strides: card.upload(bytes_of(&vec![0u32; shifts.len()])),
            shifts: card.upload(bytes_of(&shifts)),
            out,
            groups: scene.groups,
            number: scene.number,
            _kept: kept,
        }
    }

    fn bind(&self, list: &ID3D12GraphicsCommandList, guest: &Guest) {
        let Guest { program, words, .. } = guest;
        let mut words = words.clone();
        if let Some(at) = guest.number {
            words[at] = self.number;
        }
        // SAFETY: a root constant of as many dwords as the interface has and one root view for each.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&program.root);
            list.SetPipelineState(&program.pipeline);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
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

    /// What `guest` wrote in one launch, in the order of the scene's views, pictures without the
    /// room between their rows.
    pub(super) fn written(&self, card: &Card, guest: &Guest) -> Vec<Vec<u8>> {
        let back: Vec<_> = self
            .out
            .iter()
            .map(|out| card.buffer(D3D12_HEAP_TYPE_READBACK, out.bytes.next_multiple_of(256)))
            .collect();
        let (dest, from, uav) = (
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_COPY_SOURCE,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        );
        card.run(|list| {
            // SAFETY: copies of whole buffers and pictures between resources of the same size.
            unsafe {
                for out in &self.out {
                    if let Some((form, size)) = out.picture {
                        let place = rows(&out.old, format(form), size, form.bytes()).0;
                        list.CopyTextureRegion(&plain(&out.made), 0, 0, 0, &place, None);
                    } else {
                        list.ResourceBarrier(&[transition(&out.made, out.rest(), dest)]);
                        list.CopyBufferRegion(&out.made, 0, &out.old, 0, out.bytes as u64);
                    }
                    list.ResourceBarrier(&[transition(&out.made, dest, uav)]);
                }
                self.bind(list, guest);
                list.Dispatch(self.groups[0], self.groups[1], self.groups[2]);
                for (out, back) in self.out.iter().zip(&back) {
                    list.ResourceBarrier(&[transition(&out.made, uav, from)]);
                    if let Some((form, size)) = out.picture {
                        let place = rows(back, format(form), size, form.bytes()).0;
                        list.CopyTextureRegion(&place, 0, 0, 0, &plain(&out.made), None);
                    } else {
                        list.CopyBufferRegion(back, 0, &out.made, 0, out.bytes as u64);
                    }
                    list.ResourceBarrier(&[transition(&out.made, from, out.rest())]);
                }
            }
        });
        self.out
            .iter()
            .zip(&back)
            .map(|(out, back)| {
                // SAFETY: the card is done with the buffer, which holds that many bytes.
                let bytes = unsafe {
                    let mut at = std::ptr::null_mut();
                    back.Map(0, None, Some(&mut at)).unwrap();
                    let bytes = std::slice::from_raw_parts(at.cast::<u8>(), out.bytes).to_vec();
                    back.Unmap(0, None);
                    bytes
                };
                let Some((form, size)) = out.picture else {
                    return bytes;
                };
                let (line, pitch) = rows_of([size[0], size[1], 1], form.bytes());
                bytes
                    .chunks(pitch)
                    .flat_map(|r| &r[..line])
                    .copied()
                    .collect()
            })
            .collect()
    }

    /// Milliseconds of the card for a launch of `guest`, as the mean of `n` one after the other.
    pub(super) fn time(&self, card: &Card, guest: &Guest, n: u32) -> f64 {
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
            card.run(|list| {
                for out in &self.out {
                    list.ResourceBarrier(&[transition(&out.made, out.rest(), uav)]);
                }
                self.bind(list, guest);
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                let wait = D3D12_RESOURCE_BARRIER {
                    Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                    ..Default::default()
                };
                for _ in 0..n {
                    list.Dispatch(self.groups[0], self.groups[1], self.groups[2]);
                    list.ResourceBarrier(std::slice::from_ref(&wait));
                }
                list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                list.ResolveQueryData(&heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                for out in &self.out {
                    list.ResourceBarrier(&[transition(&out.made, uav, out.rest())]);
                }
            });
            let mut at = std::ptr::null_mut();
            back.Map(0, None, Some(&mut at)).unwrap();
            let [from, to] = at.cast::<[u64; 2]>().read();
            back.Unmap(0, None);
            to.wrapping_sub(from) as f64 * 1000.0
                / card.queue.GetTimestampFrequency().unwrap() as f64
                / f64::from(n)
        }
    }
}

fn picture(
    card: &Card,
    shape: Shape,
    format: DXGI_FORMAT,
    size: [u32; 3],
    write: bool,
) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: match shape {
            Shape::Volume => D3D12_RESOURCE_DIMENSION_TEXTURE3D,
            Shape::Line => D3D12_RESOURCE_DIMENSION_TEXTURE1D,
            _ => D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        },
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: size[2] as u16,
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
    card.resource(
        D3D12_HEAP_TYPE_DEFAULT,
        &desc,
        D3D12_RESOURCE_STATE_COPY_DEST,
    )
}

fn view_of(shape: Shape, format: DXGI_FORMAT, size: [u32; 3]) -> D3D12_SHADER_RESOURCE_VIEW_DESC {
    let (dimension, view) = match shape {
        Shape::Line => (
            D3D12_SRV_DIMENSION_TEXTURE1D,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture1D: D3D12_TEX1D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        ),
        Shape::Cube => (
            D3D12_SRV_DIMENSION_TEXTURECUBE,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                TextureCube: D3D12_TEXCUBE_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        ),
        Shape::Flat => (
            D3D12_SRV_DIMENSION_TEXTURE2D,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        ),
        Shape::Layers => (
            D3D12_SRV_DIMENSION_TEXTURE2DARRAY,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2DArray: D3D12_TEX2D_ARRAY_SRV {
                    MipLevels: 1,
                    ArraySize: size[2],
                    ..Default::default()
                },
            },
        ),
        Shape::Volume => (
            D3D12_SRV_DIMENSION_TEXTURE3D,
            D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture3D: D3D12_TEX3D_SRV {
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        ),
    };
    D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        ViewDimension: dimension,
        Anonymous: view,
    }
}

/// The title's program `hash`, from the file of the programs it created.
fn titles_code(hash: &str) -> Vec<u8> {
    let cache = std::fs::read(std::env::var_os("BUNT_TEST_SHADER_CACHE").unwrap()).unwrap();
    let mut records = cache
        .strip_prefix(b"VICPSHD1")
        .expect("created-shaders.bin");
    loop {
        let (size, rest) = records
            .split_first_chunk::<4>()
            .expect("the program is not in BUNT_TEST_SHADER_CACHE");
        let (input, next) = rest.split_at(u32::from_le_bytes(*size) as usize);
        if &blake3::hash(input).to_hex()[..16] == hash {
            break input.to_vec();
        }
        records = next;
    }
}

/// Its translation. Says which of its steps make halves: `v_cvt_pkrtz_f16_f32` cuts off, the others
/// round to the nearest.
fn titles(hash: &str) -> HostShader {
    let input = titles_code(hash);
    println!("the title's steps on halves: {:?}", halves(&input));
    emit::translate(&input).unwrap()
}

/// How often each step that takes or makes halves stands in the console's code of `input`.
fn halves(input: &[u8]) -> std::collections::BTreeMap<&'static str, u32> {
    let container = Container::parse(input).unwrap();
    let part = container.part(FourCC::DXIL).unwrap().data;
    let mut steps = std::collections::BTreeMap::new();
    // (Only told, so what cannot be read here is left out.)
    for program in bunt_shader::native_programs(part).unwrap_or_default() {
        for step in bunt_shader::gfx10::decode(&program.code).unwrap_or_default() {
            if let Some(name) = step.name().filter(|name| name.contains("f16")) {
                *steps.entry(name).or_default() += 1;
            }
        }
    }
    steps
}

/// The file of `hash` in the pack that BUNT_SHADER_REPLACE names.
///
/// A file older than the texts is not theirs: `cargo test` does not build them, only a build of `bunt` does.
pub(super) fn built(hash: &str) -> File {
    let path = pack().join(FOLDER).join(format!("{hash}.compute.dxil"));
    let time = |path: &Path| std::fs::metadata(path).unwrap().modified().unwrap();
    // (As the build asks: the program's own text, and what any of them may take in.)
    let texts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/by-hand");
    let own = texts.join(format!("{hash}.compute.hlsl"));
    let shared = std::fs::read_dir(texts)
        .unwrap()
        .map(|text| text.unwrap().path());
    let shared = shared.filter(|text| text.extension().is_some_and(|end| end == "hlsli"));
    for text in shared.chain([own]) {
        assert!(
            time(&path) >= time(&text),
            "{} is older than {}: cargo build --release -p bunt-engine first",
            path.display(),
            text.display()
        );
    }
    let name = blake3::hash(&std::fs::read(&path).unwrap()).to_hex();
    println!("{}: {}", path.display(), &name[..16]);
    load(&path).unwrap().1
}

/// The title's program and the one written by hand, ready to run, with what they ask for said.
fn both(host: &Host, hash: &str) -> [Guest; 2] {
    let title = titles(hash);
    println!("the translation's interface: {}", interface(&title));
    assert!(fits(hash, &title), "not what {hash} was written against");
    let mut replaced = title.clone();
    replaced.dxil = code(&built(hash));
    println!(
        "lanes, fewest and most: the title's {:?}, written by hand {:?}",
        lanes(&title.dxil),
        lanes(&replaced.dxil)
    );
    [Guest::new(host, &title), Guest::new(host, &replaced)]
}

/// Prints what each launch takes, by turns, after one turn that warms the card up.
fn race(card: &Card, rooms: &[Room], [title, ours]: &[Guest; 2], n: u32) {
    for turn in 0..4 {
        let mean = |guest: &Guest| {
            rooms.iter().map(|r| r.time(card, guest, n)).sum::<f64>() / rooms.len() as f64
        };
        let (title, ours) = (mean(title), mean(ours));
        println!("turn {turn}: the title's {title:.4} ms a launch, written by hand {ours:.4} ms");
    }
}

/// At most one value in 1,000 differs, one in 10,000 by more than a step: set before the first run
/// on a card.
fn within(of: &Apart) -> bool {
    of.differ * 1_000 <= of.values && of.further * 10_000 <= of.values
}

/// Adds to `told` how far `out` is from each way the blur can have been made ([`blurs::WAYS`]), as
/// halves.
fn name_way(told: &mut [Apart], of: &blurs::Blurred, pass: usize, out: &[u8]) {
    let out = of.part(out);
    for (told, &way) in told.iter_mut().zip(&blurs::WAYS) {
        for (&a, &b) in out.iter().zip(&of.worked(pass, way)) {
            told.add(blurs::step(a), blurs::step(b));
        }
    }
}

/// The title's code for a point's weight, up to where the lanes wait for each other: what it does with
/// numbers, in its order. For one's own eyes, it is the title's.
fn print_weights(hash: &str) {
    let input = titles_code(hash);
    let container = Container::parse(&input).unwrap();
    let part = container.part(FourCC::DXIL).unwrap().data;
    for program in bunt_shader::native_programs(part).unwrap_or_default() {
        let steps = bunt_shader::gfx10::decode(&program.code).unwrap_or_default();
        let named = |step: &bunt_shader::gfx10::Instruction, of: &[&str]| {
            step.name()
                .is_some_and(|name| of.iter().any(|of| name.contains(of)))
        };
        for step in steps.iter().take_while(|step| !named(step, &["s_barrier"])) {
            if named(step, &["_f32", "_f16", "_b32", "image_", "ds_"]) && !named(step, &["s_"]) {
                println!("    {}", step.text(program.wave64));
            }
        }
    }
}

/// 3d002bca and f753697c as translated and written by hand, on the same pictures.
///
/// The title's sums of halves are translated as floats rounded to halves and written by hand as that.
/// The console rounds a product and its sum once. Where the two ways part, some 27,000 of 50 million
/// values are another (worked out here), and a card that adds up in halves gives the console's. With
/// 1 << 24 in `BUNT_SHADER_OPT` the title's are translated so too. The test says which way each has.
/// The light is written as whole floats, as a card may cut off what a half does not hold when it
/// writes one, and counted in the steps of a half.
#[test]
#[ignore = "requires BUNT_TEST_SHADER_CACHE, BUNT_SHADER_REPLACE and a D3D12 device"]
fn the_blurs_give_what_the_titles_give() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let plain = emit::shader_opt() & 256 != 0;
    println!(
        "the title's multiply: {}",
        if plain { "the card's" } else { "the console's" }
    );
    let mut fine = true;
    for (pass, hash) in blurs::HASHES.into_iter().enumerate() {
        println!("== {hash}");
        let guests = both(&host, hash);
        println!("the title's weight of a point:");
        print_weights(hash);
        let mut total = [0; 2].map(|_| Apart::default());
        let mut bits = Apart::default();
        let mut colours = [0; 3];
        let mut ways = [0; 2].map(|_| vec![Apart::default(); blurs::WAYS.len()]);
        let mut compare = |name: &str, of: &blurs::Blurred, worked: bool, odd: bool| {
            let room = Room::new(&card, &of.scene, Shown::AtSlots);
            let [title, ours] = [0, 1].map(|n| room.written(&card, &guests[n]).remove(0));
            for (n, (a, b)) in of.part(&title).iter().zip(&of.part(&ours)).enumerate() {
                if n % 4 < 3 && blurs::step(*a) != blurs::step(*b) {
                    colours[n % 4] += 1;
                }
            }
            for (part, apart) in of.apart(&title, &ours) {
                if apart.differ > 0 {
                    println!("  {name}, {part}: {apart:?}");
                }
                if part == "last bits of whole floats" {
                    bits.join(&apart);
                } else {
                    total[usize::from(odd)].join(&apart);
                }
            }
            if worked {
                name_way(&mut ways[0], of, pass, &title);
                name_way(&mut ways[1], of, pass, &ours);
            }
            let room = Room::new(&card, &of.scene, Shown::InTheHeap);
            let again = room.written(&card, &guests[1]).remove(0);
            assert!(ours == again, "{name}: by place in the heap");
        };
        for seed in 0..8 {
            for kin in blurs::KINS {
                let odd = plain && kin == blurs::Kin::Wild;
                let worked = kin != blurs::Kin::Wild;
                let of = blurs::scene(seed, kin);
                compare(&format!("scene {seed}, {kin:?}"), &of, worked, odd);
            }
        }
        for size in [[2560, 1440], [3840, 2160]] {
            compare(&format!("{size:?}"), &blurs::large(5, size), false, false);
        }
        println!("light: {:?}\nlast bits of whole floats: {bits:?}", total[0]);
        println!("told only: {:?}\nred, green, blue: {colours:?}", total[1]);
        for (n, way) in blurs::WAYS.iter().enumerate() {
            let [title, ours] = [0, 1].map(|who| (ways[who][n].differ, ways[who][n].most));
            println!(
                "  {way:?}: the title's {title:?}, ours {ours:?} of {}",
                ways[0][n].values
            );
        }
        let large = [21, 22].map(|seed| {
            Room::new(
                &card,
                &blurs::large(seed, [2560, 1440]).scene,
                Shown::AtSlots,
            )
        });
        race(&card, &large, &guests, 50);
        fine &= total[0].further == 0 && total[0].differ * 10_000 <= total[0].values;
    }
    assert!(fine, "further from the title's than they may be");
}

/// The blurs by hand against the same worked out here. Needs none of the title's files, and says
/// whether the card's compiler keeps the rounding as it is written.
#[test]
#[ignore = "requires BUNT_SHADER_REPLACE and a D3D12 device"]
fn the_blurs_round_as_they_are_written() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    for (pass, hash) in blurs::HASHES.into_iter().enumerate() {
        let shader = blur_translation(code(&built(hash)));
        assert!(fits(hash, &shader));
        let guest = Guest::new(&host, &shader);
        let mut told = vec![Apart::default(); blurs::WAYS.len()];
        for seed in 0..4 {
            for kin in blurs::KINS {
                let of = blurs::scene(seed, kin);
                let room = Room::new(&card, &of.scene, Shown::AtSlots);
                let ours = room.written(&card, &guest).remove(0);
                let elsewhere = Room::new(&card, &of.scene, Shown::InTheHeap);
                assert!(ours == elsewhere.written(&card, &guest)[0], "{kin:?}");
                if kin != blurs::Kin::Wild {
                    name_way(&mut told, &of, pass, &ours);
                }
            }
        }
        for (way, of) in blurs::WAYS.iter().zip(&told) {
            println!("{hash}, {way:?}: {of:?}");
        }
        // (A last bit of a reciprocal may turn a rounding, and where light below nothing leaves next to
        // nothing of a sum, one is many steps.)
        assert!(within(&told[0]), "{hash}");
        assert!(
            told[0].differ < told[1].differ && told[2].differ * 10 > told[2].values,
            "{hash}: not rounded as written"
        );
    }
}

/// a53a7977, 5a51983c and 2fe07814 as translated and written by hand, on the same rays, probes, lamps
/// and air.
///
/// Ours and Tequila's text gave the same halves for the first and the same lists for the second when
/// both were worked out on the processor. For the third there is no other text.
#[test]
#[ignore = "requires BUNT_TEST_SHADER_CACHE, BUNT_SHADER_REPLACE and a D3D12 device"]
fn the_light_of_what_the_rays_hit_is_the_titles() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let mut fine = true;
    for (hash, which) in hits::PROGRAMS {
        println!("== {hash}");
        let guests = both(&host, hash);
        let (mut total, mut bits) = ([0; 2].map(|_| Apart::default()), Apart::default());
        for seed in 0..8 {
            for kin in hits::KINS {
                let of = hits::scene(which, seed, kin);
                let room = Room::new(&card, &of.scene, Shown::AtSlots);
                let [title, ours] = [0, 1].map(|n| room.written(&card, &guests[n]));
                let again = of.apart(&title, &room.written(&card, &guests[0]));
                let found = [&title, &ours].map(|out| of.found(out));
                println!("scene {seed}, {kin:?}: {found:?}");
                for (n, (name, apart)) in of.apart(&title, &ours).into_iter().enumerate() {
                    if apart.differ > 0 {
                        println!("  {name}: {apart:?}, the title's again {:?}", again[n].1);
                    }
                    match n {
                        1 => bits.join(&apart),
                        _ => total[n / 2].join(&apart),
                    }
                }
                for line in of.told(&title, &ours).iter().take(40) {
                    println!("    {line}");
                }
                let room = Room::new(&card, &of.scene, Shown::InTheHeap);
                for (name, apart) in of.apart(&ours, &room.written(&card, &guests[1])) {
                    assert_eq!(apart.differ, 0, "{name}, by place in the heap");
                }
            }
        }
        println!("light: {:?}\nlast bits of whole floats: {bits:?}", total[0]);
        println!("counts and lists: {:?}", total[1]);
        let large =
            [21, 22].map(|seed| Room::new(&card, &hits::large(which, seed).scene, Shown::AtSlots));
        race(&card, &large, &guests, 20);
        fine &= total
            .iter()
            .all(|of| of.further == 0 && of.differ * 10_000 <= of.values);
    }
    assert!(fine, "further from the title's than they may be");
}

/// The same three by themselves: the same result whichever way the views are handed over, and light
/// in the scenes. Needs none of the title's files.
#[test]
#[ignore = "requires BUNT_SHADER_REPLACE and a D3D12 device"]
fn what_the_rays_hit_is_read_where_the_layer_puts_it() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    for (hash, which) in hits::PROGRAMS {
        let shader = hits_translation(hash, code(&built(hash)));
        assert!(fits(hash, &shader));
        let guest = Guest::new(&host, &shader);
        for seed in 0..2 {
            for kin in hits::KINS {
                let of = hits::scene(which, seed, kin);
                let [slots, heap] = [Shown::AtSlots, Shown::InTheHeap]
                    .map(|shown| Room::new(&card, &of.scene, shown).written(&card, &guest));
                println!("{hash}, scene {seed}, {kin:?}: {} found", of.found(&slots));
                for (name, apart) in of.apart(&slots, &heap) {
                    assert_eq!(apart.differ, 0, "{name}");
                }
                assert!(of.found(&slots) > 0 || kin == hits::Kin::Bare, "{kin:?}");
            }
        }
        // Light from before that is no number in any colour is none, and its ray does not count ("Bare" and
        // "Night" of seed 4 have one each).
        for (seed, kin) in [0, 1, 4]
            .into_iter()
            .flat_map(|seed| hits::KINS.map(|kin| (seed, kin)))
        {
            if which == hits::Which::Whole {
                let of = hits::scene(which, seed, kin);
                let out = Room::new(&card, &of.scene, Shown::AtSlots).written(&card, &guest);
                let counted = scene::bytes(&of.counted());
                assert!(
                    out[0][..counted.len()] == counted,
                    "scene {seed}, {kin:?}: counts"
                );
            }
        }
    }
}

/// 5cf00dc3 as translated and written by hand, on the same lamps, points and maps: the same light
/// in each point, the same groups with one number, the same entries in both lists.
///
/// Which block of the atlas a group gets hangs on which came first, so the results are compared by
/// what each group's number leads to. The groups the picture's edge cuts stand by themselves and are
/// only told: there a lane asks another for its depth that never ran. Only told are as well:
/// - The scene whose cut groups miss their first point too. There the title's own program gives other
///   points from launch to launch (4 to 16 of some 50,000 on an RX 9070 XT). Said is how many of
///   ours none of several launches of the title's gave.
/// - The two scenes of numbers no picture should hold, when the title is translated with the card's
///   plain multiply for the console's (`BUNT_SHADER_OPT` 256, the launcher's for an RX 9000):
///   nothing times infinity is nothing on the console and in ours.
/// - The other way to hand over the constants, against the first.
#[test]
#[ignore = "requires BUNT_TEST_SHADER_CACHE, BUNT_SHADER_REPLACE and a D3D12 device"]
fn the_lamps_program_gives_what_the_titles_gives() {
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let guests = both(&host, lamps::HASH);
    let plain = emit::shader_opt() & 256 != 0;
    println!(
        "the title's multiply: {}",
        if plain { "the card's" } else { "the console's" }
    );
    let mut total = [Apart::default(), Apart::default(), Apart::default()];
    for seed in 0..6 {
        for kin in lamps::KINS {
            let lit = lamps::scene(seed, kin);
            let room = Room::new(&card, &lit.scene, Shown::AtSlots);
            let [title, ours] = [0, 1].map(|n| room.written(&card, &guests[n]));
            let again = lit.apart(&title, &room.written(&card, &guests[0]));
            println!(
                "scene {seed}, {kin:?}: {:?} and {:?}",
                lit.found(&title),
                lit.found(&ours)
            );
            let loose = kin == lamps::Kin::CutFirst;
            if loose {
                let mut launches = vec![title.clone()];
                launches.extend((1..8).map(|_| room.written(&card, &guests[0])));
                println!(
                    "  points none of 8 launches of the title's gave: {} of ours, {} of a ninth of its own",
                    lit.unheard(&launches, &ours),
                    lit.unheard(&launches, &room.written(&card, &guests[0]))
                );
            }
            let odd = loose || plain && matches!(kin, lamps::Kin::Nothings | lamps::Kin::Wild);
            for (n, (name, of)) in lit.apart(&title, &ours).into_iter().enumerate() {
                if of.differ > 0 {
                    println!("  {name}: {of:?}");
                }
                if name == "points of cut groups" {
                    continue;
                }
                assert!(
                    loose || again[n].1.differ == 0,
                    "{name}: the title's does not give itself again"
                );
                total[if odd { 2 } else { usize::from(n > 0) }].join(&of);
            }
            // The other way to hand over the constants.
            let room = Room::new(&card, &lit.scene, Shown::InTheHeap);
            for (name, of) in lit.apart(&ours, &room.written(&card, &guests[1])) {
                if of.differ > 0 {
                    println!("  constants by their place in the heap, {name}: {of:?}");
                }
            }
        }
    }
    println!(
        "points: {:?}\ngroups and lists: {:?}\ntold only: {:?}",
        total[0], total[1], total[2]
    );
    let large = [21, 22].map(|seed| Room::new(&card, &lamps::large(seed).scene, Shown::AtSlots));
    race(&card, &large, &guests, 20);
    assert!(within(&total[0]) && within(&total[1]), "{total:?}");
}

/// 71883e40 as translated and written by hand, on the same reflections, surfaces and images before,
/// at half the screen's size and at its full size.
///
/// With the card's plain multiply for the console's (see above) a point without any neighbour is not
/// a number for the title's program and black for ours, as on the console. So those scenes are only
/// told then.
///
/// As played, with that multiply, an RX 9070 XT gave 57 other values of light of 1,680,840 and none by
/// more than a step: about as many as one last bit in its reciprocals and roots would make. With halves
/// cut off in place of rounded it was 698,977, by up to 1,092 steps. The pictures of more than 2,048
/// points to a side came after that run and are counted by themselves, by the limits set before it.
#[test]
#[ignore = "requires BUNT_TEST_SHADER_CACHE, BUNT_SHADER_REPLACE and a D3D12 device"]
fn the_reflections_program_gives_what_the_titles_gives() {
    use reflections::Kin;
    settle();
    let host = Host::new().unwrap();
    let card = Card::new(&host);
    let guests = both(&host, reflections::HASH);
    let plain = emit::shader_opt() & 256 != 0;
    println!(
        "the title's multiply: {}",
        if plain { "the card's" } else { "the console's" }
    );
    let mut total = [0; 4].map(|_| Apart::default());
    for seed in 0..10 {
        for kin in reflections::KINS {
            let of = reflections::scene(seed, kin);
            let room = Room::new(&card, &of.scene, Shown::AtSlots);
            let [title, ours] = [0, 1].map(|n| room.written(&card, &guests[n]));
            let again = of.apart(&title, &room.written(&card, &guests[0]));
            println!(
                "scene {seed}, {kin:?}: {:?} and {:?}",
                of.found(&title),
                of.found(&ours)
            );
            let odd = plain && matches!(kin, Kin::Dark | Kin::Single | Kin::Wild);
            for (n, (name, apart)) in of.apart(&title, &ours).into_iter().enumerate() {
                if apart.differ > 0 {
                    println!("  {name}: {apart:?}");
                }
                assert_eq!(
                    again[n].1.differ, 0,
                    "{name}: the title's does not give itself again"
                );
                if name == "the picture not written" {
                    assert_eq!(apart.differ, 0, "{name}");
                    continue;
                }
                let to = match kin {
                    Kin::Long => 3,
                    _ if odd => 2,
                    _ => usize::from(n > 0),
                };
                total[to].join(&apart);
            }
            let room = Room::new(&card, &of.scene, Shown::InTheHeap);
            for (name, of) in of.apart(&ours, &room.written(&card, &guests[1])) {
                assert_eq!(of.differ, 0, "{name}, by place in the heap");
            }
        }
    }
    println!(
        "light: {:?}\nnotes and lists: {:?}\ntold only: {:?}\nof the long pictures: {:?}",
        total[0], total[1], total[2], total[3]
    );
    let large =
        [21, 22].map(|seed| Room::new(&card, &reflections::large(seed).scene, Shown::AtSlots));
    race(&card, &large, &guests, 50);
    let as_played = |of: &Apart| of.further == 0 && of.differ * 10_000 <= of.values;
    let holds = if plain { as_played } else { within };
    assert!(holds(&total[0]) && holds(&total[1]), "{total:?}");
    assert!(within(&total[3]), "{total:?}");
}
