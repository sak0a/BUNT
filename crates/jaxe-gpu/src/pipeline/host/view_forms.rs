//! What it costs that a compute program opens its views through our lists of slots, against the same views named by its
//! root signature. For the question whether our own programs (`shaders/replace`) should name them.
//!
//! The same reads three ways:
//! - **list**, as the engine binds today: a list of slots in scratch memory, raw view shifts by slot, and each view out
//!   of the heap of a million, wherever its slot is;
//! - **own table**: the views side by side in one table of the program's own;
//! - **root views**: buffers by their addresses in the root signature, textures in such a table (they cannot be there).
//!
//! In three programs: a light one (4 views), a heavy one (12), both in `view_forms.hlsl`, and one of the game's, the
//! light history 34fb51b8a0312e82 as a Radeon runs it (`shaders/replace/lighting-history`). Only the list form is written
//! by hand: [`direct`] makes the others out of the same text, and all are compiled as `apps/jaxe/build.rs` compiles the
//! replacements.
//!
//! Each pass covers a picture of 2560x1440. Eight passes are timed together, one after the other, each with a list, slots,
//! constants and buffers of its own, so none finds the views of the one before in a cache. 128 MiB are written ahead of
//! them, which is more than any card's caches hold. The forms take turns in each round, and each is compared to the list
//! form of its own round. That one runs twice: its second time says what the measurement is worth.
//!
//! By itself on a PC with a card, with the game closed. It takes some seconds and changes nothing:
//! `cargo test -p jaxe-gpu --lib views_by_list_table_and_root -- --ignored --nocapture`
//!
//! It leaves what it compiled in `view-forms` beside the test program. On a PC without a compiler that program runs by
//! itself, with this folder beside it: `jaxe_gpu-<hash>.exe views_by_list_table_and_root --ignored --nocapture`.

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};

use jaxe_shader::emit::{CONSTANTS_IN_HEAP, SLOT_SHIFTS, SLOT_STRIDES_COUNT, SLOT_TABLES};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{Error, Interface, Result};

use super::{ROOT_CBV_SPACE, SAMPLER_SPACE, USER_DATA_SPACE, root_signature};
use crate::texevents::card_upload::{adapter_name, buffer, made, moved, wait};

/// One of the game's programs. What it has ahead of its `main` is how all three open their views.
const GAME: &str =
    include_str!("../../../../../shaders/replace/lighting-history/34fb51b8a0312e82.compute.hlsl");
const MADE_UP: &str = include_str!("view_forms.hlsl");
/// What `apps/jaxe/build.rs` compiles that one with.
const DEFINED: &str = "JAXE_GI_HALF_CLEAR=1";

const SIZE: [u32; 2] = [2560, 1440];
/// Passes timed together, each with views of its own.
const PASSES: usize = 8;
/// Rounds recorded: each form at each place, forwards and backwards.
const ROUNDS: usize = 8;
/// How often they are run. The first time is not counted.
const TIMES: usize = 7;

const FORMS: [&str; 4] = ["list", "list again", "own table", "root views"];
/// The form of each of them.
const BY: [Form; 4] = [Form::List, Form::List, Form::Table, Form::Root];
const PROGRAMS: [&str; 3] = [
    "light, 4 views",
    "heavy, 12 views",
    "the game's light history",
];
const GAMES: usize = 2;

/// Up to this share of the list form's time: go. Over the second: drop.
const LIMITS: [f64; 2] = [0.80, 0.95];
/// Between the two: go for so many ms saved on one pass of the game's program.
const WORTH: f64 = 0.03;

/// The view heap as the engine lays it out (`crate::descriptor::host`), by the slots our programs name: the raw view of
/// all data behind the title's slots, single slots, the views made ahead, a null view.
const HEAP: u32 = 1_000_000;
const HEAP_VIEW: u32 = 606_783;
const AHEAD: std::ops::Range<u32> = 737_856..NULL;
const NULL: u32 = HEAP - 1;
/// The views of the lists' buffer by pass, and the programs' own tables.
const LISTS_AT: u32 = 690_000;
const TABLES_AT: u32 = 700_000;
const TABLE_ROOM: u32 = 64;
/// The words of the two lists.
const LISTS: [u32; 2] = [124, 29];
const DATA: usize = 64 << 20;
const FLUSH: usize = 128 << 20;
/// What a picture holds before a pass writes it.
const UNWRITTEN: u8 = 0xcd;

/// A view's list, and its byte in the console's table.
type Place = (usize, u32);

/// A texture that is read: its format, the bytes of a texel, by what its sides are divided, and what it holds, which
/// repeats after 256 texels of the full picture.
type Read = (Place, DXGI_FORMAT, u32, u32, fn(u32, u32) -> u32);
const READ: [Read; 20] = [
    ((0, 1792), DXGI_FORMAT_R8_UINT, 1, 16, |_, _| 0),
    ((0, 1856), DXGI_FORMAT_R8G8_UINT, 2, 1, |x, y| {
        class(x, y) << 8
    }),
    ((0, 2080), DXGI_FORMAT_R16G16_SNORM, 4, 1, |x, y| {
        let part = |at| (wave(at, y, 2) * 80.0) as i16 as u16;
        u32::from(part(x)) | u32::from(part(x + 64)) << 16
    }),
    ((0, 2560), DXGI_FORMAT_R32_FLOAT, 4, 0, |_, _| {
        1f32.to_bits()
    }),
    ((0, 2752), DXGI_FORMAT_R32_FLOAT, 4, 1, |x, y| {
        depth(x, y).to_bits()
    }),
    ((1, 32), DXGI_FORMAT_R32_FLOAT, 4, 1, |x, y| {
        // Below zero where the surface mirrors, as the program leaves it.
        (if mirrors(x, y) != 0 {
            -far(x, y)
        } else {
            far(x, y)
        })
        .to_bits()
    }),
    ((1, 64), DXGI_FORMAT_R8G8B8A8_UNORM, 4, 1, |x, y| {
        normal(x, y, 12)
    }),
    ((1, 96), DXGI_FORMAT_R11G11B10_FLOAT, 4, 1, |x, y| {
        small(x, y, 5)
    }),
    ((1, 128), DXGI_FORMAT_R8_UINT, 1, 1, |x, y| {
        // As the program packs it: the surface's class, its roughness, the count of pictures.
        class(x, y) << 6 | 1 << 4 | 12
    }),
    ((1, 160), DXGI_FORMAT_R9G9B9E5_SHAREDEXP, 4, 1, |x, y| {
        shared(x, y, 3)
    }),
    ((1, 192), DXGI_FORMAT_R8_UINT, 1, 1, |x, y| {
        3 << 4 | (8 + (x / 32 + y / 32) % 8)
    }),
    // (Of half a side: the program takes it through a gather.)
    ((1, 224), DXGI_FORMAT_R16G16_UNORM, 4, 2, |x, y| {
        0xf000 | ((far(x, y) * 65535.0) as u32) << 16
    }),
    ((1, 256), DXGI_FORMAT_R8G8_UINT, 2, 1, |x, y| {
        mirrors(x, y) << 10 | u32::from((x / 32 + y / 32) % 4 == 1) << 11
    }),
    ((1, 288), DXGI_FORMAT_R9G9B9E5_SHAREDEXP, 4, 1, |x, y| {
        shared(x, y, 1)
    }),
    ((1, 320), DXGI_FORMAT_R16_UINT, 2, 2, |x, y| {
        shared(x, y, 2) & 0xffff
    }),
    ((1, 352), DXGI_FORMAT_R11G11B10_FLOAT, 4, 1, |x, y| {
        small(x, y, 4)
    }),
    ((1, 384), DXGI_FORMAT_R16_UINT, 2, 2, |x, y| {
        shared(x, y, 6) & 0xffff
    }),
    ((1, 416), DXGI_FORMAT_R9G9B9E5_SHAREDEXP, 4, 1, |x, y| {
        shared(x, y, 7)
    }),
    ((1, 448), DXGI_FORMAT_R16G16_UNORM, 4, 1, |x, y| {
        normal(x, y, 16)
    }),
    ((1, 480), DXGI_FORMAT_R11G11B10_FLOAT, 4, 1, |x, y| {
        small(x, y, 1)
    }),
];

