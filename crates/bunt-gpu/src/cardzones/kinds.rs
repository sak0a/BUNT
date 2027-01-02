//! What the title's barriers, texture copies, clears and draws are, told apart for the full card
//! times (`BUNT_CARD_TIMES=1` in a build with the `bench` feature: [`super::counting`]).
//!
//! What a barrier has a Radeon flush and where the card waits for it is read from AMD's open
//! driver for RDNA 4 (PAL, `gfx12Barrier.cpp`, `gfx12UniversalCmdBuffer.cpp`). The Windows
//! driver need not do the same: these are kinds to sum the card's time by, no account of what it did.

use crate::barriers::{Global, Texture};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

#[cfg(test)]
pub(crate) mod tests;

/// What a mark's work is, beside its name.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Kind {
    Barrier(Barrier),
    Copy(Copied),
    Clear(Cleared),
    Draw(Planes),
}

impl Kind {
    pub(crate) fn text(self) -> String {
        match self {
            Self::Barrier(b) => b.text(),
            Self::Copy(c) => c.text(),
            Self::Clear(c) => c.text(),
            Self::Draw(planes) => format!("{planes:?}"),
        }
    }
}

/// One `Barrier` call: what it waits for and what it flushes, all its entries together, as the
/// driver takes them.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub(crate) struct Barrier(u32);

const COMMON: u32 = D3D12_BARRIER_ACCESS_COMMON.0 as u32;
const NO_ACCESS: u32 = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;
const COPY_READ: u32 = D3D12_BARRIER_ACCESS_COPY_SOURCE.0 as u32;
const COPY_WRITE: u32 = (D3D12_BARRIER_ACCESS_COPY_DEST.0 | D3D12_BARRIER_ACCESS_RESOLVE_DEST.0) as u32;
const SHADER_READ: u32 = D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32;
const SHADER_WRITE: u32 = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
const FETCHED: u32 = (D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 | D3D12_BARRIER_ACCESS_INDEX_BUFFER.0) as u32;
const TARGETS: u32 = (D3D12_BARRIER_ACCESS_RENDER_TARGET.0 | D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE.0) as u32;
/// What goes past the card's L2.
const PAST_L2: u32 =
    FETCHED | COPY_READ | D3D12_BARRIER_ACCESS_COPY_DEST.0 as u32 | D3D12_BARRIER_ACCESS_STREAM_OUTPUT.0 as u32;
const WRITES: u32 = TARGETS
    | SHADER_WRITE
    | COPY_WRITE
    | (D3D12_BARRIER_ACCESS_STREAM_OUTPUT.0 | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0) as u32;
const SYNC_COPY: u32 = D3D12_BARRIER_SYNC_COPY.0 as u32;
/// The stages a wait for which need not stop the card's front.
const LATE: u32 = (D3D12_BARRIER_SYNC_PIXEL_SHADING.0
    | D3D12_BARRIER_SYNC_DEPTH_STENCIL.0
    | D3D12_BARRIER_SYNC_RENDER_TARGET.0) as u32;

/// The accesses of a side by kind, in the order of [`Barrier::BEFORE`]'s and `AFTER`'s bits.
const SIDES: [(&str, u32); 6] = [
    ("targets", TARGETS),
    ("shader writes", SHADER_WRITE),
    ("copy writes", COPY_WRITE),
    ("arguments or indices", FETCHED),
    ("copy reads", COPY_READ | D3D12_BARRIER_ACCESS_RESOLVE_SOURCE.0 as u32),
    ("reads", !(TARGETS | SHADER_WRITE | COPY_WRITE | FETCHED | COPY_READ | D3D12_BARRIER_ACCESS_RESOLVE_SOURCE.0 as u32 | NO_ACCESS)),
];

/// The accesses a side names, all of them for COMMON.
fn named(access: u32) -> u32 {
    match access {
        COMMON => !NO_ACCESS,
        NO_ACCESS => 0,
        named => named,
    }
}

