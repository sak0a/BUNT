use super::*;

const DRAW: u32 = 0;

#[test]
fn it_is_on_unless_told_otherwise() {
    for value in [None, Some(""), Some("1"), Some("on")] {
        assert_eq!(asked(value), Chosen::Both, "{value:?}");
    }
    for value in ["0", " 0 ", "off", "OFF"] {
        assert_eq!(asked(Some(value)), Chosen::Nothing, "{value:?}");
    }
    assert_eq!(asked(Some(" Records ")), Chosen::Records);
}

/// In a process of its own, as the last culling and the frames are the whole program's.
#[test]
fn windows_are_drawn_while_their_culling_runs_and_not_once_it_has_stopped() {
    if crate::host::test_card::apart_with(&[("JAXE_WINDOW_GUARD", "")]) {
        return;
    }
    let pass = crate::frame::pass_for_test;
    let counts = || [0, 1].map(|n| BEHIND[n].load(Relaxed));
    // (Nothing is at address 0 to be told of.)
    let out = || without_culling(0);
    pass(50);
    assert!(!out(), "no culling was ever seen: nothing is known of these programs");
    for _ in 0..20 {
        // The draws of a frame are recorded ahead of its culling, or behind.
        pass(1);
        assert!(!out());
        CULLED.ran(&[], crate::frame::current());
        assert!(!out());
    }
    assert_eq!(counts(), [0, 0], "play");
    pass(1);
    assert!(!out());
    pass(1);
    assert!(!out(), "two frames behind");
    assert_eq!(counts(), [1, 0]);
    for frames in 1..=12 {
        pass(1);
        assert!(out() && out());
        assert_eq!(counts(), [1, 2 * frames]);
    }
    // A list recorded late takes nothing back.
    CULLED.ran(&[], crate::frame::current());
    CULLED.ran(&[], 3);
    assert!(!out());
    assert_eq!(counts(), [1, 24]);
}

#[test]
fn a_record_is_known_by_what_the_last_cullings_wrote() {
    let culled = Culled::new();
    assert!(!culled.holds(0) && !culled.holds(0x1000));
    culled.ran(&[(0x1000, 40), (0x9000, 80_000), (0x40_0000, 200_000)], 7);
    assert!(culled.holds(0x1000) && culled.holds(0x1027));
    assert!(!culled.holds(0x1028) && !culled.holds(0xfff) && !culled.holds(0x9000), "no list of windows is a record");
    assert_eq!([&culled.lists, &culled.frame].map(|v| v.load(Relaxed)), [280_000, 7]);
    // Seen with a part of its views, or with none, it keeps what it was known by.
    culled.ran(&[(0x9000, 80_000)], 8);
    culled.ran(&[], 9);
    assert!(culled.holds(0x1000));
    assert_eq!([&culled.lists, &culled.frame].map(|v| v.load(Relaxed)), [280_000, 9]);
    assert_eq!([9, 10, 12, 3].map(|frame| culled.behind(frame)), [0, 1, 3, 0]);
    assert_eq!(Culled::new().behind(1_000), 0);
    // The same again takes no place from another.
    (0..100).for_each(|_| culled.ran(&[(0x1000, 40)], 10));
    culled.ran(&[(0x2000, 40)], 11);
    assert!(culled.holds(0x1000) && culled.holds(0x2000));
    (0..8).for_each(|n| culled.ran(&[(0x10_0000 + n * 64, 40)], 12));
    assert!(!culled.holds(0x1000) && culled.holds(0x10_0000));
}

#[test]
fn a_draw_left_out_is_said_with_all_its_numbers() {
    let mut words = [0; TOLD];
    words[1] = 90_000;
    assert_eq!(refused(&words), None);
    words[..11].copy_from_slice(&[3, 90_000, 0xffee_fd94, 0x5661_fc67, 6, u32::MAX, 1, 2, 0, MOST, DRAW + 1]);
    assert_eq!(
        refused(&words).unwrap(),
        "distant windows: left out a draw of 6 vertices, 4294967295 instances, from vertex 1 and instance 2 on, of \
         program 5661fc67ffeefd94: more than 4194304 vertices, 3 so far"
    );
    (words[7], words[8], words[10]) = (-4_i32 as u32, 9, INDEXED + 1);
    assert!(refused(&words).unwrap().ends_with(": more than 4194304 vertices, 3 so far"));
    (words[9], words[10]) = (32_768, INDEXED + 1 + (EACH << 8));
    assert!(refused(&words).unwrap().ends_with(": not 6 or 30 indices for each of at most 32768 windows and nothing else, 3 so far"));
    let line = refused(&words).unwrap();
    assert!(line.contains("6 indices, 4294967295 instances, from index 1 and instance 9 on, -4 added to each"), "{line}");
}