/// The textures that are written: format, bytes of a texel, divisor.
const WRITTEN: [(Place, DXGI_FORMAT, u32, u32); 11] = [
    ((1, 512), DXGI_FORMAT_R32_FLOAT, 4, 1),
    ((1, 544), DXGI_FORMAT_R8_UINT, 1, 1),
    ((1, 576), DXGI_FORMAT_R16G16_UNORM, 4, 1),
    ((1, 608), DXGI_FORMAT_R32_UINT, 4, 1),
    ((1, 640), DXGI_FORMAT_R32_UINT, 4, 1),
    ((1, 672), DXGI_FORMAT_R16G16B16A16_FLOAT, 8, 1),
    ((1, 704), DXGI_FORMAT_R16G16B16A16_FLOAT, 8, 1),
    ((1, 736), DXGI_FORMAT_R32_UINT, 4, 1),
    ((1, 768), DXGI_FORMAT_R11G11B10_FLOAT, 4, 1),
    ((1, 800), DXGI_FORMAT_R16G16B16A16_FLOAT, 8, 1),
    ((1, 832), DXGI_FORMAT_R16_UINT, 2, 2),
];
/// Which of them each program writes with these constants.
const WRITES: [&[u32]; 3] = [&[800], &[736], &[512, 544, 576, 608, 640, 736, 768, 832]];

/// The constants, then the raw buffers: dwords by their byte. The last number is how many bytes the buffer lies behind
/// the 16 that a view begins at.
type Bytes = (Place, &'static [(usize, f32)], u32);
const BYTES: [Bytes; 7] = [
    (
        (1, 896),
        &[
            (32, ONE),
            (44, ONE),
            (124, 10.0),
            (132, f32::from_bits(30)),
            (136, f32::from_bits(16)),
            (140, 0.1),
            (188, 1.0),
            (220, 1.0),
            (264, 10.0),
            (336, 1.0),
            (356, 0.5625),
            (376, 1.0),
            (400, 0.5),
            (404, 0.5),
            (488, 1.0),
            (520, 0.5),
        ],
        0,
    ),
    // The picture before was seen from the same place.
    ((1, 864), &[(416, 1.0), (436, 1.0 / 0.5625), (460, 1.0)], 0),
    ((0, 3936), &[(16, 1.0)], 0),
    ((0, 3840), &[(144, 0.5), (672, ONE)], 0),
    (
        (1, 0),
        &[(8, 0.1), (16, 1.0), (32, 0.5625), (48, 1.0), (56, 10.0)],
        8,
    ),
    ((0, 736), &[(0, 1.1), (4, 0.9)], 4),
    ((0, 1216), &[(0, 1.0)], 12),
];
const CONSTANTS: usize = 4;
/// The whole number, as the bits of a float.
const ONE: f32 = f32::from_bits(1);

/// A slow wave between -1 and 1 that repeats after 256 texels.
fn wave(x: u32, y: u32, n: u32) -> f32 {
    let turn = |at: u32| (at % 256) as f32 / 256.0 * std::f32::consts::TAU;
    (turn(x) * n as f32).sin() * turn(y).cos()
}
fn depth(x: u32, y: u32) -> f32 {
    0.5 + 0.1 * wave(x, y, 1)
}
/// The depth as the programs make it of [`depth`].
fn far(x: u32, y: u32) -> f32 {
    0.1 / (1.0 - depth(x, y))
}
/// Whether the surface mirrors, in patches: three of four.
fn mirrors(x: u32, y: u32) -> u32 {
    u32::from((x / 32 + y / 32) % 4 != 0)
}
/// The surface's kind, in patches.
fn class(x: u32, y: u32) -> u32 {
    x / 64 % 4 * u32::from(y / 64 % 4 == 0)
}
/// A direction on an octahedron, two times 12 or 16 bits.
fn normal(x: u32, y: u32, bits: u32) -> u32 {
    let part = |n| ((0.5 + 0.2 * wave(x + n, y, 1)) * ((1 << bits) - 1) as f32) as u32;
    part(0) | part(40) << bits
}
/// Three floats of 11, 11 and 10 bits, a half to one.
fn small(x: u32, y: u32, n: u32) -> u32 {
    let part = |k: u32| ((wave(x + 30 * k, y, n) + 1.0) * 31.0) as u32;
    14 << 6 | part(0) | (14 << 6 | part(1)) << 11 | (14 << 5 | part(2) / 2) << 22
}
/// Three of nine bits with one exponent, up to one.
fn shared(x: u32, y: u32, n: u32) -> u32 {
    let part = |k: u32| ((wave(x + 30 * k, y, n) + 1.0) * 255.0) as u32;
    15 << 27 | part(2) << 18 | part(1) << 9 | part(0)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    List,
    Table,
    Root,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Texture,
    Buffer,
    Written,
}

/// `source` with its views named by the root signature, and which they are, in the order of the table: textures, buffers,
/// those written. Buffers of the console's raw views begin where a view may begin; how many dwords behind it their bytes
/// are is in the root constants (`ud[1].w`, two bits for each buffer in turn), or nothing with `ROOT_VIEWS`, where they
/// are named by their address.
fn direct(source: &str) -> (String, Vec<(Kind, Place)>) {
    let (head, body) = source.split_at(main_of(source));
    let mut views: Vec<(Kind, Place, String)> = Vec::new();
    let mut lines = Vec::new();
    for line in body.lines() {
        // A word of a list: `t_tables.Load((ud[1].x >> 5u) * 4u + 344u)`, four bytes for the console's 32.
        let place = |word: &str| -> Place {
            let word = word.strip_prefix("t_tables.Load((ud[1].").expect(line);
            let (table, at) = word.split_once(" >> 5u) * 4u + ").expect(line);
            let at = at
                .strip_suffix("u)")
                .expect(line)
                .parse::<u32>()
                .expect(line);
            (usize::from(table == "y"), at * 8)
        };
        let mut view = |kind, place, what: &str| {
            let had = views.iter().position(|v| (v.0, v.1) == (kind, place));
            had.unwrap_or_else(|| {
                views.push((kind, place, what.to_owned()));
                views.len() - 1
            })
        };
        if let Some((left, word)) = line.split_once(" = ResourceDescriptorHeap[min(") {
            let word = word.split_once(", NULL_VIEW_SLOT)];").unwrap().0;
            let what = left.split_whitespace().next().unwrap();
            let kind = if what.starts_with("RW") {
                Kind::Written
            } else {
                Kind::Texture
            };
            lines.push(format!("{left} = V{};", view(kind, place(word), what)));
            continue;
        }
        let opened = ["open_cbv_word(", "open_raw_word("].iter().enumerate();
        if let Some((raw, (left, rest))) = opened
            .filter_map(|(n, by)| Some((n, line.split_once(by)?)))
            .next()
        {
            let (word, base) = rest.rsplit_once(", ").unwrap();
            let n = view(Kind::Buffer, place(word), "ByteAddressBuffer");
            let nth = views[..n].iter().filter(|v| v.0 == Kind::Buffer).count();
            let base = base.split_once(')').unwrap().0;
            let behind = if raw == 1 {
                format!("BEHIND({nth})")
            } else {
                "0u".to_owned()
            };
            lines.push(format!("{left}V{n}; {base} = {behind};"));
            continue;
        }
        lines.push(line.to_owned());
    }
    let mut out = head.to_owned();
    out += "\n#ifdef ROOT_VIEWS\n#define BEHIND(n) 0u\n#else\n#define BEHIND(n) (((ud[1].w >> (2u * n)) & 3u) << 2u)\n#endif\n";
    let mut order: Vec<usize> = (0..views.len()).collect();
    order.sort_by_key(|&n| views[n].0 as u8);
    let read = views.iter().filter(|v| v.0 != Kind::Written).count();
    for (at, &n) in order.iter().enumerate() {
        let (kind, _, what) = &views[n];
        let register = match kind {
            Kind::Written => format!("u{}", at - read),
            _ => format!("t{at}"),
        };
        out += &format!("{what} V{n} : register({register}, space9);\n");
    }
    out += &lines.join("\n");
    out.push('\n');
    (
        out,
        order.iter().map(|&n| (views[n].0, views[n].1)).collect(),
    )
}

/// Where the program's `main` begins, with what is said of it.
fn main_of(source: &str) -> usize {
    let at = source.find("\nvoid main(").expect("a compute program");
    let said = ["\n[WaveSize(", "\n[numthreads("];
    let said = said.iter().filter_map(|by| source[..at].rfind(by));
    said.min().expect("its groups")
}

/// The programs as text, the list form of each.
fn sources() -> [String; 3] {
    let head = &GAME[..main_of(GAME)];
    let mut own = MADE_UP.match_indices("\n// ----").map(|(at, _)| at);
    let (light, heavy) = (own.next().unwrap(), own.next().unwrap());
    [
        format!("{head}{}", &MADE_UP[light..heavy]),
        format!("{head}{}", &MADE_UP[heavy..]),
        GAME.to_owned(),
    ]
}

/// The compiler as `apps/jaxe/build.rs` finds it.
fn compiler() -> PathBuf {
    if let Some(named) = std::env::var_os("DXC").filter(|d| !d.is_empty()) {
        return named.into();
    }
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let found = std::fs::read_dir(kits).into_iter().flatten().flatten();
    let found = found.map(|version| version.path().join(r"x64\dxc.exe"));
    found
        .filter(|exe| exe.is_file())
        .max()
        .unwrap_or_else(|| "dxc".into())
}

/// `text` compiled as the replacements are; without a compiler, what was compiled of the same text elsewhere.
fn compiled(name: &str, text: &str, defines: &[&str]) -> std::result::Result<Vec<u8>, String> {
    let beside = std::env::current_exe().map_err(|e| e.to_string())?;
    let folder = beside.with_file_name("view-forms");
    let (from, to) = (
        folder.join(format!("{name}.hlsl")),
        folder.join(format!("{name}.dxil")),
    );
    let same = std::fs::read_to_string(&from).is_ok_and(|had| had == text);
    if !same {
        // What lies there is of another text.
        let _ = std::fs::remove_file(&to);
        std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(&from, text))
            .map_err(|e| format!("{}: {e}", from.display()))?;
    }
    let ran = std::process::Command::new(compiler())
        .args([
            "-nologo",
            "-T",
            "cs_6_6",
            "-E",
            "main",
            "-HV",
            "2021",
            "-O3",
            "-Qstrip_reflect",
        ])
        .args(defines.iter().flat_map(|name| ["-D", name]))
        .arg(&from)
        .arg("-Fo")
        .arg(&to)
        .output();
    match ran {
        Ok(ran) if !ran.status.success() => {
            return Err(format!("{name}: {}", String::from_utf8_lossy(&ran.stderr)));
        }
        Ok(_) => {}
        Err(e) if !to.is_file() => return Err(format!("no dxc ({e}) and no {}", to.display())),
        Err(_) => {}
    }
    std::fs::read(&to).map_err(|e| format!("{}: {e}", to.display()))
}

