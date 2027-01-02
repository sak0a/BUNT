//! Asks the card how the numbers that the title keeps in a 16-bit depth come back from the depth that stands in for it
//! (`jaxe_shader`, `emit/by_hash/night_windows.rs`). No game and no shaders are needed.
use super::*;

/// Every number of 16 bits has its texel.
const SIDE: u32 = 256;
const PITCH: u32 = 512;
const NUMBERS: u32 = SIDE * SIDE;

/// Reads a number back as the title's far windows do, and to the nearest.
const READS: &str = r#"
Texture2D<float> depth : register(t0);
RWStructuredBuffer<uint> numbers : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    float steps = depth.Load(int3(at.xy, 0)) * 65535.0;
    uint n = 2 * (at.x + 256 * at.y);
    numbers[n] = uint(steps);
    numbers[n + 1] = uint(floor(steps + 0.5));
}
"#;

fn read(device: &ID3D12Device) -> windows::core::Result<(ID3D12RootSignature, ID3D12PipelineState)> {
    use windows::core::s;
    let range = D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
        ..Default::default()
    };
    let params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: &range },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_UAV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR::default() },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let code = compile(READS, s!("main"), s!("cs_5_1"))?;
    // SAFETY: `range` and `code` outlive the calls.
    unsafe {
        let root = root_signature_from_params(device, &params)?;
        let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
            ..Default::default()
        };
        let pipeline = device.CreateComputePipelineState(&desc)?;
        Ok((root, pipeline))
    }
}

fn texture(format: i32, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: SIDE.into(),
        Height: SIDE,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT(format),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    };
    crate::dlssfg::texture(&desc, state).expect("a texture")
}

/// The numbers 0 to 65,535 through the engine's own pass into the depth, and back as two whole numbers each.
fn through_the_depth() -> Vec<[u32; 2]> {
    let host = host().expect("a D3D12 device");
    let (root, pipeline) = read(&host.device).expect("the reader");
    let (upload, data) = host.shared_buffer(Pool::Upload, u64::from(PITCH * SIDE)).expect("an upload buffer");
    let bytes = u64::from(NUMBERS) * 8;
    let numbers = host.uav_buffer(Pool::Copies, bytes).expect("a buffer");
    let (target, source) = (D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE);
    // 53 is R16_TYPELESS, the twin that holds steps, and 44 R24G8_TYPELESS, which stands in for the title's depth.
    let twin = texture(53, D3D12_RESOURCE_FLAG_NONE, target);
    let depth = texture(44, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_STATE_DEPTH_WRITE);
    let list = host.new_list().expect("a list");
    for resource in [&upload, &numbers, &twin, &depth] {
        list.keep(resource);
    }
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut back: Option<ID3D12Resource> = None;
    // SAFETY: an open list, live objects of the sizes named, and the list has run when its outcome is read.
    unsafe {
        data.cast::<[u16; NUMBERS as usize]>().write(std::array::from_fn(|n| n as u16));
        host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, target, None, &mut back).unwrap();
        let back = back.unwrap();
        let of = |resource: &ID3D12Resource, kind, place| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(resource),
            Type: kind,
            Anonymous: place,
        };
        let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
            Offset: 0,
            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                Format: DXGI_FORMAT(53),
                Width: SIDE,
                Height: SIDE,
                Depth: 1,
                RowPitch: PITCH,
            },
        };
        let from = of(
            &upload,
            D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
        );
        let to = of(
            &twin,
            D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        );
        let list4 = &list.list;
        list4.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        list4.ResourceBarrier(&[transition(&twin, target, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)]);
        assert!(record_plane_pass(list4, &depth, &twin), "the pass into the depth");
        let reads = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        list4.ResourceBarrier(&[
            transition(&depth, D3D12_RESOURCE_STATE_DEPTH_WRITE, reads),
            transition(&numbers, target, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ]);
        let views: ID3D12DescriptorHeap = host
            .device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .unwrap();
        // 46 is R24_UNORM_X8_TYPELESS, as the title's view of it is made.
        let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT(46),
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() },
            },
        };
        host.device.CreateShaderResourceView(&depth, Some(&view), views.GetCPUDescriptorHandleForHeapStart());
        list4.SetDescriptorHeaps(&[Some(views.clone())]);
        list4.SetComputeRootSignature(&root);
        list4.SetPipelineState(&pipeline);
        list4.SetComputeRootDescriptorTable(0, views.GetGPUDescriptorHandleForHeapStart());
        list4.SetComputeRootUnorderedAccessView(1, numbers.GetGPUVirtualAddress());
        list4.Dispatch(SIDE / 8, SIDE / 8, 1);
        list4.ResourceBarrier(&[transition(&numbers, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, source)]);
        list4.CopyBufferRegion(&back, 0, &numbers, 0, bytes);
        list.close();
        host.execute(&[&list]);
        host.device.GetDeviceRemovedReason().unwrap();
        let mut mapped = std::ptr::null_mut();
        back.Map(0, None, Some(&mut mapped)).unwrap();
        std::slice::from_raw_parts(mapped.cast::<[u32; 2]>(), NUMBERS as usize).to_vec()
    }
}

/// Says what the card does. Only the rule itself is held to something: to the nearest, every number is right.
#[test]
#[ignore = "asks the card of a D3D12 device"]
fn which_materials_come_back_from_the_cards_depth() {
    let back = through_the_depth();
    let wrong = |way: usize, of: u32| (0..of).filter(|&n| back[n as usize][way] != n).count();
    println!(
        "far windows: of the materials 1 to 31, {} come back as another one as the title reads them; of all 65,536 \
         numbers {}. To the nearest: {}",
        wrong(0, 32),
        wrong(0, NUMBERS),
        wrong(1, NUMBERS),
    );
    println!("materials 1 to 8 come back as {:?}", back[1..9].iter().map(|n| n[0]).collect::<Vec<_>>());
    println!(
        "{}",
        if wrong(0, 32) == 0 {
            "This card needs nothing: JAXE_NIGHT_WINDOWS=1 would change no picture."
        } else {
            "This card has the fault: compare the pictures with JAXE_NIGHT_WINDOWS=1."
        }
    );
    assert_eq!(wrong(1, NUMBERS), 0);
}