/// What the card's L2 is given to do by a global barrier of these accesses: nothing, written back
/// (what follows goes past it), or written back and emptied (what was before went past it).
fn l2([before, after]: [u32; 2]) -> u32 {
    if before & PAST_L2 != 0 && after & !PAST_L2 != 0 {
        Barrier::L2_EMPTIED
    } else if after & PAST_L2 != 0 && before & !PAST_L2 != 0 {
        Barrier::L2_BACK
    } else {
        0
    }
}

/// `access` without the copy's read where a shader's read stands beside it: every read of a title
/// texture is given one (`crate::barriers`' `side`).
fn without_copy(access: u32) -> u32 {
    if access & SHADER_READ != 0 { access & !COPY_READ } else { access }
}

impl Barrier {
    const LAYOUT: u32 = 1;
    /// A depth texture's coarse depth is set up from nothing, or made good again after a layout in
    /// which it was not kept: a pass of the driver's.
    const DEPTH_NEW: u32 = 1 << 1;
    const DEPTH_MENDED: u32 = 1 << 2;
    const TARGETS_FLUSHED: u32 = 1 << 3;
    const L2_BACK: u32 = 1 << 4;
    const L2_EMPTIED: u32 = 1 << 5;
    /// The L2 is emptied for entries alone that only read before.
    const AFTER_READS: u32 = 1 << 6;
    /// The L2 has work for entries alone whose copy read stands beside a shader's.
    const L2_FOR_COPY: u32 = 1 << 7;
    const FRONT: u32 = 1 << 8;
    /// The card's front waits for a copy alone that stands beside a texture's read.
    const FRONT_FOR_COPY: u32 = 1 << 9;
    const LATE: u32 = 1 << 10;
    /// An access pair D3D12 refuses in a global barrier, recorded as any to any.
    const MADE_ANY: u32 = 1 << 11;
    const LEGACY: u32 = 1 << 12;
    const ANY_BEFORE: u32 = 1 << 13;
    const ANY_AFTER: u32 = 1 << 14;
    /// The first bit of [`SIDES`] before and after.
    const BEFORE: u32 = 16;
    const AFTER: u32 = 24;

