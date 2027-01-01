use super::*;
use crate::barriers::{FULL, WHOLE};

const ALL: u32 = D3D12_BARRIER_SYNC_ALL.0 as u32;
const COMPUTE: u32 = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
const PIXEL: u32 = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
const TARGET: u32 = D3D12_BARRIER_SYNC_RENDER_TARGET.0 as u32;
const INDIRECT: u32 = D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 as u32;
const ARGUMENT: u32 = D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 as u32;
const COLOUR: u32 = D3D12_BARRIER_ACCESS_RENDER_TARGET.0 as u32;
const DEPTH: u32 = D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE.0 as u32;

fn global(sync: [u32; 2], access: [u32; 2]) -> Global {
    Global { sync, access }
}

fn of(globals: &[Global]) -> String {
    Barrier::of(globals, &[], |_| false, false, false).text()
}

#[test]
fn a_global_barrier_is_told_by_its_accesses_and_what_the_l2_does() {
    let shaders = global([COMPUTE; 2], [SHADER_WRITE, SHADER_READ]);
    assert_eq!(of(&[shaders]), "shader writes > reads, front waits");
    let arguments = global([COMPUTE, INDIRECT | COMPUTE], [SHADER_WRITE, ARGUMENT | SHADER_READ]);
    assert_eq!(of(&[arguments]), "shader writes > arguments or indices and reads, L2 back, front waits");
    // Read before, written after: nothing is there to write back, but what was read went past the L2.
    let again = global([INDIRECT, COMPUTE], [ARGUMENT, SHADER_WRITE]);
    assert_eq!(of(&[again]), "arguments or indices > shader writes, L2 emptied, after reads alone, front waits");
    let copied = global([SYNC_COPY, COMPUTE], [D3D12_BARRIER_ACCESS_COPY_DEST.0 as u32, SHADER_READ]);
    assert_eq!(of(&[copied]), "copy writes > reads, L2 emptied, front waits");
    // One entry with writes is enough for the whole call.
    let both = of(&[again, copied]);
    assert!(both.contains("L2 emptied") && !both.contains("after reads alone"), "{both}");
    assert_eq!(of(&[FULL]), "anything > anything, targets flushed, L2 emptied, front waits");
    // Nothing is waited for where a side names no stage.
    assert_eq!(of(&[global([0, COMPUTE], [NO_ACCESS, SHADER_READ])]), "nothing > reads");
}

#[test]
fn a_copys_read_beside_a_shaders_is_told_where_it_alone_makes_work() {
    let read = SHADER_READ | COPY_READ;
    let written = global([COMPUTE, COMPUTE | SYNC_COPY], [SHADER_WRITE, read]);
    assert_eq!(of(&[written]), "shader writes > reads, L2 back, L2 for a copy's read alone, front waits");
    let reads = global([ALL, ALL], [read, read]);
    assert_eq!(of(&[reads]), "reads > reads, L2 emptied, after reads alone, L2 for a copy's read alone, front waits");
    // A copy's read by itself is the title's own; so is an entry beside it that needs the L2 written back.
    let copy = global([COMPUTE, SYNC_COPY], [SHADER_WRITE, COPY_READ]);
    assert_eq!(of(&[copy]), "shader writes > copy reads, L2 back, front waits");
    assert!(!of(&[written, copy]).contains("alone"));
}

fn texture(sync: [u32; 2], access: [u32; 2], layout: [D3D12_BARRIER_LAYOUT; 2]) -> Texture {
    Texture::for_test(sync, access, layout.map(|l| l.0 as u32), WHOLE)
}

fn with(textures: &[Texture], depth: bool) -> String {
    Barrier::of(&[], textures, |_| depth, false, false).text()
}

