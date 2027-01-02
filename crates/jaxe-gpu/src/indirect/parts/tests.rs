use super::*;

const NOTHING: Ahead = Ahead { wait: false, state: false, look: false, copy: false };
const WAIT: Ahead = Ahead { wait: true, ..NOTHING };

#[test]
fn the_words_say_which_calls_and_what_is_put_ahead_of_them() {
    for value in ["", " ", "draw", "windows,mesh"] {
        assert_eq!(Asked::of(value), Ok(None), "{value:?} puts nothing ahead of a call");
    }
    assert_eq!(Asked::of("draw,barrier"), Err("barrier"));
    let all = Asked::of("wait").unwrap().unwrap();
    assert_eq!((all.kinds, all.ahead), ([true, true, true, false], WAIT));
    let some = Asked::of("windows + wait, state").unwrap().unwrap();
    assert_eq!((some.kinds, some.ahead), ([false, false, false, true], Ahead { state: true, ..WAIT }));
    assert!(asked().is_none(), "off in a run that does not ask");
}

#[test]
fn a_call_is_taken_by_its_kind_and_windows_by_their_two_programs() {
    let takes = |words: &str, kind, program: &str| Asked::of(words).unwrap().unwrap().takes(kind, program);
    const WINDOW: &str = "5661fc67ffeefd94";
    assert_eq!(takes("wait", 0, WINDOW), Some(Kind::Draw));
    assert_eq!(takes("wait draw windows", 1, WINDOW), Some(Kind::Windows), "counted by itself where named");
    assert_eq!(takes("wait windows", 0, WINDOW), Some(Kind::Windows));
    for (kind, program) in [(0, "a09dcf112c9345a7"), (2, WINDOW), (MESH, WINDOW)] {
        assert_eq!(takes("wait windows", kind, program), None, "{kind} {program}");
    }
    assert_eq!([0, 1, 2, MESH, 9].map(|kind| takes("dispatch copy", kind, "")), [None, None, Some(Kind::Dispatch), None, None]);
    assert_eq!(takes("mesh copy", MESH, ""), Some(Kind::Mesh));
}

#[test]
fn the_last_line_has_each_kind() {
    assert_eq!(
        line([[1, 2, 3, 4], [5, 6, 7, 8], [0; 4], [9, 0, 0, 0]]),
        "indirect parts, by the end of the run: calls: dispatch 1, draw 2, mesh 3, windows 4; waits of ours ahead of them: \
         dispatch 5, draw 6, mesh 7, windows 8; state set anew: dispatch 0, draw 0, mesh 0, windows 0; looks: dispatch 9, \
         draw 0, mesh 0, windows 0"
    );
}

/// `wait` is one barrier on the list and nothing else.
#[test]
fn a_wait_is_one_barrier_from_compute_to_the_arguments() {
    use crate::barriers::{ACCESS_INDIRECT_ARGUMENT, ACCESS_UNORDERED_ACCESS, Global, SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT};
    if crate::host::test_card::apart_with(&[("JAXE_INDIRECT_PARTS", "draw,wait")]) {
        return;
    }
    // (A list that stands in ends the process at any call it does not know: a dispatch with arguments, a pipeline set.)
    let list = crate::host::stand_in::install().new_list().unwrap();
    let record = crate::heaps::stand_in::buffer();
    let globals = || crate::host::stand_in::globals(windows::core::Interface::as_raw(&list.list) as usize);
    let put = ahead(&list, (&record, 0), (0, 16, 1), None, "").unwrap();
    assert!(put.copy.is_none() && !put.state, "the title's own record, and nothing to set again");
    assert_eq!(
        globals(),
        [Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
        }]
    );
    assert!(ahead(&list, (&record, 0), (2, 12, 1), None, "").is_none(), "a dispatch was not asked for");
    assert_eq!(globals().len(), 1);
}

/// `cargo test -p jaxe-gpu --lib indirect::parts -- --ignored --test-threads=1`, on any device.
mod on_a_device {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
    use windows::Win32::Graphics::Direct3D::{D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, ID3DBlob};
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::{PCSTR, s};

    use super::*;
    use crate::host::host;
    use crate::hostmem::Pool;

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

    fn compiled(text: &str, entry: PCSTR, target: PCSTR) -> ID3DBlob {
        let mut code = None;
        // SAFETY: a text and names that live through the call, and a place of ours.
        unsafe { D3DCompile(text.as_ptr().cast(), text.len(), None, None, None, entry, target, 0, 0, &mut code, None) }.unwrap();
        code.unwrap()
    }