    /// A call of `globals` and `textures`, `depth` telling which of these are depth textures.
    /// `made_any`: an entry of it had a pair that is no global barrier's. `legacy`: the title's
    /// call is a `ResourceBarrier`.
    pub(crate) fn of(
        globals: &[Global],
        textures: &[Texture],
        depth: impl Fn(usize) -> bool,
        made_any: bool,
        legacy: bool,
    ) -> Self {
        let mut bits = 0;
        // What the entries have in common, over those it is asked of.
        let (mut after_reads, mut l2_for_copy, mut front_for_copy) = (true, true, true);
        let sides = |access: [u32; 2]| {
            let mut bits = 0;
            for (i, [any, first]) in [[Self::ANY_BEFORE, Self::BEFORE], [Self::ANY_AFTER, Self::AFTER]].into_iter().enumerate() {
                if access[i] == COMMON {
                    bits |= any;
                    continue;
                }
                let shown = without_copy(access[i]);
                for (k, (_, of)) in SIDES.iter().enumerate() {
                    bits |= u32::from(named(shown) & of != 0) << (first + k as u32);
                }
            }
            bits
        };
        let mut waits = |sync: [u32; 2], access: [u32; 2]| {
            if sync[0] == 0 || sync[1] == 0 {
                return 0;
            }
            let front = sync[1] & !LATE;
            if front == 0 {
                return Self::LATE;
            }
            front_for_copy &= front == SYNC_COPY && access[1] != COMMON && access[1] & SHADER_READ != 0 && sync[1] & LATE != 0;
            Self::FRONT
        };
        let targets = |access: [u32; 2]| {
            let [before, after] = access.map(named);
            u32::from(before & TARGETS != 0 && (before | after) & !TARGETS != 0) * Self::TARGETS_FLUSHED
        };
        for g in globals {
            bits |= sides(g.access) | waits(g.sync, g.access) | targets(g.access);
            let work = l2(g.access.map(named));
            bits |= work;
            if work != 0 {
                l2_for_copy &= !g.access.contains(&COMMON) && l2(g.access.map(without_copy).map(named)) == 0;
            }
            if work == Self::L2_EMPTIED {
                after_reads &= named(g.access[0]) & WRITES == 0;
            }
        }
        for (i, t) in textures.iter().enumerate() {
            bits |= sides(t.access) | waits(t.sync, t.access) | targets(t.access);
            bits |= u32::from(t.layout[0] != t.layout[1]) * Self::LAYOUT;
            if t.layout[0] != t.layout[1] && depth(i) {
                let [from, to] = t.layout.map(|l| D3D12_BARRIER_LAYOUT(l as i32));
                bits |= match (from, to) {
                    (_, D3D12_BARRIER_LAYOUT_UNDEFINED) => 0,
                    (D3D12_BARRIER_LAYOUT_UNDEFINED, _) => Self::DEPTH_NEW,
                    _ if !keeps_depth(from) && keeps_depth(to) => Self::DEPTH_MENDED,
                    _ => 0,
                };
            }
        }
        // The whole call is emptied for if any entry asks for it, which writes back too.
        if bits & Self::L2_EMPTIED != 0 {
            bits &= !Self::L2_BACK;
            bits |= u32::from(after_reads) * Self::AFTER_READS;
        }
        if bits & (Self::L2_EMPTIED | Self::L2_BACK) != 0 {
            bits |= u32::from(l2_for_copy) * Self::L2_FOR_COPY;
        }
        if bits & Self::FRONT != 0 {
            bits &= !Self::LATE;
            bits |= u32::from(front_for_copy) * Self::FRONT_FOR_COPY;
        }
        Self(bits | u32::from(made_any) * Self::MADE_ANY | u32::from(legacy) * Self::LEGACY)
    }

    /// What kinds of calls are summed by beside their own: a name, and the bit they share.
    const SHARED: [(&'static str, u32); 10] = [
        ("a layout changes", Self::LAYOUT),
        ("coarse depth set up from nothing", Self::DEPTH_NEW),
        ("coarse depth mended", Self::DEPTH_MENDED),
        ("targets flushed", Self::TARGETS_FLUSHED),
        ("L2 written back", Self::L2_BACK),
        ("L2 written back and emptied", Self::L2_EMPTIED),
        ("of these after reads alone", Self::AFTER_READS),
        ("L2 work for a copy's read beside a shader's alone", Self::L2_FOR_COPY),
        ("the card's front waits for a copy beside a texture's read alone", Self::FRONT_FOR_COPY),
        ("a pair of accesses made any to any", Self::MADE_ANY),
    ];

    fn text(self) -> String {
        let has = |bit: u32| self.0 & bit != 0;
        let side = |any: u32, first: u32| {
            if has(any) {
                return "anything".to_owned();
            }
            let on: Vec<_> = (0..SIDES.len()).filter(|&i| has(1 << (first + i as u32))).map(|i| SIDES[i].0).collect();
            if on.is_empty() { "nothing".to_owned() } else { on.join(" and ") }
        };
        let mut text = format!("{} > {}", side(Self::ANY_BEFORE, Self::BEFORE), side(Self::ANY_AFTER, Self::AFTER));
        for (bit, what) in [
            (Self::LAYOUT, "layout"),
            (Self::DEPTH_NEW, "coarse depth new"),
            (Self::DEPTH_MENDED, "coarse depth mended"),
            (Self::TARGETS_FLUSHED, "targets flushed"),
            (Self::L2_BACK, "L2 back"),
            (Self::L2_EMPTIED, "L2 emptied"),
            (Self::AFTER_READS, "after reads alone"),
            (Self::L2_FOR_COPY, "L2 for a copy's read alone"),
            (Self::FRONT, "front waits"),
            (Self::FRONT_FOR_COPY, "for a copy alone"),
            (Self::LATE, "pixels wait"),
            (Self::MADE_ANY, "made any"),
            (Self::LEGACY, "legacy"),
        ] {
            if has(bit) {
                text.push_str(", ");
                text.push_str(what);
            }
        }
        text
    }
}

/// Whether the driver keeps a depth texture's coarse depth in `layout`: not in one that lets
/// shaders or copies write it.
fn keeps_depth(layout: D3D12_BARRIER_LAYOUT) -> bool {
    !matches!(
        layout,
        D3D12_BARRIER_LAYOUT_UNDEFINED
            | D3D12_BARRIER_LAYOUT_COMMON
            | D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS
            | D3D12_BARRIER_LAYOUT_COPY_DEST
            | D3D12_BARRIER_LAYOUT_RESOLVE_DEST
            | D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON
            | D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_UNORDERED_ACCESS
            | D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COPY_DEST
    )
}

/// The ends of a copy of a texture's part.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Way {
    FromBuffer,
    BetweenTextures,
    ToBuffer,
}

