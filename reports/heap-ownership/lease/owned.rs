//! Single-use isolated draw. Every referenced GPU object originates here.
use super::*;
use crate::owner::Scene;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;

const SIDE: u32 = 128;
const COLOR: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const TABLE: u32 = COUNT as u32;

struct Owned {
    scene: Scene,
    epoch: Epoch,
    heap: ID3D12DescriptorHeap,
    _rtv: ID3D12DescriptorHeap,
    _arena: ID3D12Resource,
    _target: ID3D12Resource,
    _allocator: ID3D12CommandAllocator,
    _signature: ID3D12RootSignature,
}

// SAFETY: constructed once inside setup. No COM object from this
// generation except the device ever leaves the private adapter. All CPU
// input is moved and the arena is unmapped before this owner is published.
unsafe impl Lease for Owned {
    fn epoch(&self) -> Epoch {
        self.epoch
    }
    fn emit(&self, out: &mut Writer) -> bool {
        self.scene.emit(self.epoch, out)
    }
}
// SAFETY: the sole approved PS masks every dynamic heap index to 10 bits.
// Slot 1024 is reserved exclusively for the typed table on the same heap.
unsafe impl NativeLease for Owned {
    fn reservation(&self) -> (&ID3D12DescriptorHeap, u32) {
        (&self.heap, TABLE)
    }
}

fn program(bytes: &'static [u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: bytes.as_ptr().cast(),
        BytecodeLength: bytes.len(),
    }
}

unsafe fn pipeline(d: &ID3D12Device, sig: &ID3D12RootSignature) -> Option<ID3D12PipelineState> {
    let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
        VS: program(include_bytes!("owned.vs")),
        PS: program(PINNED),
        SampleMask: u32::MAX,
        PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
        RasterizerState: D3D12_RASTERIZER_DESC {
            FillMode: D3D12_FILL_MODE_SOLID,
            CullMode: D3D12_CULL_MODE_NONE,
            DepthClipEnable: true.into(),
            ..Default::default()
        },
        NumRenderTargets: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    desc.BlendState.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
        SrcBlend: D3D12_BLEND_ONE,
        DestBlend: D3D12_BLEND_ZERO,
        BlendOp: D3D12_BLEND_OP_ADD,
        SrcBlendAlpha: D3D12_BLEND_ONE,
        DestBlendAlpha: D3D12_BLEND_ZERO,
        BlendOpAlpha: D3D12_BLEND_OP_ADD,
        LogicOp: D3D12_LOGIC_OP_NOOP,
        RenderTargetWriteMask: 15,
        ..Default::default()
    };
    desc.DepthStencilState.DepthFunc = D3D12_COMPARISON_FUNC_ALWAYS;
    desc.RTVFormats[0] = COLOR;
    desc.pRootSignature = ManuallyDrop::new(Some(sig.clone()));
    let pso = unsafe { d.CreateGraphicsPipelineState(&desc) }.ok();
    unsafe { ManuallyDrop::drop(&mut desc.pRootSignature) };
    pso
}

unsafe fn resource(
    d: &ID3D12Device,
    desc: D3D12_RESOURCE_DESC,
    upload: bool,
    remaining: &mut usize,
) -> Option<ID3D12Resource> {
    let bytes = unsafe { d.GetResourceAllocationInfo(0, &[desc]) }.SizeInBytes;
    if matches!(bytes, 0 | u64::MAX) || (upload && bytes < desc.Width) {
        return None;
    }
    *remaining = remaining.checked_sub(usize::try_from(bytes).ok()?)?;
    let heap = D3D12_HEAP_PROPERTIES {
        Type: if upload {
            D3D12_HEAP_TYPE_UPLOAD
        } else {
            D3D12_HEAP_TYPE_DEFAULT
        },
        CreationNodeMask: 1,
        VisibleNodeMask: 1,
        ..Default::default()
    };
    let state = if upload {
        D3D12_RESOURCE_STATE_GENERIC_READ
    } else {
        D3D12_RESOURCE_STATE_RENDER_TARGET
    };
    let mut out = None;
    let clear = D3D12_CLEAR_VALUE {
        Format: COLOR,
        Anonymous: D3D12_CLEAR_VALUE_0 { Color: [0.0; 4] },
    };
    let optimized = (!upload).then_some(&clear as *const _);
    unsafe {
        d.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            state,
            optimized,
            &mut out,
        )
    }
    .ok()?;
    out
}

fn diagnostics(q: &ID3D12InfoQueue) -> [u64; 4] {
    unsafe {
        [
            q.GetNumStoredMessages(),
            q.GetNumMessagesAllowedByStorageFilter(),
            q.GetNumMessagesDeniedByStorageFilter(),
            q.GetNumMessagesDiscardedByMessageCountLimit(),
        ]
    }
}