struct Program {
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    form: Form,
    /// What it names itself, in the order of its table. (Nothing in the list form.)
    views: Vec<(Kind, Place)>,
    /// The first slot of its tables, one for each pass.
    tables: u32,
}

impl Program {
    fn buffers(&self) -> impl Iterator<Item = usize> {
        let buffers = self.views.iter().filter(|v| v.0 == Kind::Buffer);
        buffers.map(|v| BYTES.iter().position(|b| b.0 == v.1).unwrap())
    }
}

/// What a pass has of its own: the bytes its lists and its buffers begin at.
struct Pass {
    lists: [u32; 2],
    data: [u32; BYTES.len()],
}

struct Bench {
    device: ID3D12Device,
    size: [u32; 2],
    heap: ID3D12DescriptorHeap,
    samplers: ID3D12DescriptorHeap,
    step: u32,
    lists: ID3D12Resource,
    shifts: ID3D12Resource,
    on_card: bool,
    data: ID3D12Resource,
    flush: ID3D12Resource,
    read: Vec<ID3D12Resource>,
    written: Vec<ID3D12Resource>,
    passes: Vec<Pass>,
    flusher: (ID3D12RootSignature, ID3D12PipelineState),
}

struct Queue {
    queue: ID3D12CommandQueue,
    kind: D3D12_COMMAND_LIST_TYPE,
    fence: ID3D12Fence,
    value: std::cell::Cell<u64>,
}

struct Recorded {
    list: ID3D12GraphicsCommandList,
    _allocator: ID3D12CommandAllocator,
}

impl Queue {
    fn new(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Self> {
        let desc = D3D12_COMMAND_QUEUE_DESC {
            Type: kind,
            ..Default::default()
        };
        // SAFETY: plain creations.
        unsafe {
            Ok(Self {
                queue: device.CreateCommandQueue(&desc)?,
                kind,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                value: Default::default(),
            })
        }
    }

    /// A list of `what`.
    fn record(
        &self,
        device: &ID3D12Device,
        what: impl FnOnce(&ID3D12GraphicsCommandList) -> Result<()>,
    ) -> Result<Recorded> {
        // SAFETY: a new list, recorded and closed here.
        unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(self.kind)?;
            let list: ID3D12GraphicsCommandList =
                device.CreateCommandList(0, self.kind, &allocator, None)?;
            what(&list)?;
            list.Close()?;
            Ok(Recorded {
                list,
                _allocator: allocator,
            })
        }
    }

    /// Runs `lists` and waits for their end.
    fn run<'a>(
        &self,
        device: &ID3D12Device,
        lists: impl IntoIterator<Item = &'a Recorded>,
    ) -> Result<()> {
        self.value.set(self.value.get() + 1);
        // SAFETY: closed lists the card is done with; all they name is live.
        unsafe {
            for list in lists {
                self.queue.ExecuteCommandLists(&[Some(list.list.cast()?)]);
            }
            self.queue.Signal(&self.fence, self.value.get())?;
            wait(&self.fence, self.value.get())?;
            device.GetDeviceRemovedReason()
        }
    }
}

fn range(
    kind: D3D12_DESCRIPTOR_RANGE_TYPE,
    n: u32,
    register: u32,
    space: u32,
) -> D3D12_DESCRIPTOR_RANGE1 {
    D3D12_DESCRIPTOR_RANGE1 {
        RangeType: kind,
        NumDescriptors: n,
        BaseShaderRegister: register,
        RegisterSpace: space,
        // As the engine's own: it may fill a view in after the list is recorded.
        Flags: D3D12_DESCRIPTOR_RANGE_FLAG_DESCRIPTORS_VOLATILE
            | D3D12_DESCRIPTOR_RANGE_FLAG_DATA_VOLATILE,
        OffsetInDescriptorsFromTableStart: D3D12_DESCRIPTOR_RANGE_OFFSET_APPEND,
    }
}