/// A copy of a texture's part: its ends, the texture's format and how large the part is.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Copied {
    way: Way,
    format: i32,
    /// 4 to this power texels hold the part.
    size: u32,
}

impl Copied {
    pub(crate) fn of(way: Way, format: DXGI_FORMAT, texels: u64) -> Self {
        // In steps of 64x64, 256x256, 1024x1024 and above.
        let size = [6, 8, 10].into_iter().find(|&s| texels <= 1 << (2 * s)).unwrap_or(32);
        Self { way, format: format.0, size }
    }

    fn text(self) -> String {
        let way = match self.way {
            Way::FromBuffer => "from a buffer",
            Way::BetweenTextures => "between textures",
            Way::ToBuffer => "to a buffer",
        };
        let size = match self.size {
            s @ ..=10 => format!("up to {0}x{0}", 1 << s),
            _ => "above 1024x1024".into(),
        };
        format!("{way}, {size} {}", format_name(self.format))
    }
}

/// What is cleared, whole or in part, and whether it was bound as a target meanwhile.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Cleared {
    /// 1 depth, 2 stencil; 0 a colour target.
    pub(crate) planes: u8,
    pub(crate) format: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) layers: u32,
    pub(crate) bound: bool,
    pub(crate) part: bool,
}

impl Cleared {
    fn text(self) -> String {
        let planes = ["", " depth", " stencil", " depth and stencil"][usize::from(self.planes & 3)];
        let layers = if self.layers > 1 { format!("x{}", self.layers) } else { String::new() };
        format!(
            "{}{planes} {}x{}{layers}, {}{}",
            format_name(self.format),
            self.width,
            self.height,
            if self.bound { "bound" } else { "not bound" },
            if self.part { ", a part" } else { "" }
        )
    }
}

/// What is done first with a target the title cleared, in the rest of its list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Next {
    /// One triangle with the whole target in view, which blends nothing and can fail no test. What
    /// its program leaves out is not seen here.
    Over,
    /// The same, but it blends, can fail a test or leaves channels as they are.
    Onto,
    Draws,
    Written,
    Read,
    Cleared,
    Nothing,
}

impl Next {
    const NAMES: [&'static str; 7] = [
        "drawn over whole",
        "drawn onto whole",
        "other draws",
        "written by shaders or copies",
        "read",
        "cleared again",
        "nothing more in its list",
    ];

    /// For a target taken to `layout` with nothing drawn since it was cleared (none: still a target).
    pub(crate) fn taken(layout: u32) -> Option<Self> {
        match D3D12_BARRIER_LAYOUT(layout as i32) {
            D3D12_BARRIER_LAYOUT_RENDER_TARGET | D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE => None,
            D3D12_BARRIER_LAYOUT_UNDEFINED => Some(Self::Nothing),
            layout if keeps_depth(layout) => Some(Self::Read),
            _ => Some(Self::Written),
        }
    }
}