unsafe fn setup(
    d: &ID3D12Device,
    scene: Scene,
    epoch: Epoch,
    budget: &mut usize,
) -> Option<(Owned, Direct)> {
    unsafe {
        if d.GetNodeCount() != 1 {
            return None;
        }
        let mut sm = D3D12_FEATURE_DATA_SHADER_MODEL {
            HighestShaderModel: D3D_SHADER_MODEL_6_6,
        };
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
        d.CheckFeatureSupport(
            D3D12_FEATURE_SHADER_MODEL,
            (&mut sm as *mut D3D12_FEATURE_DATA_SHADER_MODEL).cast(),
            size_of_val(&sm) as u32,
        )
        .ok()?;
        d.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS,
            (&mut options as *mut D3D12_FEATURE_DATA_D3D12_OPTIONS).cast(),
            size_of_val(&options) as u32,
        )
        .ok()?;
        if sm.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0
            || options.ResourceBindingTier.0 < D3D12_RESOURCE_BINDING_TIER_3.0
        {
            return None;
        }
        let signature: ID3D12RootSignature = d
            .CreateRootSignature(0, include_bytes!("owned.root"))
            .ok()?;
        let pso = pipeline(d, &signature)?;
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let queue: ID3D12CommandQueue = d
            .CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: direct,
                ..Default::default()
            })
            .ok()?;
        let allocator: ID3D12CommandAllocator = d.CreateCommandAllocator(direct).ok()?;
        let list: ID3D12GraphicsCommandList =
            d.CreateCommandList(0, direct, &allocator, &pso).ok()?;
        let heap: ID3D12DescriptorHeap = d
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: TABLE + 1,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })
            .ok()?;
        let rtv: ID3D12DescriptorHeap = d
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                NumDescriptors: 1,
                ..Default::default()
            })
            .ok()?;
        let target = resource(
            d,
            D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: SIDE as u64,
                Height: SIDE,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: COLOR,
                Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            },
            false,
            budget,
        )?;
        let rt = rtv.GetCPUDescriptorHandleForHeapStart();
        if rt.ptr == 0 {
            return None;
        }
        d.CreateRenderTargetView(&target, None, rt);
        let arena = resource(
            d,
            D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: scene.bytes() as u64,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                ..Default::default()
            },
            true,
            budget,
        )?;
        let mut p = std::ptr::null_mut();
        arena
            .Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut p))
            .ok()?;
        if p.is_null() || !p.cast::<u32>().is_aligned() {
            arena.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            return None;
        }
        let bytes = scene.bytes();
        scene.populate(std::slice::from_raw_parts_mut(p.cast(), bytes / 4));
        arena.Unmap(0, None);

        let cpu = heap.GetCPUDescriptorHandleForHeapStart();
        let gpu = heap.GetGPUDescriptorHandleForHeapStart();
        let step = d.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        for (i, &(first, n)) in scene.views().iter().enumerate() {
            let (ptr, _) = descriptor(cpu.ptr, gpu.ptr, step, TABLE + 1, i as u32)?;
            let raw = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: u64::from(first),
                        NumElements: n.max(1),
                        StructureByteStride: 0,
                        Flags: D3D12_BUFFER_SRV_FLAG_RAW,
                    },
                },
            };
            let view = (n != 0).then_some(&arena);
            d.CreateShaderResourceView(view, Some(&raw), D3D12_CPU_DESCRIPTOR_HANDLE { ptr });
        }

        let address = arena.GetGPUVirtualAddress();
        if address == 0 {
            return None;
        }
        let shift = address.checked_add((TABLE_COUNT * 4) as u64)?;
        list.SetDescriptorHeaps(&[Some(heap.clone())]);
        list.SetGraphicsRootSignature(&signature);
        let b0 = scene.root();
        list.SetGraphicsRoot32BitConstants(0, 4, b0.as_ptr().cast(), 0);
        list.SetGraphicsRootShaderResourceView(1, address);
        list.SetGraphicsRootShaderResourceView(2, shift);
        // The V2 adapter will set parameter 3, at slot TABLE.
        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        list.RSSetViewports(&[D3D12_VIEWPORT {
            Width: SIDE as f32,
            Height: SIDE as f32,
            MaxDepth: 1.0,
            ..Default::default()
        }]);
        list.RSSetScissorRects(&[windows::Win32::Foundation::RECT {
            right: SIDE as i32,
            bottom: SIDE as i32,
            ..Default::default()
        }]);
        list.OMSetRenderTargets(1, Some(&rt), true, None);
        list.ClearRenderTargetView(rt, &[0.0; 4], None);
        Some((
            Owned {
                scene,
                epoch,
                heap,
                _rtv: rtv,
                _arena: arena,
                _target: target,
                _allocator: allocator,
                _signature: signature,
            },
            Direct {
                device: d.clone(),
                queue,
                list,
                pso,
                root: 3,
                parameters: 4,
            },
        ))
    }
}