fn root_view(kind: D3D12_ROOT_PARAMETER_TYPE, register: u32, space: u32) -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: kind,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Descriptor: D3D12_ROOT_DESCRIPTOR1 {
                ShaderRegister: register,
                RegisterSpace: space,
                Flags: D3D12_ROOT_DESCRIPTOR_FLAG_DATA_VOLATILE,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

impl Program {
    /// Its root signature is the engine's (`HostPipeline::new`): the user data, then the table that shows the lists and
    /// the shifts' address; or the table of the `views` it names itself, then the buffers of the root form.
    fn new(
        device: &ID3D12Device,
        code: &[u8],
        form: Form,
        views: Vec<(Kind, Place)>,
        tables: u32,
    ) -> Result<Self> {
        let count = |kind| views.iter().filter(|v| v.0 == kind).count() as u32;
        let (textures, buffers) = (count(Kind::Texture), count(Kind::Buffer));
        let mut ranges = Vec::new();
        if form == Form::List {
            let at = (u32::from(SLOT_TABLES), ROOT_CBV_SPACE);
            ranges.push(range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 1, at.0, at.1));
        } else {
            let read = if form == Form::Root {
                textures
            } else {
                textures + buffers
            };
            ranges.push(range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, read, 0, 9));
            ranges.push(range(
                D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                count(Kind::Written),
                0,
                9,
            ));
        }
        let mut parameters = vec![
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER1_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: USER_DATA_SPACE,
                        Num32BitValues: 8,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER1_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE1 {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        if form == Form::List {
            let (kind, at) = (D3D12_ROOT_PARAMETER_TYPE_SRV, u32::from(SLOT_SHIFTS));
            parameters.push(root_view(kind, at, ROOT_CBV_SPACE));
        } else if form == Form::Root {
            let named = textures..textures + buffers;
            parameters.extend(named.map(|n| root_view(D3D12_ROOT_PARAMETER_TYPE_SRV, n, 9)));
        }
        let sampler = |n, filter| D3D12_STATIC_SAMPLER_DESC {
            Filter: filter,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
            MaxLOD: f32::MAX,
            ShaderRegister: n,
            RegisterSpace: SAMPLER_SPACE,
            ..Default::default()
        };
        let samplers = [
            // (The game's program gathers whole numbers through the first, which no driver filters.)
            sampler(0, D3D12_FILTER_MIN_MAG_MIP_POINT),
            sampler(1, D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT),
        ];
        let (root, pipeline) = pipeline(device, code, &parameters, &samplers)?;
        Ok(Self {
            root,
            pipeline,
            form,
            views,
            tables,
        })
    }
}

fn pipeline(
    device: &ID3D12Device,
    code: &[u8],
    parameters: &[D3D12_ROOT_PARAMETER1],
    samplers: &[D3D12_STATIC_SAMPLER_DESC],
) -> Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    let (root, _) = root_signature(device, parameters, samplers, true)?;
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        // SAFETY: a borrowed pointer the description never releases.
        pRootSignature: unsafe { std::mem::transmute_copy(&root) },
        CS: D3D12_SHADER_BYTECODE {
            pShaderBytecode: code.as_ptr().cast(),
            BytecodeLength: code.len(),
        },
        ..Default::default()
    };
    // SAFETY: the description points at live data.
    let pipeline = unsafe { device.CreateComputePipelineState(&desc)? };
    Ok((root, pipeline))
}

const FLUSHER: &str = "RWByteAddressBuffer lot : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint at = (id.x + id.y * 65536u) * 16u;
    lot.Store4(at, lot.Load4(at) + 1u);
}
";

fn texture(
    device: &ID3D12Device,
    format: DXGI_FORMAT,
    [w, h]: [u32; 2],
    written: bool,
) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: w.into(),
        Height: h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Flags: if written {
            D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS
        } else {
            D3D12_RESOURCE_FLAG_NONE
        },
        ..Default::default()
    };
    made(
        device,
        D3D12_HEAP_TYPE_DEFAULT,
        &desc,
        D3D12_RESOURCE_STATE_COPY_DEST,
    )
}

/// `buffer`, mapped for the writes of the CPU until its end.
fn mapped(buffer: &ID3D12Resource) -> Result<*mut u8> {
    let mut at = std::ptr::null_mut();
    // SAFETY: a live buffer the CPU maps.
    unsafe { buffer.Map(0, Some(&D3D12_RANGE::default()), Some(&mut at))? };
    Ok(at.cast())
}

/// Copies all of `picture` to or from `rows`, which begin at `at`.
///
/// # Safety
/// An open list; both live until it has run, in the states the copy asks for.
unsafe fn copy(
    list: &ID3D12GraphicsCommandList,
    picture: &ID3D12Resource,
    rows: &ID3D12Resource,
    at: u64,
    out: bool,
) {
    // SAFETY: borrowed for the call, never let go; the caller's.
    unsafe {
        let desc = picture.GetDesc();
        let texel = texel(desc.Format);
        let picture = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(picture),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                SubresourceIndex: 0,
            },
        };
        let rows = D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(rows),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: at,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: desc.Format,
                        Width: desc.Width as u32,
                        Height: desc.Height,
                        Depth: 1,
                        RowPitch: pitch(desc.Width as u32, texel),
                    },
                },
            },
        };
        let (to, from) = if out {
            (&rows, &picture)
        } else {
            (&picture, &rows)
        };
        list.CopyTextureRegion(to, 0, 0, 0, from, None);
    }
}

fn texel(format: DXGI_FORMAT) -> u32 {
    let read = READ.iter().map(|t| (t.1, t.2));
    let written = WRITTEN.iter().map(|t| (t.1, t.2));
    read.chain(written)
        .find(|t| t.0 == format)
        .expect("a format of ours")
        .1
}

fn pitch(width: u32, texel: u32) -> u32 {
    (width * texel).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT)
}

/// The sides of a texture whose own are divided by `by`. 0: a single texel.
fn sides(size: [u32; 2], by: u32) -> [u32; 2] {
    if by == 0 {
        [1; 2]
    } else {
        size.map(|side| side.div_ceil(by))
    }
}

/// Numbers without an order, the same ones each time.
struct Lot(u64);
impl Lot {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        ((self.0 >> 33) % u64::from(n)) as u32
    }
    /// One that came not before.
    fn new_below(&mut self, n: u32, had: &mut std::collections::HashSet<u32>) -> u32 {
        loop {
            let one = self.below(n);
            if had.insert(one) {
                return one;
            }
        }
    }
}