#[test]
fn a_texture_barrier_is_told_by_its_layouts_and_where_the_card_waits() {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_BARRIER_LAYOUT_COMMON as COMMON, D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE as WRITTEN,
        D3D12_BARRIER_LAYOUT_GENERIC_READ as READ, D3D12_BARRIER_LAYOUT_RENDER_TARGET as TARGETED,
        D3D12_BARRIER_LAYOUT_UNDEFINED as NONE,
    };
    let read = SHADER_READ | COPY_READ;
    // As the title's goes to the card: read by pixels alone, and given a copy's read.
    let pixels = texture([TARGET, PIXEL | SYNC_COPY], [COLOUR, read], [TARGETED, READ]);
    let said = "targets > reads, layout, targets flushed, front waits, for a copy alone";
    assert_eq!(with(&[pixels], false), said);
    // Without that copy the front goes on; with a compute program it waits anyway.
    let alone = texture([TARGET, PIXEL], [COLOUR, SHADER_READ], [TARGETED, READ]);
    assert_eq!(with(&[alone], false), "targets > reads, layout, targets flushed, pixels wait");
    let compute = texture([TARGET, COMPUTE | SYNC_COPY], [COLOUR, read], [TARGETED, READ]);
    assert_eq!(with(&[compute], false), "targets > reads, layout, targets flushed, front waits");
    assert_eq!(with(&[pixels, compute], false), with(&[compute], false));
    assert_eq!(with(&[pixels, alone], false), said);

    let sync = [ALL; 2];
    let first = texture(sync, [NO_ACCESS, DEPTH], [NONE, WRITTEN]);
    let mended = texture(sync, [SHADER_WRITE, DEPTH], [COMMON, WRITTEN]);
    let kept = texture(sync, [DEPTH, SHADER_READ], [WRITTEN, READ]);
    assert!(with(&[first], true).contains("coarse depth new"));
    assert!(with(&[mended], true).contains("coarse depth mended"));
    for (t, depth) in [(first, false), (mended, false), (kept, true)] {
        assert!(!with(&[t], depth).contains("coarse"));
    }
}

#[test]
fn a_calls_origin_and_pairs_made_any_are_told() {
    let t = Barrier::of(&[FULL], &[], |_| false, true, true).text();
    assert!(t.ends_with("front waits, made any, legacy"), "{t}");
}

fn depth(func: D3D12_COMPARISON_FUNC, write: bool) -> D3D12_DEPTH_STENCIL_DESC {
    let face = D3D12_DEPTH_STENCILOP_DESC {
        StencilFailOp: D3D12_STENCIL_OP_KEEP,
        StencilDepthFailOp: D3D12_STENCIL_OP_KEEP,
        StencilPassOp: D3D12_STENCIL_OP_KEEP,
        StencilFunc: D3D12_COMPARISON_FUNC_ALWAYS,
    };
    D3D12_DEPTH_STENCIL_DESC {
        DepthEnable: true.into(),
        DepthWriteMask: if write { D3D12_DEPTH_WRITE_MASK_ALL } else { D3D12_DEPTH_WRITE_MASK_ZERO },
        DepthFunc: func,
        StencilEnable: true.into(),
        StencilReadMask: 0xff,
        StencilWriteMask: 0xff,
        FrontFace: face,
        BackFace: face,
    }
}

fn planes(d: &D3D12_DEPTH_STENCIL_DESC, view: D3D12_DSV_FLAGS) -> Planes {
    let blend = D3D12_BLEND_DESC::default();
    Outputs::of(d, false, DXGI_FORMAT_D32_FLOAT_S8X24_UINT, D3D12_CULL_MODE_NONE, &blend).planes(view)
}

/// Of a pipeline that writes depth and marks the stencil (`marks`), or has neither; its pixels
/// replace every target or blend.
pub(crate) fn output(marks: bool, replaces: bool) -> Outputs {
    let mut d = depth(D3D12_COMPARISON_FUNC_GREATER_EQUAL, true);
    d.FrontFace.StencilPassOp = D3D12_STENCIL_OP_REPLACE;
    let mut blend = D3D12_BLEND_DESC::default();
    blend.RenderTarget[0].RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
    blend.RenderTarget[0].BlendEnable = (!replaces).into();
    let format = if marks { DXGI_FORMAT_D32_FLOAT_S8X24_UINT } else { DXGI_FORMAT_UNKNOWN };
    Outputs::of(&d, false, format, D3D12_CULL_MODE_NONE, &blend)
}