/// Sole owner. No API for retrieving, replacing or mutating a live object.
pub struct Trial {
    device: ID3D12Device,
    info: ID3D12InfoQueue,
    adapter: Adapter,
    version: u64,
    observed: Option<[u64; 4]>,
}

impl Trial {
    /// # Safety
    /// Use a dedicated test device with the debug layer enabled. No other
    /// user of its info queue may clear, reconfigure or suppress messages.
    pub unsafe fn take(device: ID3D12Device) -> Option<Self> {
        let info = device.cast::<ID3D12InfoQueue>().ok()?;
        unsafe { device.GetDeviceRemovedReason() }.ok()?;
        Some(Self {
            device,
            info,
            adapter: Adapter::take()?,
            version: 0,
            observed: None,
        })
    }

    fn healthy(&self) -> bool {
        (unsafe { self.device.GetDeviceRemovedReason().is_ok() })
            && self
                .observed
                .is_none_or(|start| start == diagnostics(&self.info))
    }

    pub fn poll(&mut self) -> Progress {
        if !self.healthy() {
            self.adapter.0.lost = true;
            return Progress::Stop;
        }
        // Observe diagnostic changes *after* reading the fence and before
        // releasing any resources. Do not lose an error at completion.
        let retired = self.adapter.0.retire(|v| {
            crate::owner::checked_completion(
                || unsafe { v.fence.GetCompletedValue() },
                || {
                    (unsafe { self.device.GetDeviceRemovedReason().is_ok() })
                        && self.observed == Some(diagnostics(&self.info))
                },
            )
        });
        let status = if retired {
            Progress::Idle
        } else if self.adapter.0.stopped() {
            Progress::Stop
        } else {
            Progress::Pending
        };
        if status == Progress::Idle {
            self.observed = None;
        }
        status
    }

    /// Only CPU data crosses this boundary. Each present raw view supplies
    /// its stride, shift and exact backing words. Missing views are null.
    pub fn submit_raw(
        &mut self,
        slots: Vec<Option<(u32, u32, Box<[u32]>)>>,
        root: [u32; 4],
        budget: usize,
    ) -> Route {
        use crate::owner::{Slot, seal};
        match self.poll() {
            Progress::Stop => return Route::Stop,
            Progress::Pending => return Route::Original,
            Progress::Idle => (),
        }
        let mut moved = Vec::new();
        if slots.len() != COUNT || moved.try_reserve_exact(COUNT).is_err() {
            return Route::Original;
        }
        for slot in slots {
            moved.push(match slot {
                None => Slot::Null,
                Some((stride, shift, words)) => Slot::Raw {
                    stride,
                    shift,
                    words,
                },
            });
        }
        match seal(moved, root) {
            Some(scene) => self.submit(scene, budget),
            None => self.adapter.0.health(Route::Original, self.healthy()),
        }
    }

    pub(crate) fn submit(&mut self, scene: Scene, mut budget: usize) -> Route {
        match self.poll() {
            Progress::Stop => return Route::Stop,
            Progress::Pending => return Route::Original,
            Progress::Idle => (),
        }
        let Some(next) = self.version.checked_add(1) else {
            self.adapter.0.lost = true;
            return Route::Stop;
        };
        self.version = next;
        let epoch = Epoch {
            heap: next,
            version: next,
        };
        if budget < scene.bytes() + 2 * BYTES {
            return Route::Original;
        }
        let before = diagnostics(&self.info);
        let Some((owner, job)) = (unsafe { setup(&self.device, scene, epoch, &mut budget) }) else {
            return self.adapter.0.health(Route::Original, self.healthy());
        };
        if diagnostics(&self.info) != before {
            return self.adapter.0.health(Route::Original, self.healthy());
        }
        let request = Request {
            epoch,
            manifest: ABI,
            ps_bytes: PINNED,
            budget_bytes: budget,
            variant_verified: true,
            exclusive_direct: true,
            indirect: false,
            async_use: false,
        };
        // SAFETY: private construction above binds the root layout serialized
        // by the runner, the single admitted PS, b0 and only our own heap.
        // Creation APIs returning void require a clean diagnostic interval.
        let result = unsafe {
            self.adapter.submit(
                request,
                Box::new(owner),
                job,
                || diagnostics(&self.info) == before,
                |list| list.DrawInstanced(3, 1, 0, 0),
            )
        };
        if result == Route::Submitted {
            self.observed = Some(before);
        }
        self.adapter.0.health(result, self.healthy())
    }
}