impl Bench {
    fn new(device: &ID3D12Device, on: &Queue, size: [u32; 2], flusher: &[u8]) -> Result<Self> {
        let on_card = crate::rebar::upload_support(device) == Some(true);
        // As `Host::card_mapped_buffer` and what it falls back to.
        let near = if on_card {
            D3D12_HEAP_TYPE_GPU_UPLOAD
        } else {
            D3D12_HEAP_TYPE_UPLOAD
        };
        let heap = |kind, count| -> Result<ID3D12DescriptorHeap> {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: kind,
                NumDescriptors: count,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            };
            // SAFETY: a plain creation.
            unsafe { device.CreateDescriptorHeap(&desc) }
        };
        let flush = made(
            device,
            D3D12_HEAP_TYPE_DEFAULT,
            &D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: FLUSH as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
                ..Default::default()
            },
            D3D12_RESOURCE_STATE_COMMON,
        )?;
        let written = [root_view(D3D12_ROOT_PARAMETER_TYPE_UAV, 0, 0)];
        let mut bench = Self {
            device: device.clone(),
            size,
            heap: heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, HEAP)?,
            samplers: heap(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, 16)?,
            // SAFETY: a plain question.
            step: unsafe {
                device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
            },
            lists: buffer(device, near, 4 << 20)?,
            shifts: buffer(device, near, SLOT_STRIDES_COUNT as usize * 4)?,
            on_card,
            data: buffer(device, D3D12_HEAP_TYPE_DEFAULT, DATA)?,
            flush,
            read: Vec::new(),
            written: Vec::new(),
            passes: Vec::new(),
            flusher: pipeline(device, flusher, &written, &[])?,
        };
        bench.fill(on)?;
        bench.show()?;
        Ok(bench)
    }

    /// Makes the textures, and what they and the buffers hold.
    fn fill(&mut self, on: &Queue) -> Result<()> {
        let largest = (pitch(self.size[0], 8) * self.size[1]) as usize;
        let upload = buffer(&self.device, D3D12_HEAP_TYPE_UPLOAD, DATA.max(largest))?;
        let to = mapped(&upload)?;
        let rest = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        for &(_, format, bytes, by, holds) in READ.iter() {
            let [w, h] = sides(self.size, by);
            let made = texture(&self.device, format, [w, h], false)?;
            let (row, scale) = (pitch(w, bytes) as usize, by.max(1));
            // One piece of 256 texels, then its rows over and over.
            let side = 256 / scale;
            let mut piece = vec![Vec::new(); side as usize];
            for (y, row) in piece.iter_mut().enumerate() {
                for x in 0..side {
                    let texel = holds(x * scale, y as u32 * scale).to_le_bytes();
                    row.extend_from_slice(&texel[..bytes as usize]);
                }
            }
            for y in 0..h as usize {
                let of = &piece[y % piece.len()];
                let line: Vec<u8> = of
                    .iter()
                    .copied()
                    .cycle()
                    .take((w * bytes) as usize)
                    .collect();
                // SAFETY: inside the upload memory, which no list reads now.
                unsafe {
                    std::ptr::copy_nonoverlapping(line.as_ptr(), to.add(y * row), line.len())
                };
            }
            let list = on.record(&self.device, |list| {
                // SAFETY: both live, the texture made for a copy.
                unsafe {
                    copy(list, &made, &upload, 0, false);
                    list.ResourceBarrier(&[moved(&made, D3D12_RESOURCE_STATE_COPY_DEST, rest)]);
                }
                Ok(())
            })?;
            on.run(&self.device, [&list])?;
            self.read.push(made);
        }
        for (_, format, _, by) in WRITTEN {
            self.written
                .push(texture(&self.device, format, sides(self.size, by), true)?);
        }

        // Each pass has its buffers and lists anywhere.
        let mut lot = Lot(1);
        let (mut pages, mut places) = (Default::default(), Default::default());
        // SAFETY: the whole of it, which no list reads now.
        unsafe { std::ptr::write_bytes(to, 0, DATA) };
        for _ in 0..PASSES {
            let data = BYTES.map(|(place, holds, behind)| {
                let at = lot.new_below(DATA as u32 / 4096, &mut pages) * 4096 + behind;
                let put = |byte: usize, value: f32| {
                    // SAFETY: inside the page.
                    unsafe { to.add(at as usize + byte).cast::<f32>().write(value) };
                };
                holds.iter().for_each(|&(byte, value)| put(byte, value));
                let [w, h] = self.size.map(|side| side as f32);
                match place {
                    (1, 896) => {
                        put(16, w);
                        put(20, h);
                        put(24, 1.0 / w);
                        put(28, 1.0 / h);
                        put(512, w / 2.0);
                        put(516, h / 2.0);
                    }
                    // Of the motion the picture holds: at most 1.5 texels on any size.
                    (1, 0) => {
                        put(76, 1.5 / w * 32767.0 / 80.0);
                        put(80, 1.5 / h * 32767.0 / 80.0);
                    }
                    _ => {}
                }
                at
            });
            let lists = [0; 2].map(|_| lot.new_below((4 << 20) / 1024, &mut places) * 1024);
            self.passes.push(Pass { lists, data });
        }
        let list = on.record(&self.device, |list| {
            // SAFETY: both of this size.
            unsafe {
                list.CopyBufferRegion(&self.data, 0, &upload, 0, DATA as u64);
                let resting = [moved(&self.data, D3D12_RESOURCE_STATE_COPY_DEST, rest)];
                list.ResourceBarrier(&resting);
                let writing: Vec<_> = self
                    .written
                    .iter()
                    .map(|to| {
                        moved(
                            to,
                            D3D12_RESOURCE_STATE_COPY_DEST,
                            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
                        )
                    })
                    .collect();
                list.ResourceBarrier(&writing);
            }
            Ok(())
        })?;
        on.run(&self.device, [&list])
    }

    fn cpu(&self, slot: u32) -> D3D12_CPU_DESCRIPTOR_HANDLE {
        // SAFETY: a live heap.
        let start = unsafe { self.heap.GetCPUDescriptorHandleForHeapStart().ptr };
        D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: start + slot as usize * self.step as usize,
        }
    }

    fn gpu(&self, slot: u32) -> D3D12_GPU_DESCRIPTOR_HANDLE {
        // SAFETY: a live heap that shaders see.
        let start = unsafe { self.heap.GetGPUDescriptorHandleForHeapStart().ptr };
        D3D12_GPU_DESCRIPTOR_HANDLE {
            ptr: start + u64::from(slot) * u64::from(self.step),
        }
    }

    /// A raw view of `bytes` of `of` at `slot`.
    fn raw(&self, slot: u32, of: &ID3D12Resource, from: u32, bytes: u32) {
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D12_BUFFER_SRV {
                    FirstElement: u64::from(from / 4),
                    NumElements: bytes / 4,
                    StructureByteStride: 0,
                    Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                },
            },
        };
        // SAFETY: a live buffer with these bytes, a slot of the heap.
        unsafe {
            self.device
                .CreateShaderResourceView(of, Some(&desc), self.cpu(slot))
        };
    }

    /// Shows what lies at `place` to pass `pass` at `slot`.
    fn view(&self, (kind, place): (Kind, Place), pass: &Pass, slot: u32) {
        // SAFETY: live textures, a slot of the heap.
        unsafe {
            match kind {
                Kind::Texture => {
                    let n = READ.iter().position(|t| t.0 == place).unwrap();
                    self.device
                        .CreateShaderResourceView(&self.read[n], None, self.cpu(slot));
                }
                Kind::Written => {
                    let n = WRITTEN.iter().position(|t| t.0 == place).unwrap();
                    let to = &self.written[n];
                    self.device
                        .CreateUnorderedAccessView(to, None, None, self.cpu(slot));
                }
                Kind::Buffer => {
                    let n = BYTES.iter().position(|b| b.0 == place).unwrap();
                    self.raw(slot, &self.data, pass.data[n] & !15, 3072 + 16);
                }
            }
        }
    }

    /// The lists of all passes, with each view at a slot anywhere among those made ahead, as views of any age lie.
    fn show(&self) -> Result<()> {
        let (lists, shifts) = (
            mapped(&self.lists)?.cast::<u32>(),
            mapped(&self.shifts)?.cast::<u32>(),
        );
        // SAFETY: the whole of each, which no list reads now. A null view as the engine's: of a texture.
        unsafe {
            std::ptr::write_bytes(shifts, 0, SLOT_STRIDES_COUNT as usize);
            let null = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_SRV {
                        MipLevels: 1,
                        ..Default::default()
                    },
                },
            };
            self.device
                .CreateShaderResourceView(None, Some(&null), self.cpu(NULL));
        }
        self.raw(HEAP_VIEW, &self.data, 0, DATA as u32);
        let mut lot = Lot(2);
        let mut slots = Default::default();
        for (n, pass) in self.passes.iter().enumerate() {
            self.raw(LISTS_AT + n as u32, &self.lists, 0, 4 << 20);
            let word = |(table, byte): Place, word: u32| {
                assert!(byte / 32 < LISTS[table]);
                let at = (pass.lists[table] + byte / 8) as usize / 4;
                // SAFETY: inside the lists.
                unsafe { lists.add(at).write(word) };
            };
            for table in 0..2 {
                (0..LISTS[table]).for_each(|entry| word((table, entry * 32), NULL));
            }
            let read = READ.iter().map(|t| (Kind::Texture, t.0));
            let written = WRITTEN.iter().map(|t| (Kind::Written, t.0));
            let raw = BYTES[CONSTANTS..].iter().map(|b| (Kind::Buffer, b.0));
            for view in read.chain(written).chain(raw) {
                let slot = AHEAD.start + lot.new_below(AHEAD.len() as u32, &mut slots);
                self.view(view, pass, slot);
                word(view.1, slot);
                if view.0 == Kind::Buffer {
                    let of = BYTES.iter().find(|b| b.0 == view.1).unwrap();
                    // SAFETY: a slot has its dword.
                    unsafe { shifts.add(slot as usize).write(of.2) };
                }
            }
            for (constants, at) in BYTES[..CONSTANTS].iter().zip(pass.data) {
                word(constants.0, CONSTANTS_IN_HEAP | at >> 4);
            }
        }
        Ok(())
    }

    /// Fills the tables of `program`'s own.
    fn tables(&self, program: &Program) {
        let root = program.form == Form::Root;
        for (pass, table) in self
            .passes
            .iter()
            .zip((program.tables..).step_by(TABLE_ROOM as usize))
        {
            let views = program
                .views
                .iter()
                .filter(|v| !(root && v.0 == Kind::Buffer));
            for (&view, slot) in views.zip(table..table + TABLE_ROOM) {
                self.view(view, pass, slot);
            }
        }
    }

    /// Records pass `k` of `program`.
    ///
    /// # Safety
    /// An open list with the heaps set. The bench outlives its run.
    unsafe fn pass(&self, list: &ID3D12GraphicsCommandList, program: &Program, k: usize) {
        let pass = &self.passes[k];
        let mut data = [0u32; 8];
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRootSignature(&program.root);
            list.SetPipelineState(&program.pipeline);
            if program.form == Form::List {
                // A list's byte in its chunk, times 8.
                (data[4], data[5]) = (pass.lists[0] * 8, pass.lists[1] * 8);
                list.SetComputeRootDescriptorTable(1, self.gpu(LISTS_AT + k as u32));
                list.SetComputeRootShaderResourceView(2, self.shifts.GetGPUVirtualAddress());
            } else {
                let table = program.tables + k as u32 * TABLE_ROOM;
                list.SetComputeRootDescriptorTable(1, self.gpu(table));
            }
            for (nth, of) in program.buffers().enumerate() {
                if program.form == Form::Root {
                    let from = self.data.GetGPUVirtualAddress() + u64::from(pass.data[of]);
                    list.SetComputeRootShaderResourceView(2 + nth as u32, from);
                }
                data[7] |= BYTES[of].2 / 4 << (2 * nth);
            }
            list.SetComputeRoot32BitConstants(0, 8, data.as_ptr().cast(), 0);
            list.Dispatch(self.size[0].div_ceil(8), self.size[1].div_ceil(4), 1);
            list.ResourceBarrier(&[all_written()]);
        }
    }

    /// Records the write of 128 MiB.
    ///
    /// # Safety
    /// As [`Self::pass`].
    unsafe fn flush(&self, list: &ID3D12GraphicsCommandList) {
        // SAFETY: the caller's.
        unsafe {
            list.SetComputeRootSignature(&self.flusher.0);
            list.SetPipelineState(&self.flusher.1);
            list.SetComputeRootUnorderedAccessView(0, self.flush.GetGPUVirtualAddress());
            list.Dispatch(1024, (FLUSH >> 20) as u32, 1);
            list.ResourceBarrier(&[all_written()]);
        }
    }

    fn heaps(&self, list: &ID3D12GraphicsCommandList) {
        // SAFETY: an open list; both live as long as the bench.
        unsafe { list.SetDescriptorHeaps(&[Some(self.heap.clone()), Some(self.samplers.clone())]) };
    }
}

