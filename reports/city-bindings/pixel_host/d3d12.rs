use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    Win32::Graphics::{Direct3D12::*, Dxgi::Common::*},
    core::{IUnknown, Interface},
};

pub fn range() -> D3D12_DESCRIPTOR_RANGE {
    D3D12_DESCRIPTOR_RANGE {
        RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
        NumDescriptors: 1,
        BaseShaderRegister: 1,
        RegisterSpace: 8,
        OffsetInDescriptorsFromTableStart: 0,
    }
}
/// # Safety
/// Return the exact heap of this lease and an exclusively allocated slot
/// outside the set reachable by the title, all prior commands and every
/// other descriptor allocator. Never infer a spare slot from heap size.
pub unsafe trait NativeLease: Lease {
    fn reservation(&self) -> (&ID3D12DescriptorHeap, u32);
}
pub struct Direct {
    pub device: ID3D12Device,
    pub queue: ID3D12CommandQueue,
    pub list: ID3D12GraphicsCommandList,
    pub pso: ID3D12PipelineState,
    pub root: u32,
    pub parameters: u32,
}
struct Hold {
    job: Direct,
    _upload: ID3D12Resource,
    gpu: D3D12_GPU_DESCRIPTOR_HANDLE,
    command: ID3D12CommandList,
    fence: ID3D12Fence,
}

impl Direct {
    unsafe fn prepare(
        self,
        heap: ID3D12DescriptorHeap,
        reserved_slot: u32,
        data: &[[u32; 2]],
        validated: impl FnOnce() -> bool,
    ) -> Option<Hold> {
        unsafe {
            let d = &self.device;
            let h = heap.GetDesc();
            let q = self.queue.GetDesc();
            if self.list.GetType() != D3D12_COMMAND_LIST_TYPE_DIRECT
                || q.Type != D3D12_COMMAND_LIST_TYPE_DIRECT
                || q.NodeMask > 1
                || d.GetNodeCount() != 1
                || h.NodeMask > 1
                || h.Type != D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV
                || h.Flags != D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE
                || reserved_slot >= h.NumDescriptors
                || self.root >= self.parameters
                || self.parameters > 64
                || data.len() != COUNT
            {
                return None;
            }
            d.GetDeviceRemovedReason().ok()?;
            let identity = d.cast::<IUnknown>().ok()?;
            for child in [
                self.queue.cast::<ID3D12DeviceChild>().ok()?,
                heap.cast().ok()?,
                self.pso.cast().ok()?,
                self.list.cast().ok()?,
            ] {
                let mut device = None::<ID3D12Device>;
                child.GetDevice(&mut device).ok()?;
                if device?.cast::<IUnknown>().ok()? != identity {
                    return None;
                }
            }
            let step = d.GetDescriptorHandleIncrementSize(h.Type);
            let mut cpu = heap.GetCPUDescriptorHandleForHeapStart();
            let mut gpu = heap.GetGPUDescriptorHandleForHeapStart();
            (cpu.ptr, gpu.ptr) =
                descriptor(cpu.ptr, gpu.ptr, step, h.NumDescriptors, reserved_slot)?;
            let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
                Format: DXGI_FORMAT_R32G32_UINT,
                ..Default::default()
            };
            d.CheckFeatureSupport(
                D3D12_FEATURE_FORMAT_SUPPORT,
                (&mut support as *mut D3D12_FEATURE_DATA_FORMAT_SUPPORT).cast(),
                size_of_val(&support) as u32,
            )
            .ok()?;
            let need = D3D12_FORMAT_SUPPORT1_BUFFER.0 | D3D12_FORMAT_SUPPORT1_SHADER_LOAD.0;
            if support.Support1.0 & need != need {
                return None;
            }
            let fence: ID3D12Fence = d.CreateFence(0, D3D12_FENCE_FLAG_NONE).ok()?;
            let command = self.list.cast::<ID3D12CommandList>().ok()?;
            let mut resource = None::<ID3D12Resource>;
            d.CreateCommittedResource(
                &D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_UPLOAD,
                    CreationNodeMask: 1,
                    VisibleNodeMask: 1,
                    ..Default::default()
                },
                D3D12_HEAP_FLAG_NONE,
                &D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                    Width: BYTES as u64,
                    Height: 1,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                    ..Default::default()
                },
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut resource,
            )
            .ok()?;
            let upload = resource?;
            let mut p = std::ptr::null_mut();
            upload
                .Map(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }), Some(&mut p))
                .ok()?;
            if p.is_null() {
                upload.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
                return None;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), p.cast(), BYTES);
            upload.Unmap(0, None);
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32G32_UINT,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: 0,
                        NumElements: COUNT as u32,
                        StructureByteStride: 0,
                        Flags: D3D12_BUFFER_SRV_FLAG_NONE,
                    },
                },
            };
            d.CreateShaderResourceView(&upload, Some(&desc), cpu);
            // The API is void. Require a scoped external debug-layer check,
            // never infer success from GetDeviceRemovedReason alone.
            if !validated() {
                return None;
            }
            d.GetDeviceRemovedReason().ok()?;
            Some(Hold {
                job: self,
                _upload: upload,
                gpu,
                command,
                fence,
            })
        }
    }
}

static TAKEN: AtomicBool = AtomicBool::new(false);
pub struct Adapter(Bank<Hold>);

#[must_use]
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    Idle,
    Pending,
    Stop,
}

impl Adapter {
    // A single bank for this process. Drop before retirement deliberately
    // disables future experiments without freeing possibly live memory.
    pub fn take() -> Option<Self> {
        TAKEN
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        Some(Self(Bank::new()))
    }
    pub fn poll(&mut self) -> Progress {
        if self.0.retire(|v| unsafe { v.fence.GetCompletedValue() }) {
            Progress::Idle
        } else if self.0.stopped() {
            Progress::Stop
        } else {
            Progress::Pending
        }
    }
    /// # Safety
    /// The caller has verified the candidate's exact DXIL/PSO/ABI identity,
    /// matching bound root signature with range() at the given pixel table,
    /// and bound shader-visible heap of this lease. The reserved index is
    /// unreachable by guest indexing and any previous commands. The private
    /// open list and its allocator cannot be reused, reset or submitted
    /// externally. Record only direct compatible draws without rebinding
    /// heaps or root state. validated checks actual creation diagnostics.
    /// On Original use a separate unchanged original list and original PSO.
    pub unsafe fn submit(
        &mut self,
        request: Request<'_>,
        owner: Box<dyn NativeLease>,
        job: Direct,
        validated: impl FnOnce() -> bool,
        draw: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> Route {
        let device = job.device.clone();
        let healthy = || unsafe { device.GetDeviceRemovedReason().is_ok() };
        if self.poll() == Progress::Stop
            || self.0.health(Route::Original, healthy()) == Route::Stop
        {
            return Route::Stop;
        }
        let (heap, slot) = owner.reservation();
        let heap = heap.clone();
        let route = self.0.submit(
            request,
            owner,
            |data| unsafe { job.prepare(heap, slot, data, validated) },
            |v| unsafe {
                let j = &v.job;
                j.list.SetPipelineState(&j.pso);
                j.list.SetGraphicsRootDescriptorTable(j.root, v.gpu);
                draw(&j.list);
                if j.list.Close().is_err() {
                    return false;
                }
                j.queue.ExecuteCommandLists(&[Some(v.command.clone())]);
                j.queue.Signal(&v.fence, 1).is_ok()
            },
        );
        // A prior fence may have failed while checking the next request.
        if route == Route::Original && self.poll() == Progress::Stop {
            return Route::Stop;
        }
        self.0.health(route, healthy())
    }
}