/// The targets cleared in a list with nothing done to them since.
#[derive(Default)]
pub(crate) struct Waiting {
    any: AtomicBool,
    /// Each by the title's texture and the host's.
    cleared: Mutex<Vec<(usize, usize, Cleared)>>,
}

/// How often each cleared target was next used in each way since the last report.
static NEXT: Mutex<Option<HashMap<Cleared, [u64; 7]>>> = Mutex::new(None);

impl Waiting {
    pub(crate) fn any(&self) -> bool {
        self.any.load(Ordering::Relaxed)
    }

    /// `next` of every target cleared and not used yet, by the title's texture and the host's: none
    /// leaves it waiting.
    pub(crate) fn used(&self, next: impl Fn(usize, usize, &Cleared) -> Option<Next>) {
        if !self.any() {
            return;
        }
        let mut waiting = self.cleared.lock().unwrap_or_else(|e| e.into_inner());
        waiting.retain(|(title, host, cleared)| {
            let Some(next) = next(*title, *host, cleared) else {
                return true;
            };
            let mut all = NEXT.lock().unwrap_or_else(|e| e.into_inner());
            all.get_or_insert_default().entry(*cleared).or_default()[next as usize] += 1;
            false
        });
        self.any.store(!waiting.is_empty(), Ordering::Relaxed);
    }

    pub(crate) fn cleared(&self, title: usize, host: usize, cleared: Cleared) {
        // (Other planes or another level are no second clear.)
        let same = |c: &Cleared| Cleared { bound: c.bound, part: c.part, ..cleared } == *c;
        self.used(|t, _, c| (t == title && same(c)).then_some(Next::Cleared));
        self.cleared.lock().unwrap_or_else(|e| e.into_inner()).push((title, host, cleared));
        self.any.store(true, Ordering::Relaxed);
    }

    /// At the list's end.
    pub(crate) fn over(&self) {
        self.used(|_, _, _| Some(Next::Nothing));
    }
}

/// Which planes of a depth texture a pipeline's draws use, as the card's depth unit is set up for
/// them: a test that can fail or a write.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Planes {
    Neither,
    Depth,
    Stencil,
    Both,
    /// Both, and depth is written.
    BothWritten,
}

impl Planes {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Neither, "neither depth nor stencil"),
        (Self::Depth, "depth"),
        (Self::Stencil, "stencil"),
        (Self::Both, "both, depth not written"),
        (Self::BothWritten, "both, depth written"),
    ];
}

/// What a pipeline does with its targets, for [`Planes`] and [`Next`].
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Outputs {
    planes: u8,
    /// Bit i: a pixel replaces every channel of target i.
    pub(crate) replaces: u8,
}

impl Outputs {
    const DEPTH_FAILS: u8 = 1;
    const DEPTH_WRITTEN: u8 = 2;
    const STENCIL_FAILS: u8 = 4;
    const STENCIL_WRITTEN: u8 = 8;