fn all_written() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                pResource: ManuallyDrop::new(None),
            }),
        },
        ..Default::default()
    }
}

/// Times of the passes: by round, each form's in ms a pass.
fn times(bench: &Bench, on: &Queue, forms: [&Program; 4]) -> Result<Vec<[f64; 4]>> {
    let device = &bench.device;
    let count = (ROUNDS * FORMS.len() * 2) as u32;
    let mut heap: Option<ID3D12QueryHeap> = None;
    let desc = D3D12_QUERY_HEAP_DESC {
        Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
        Count: count,
        NodeMask: 0,
    };
    // SAFETY: a plain creation and a question.
    let ms = unsafe {
        device.CreateQueryHeap(&desc, &mut heap)?;
        1e3 / on.queue.GetTimestampFrequency()? as f64
    };
    let heap = heap.ok_or_else(Error::empty)?;
    let back = buffer(device, D3D12_HEAP_TYPE_READBACK, count as usize * 8)?;
    // The card's clocks come up ahead of what counts.
    let mut lists = vec![on.record(device, |list| {
        bench.heaps(list);
        // SAFETY: an open list; the bench outlives it.
        (0..10).for_each(|_| unsafe { bench.flush(list) });
        Ok(())
    })?];
    for round in 0..ROUNDS {
        lists.push(on.record(device, |list| {
            bench.heaps(list);
            for form in order(round) {
                let at = ((round * FORMS.len() + form) * 2) as u32;
                // SAFETY: an open list; the bench outlives it.
                unsafe {
                    bench.flush(list);
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at);
                    (0..PASSES).for_each(|k| bench.pass(list, forms[form], k));
                    list.EndQuery(&heap, D3D12_QUERY_TYPE_TIMESTAMP, at + 1);
                }
            }
            let (at, n) = ((round * FORMS.len() * 2) as u32, FORMS.len() as u32 * 2);
            // SAFETY: the times just taken.
            unsafe {
                list.ResolveQueryData(
                    &heap,
                    D3D12_QUERY_TYPE_TIMESTAMP,
                    at,
                    n,
                    &back,
                    u64::from(at) * 8,
                )
            };
            Ok(())
        })?);
    }
    let mut out = Vec::new();
    for time in 0..TIMES {
        on.run(device, &lists)?;
        if time == 0 {
            continue;
        }
        let mut at = std::ptr::null_mut();
        // SAFETY: times the card has written, mapped for the read.
        let rounds = unsafe {
            back.Map(0, None, Some(&mut at))?;
            let rounds = at.cast::<[[[u64; 2]; 4]; ROUNDS]>().read_unaligned();
            back.Unmap(0, Some(&D3D12_RANGE::default()));
            rounds
        };
        out.extend(rounds.map(|forms| {
            forms.map(|[from, to]| {
                assert!(to > from, "no times: {from} to {to}");
                (to - from) as f64 * ms / PASSES as f64
            })
        }));
    }
    Ok(out)
}