/// The lists hold four bytes for a window at least. One that was seen in part sets no limit a true draw
/// could pass.
#[test]
fn no_more_windows_are_drawn_than_the_lists_can_hold() {
    assert_eq!(Culled::new().most(), 139_810, "no list was seen");
    // The two runs by night and by day, whose largest draws had 9,884 and 5,361 windows; a list seen in part; a long one.
    for (bytes, most) in [(381_972, 95_493), (116_564, 32_768), (5_000, 32_768), (9_000_000, 139_810)] {
        let culled = Culled::new();
        culled.ran(&[(0x9000, bytes), (0x1000, 40)], 7);
        assert_eq!(culled.most(), most, "{bytes}");
    }
}

/// The limits in the shader come with the call, and it compiles.
#[test]
fn the_shader_compiles() {
    let (mut code, mut errors) = (None, None);
    // SAFETY: a text and names that live through the call, and places of ours.
    let made = unsafe {
        windows::Win32::Graphics::Direct3D::Fxc::D3DCompile(
            SHADER.as_ptr().cast(),
            SHADER.len(),
            None,
            None,
            None,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    // (Some of Wine's compilers take no such text, the clamp's as little.)
    if made.as_ref().is_err_and(|e| e.code() == windows::Win32::Foundation::E_NOTIMPL) {
        return;
    }
    let errors = || {
        let errors: windows::Win32::Graphics::Direct3D::ID3DBlob = errors?;
        // SAFETY: the text's own bytes.
        let text = unsafe { std::slice::from_raw_parts(errors.GetBufferPointer().cast::<u8>(), errors.GetBufferSize()) };
        Some(String::from_utf8_lossy(text).into_owned())
    };
    assert!(made.is_ok() && code.is_some(), "{:?}", errors());
}

/// `cargo test -p jaxe-gpu --lib window_guard -- --ignored --test-threads=1`, on any device.
mod on_a_device {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::{PCSTR, s};

    use super::*;
    use crate::barriers::{Wait, wait};
    use crate::hostmem::Pool;

    const ALL: u32 = u32::MAX;

    fn upload(words: &[u32]) -> ID3D12Resource {
        let (buffer, data) = host().unwrap().upload_buffer(Pool::Upload, 4 * words.len() as u64).unwrap();
        // SAFETY: a mapping of that many bytes, that nothing else has.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), data.cast(), words.len()) };
        buffer
    }

    fn words_of(buffer: &ID3D12Resource, words: usize) -> Vec<u32> {
        let mut data = std::ptr::null_mut();
        // SAFETY: a mapping of that many bytes, which the card has written.
        unsafe {
            buffer.Map(0, None, Some(&mut data)).unwrap();
            let out = std::slice::from_raw_parts(data.cast::<u32>(), words).to_vec();
            buffer.Unmap(0, None);
            out
        }
    }

    /// The copy the draw reads of `record`, the only one of its call.
    fn copy_of(kind: u32, record: &[u32], limits: (u32, u32, u32)) -> Vec<u32> {
        copies_of(kind, 1, record, limits)
    }

    /// The copies the `max` draws of a call read of `record`, which has as many.
    fn copies_of(kind: u32, max: u32, record: &[u32], limits: (u32, u32, u32)) -> Vec<u32> {
        let host = host().unwrap();
        let back = host.read_back_buffer(Pool::ReadBack, 64).unwrap();
        let list = host.new_list().unwrap();
        let source = upload(&[&[7, 7], record].concat());
        let size = 4 * record.len() as u64;
        let (from, at) = looked_at(&list, (&source, 8), (kind, size as u32 / max, max), limits, "81749e9de9a48b7b").unwrap();
        wait(&list, Wait::CopyBefore);
        // SAFETY: an open list and live buffers.
        unsafe { list.list.CopyBufferRegion(&back, 0, &from, at, size) };
        list.note_gpu_work();
        list.close();
        host.execute(&[&list]);
        words_of(&back, record.len())
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_record_is_copied_as_it_is_or_as_a_draw_of_nothing() {
        const M: u32 = MOST;
        let (most, no_limit) = ((0, M, ALL), (0, OF_ANY, ALL));
        // True ones, among them those with no window, at the limit, and with numbers of the title's where they begin.
        for (kind, record, limits) in [
            (DRAW, vec![6, 0, 0, 0], most),
            (DRAW, vec![0, ALL, 0, 0], most),
            (DRAW, vec![6, 120_000, 0, 0], most),
            (DRAW, vec![1, M, 0, 0], most),
            (DRAW, vec![M, 1, ALL, ALL], most),
            (DRAW, vec![M, 16, 1, 2], no_limit),
            (INDEXED, vec![36, 9_000, 4, -3_i32 as u32, 77], (0, M, 40)),
            (INDEXED, vec![36, 0, ALL, 1, 1], (0, M, 40)),
            (INDEXED, vec![6, 2, 0, 0, 0], (0, M, 6)),
        ] {
            assert_eq!(copy_of(kind, &record, limits), record, "{record:?}");
        }
        for (kind, record, limits) in [
            (DRAW, vec![6, M, 5, 9], most),
            (DRAW, vec![ALL, 1, 0, 0], most),
            (DRAW, vec![1, ALL, 0, 0], most),
            (DRAW, vec![0x1_0000, 0x1_0000, 1, 1], most),
            (DRAW, vec![M + 1, 1, 0, 0], most),
            (DRAW, vec![M, 17, 1, 2], no_limit),
            (INDEXED, vec![36, 9_000, 5, 0, 0], (0, M, 40)),
            (INDEXED, vec![6, 1, ALL, 0, 0], (0, M, 40)),
            (INDEXED, vec![41, 1, 0, 0, 0], (0, M, 40)),
            (INDEXED, vec![36, M, 0, 0, 8], (0, M, 40)),
        ] {
            let mut nothing = record.clone();
            nothing[..2].fill(0);
            assert_eq!(copy_of(kind, &record, limits), nothing, "{record:?}");
        }
        // Each of a call by itself.
        let three = [[6, 9, 1, 2], [6, ALL, 3, 4], [6, 8, 5, 6]].concat();
        let mut wanted = three.clone();
        wanted[4..6].fill(0);
        assert_eq!(copies_of(DRAW, 3, &three, most), wanted);
        let words = guard().unwrap().read();
        assert_eq!((words[0], words[1]), (11, OF_ANY), "left out, and the largest that ran");
        let line = refused(&words).unwrap();
        assert!(line.contains("6 vertices, 4194304 instances, from vertex 5 and instance 9 on, of program 81749e9de9a48b7b"), "{line}");
    }

    /// As the title's own programs have them: 6 or 30 indices, some windows, and nothing else.
    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_record_of_windows_has_one_form_and_any_other_draws_nothing() {
        const WINDOWS: u32 = 40_000;
        let limits = (EACH, WINDOWS, 3_000);
        let look = |record: [u32; 5]| copy_of(INDEXED, &record, limits);
        // (The other tests of a device count too.)
        let counts = || guard().map_or([0; 4], |g| [0, 13, 14, 15].map(|at| g.read()[at]));
        let before = counts();
        // Those of a run, one with every window there can be, and one that draws nothing as it is.
        let none_of_any = [7, 0, 9, 9, 9];
        for each in [6, 30] {
            for windows in [0, 1, 9_884, WINDOWS] {
                let record = [each, windows, 0, 0, 0];
                assert_eq!(look(record), record, "{record:?}");
            }
        }
        assert_eq!(look(none_of_any), none_of_any);
        // What an RX 9070 XT was given at its loads, then each number for itself, with sizes the look at the size let
        // through.
        let indices = [[50_908, 34, 1_030_590_824, 0, 0], [3_213_411_987, 1_020_984_593, 7, 8, 9], [2_900, 1_400, 0, 0, 0], [31, 5, 0, 0, 0], [7, 5, 0, 0, 0]];
        let begins = [[30, 5, 1, 0, 0], [6, 5, 0, -4_i32 as u32, 0], [30, 5, 0, 0, 7]];
        let windows = [[30, WINDOWS + 1, 0, 0, 0], [6, ALL, 0, 0, 0]];
        for record in indices.iter().chain(&begins).chain(&windows) {
            assert_eq!(look(*record), [0, 0, record[2], record[3], record[4]], "{record:?}");
        }
        // With a buffer that ends before a window does.
        assert_eq!(copy_of(INDEXED, &[30, 5, 0, 0, 0], (EACH, WINDOWS, 29)), [0; 5]);
        let now = counts();
        assert_eq!([0, 1, 2, 3].map(|i| now[i] - before[i]), [11, 5, 3, 2], "left out, and those with a reason of their own");
    }

    fn compiled(text: &str, entry: PCSTR, target: PCSTR) -> windows::Win32::Graphics::Direct3D::ID3DBlob {
        let mut code = None;
        // SAFETY: a text and names that live through the call, and a place of ours.
        unsafe { D3DCompile(text.as_ptr().cast(), text.len(), None, None, None, entry, target, 0, 0, &mut code, None) }.unwrap();
        code.unwrap()
    }

    /// Windows as the title draws them: a square for each instance, placed by its number.
    const DRAWS: &str = "
        float4 place(uint v : SV_VertexID, uint i : SV_InstanceID) : SV_Position {
            float2 corner = float2(v == 1u || v == 2u || v == 4u, v == 2u || v == 4u || v == 5u);
            float2 at = float2(i % 16u, (i / 16u) % 16u);
            return float4((at + corner * 0.75f) / 8.0f - 1.0f, 0, 1);
        }
        float4 lit(float4 at : SV_Position) : SV_Target { return float4(at.xy / 64.0f, 0.5f, 1); }";
    const SIDE: u32 = 64;

    /// The picture the indirect draw of `record` leaves, drawn through the look at it or without.
    fn picture(record: &[u32; 4], looked: bool) -> Vec<u32> {
        let host = host().unwrap();
        // SAFETY: descriptions, objects and an open list that live through the calls and, as the list is waited for, the
        // work they are for.
        unsafe {
            let desc = D3D12_ROOT_SIGNATURE_DESC::default();
            let mut blob = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes).unwrap();
            let [vs, ps] = [(s!("place"), s!("vs_5_0")), (s!("lit"), s!("ps_5_0"))].map(|(e, t)| compiled(DRAWS, e, t));
            let code = |b: &windows::Win32::Graphics::Direct3D::ID3DBlob| D3D12_SHADER_BYTECODE {
                pShaderBytecode: b.GetBufferPointer(),
                BytecodeLength: b.GetBufferSize(),
            };
            let mut d = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: ALL,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            d.RTVFormats[0] = DXGI_FORMAT_R8G8B8A8_UNORM;
            d.BlendState.RenderTarget[0].RenderTargetWriteMask = 15;
            let pipeline: ID3D12PipelineState = host.device.CreateGraphicsPipelineState(&d).unwrap();
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(SIDE),
                Height: SIDE,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                ..Default::default()
            };
            let mut target: Option<ID3D12Resource> = None;
            let state = D3D12_RESOURCE_STATE_RENDER_TARGET;
            host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut target).unwrap();
            let target = target.unwrap();
            let mut signature: Option<ID3D12CommandSignature> = None;
            let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, ..Default::default() };
            let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 16, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
            host.device.CreateCommandSignature(&desc, None, &mut signature).unwrap();

            let source = upload(record);
            let list = host.new_list().unwrap();
            let l = &list.list;
            let rtv = host.rtv(0, Some(&target), None);
            l.ClearRenderTargetView(rtv, &[0.0; 4], None);
            let own = (&source, 0);
            let copy = looked.then(|| looked_at(&list, own, (DRAW, 16, 1), (0, MOST, ALL), "5661fc67ffeefd94").unwrap());
            let (from, at) = crate::indirect::checked_or_own(copy, own);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            l.SetGraphicsRootSignature(&root);
            l.SetPipelineState(&pipeline);
            l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let side = SIDE as f32;
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: side, Height: side, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[RECT { left: 0, top: 0, right: SIDE as i32, bottom: SIDE as i32 }]);
            l.ExecuteIndirect(signature.as_ref().unwrap(), 1, &*from, at, None, 0);
            l.ResourceBarrier(&[crate::host::transition(&target, state, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let row = SIDE * 4;
            let back = host.read_back_buffer(Pool::ReadBack, u64::from(row * SIDE)).unwrap();
            let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                Offset: 0,
                Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                    Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                    Width: SIDE,
                    Height: SIDE,
                    Depth: 1,
                    RowPitch: row,
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&target),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            list.note_gpu_work();
            list.close();
            host.execute(&[&list]);
            words_of(&back, (SIDE * SIDE) as usize)
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn a_true_record_draws_the_same_picture_and_a_foreign_one_draws_nothing() {
        let nothing = vec![0u32; (SIDE * SIDE) as usize];
        for windows in [0, 1, 37, 256] {
            let record = [6, windows, 0, 0];
            let own = picture(&record, false);
            assert_eq!(own != nothing, windows != 0, "{windows} windows are to be seen");
            assert!(picture(&record, true) == own, "{windows} windows");
        }
        // A few more than fit: without the look they are drawn.
        let foreign = [6, MOST / 6 + 1, 0, 0];
        assert!(picture(&foreign, false) != nothing);
        assert!(picture(&foreign, true) == nothing);
        for foreign in [[6, ALL, 3, 9], [0x3f80_0000, 0x4120_0000, 0, 0], [ALL; 4]] {
            assert!(picture(&foreign, true) == nothing, "{foreign:?}");
        }
    }
}