    pub(crate) fn of(
        d: &D3D12_DEPTH_STENCIL_DESC,
        bounds: bool,
        format: DXGI_FORMAT,
        cull: D3D12_CULL_MODE,
        blend: &D3D12_BLEND_DESC,
    ) -> Self {
        let mut planes = 0;
        let has_stencil = matches!(format, DXGI_FORMAT_D24_UNORM_S8_UINT | DXGI_FORMAT_D32_FLOAT_S8X24_UINT);
        let (func, always) = (d.DepthFunc, D3D12_COMPARISON_FUNC_ALWAYS);
        if format != DXGI_FORMAT_UNKNOWN {
            let tested = d.DepthEnable.as_bool() && func != D3D12_COMPARISON_FUNC_NEVER;
            planes |= u8::from(tested && func != always || bounds) * Self::DEPTH_FAILS;
            // (An equal depth is the one that is there.)
            let written = tested && d.DepthWriteMask == D3D12_DEPTH_WRITE_MASK_ALL && func != D3D12_COMPARISON_FUNC_EQUAL;
            planes |= u8::from(written) * Self::DEPTH_WRITTEN;
        }
        if has_stencil && d.StencilEnable.as_bool() {
            for (face, culled) in [(&d.FrontFace, D3D12_CULL_MODE_FRONT), (&d.BackFace, D3D12_CULL_MODE_BACK)] {
                if cull == culled {
                    continue;
                }
                let fails = face.StencilFunc != always;
                planes |= u8::from(fails) * Self::STENCIL_FAILS;
                let keep = D3D12_STENCIL_OP_KEEP;
                let writes = fails && face.StencilFailOp != keep
                    || planes & Self::DEPTH_FAILS != 0 && face.StencilDepthFailOp != keep
                    || face.StencilFunc != D3D12_COMPARISON_FUNC_NEVER && face.StencilPassOp != keep;
                planes |= u8::from(writes && d.StencilWriteMask != 0) * Self::STENCIL_WRITTEN;
            }
        }
        let mut replaces = 0;
        for i in 0..8 {
            let rt = &blend.RenderTarget[if blend.IndependentBlendEnable.as_bool() { i } else { 0 }];
            let whole = !rt.BlendEnable.as_bool()
                && !rt.LogicOpEnable.as_bool()
                && !blend.AlphaToCoverageEnable.as_bool()
                && i32::from(rt.RenderTargetWriteMask) == D3D12_COLOR_WRITE_ENABLE_ALL.0;
            replaces |= u8::from(whole) << i;
        }
        Self { planes, replaces }
    }

    /// Its draws' planes with a depth view of these flags.
    pub(crate) fn planes(self, view: D3D12_DSV_FLAGS) -> Planes {
        let mut used = self.planes;
        if view.contains(D3D12_DSV_FLAG_READ_ONLY_DEPTH) {
            used &= !Self::DEPTH_WRITTEN;
        }
        if view.contains(D3D12_DSV_FLAG_READ_ONLY_STENCIL) {
            used &= !Self::STENCIL_WRITTEN;
        }
        let depth = used & (Self::DEPTH_FAILS | Self::DEPTH_WRITTEN) != 0;
        let stencil = used & (Self::STENCIL_FAILS | Self::STENCIL_WRITTEN) != 0;
        match (depth, stencil) {
            (false, false) => Planes::Neither,
            (true, false) => Planes::Depth,
            (false, true) => Planes::Stencil,
            _ if used & Self::DEPTH_WRITTEN != 0 => Planes::BothWritten,
            _ => Planes::Both,
        }
    }

    pub(crate) fn can_fail(self) -> bool {
        self.planes & (Self::DEPTH_FAILS | Self::STENCIL_FAILS) != 0
    }
}