/// The forms in the order of a round: each comes equally often at each place and right behind each other one.
fn order(round: usize) -> [usize; 4] {
    let turned = [0, 1, 3, 2].map(|n| (n + round) % 4);
    let [a, b, c, d] = turned;
    if round / 4 % 2 == 0 {
        turned
    } else {
        [d, c, b, a]
    }
}

/// What each form writes in each pass is what the list form writes in the first: how many bytes that are, and how many of
/// them are others. Of the game's program also how many texels took light of the picture before.
fn check(
    bench: &Bench,
    on: &Queue,
    program: usize,
    forms: [&Program; 4],
) -> Result<(usize, usize, f64)> {
    let device = &bench.device;
    let written: Vec<usize> = WRITES[program]
        .iter()
        .map(|&at| WRITTEN.iter().position(|w| w.0 == (1, at)).unwrap())
        .collect();
    let mut places = vec![0usize];
    for &n in &written {
        let [w, h] = sides(bench.size, WRITTEN[n].3);
        let end = places[places.len() - 1] + (pitch(w, WRITTEN[n].2) * h) as usize;
        places.push(end.next_multiple_of(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT as usize));
    }
    let bytes = *places.last().unwrap();
    let unwritten = buffer(device, D3D12_HEAP_TYPE_UPLOAD, bytes)?;
    let back = buffer(device, D3D12_HEAP_TYPE_READBACK, bytes)?;
    // SAFETY: the whole of it.
    unsafe { std::ptr::write_bytes(mapped(&unwritten)?, UNWRITTEN, bytes) };
    let all = |from, to| -> Vec<_> {
        written
            .iter()
            .map(|&n| moved(&bench.written[n], from, to))
            .collect()
    };
    let [writing, to, from] = [
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_COPY_DEST,
        D3D12_RESOURCE_STATE_COPY_SOURCE,
    ];
    let mut first: Vec<u8> = Vec::new();
    let (mut others, mut lit) = (0, 1.0);
    for form in [0, 2, 3] {
        for k in 0..PASSES {
            let list = on.record(device, |list| {
                bench.heaps(list);
                let copies = |rows, out| {
                    for (&n, &at) in written.iter().zip(&places) {
                        // SAFETY: in the states the copy asks for; all live.
                        unsafe { copy(list, &bench.written[n], rows, at as u64, out) };
                    }
                };
                // SAFETY: an open list; the bench outlives it.
                unsafe {
                    list.ResourceBarrier(&all(writing, to));
                    copies(&unwritten, false);
                    list.ResourceBarrier(&all(to, writing));
                    bench.pass(list, forms[form], k);
                    list.ResourceBarrier(&all(writing, from));
                    copies(&back, true);
                    list.ResourceBarrier(&all(from, writing));
                }
                Ok(())
            })?;
            on.run(device, [&list])?;
            let mut at = std::ptr::null_mut();
            // SAFETY: bytes the card has written, mapped for the read.
            let got = unsafe {
                back.Map(0, None, Some(&mut at))?;
                std::slice::from_raw_parts(at.cast::<u8>(), bytes)
            };
            if first.is_empty() {
                first = got.to_vec();
                for ((&n, &from), &to) in written.iter().zip(&places).zip(&places[1..]) {
                    let left = first[from..to].iter().filter(|b| **b == UNWRITTEN).count();
                    assert!(
                        left < (to - from) / 2,
                        "picture {:?} was not written",
                        WRITTEN[n].0
                    );
                    if program == GAMES && WRITTEN[n].0 == (1, 544) {
                        // Its count of pictures is in the low four bits, 1 is this one alone. (The rows' ends hold none.)
                        let texels = (bench.size[0] * bench.size[1]) as usize;
                        let older = first[from..to]
                            .iter()
                            .filter(|b| **b != UNWRITTEN && *b & 15 > 1)
                            .count();
                        lit = older as f64 / texels as f64;
                    }
                }
            } else if got != first {
                others += got.iter().zip(&first).filter(|(a, b)| a != b).count();
            }
            // SAFETY: mapped above.
            unsafe { back.Unmap(0, Some(&D3D12_RANGE::default())) };
        }
    }
    Ok((bytes, others, lit))
}

/// The first quarter's end, the middle and the last quarter's beginning.
fn quarters(mut of: Vec<f64>) -> [f64; 3] {
    of.sort_by(f64::total_cmp);
    [of.len() / 4, of.len() / 2, of.len() * 3 / 4].map(|n| of[n])
}

/// What the measurement says. By program and queue: the list form's ms a pass, and the quarters of each form's share of it
/// (the list form's second time first). The light program is only shown.
fn verdict(of: &[[(f64, [[f64; 3]; 3]); 2]; 3]) -> String {
    let steady = |r: &[f64; 3]| (r[1] - 1.0).abs() <= 0.02 && r[2] - r[0] <= 0.06;
    if !of[1..]
        .iter()
        .flatten()
        .all(|(_, shares)| steady(&shares[0]))
    {
        return "NOT USABLE: the list form's second time is not its first within 2 % (or its quarters are more than 6 % \
                apart). Close what else uses the card and run it again"
            .to_owned();
    }
    let game = &of[GAMES];
    // A form is as good as on the queue where it is worse.
    let share = |form: usize| {
        game.iter()
            .map(|(_, shares)| shares[form][1])
            .fold(0.0, f64::max)
    };
    let form = if share(1) <= share(2) { 1 } else { 2 };
    let (name, share) = (FORMS[form + 1], share(form));
    let saved = game
        .iter()
        .map(|(ms, s)| ms * (1.0 - s[form][1]))
        .fold(f64::MAX, f64::min);
    let what = format!(
        "{name}: {share:.2} of the list form's time in the game's program, {saved:.3} ms less a pass (the worse queue)"
    );
    if share <= LIMITS[0] {
        format!("GO with {what}")
    } else if share > LIMITS[1] {
        format!("DROP, best is {what}")
    } else if saved >= WORTH {
        format!("BETWEEN, go for the largest programs alone (at least {WORTH} ms) with {what}")
    } else {
        format!("BETWEEN, drop (less than {WORTH} ms) at {what}")
    }
}

#[test]
#[ignore = "measures a card on Windows, by itself with the game closed"]
fn views_by_list_table_and_root() {
    // SAFETY: a device of the test's own on the adapter the game takes.
    let device = match unsafe { crate::host::create_host_device() } {
        Ok((device, _)) => device,
        Err(e) => return println!("nothing measured: no D3D12 device ({e})"),
    };
    let mut programs = Vec::new();
    let names = ["light", "heavy", "game"];
    for (n, (name, list)) in names.iter().zip(sources()).enumerate() {
        let (own, views) = direct(&list);
        let made = |form: &str, text: &str, defines: &[&str]| {
            compiled(&format!("{name}-{form}"), text, defines).unwrap_or_else(|e| panic!("{e}"))
        };
        let tables = TABLES_AT + (2 * n * PASSES) as u32 * TABLE_ROOM;
        let more = tables + PASSES as u32 * TABLE_ROOM;
        assert!(views.len() <= TABLE_ROOM as usize);
        let new = |code: Vec<u8>, form, views, tables| {
            Program::new(&device, &code, form, views, tables)
                .unwrap_or_else(|e| panic!("{name}, {form:?}: {e}"))
        };
        programs.push([
            new(made("list", &list, &[DEFINED]), Form::List, Vec::new(), 0),
            new(
                made("table", &own, &[DEFINED]),
                Form::Table,
                views.clone(),
                tables,
            ),
            new(
                made("root", &own, &[DEFINED, "ROOT_VIEWS"]),
                Form::Root,
                views,
                more,
            ),
        ]);
    }
    let flusher = compiled("flush", FLUSHER, &[]).unwrap_or_else(|e| panic!("{e}"));
    measure(&device, &programs, &flusher).unwrap();
}