    /// A square for each instance, placed by its number.
    const DRAWS: &str = "
        float4 place(uint v : SV_VertexID, uint i : SV_InstanceID) : SV_Position {
            float2 corner = float2(v == 1u || v == 2u || v == 4u, v == 2u || v == 4u || v == 5u);
            float2 at = float2(i % 16u, (i / 16u) % 16u);
            return float4((at + corner * 0.75f) / 8.0f - 1.0f, 0, 1);
        }
        float4 lit(float4 at : SV_Position) : SV_Target { return float4(at.xy / 64.0f, 0.5f, 1); }";
    const SIDE: u32 = 64;

    /// The picture an indirect draw leaves with `ahead` put ahead of it, and its record afterwards.
    fn drawn(record: &[u32; 4], ahead: Ahead) -> (Vec<u32>, Vec<u32>) {
        let host = host().unwrap();
        // SAFETY: descriptions, objects and an open list that live through the calls and, as the list is waited for, the
        // work they are for.
        unsafe {
            let mut blob = None;
            D3D12SerializeRootSignature(&D3D12_ROOT_SIGNATURE_DESC::default(), D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let root: ID3D12RootSignature = host.device.CreateRootSignature(0, bytes).unwrap();
            let [vs, ps] = [(s!("place"), s!("vs_5_0")), (s!("lit"), s!("ps_5_0"))].map(|(e, t)| compiled(DRAWS, e, t));
            let code = |b: &ID3DBlob| D3D12_SHADER_BYTECODE { pShaderBytecode: b.GetBufferPointer(), BytecodeLength: b.GetBufferSize() };
            let mut d = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                pRootSignature: std::mem::transmute_copy(&root),
                VS: code(&vs),
                PS: code(&ps),
                SampleMask: u32::MAX,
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

            let (source, data) = host.upload_buffer(Pool::Upload, 16).unwrap();
            data.cast::<[u32; 4]>().write(*record);
            let list = host.new_list().unwrap();
            let l = &list.list;
            let rtv = host.rtv(0, Some(&target), None);
            l.ClearRenderTargetView(rtv, &[0.0; 4], None);
            let own = (&source, 0);
            let put = put(&list, ahead, Kind::Draw, own, (0, 16, 1), None, "5661fc67ffeefd94");
            assert_eq!(put.copy.is_some(), ahead.copy, "{ahead:?}");
            assert_eq!(put.state, ahead != NOTHING && ahead != WAIT, "{ahead:?}");
            let (from, at) = super::super::super::checked_or_own(put.copy, own);
            l.OMSetRenderTargets(1, Some(&rtv), false, None);
            l.SetGraphicsRootSignature(&root);
            l.SetPipelineState(&pipeline);
            l.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            let side = SIDE as f32;
            l.RSSetViewports(&[D3D12_VIEWPORT { Width: side, Height: side, MaxDepth: 1.0, ..Default::default() }]);
            l.RSSetScissorRects(&[RECT { left: 0, top: 0, right: SIDE as i32, bottom: SIDE as i32 }]);
            l.ExecuteIndirect(signature.as_ref().unwrap(), 1, &*from, at, None, 0);
            l.ResourceBarrier(&[crate::host::transition(&target, state, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            let back = host.read_back_buffer(Pool::ReadBack, u64::from(SIDE * SIDE * 4)).unwrap();
            let after = host.read_back_buffer(Pool::ReadBack, 16).unwrap();
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
                            Width: SIDE,
                            Height: SIDE,
                            Depth: 1,
                            RowPitch: SIDE * 4,
                        },
                    },
                },
            };
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&target),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            l.CopyBufferRegion(&after, 0, &source, 0, 16);
            list.note_gpu_work();
            list.close();
            host.execute(&[&list]);
            (words_of(&back, (SIDE * SIDE) as usize), words_of(&after, 4))
        }
    }

    #[test]
    #[ignore = "requires a D3D12 device"]
    fn no_part_changes_the_picture_or_the_record() {
        for record in [[6, 37, 0, 0], [6, 256, 0, 0], [6, 0, 3, 9]] {
            let (picture, after) = drawn(&record, NOTHING);
            assert_eq!(after, record);
            assert_eq!(picture.iter().any(|&texel| texel != 0), record[1] != 0);
            for ahead in [
                WAIT,
                Ahead { state: true, ..NOTHING },
                Ahead { state: true, ..WAIT },
                Ahead { look: true, ..NOTHING },
                Ahead { copy: true, ..NOTHING },
            ] {
                let (with, record_after) = drawn(&record, ahead);
                assert!(with == picture, "{ahead:?} {record:?}");
                assert_eq!(record_after, record, "{ahead:?}");
            }
        }
    }
}