#[test]
fn a_draw_uses_a_plane_it_writes_or_can_fail_by() {
    let (any, greater) = (D3D12_COMPARISON_FUNC_ALWAYS, D3D12_COMPARISON_FUNC_GREATER_EQUAL);
    let none = D3D12_DSV_FLAG_NONE;
    // A stencil that is on, passes always and keeps what is there is not used.
    assert_eq!(planes(&depth(greater, true), none), Planes::Depth);
    assert_eq!(planes(&depth(any, false), none), Planes::Neither);
    let mut marks = depth(greater, true);
    marks.FrontFace.StencilPassOp = D3D12_STENCIL_OP_REPLACE;
    assert_eq!(planes(&marks, none), Planes::BothWritten);
    assert_eq!(planes(&marks, D3D12_DSV_FLAG_READ_ONLY_DEPTH), Planes::Both);
    assert_eq!(planes(&marks, D3D12_DSV_FLAG_READ_ONLY_STENCIL), Planes::Depth);
    marks.StencilWriteMask = 0;
    assert_eq!(planes(&marks, none), Planes::Depth);
    let mut tests = depth(D3D12_COMPARISON_FUNC_EQUAL, true);
    tests.BackFace.StencilFunc = D3D12_COMPARISON_FUNC_EQUAL;
    // (An equal depth is written by nobody.)
    assert_eq!(planes(&tests, none), Planes::Both);
    let blend = D3D12_BLEND_DESC::default();
    let of = |format, cull| Outputs::of(&tests, false, format, cull, &blend).planes(none);
    // The face that tests is culled, or the texture has no stencil, or there is none at all.
    assert_eq!(of(DXGI_FORMAT_D32_FLOAT_S8X24_UINT, D3D12_CULL_MODE_BACK), Planes::Depth);
    assert_eq!(of(DXGI_FORMAT_D32_FLOAT, D3D12_CULL_MODE_NONE), Planes::Depth);
    assert_eq!(of(DXGI_FORMAT_UNKNOWN, D3D12_CULL_MODE_NONE), Planes::Neither);
    tests.DepthEnable = false.into();
    assert_eq!(planes(&tests, none), Planes::Stencil);
}

#[test]
fn a_pixel_replaces_a_target_only_whole_and_unblended() {
    let mut blend = D3D12_BLEND_DESC { IndependentBlendEnable: true.into(), ..Default::default() };
    for rt in &mut blend.RenderTarget {
        rt.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
    }
    blend.RenderTarget[1].BlendEnable = true.into();
    blend.RenderTarget[2].RenderTargetWriteMask = 7;
    let d = depth(D3D12_COMPARISON_FUNC_ALWAYS, false);
    let of = |blend: &D3D12_BLEND_DESC| Outputs::of(&d, false, DXGI_FORMAT_D32_FLOAT, D3D12_CULL_MODE_NONE, blend);
    assert_eq!(of(&blend).replaces, !0b110);
    blend.IndependentBlendEnable = false.into();
    assert_eq!(of(&blend).replaces, !0);
    blend.AlphaToCoverageEnable = true.into();
    assert_eq!(of(&blend).replaces, 0);
}

#[test]
fn copies_are_told_by_their_size() {
    let of = |texels| Copied::of(Way::FromBuffer, DXGI_FORMAT_BC7_UNORM, texels).text();
    assert_eq!(of(64 * 64), "from a buffer, up to 64x64 BC7");
    assert_eq!(of(64 * 64 + 1), "from a buffer, up to 256x256 BC7");
    assert_eq!(of(1024 * 1024), "from a buffer, up to 1024x1024 BC7");
    assert_eq!(of(2560 * 1440), "from a buffer, above 1024x1024 BC7");
}

const SCREEN: Cleared =
    Cleared { planes: 0, format: 26, width: 2560, height: 1440, layers: 1, bound: true, part: false };