/// A format by its name without `DXGI_FORMAT_`, for those a frame's textures have; else its number.
pub(crate) fn format_name(format: i32) -> String {
    let name = match DXGI_FORMAT(format) {
        DXGI_FORMAT_R32G32B32A32_FLOAT => "RGBA32F",
        DXGI_FORMAT_R16G16B16A16_FLOAT => "RGBA16F",
        DXGI_FORMAT_R16G16B16A16_UNORM => "RGBA16",
        DXGI_FORMAT_R32G32_FLOAT => "RG32F",
        DXGI_FORMAT_R32G32_UINT => "RG32UI",
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => "D32S8",
        DXGI_FORMAT_R10G10B10A2_UNORM => "RGB10A2",
        DXGI_FORMAT_R11G11B10_FLOAT => "RG11B10F",
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_TYPELESS => "RGBA8",
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => "RGBA8 sRGB",
        DXGI_FORMAT_R16G16_FLOAT => "RG16F",
        DXGI_FORMAT_R16G16_UNORM => "RG16",
        DXGI_FORMAT_R32_TYPELESS => "R32",
        DXGI_FORMAT_D32_FLOAT => "D32",
        DXGI_FORMAT_R32_FLOAT => "R32F",
        DXGI_FORMAT_R32_UINT => "R32UI",
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => "D24S8",
        DXGI_FORMAT_R8G8_UNORM => "RG8",
        DXGI_FORMAT_R16_FLOAT => "R16F",
        DXGI_FORMAT_D16_UNORM => "D16",
        DXGI_FORMAT_R16_UNORM => "R16",
        DXGI_FORMAT_R8_UNORM => "R8",
        DXGI_FORMAT_R8_UINT => "R8UI",
        DXGI_FORMAT_BC1_UNORM | DXGI_FORMAT_BC1_UNORM_SRGB => "BC1",
        DXGI_FORMAT_BC3_UNORM | DXGI_FORMAT_BC3_UNORM_SRGB => "BC3",
        DXGI_FORMAT_BC4_UNORM => "BC4",
        DXGI_FORMAT_BC5_UNORM => "BC5",
        DXGI_FORMAT_BC7_UNORM | DXGI_FORMAT_BC7_UNORM_SRGB => "BC7",
        _ => return format!("format {format}"),
    };
    name.to_owned()
}

/// What the landed marks of one kind and name hold.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) struct Told {
    pub(super) ticks: u64,
    pub(super) stretches: u64,
    pub(super) longest: u64,
    /// The title's calls in these stretches.
    pub(super) calls: u64,
    /// The barriers in the calls, the texels copied.
    pub(super) parts: u64,
}

impl Told {
    pub(super) fn join(&mut self, o: Self) {
        self.ticks += o.ticks;
        self.stretches += o.stretches;
        self.longest = self.longest.max(o.longest);
        self.calls += o.calls;
        self.parts += o.parts;
    }
}

pub(super) type Tolds = HashMap<(Kind, String), Told>;