fn measure(device: &ID3D12Device, programs: &[[Program; 3]], flusher: &[u8]) -> Result<()> {
    // A smaller picture, to try the test itself on a slow card.
    let size = std::env::var("JAXE_TEST_VIEW_SIZE").ok().and_then(|size| {
        let (w, h) = size.split_once('x')?;
        Some([w.parse().ok()?, h.parse().ok()?])
    });
    let size = size.unwrap_or(SIZE);
    let queues = [
        Queue::new(device, D3D12_COMMAND_LIST_TYPE_DIRECT)?,
        Queue::new(device, D3D12_COMMAND_LIST_TYPE_COMPUTE)?,
    ];
    let bench = Bench::new(device, &queues[0], size, flusher)?;
    programs
        .iter()
        .flatten()
        .for_each(|program| bench.tables(program));
    println!(
        "\nviews by list, own table and root views on {}\n{}x{}, {PASSES} passes a time, {} rounds, lists in the {} \
         memory. Share of the list form's time in the same round: middle (quarters)",
        adapter_name(device),
        size[0],
        size[1],
        ROUNDS * (TIMES - 1),
        if bench.on_card { "card's" } else { "PC's" },
    );
    let mut all = [[(0.0, [[0.0; 3]; 3]); 2]; 3];
    let mut faults = Vec::new();
    for (on, name) in queues.iter().zip(["graphics queue", "compute queue"]) {
        print!("{name:<26} {:>19}", "list, ms a pass");
        FORMS[1..].iter().for_each(|form| print!(" {form:>19}"));
        println!();
        for (n, program) in programs.iter().enumerate() {
            let forms = BY.map(|form| &program[form as usize]);
            let times = times(&bench, on, forms)?;
            let ms = quarters(times.iter().map(|t| t[0]).collect());
            let shares =
                [1, 2, 3].map(|form| quarters(times.iter().map(|t| t[form] / t[0]).collect()));
            print!(
                "{:<26} {:>7.3} ({:.3}-{:.3})",
                PROGRAMS[n], ms[1], ms[0], ms[2]
            );
            shares
                .iter()
                .for_each(|[a, b, c]| print!(" {b:>6.3} ({a:.2}-{c:.2})"));
            println!();
            all[n][(on.kind == D3D12_COMMAND_LIST_TYPE_COMPUTE) as usize] = (ms[1], shares);
            let (bytes, wrong, lit) = check(&bench, on, n, forms)?;
            if wrong != 0 {
                faults.push(format!(
                    "{name}, {}: the forms do not write the same, {wrong} bytes of {PASSES} passes with {bytes} each",
                    PROGRAMS[n]
                ));
            }
            if n == GAMES {
                let lit = lit * 100.0;
                println!("  (it took light of the picture before at {lit:.0} % of the texels)");
                if lit < 80.0 {
                    faults.push(format!("{name}: that program ran past much of its work"));
                }
            }
        }
    }
    // (All times are out by now.)
    assert!(faults.is_empty(), "NOT VALID: {faults:#?}");
    println!("all forms wrote the same in every pass, on both queues");
    println!("{}", verdict(&all));
    Ok(())
}

#[test]
fn a_program_with_views_of_its_own_opens_the_same_ones() {
    let [light, heavy, game] = sources();
    let places = |views: &[(Kind, Place)], kind| -> Vec<Place> {
        let mut places: Vec<_> = views.iter().filter(|v| v.0 == kind).map(|v| v.1).collect();
        places.sort();
        places
    };
    for (source, textures, buffers, written) in
        [(&light, 2, 2, 1), (&heavy, 7, 5, 1), (&game, 20, 7, 11)]
    {
        let (own, views) = direct(source);
        let main = &own[main_of(&own)..];
        for left in ["ResourceDescriptorHeap[min(", "t_tables", "open_"] {
            assert!(!main.contains(left), "{left} is left");
        }
        let counts =
            [Kind::Texture, Kind::Buffer, Kind::Written].map(|kind| places(&views, kind).len());
        assert_eq!(counts, [textures, buffers, written]);
        // In the order of the table, and each of them there to be shown.
        assert!(views.is_sorted_by_key(|v| v.0 as u8));
        assert!(
            places(&views, Kind::Texture)
                .iter()
                .all(|p| READ.iter().any(|t| t.0 == *p))
        );
        assert!(
            places(&views, Kind::Buffer)
                .iter()
                .all(|p| BYTES.iter().any(|t| t.0 == *p))
        );
        assert!(
            places(&views, Kind::Written)
                .iter()
                .all(|p| WRITTEN.iter().any(|t| t.0 == *p))
        );
    }
    // The slots the programs name.
    for (name, slot) in [("HEAP_VIEW_SLOT", HEAP_VIEW), ("NULL_VIEW_SLOT", NULL)] {
        let line = game
            .lines()
            .find(|line| line.starts_with(&format!("static const uint {name}")));
        assert!(line.unwrap().ends_with(&format!("= {slot}u;")));
    }
    // Constants begin at their view, a raw buffer a little behind it. Offset 24 of the second list is byte 192.
    let (own, views) = direct(&game);
    assert!(own.contains("cbMain_dBase = 0u;") && own.contains("camBufOffset = BEHIND(4);"));
    let rough = views.iter().position(|v| v.1 == (1, 192)).unwrap();
    let named = format!("register(t{rough}, space9)");
    let named = own.lines().find(|line| line.contains(&named)).unwrap();
    let name = named.split_whitespace().nth(1).unwrap();
    assert!(own.contains(&format!("gbufRoughTex = {name};")));
}

#[test]
fn the_forms_take_turns() {
    let rounds: Vec<_> = (0..ROUNDS).map(order).collect();
    for form in 0..4 {
        for place in 0..4 {
            assert_eq!(
                rounds.iter().filter(|r| r[place] == form).count(),
                ROUNDS / 4
            );
        }
        for other in (0..4).filter(|o| *o != form) {
            let behind = |r: &&[usize; 4]| r.windows(2).any(|w| w == [form, other]);
            assert_eq!(rounds.iter().filter(behind).count(), ROUNDS / 4);
        }
    }
}

#[test]
fn the_verdict_goes_by_the_worse_queue_of_the_games_program() {
    let steady = [1.0, 1.0, 1.0];
    let of = |ms, graphics: [f64; 2], compute: [f64; 2], again| {
        let one = |[a, b]: [f64; 2]| (ms, [again, [a; 3], [b; 3]]);
        [
            [one([1.0; 2]); 2],
            [one([1.0; 2]); 2],
            [one(graphics), one(compute)],
        ]
    };
    let says = |all, what: &str| {
        let told = verdict(&all);
        assert!(told.starts_with(what), "{told}");
    };
    says(
        of(0.25, [0.70, 0.90], [0.80, 0.90], steady),
        "GO with own table: 0.80",
    );
    says(
        of(0.25, [0.70, 0.75], [0.90, 0.78], steady),
        "GO with root views: 0.78",
    );
    says(
        of(0.25, [0.97, 0.96], [0.70, 0.70], steady),
        "DROP, best is root views: 0.96",
    );
    says(of(0.25, [0.85, 0.99], [0.85, 0.99], steady), "BETWEEN, go");
    says(
        of(0.10, [0.85, 0.99], [0.85, 0.99], steady),
        "BETWEEN, drop",
    );
    says(
        of(0.25, [0.50, 0.50], [0.50, 0.50], [1.0, 1.03, 1.04]),
        "NOT USABLE",
    );
}