#[test]
fn the_report_sums_by_kind_and_by_what_kinds_share() {
    let told = |ticks, calls, parts| Told { ticks, stretches: 1, longest: ticks, calls, parts };
    let barrier = |globals: &[Global]| Kind::Barrier(Barrier::of(globals, &[], |_| false, false, false));
    let title = || super::super::TITLE_BARRIERS.to_owned();
    let again = barrier(&[global([INDIRECT, COMPUTE], [ARGUMENT, SHADER_WRITE])]);
    let shaders = barrier(&[global([COMPUTE; 2], [SHADER_WRITE, SHADER_READ])]);
    let waiting = Waiting::default();
    waiting.cleared(1, 2, SCREEN);
    waiting.used(|title, host, _| ((title, host) == (1, 2)).then_some(Next::Over));
    waiting.cleared(1, 2, SCREEN);
    // A clear of another level is none of this; a second of the same is.
    waiting.cleared(1, 2, Cleared { width: 1280, ..SCREEN });
    waiting.cleared(1, 2, Cleared { bound: false, ..SCREEN });
    waiting.over();
    assert!(!waiting.any());
    let all: Tolds = [
        ((again, title()), told(3000, 10, 12)),
        ((shaders, title()), told(1000, 30, 30)),
        ((barrier(&[FULL]), super::super::TITLE_SYNCS.to_owned()), told(500, 2, 2)),
        ((Kind::Copy(Copied::of(Way::ToBuffer, DXGI_FORMAT_R32_FLOAT, 1)), String::new()), told(200, 2, 2_000_000)),
        ((Kind::Clear(SCREEN), String::new()), told(400, 2, 2)),
        ((Kind::Draw(Planes::Depth), "draws: vertex a".into()), told(9000, 50, 0)),
        ((Kind::Draw(Planes::Both), "draws: vertex a + pixel b".into()), told(600, 4, 0)),
        ((Kind::Draw(Planes::BothWritten), "draws: vertex a + pixel b".into()), told(800, 6, 0)),
    ]
    .into();
    // 1000 ticks a millisecond, two frames.
    let lines = lines(&all, |t| t as f64 / 1000.0, 2.0, 40);
    let [barriers, copies, clears, draws] = &lines[..] else { panic!("{lines:#?}") };
    let has = |line: &str, parts: &[&str]| parts.iter().for_each(|p| assert!(line.contains(p), "{p}\nin {line}"));
    has(barriers, &[
        "2.250 ms in 21.0 calls of 22.0 barriers",
        "): arguments or indices > shader writes, L2 emptied, after reads alone, front waits 1.500 (5.0, 6.0, 0.5, 3.000); shader",
        "; pipeline sync, anything > anything",
        "L2 written back and emptied 1.750 (6.0); of these after reads alone 1.500 (5.0)",
        "targets flushed 0.250 (1.0)",
    ]);
    assert!(!barriers.contains("a layout changes"), "nothing shares it: {barriers}");
    has(copies, &["0.100 ms in 1.0 copies of 1.000 million texels", "to a buffer, up to 64x64 R32F 0.100 (1.0, 1.000, 0.200)"]);
    has(clears, &["RG11B10F 2560x1440, bound [then drawn over whole 0.5, cleared again 0.5] 0.200 (1.0, 0.400)"]);
    has(draws, &[
        "neither depth nor stencil 0.000 (0.0); depth 4.500 (25.0); stencil 0.000 (0.0); both, depth not written 0.300 (2.0); both, depth written 0.400 (3.0)",
        "by program: draws: vertex a + pixel b, depth written 0.400 (3.0); draws: vertex a + pixel b 0.300 (2.0)",
    ]);
    said();
    let after = super::lines(&all, |t| t as f64 / 1000.0, 2.0, 40);
    assert!(after[2].contains("bound [then ]"), "{}", after[2]);
    assert!(super::lines(&Tolds::new(), |t| t as f64, 1.0, 40).is_empty());
    assert!(!super::lines(&all, |t| t as f64, 1.0, 1)[0].contains("; shader writes > reads"), "one row alone");
}