/// A queue's kinds as they are reported: `ms` of a number of its ticks, `frames` what all is over,
/// `most` rows of a line.
pub(super) fn lines(all: &Tolds, ms: impl Fn(u64) -> f64, frames: f64, most: usize) -> Vec<String> {
    let per = |n: u64| n as f64 / frames;
    let time = |t: u64| ms(t) / frames;
    // Rows of one text, heaviest first, and all of them together.
    let rows = |text: &dyn Fn(&Kind, &str) -> Option<String>| {
        let mut by: HashMap<String, Told> = HashMap::new();
        let mut sum = Told::default();
        for ((kind, name), told) in all {
            if let Some(text) = text(kind, name) {
                by.entry(text).or_default().join(*told);
                sum.join(*told);
            }
        }
        let mut by: Vec<_> = by.into_iter().collect();
        by.sort_by(|a, b| b.1.ticks.cmp(&a.1.ticks).then_with(|| a.0.cmp(&b.0)));
        (by, sum)
    };
    let text = |rows: &[(String, Told)], row: &dyn Fn(&str, &Told) -> String| {
        let all: Vec<_> = rows.iter().take(most).map(|(name, told)| row(name, told)).collect();
        all.join("; ")
    };
    let mut lines = Vec::new();

    let (by, sum) = rows(&|kind, name| match kind {
        Kind::Barrier(b) => Some(format!("{}{}", if name == super::TITLE_SYNCS { "pipeline sync, " } else { "" }, b.text())),
        _ => None,
    });
    if sum.calls > 0 {
        let shared: Vec<String> = Barrier::SHARED
            .iter()
            .filter_map(|&(name, bit)| {
                let (_, sum) = rows(&|kind, _| matches!(kind, Kind::Barrier(b) if b.0 & bit != 0).then(String::new));
                (sum.calls > 0).then(|| format!("{name} {:.3} ({:.1})", time(sum.ticks), per(sum.calls)))
            })
            .collect();
        lines.push(format!(
            "the title's barriers by kind, {:.3} ms in {:.1} calls of {:.1} barriers, as ms (calls, barriers, stretches, \
             the longest in ms): {}; by what calls share, as ms (calls): {}",
            time(sum.ticks),
            per(sum.calls),
            per(sum.parts),
            text(&by, &|name, t| format!(
                "{name} {:.3} ({:.1}, {:.1}, {:.1}, {:.3})",
                time(t.ticks), per(t.calls), per(t.parts), per(t.stretches), ms(t.longest)
            )),
            shared.join("; ")
        ));
    }

    let (by, sum) = rows(&|kind, _| match kind {
        Kind::Copy(c) => Some(c.text()),
        _ => None,
    });
    if sum.calls > 0 {
        let texels = |t: &Told| per(t.parts) / 1e6;
        lines.push(format!(
            "the title's copies of texture parts, {:.3} ms in {:.1} copies of {:.3} million texels, as ms (copies, million \
             texels, the longest stretch in ms): {}",
            time(sum.ticks),
            per(sum.calls),
            texels(&sum),
            text(&by, &|name, t| format!("{name} {:.3} ({:.1}, {:.3}, {:.3})", time(t.ticks), per(t.calls), texels(t), ms(t.longest)))
        ));
    }

    let next = |cleared: &Cleared| {
        let all = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        let counts = all.as_ref().and_then(|all| all.get(cleared)).copied().unwrap_or_default();
        let on: Vec<_> = (0..counts.len())
            .filter(|&i| counts[i] > 0)
            .map(|i| format!("{} {:.1}", Next::NAMES[i], per(counts[i])))
            .collect();
        on.join(", ")
    };
    let (by, sum) = rows(&|kind, _| match kind {
        Kind::Clear(c) => Some(format!("{} [then {}]", c.text(), next(c))),
        _ => None,
    });
    if sum.calls > 0 {
        lines.push(format!(
            "the title's clears by target, {:.3} ms in {:.1} clears, as target [what is done with it first, times] ms (clears, \
             the longest stretch in ms): {}",
            time(sum.ticks),
            per(sum.calls),
            text(&by, &|name, t| format!("{name} {:.3} ({:.1}, {:.3})", time(t.ticks), per(t.calls), ms(t.longest)))
        ));
    }

    let (_, sum) = rows(&|kind, _| matches!(kind, Kind::Draw(_)).then(String::new));
    if sum.calls > 0 {
        let uses: Vec<String> = Planes::ALL
            .iter()
            .map(|&(planes, name)| {
                let (_, sum) = rows(&|kind, _| (*kind == Kind::Draw(planes)).then(String::new));
                format!("{name} {:.3} ({:.1})", time(sum.ticks), per(sum.calls))
            })
            .collect();
        let (by, _) = rows(&|kind, name| match kind {
            Kind::Draw(Planes::Both) => Some(name.to_owned()),
            Kind::Draw(Planes::BothWritten) => Some(format!("{name}, depth written")),
            _ => None,
        });
        lines.push(format!(
            "the draws by the depth planes they use, as ms (draw calls): {}; those of both by program: {}",
            uses.join("; "),
            text(&by, &|name, t| format!("{name} {:.3} ({:.1})", time(t.ticks), per(t.calls)))
        ));
    }
    lines
}

/// How a target cleared as `cleared` was next used so far.
#[cfg(test)]
pub(crate) fn taken_so_far(cleared: &Cleared) -> Vec<Next> {
    use Next::*;
    let all = NEXT.lock().unwrap();
    let counts = all.as_ref().and_then(|all| all.get(cleared)).copied().unwrap_or_default();
    [Over, Onto, Draws, Written, Read, Cleared, Nothing]
        .into_iter()
        .flat_map(|next| std::iter::repeat_n(next, counts[next as usize] as usize))
        .collect()
}

/// The next uses of cleared targets counted so far are over ([`lines`] said them).
pub(crate) fn said() {
    NEXT.lock().unwrap_or_else(|e| e.into_inner()).take();
}
