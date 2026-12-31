//! What stands between the card's work, in microseconds of its own clock: a barrier as the title states it and as the
//! layer passes it on, a dispatch in parts and whole, the end of a list and of a submission. A lap gives these only
//! as sums over the frame, with whatever else fell into them.
//!
//! By itself on a PC with a card, with the game closed. It takes some seconds and changes nothing:
//! `cargo test --locked -p jaxe-gpu --lib indirect::prices::what_stands_between_the_cards_work -- --exact --ignored --nocapture`
//!
//! That a barrier with every use on both sides costs a Radeon RX 9000 five times one that names them was measured by
//! Macko's port (`barriers_cost.rs`, GPL-3.0-or-later). The ways here are ours and the title's.

use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{Interface, Result};

use super::{Clamp, IN_PARTS, PART, PART_BYTES, SPLIT, make_for, make_from, record_clamp_at};
use crate::barriers::{
    ACCESS_COPY_SOURCE, ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, FULL, Global,
    LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS, SYNC_ALL, SYNC_ALL_SHADING, SYNC_COMPUTE_SHADING, SYNC_COPY,
    SYNC_EXECUTE_INDIRECT, SYNC_NONE,
};

/// Times the thing is done in a list, and lists or calls in a row.
const TIMES: u32 = 200;
const ROW: usize = 48;
const ROUNDS: usize = 9;

/// Some work of 64 threads a group. It writes u0, the fourth root parameter, as the clamp does.
const WORK: &str = "
RWStructuredBuffer<uint> o : register(u0);
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    uint v = id.x;
    [loop] for (uint n = 0; n < 64; n++) v = v * 1664525u + 1013904223u;
    o[id.x & 4095u] = v;
}
";

fn made(device: &ID3D12Device, heap: D3D12_HEAP_TYPE, bytes: u64, flags: D3D12_RESOURCE_FLAGS) -> Result<ID3D12Resource> {
    let state = match heap {
        D3D12_HEAP_TYPE_UPLOAD => D3D12_RESOURCE_STATE_GENERIC_READ,
        D3D12_HEAP_TYPE_READBACK => D3D12_RESOURCE_STATE_COPY_DEST,
        _ => D3D12_RESOURCE_STATE_COMMON,
    };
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
    let heap = D3D12_HEAP_PROPERTIES { Type: heap, ..Default::default() };
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out)? };
    out.ok_or_else(windows::core::Error::empty)
}

/// A picture of 2560x1440 that shaders write, in that layout.
fn picture(device: &ID3D12Device) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 2560,
        Height: 1440,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let layout = D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS;
    let device: ID3D12Device10 = device.cast()?;
    let mut out: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource3(&heap, D3D12_HEAP_FLAG_NONE, &desc, layout, None, None, None, &mut out)? };
    out.ok_or_else(windows::core::Error::empty)
}

type List = ID3D12GraphicsCommandList7;
/// Sync, access and layout of one side of a texture's barrier.
type Side = (u32, u32, u32);

struct Bench {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// The queue's last work, and what it stands at until all it is to run was sent.
    done: ID3D12Fence,
    gate: ID3D12Fence,
    value: std::cell::Cell<u64>,
    stamps: ID3D12QueryHeap,
    back: ID3D12Resource,
    work: Clamp,
    out: ID3D12Resource,
    picture: ID3D12Resource,
}

struct Recorded {
    list: List,
    _allocator: ID3D12CommandAllocator,
}

impl Bench {
    fn new(device: &ID3D12Device) -> Result<Self> {
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        let heap = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 };
        let mut stamps: Option<ID3D12QueryHeap> = None;
        // SAFETY: plain creations.
        unsafe {
            device.CreateQueryHeap(&heap, &mut stamps)?;
            Ok(Self {
                device: device.clone(),
                queue: device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: direct, ..Default::default() })?,
                done: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                gate: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                value: Default::default(),
                stamps: stamps.ok_or_else(windows::core::Error::empty)?,
                back: made(device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE)?,
                work: make_from(device, WORK)?,
                out: made(device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)?,
                picture: picture(device)?,
            })
        }
    }

    /// Sets what [`WORK`] needs. `list` is open.
    fn bind(&self, list: &List) {
        // SAFETY: live objects of the bench's.
        unsafe {
            list.SetComputeRootSignature(&self.work.root);
            list.SetPipelineState(&self.work.pso);
            list.SetComputeRootUnorderedAccessView(3, self.out.GetGPUVirtualAddress());
        }
    }

    /// A closed list of what `f` records. The times taken at its begin and end, if it is the first or the last.
    fn record(&self, first: bool, last: bool, f: impl FnOnce(&List)) -> Result<Recorded> {
        let direct = D3D12_COMMAND_LIST_TYPE_DIRECT;
        // SAFETY: a new list, recorded and closed here.
        unsafe {
            let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(direct)?;
            let list: List = self.device.CreateCommandList(0, direct, &allocator, None)?;
            self.bind(&list);
            if first {
                list.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            }
            f(&list);
            if last {
                list.EndQuery(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                list.ResolveQueryData(&self.stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.back, 0);
            }
            list.Close()?;
            Ok(Recorded { list, _allocator: allocator })
        }
    }

    /// The least time of `lists` in the calls `send` makes, all of which the card has before it begins.
    fn least(&self, lists: &[Recorded], send: impl Fn(&[Option<ID3D12CommandList>], &dyn Fn(bool)) -> Result<()>) -> Result<f64> {
        let lists: Vec<Option<ID3D12CommandList>> = lists.iter().map(|l| l.list.cast().ok()).collect();
        let mut least = f64::MAX;
        for _ in 0..ROUNDS {
            // SAFETY: closed lists that the card is done with, and fences and buffers of the bench's.
            unsafe {
                let open = self.value.get() + 1;
                self.queue.Wait(&self.gate, open)?;
                let next = |met: bool| {
                    self.value.set(self.value.get() + 1);
                    self.queue.Signal(&self.done, self.value.get()).unwrap();
                    if met {
                        self.queue.Wait(&self.done, self.value.get()).unwrap();
                    }
                };
                send(&lists, &next)?;
                next(false);
                self.gate.Signal(self.value.get())?;
                let event = CreateEventW(None, false, false, None)?;
                self.done.SetEventOnCompletion(self.value.get(), event)?;
                let ran = WaitForSingleObject(event, 20_000);
                CloseHandle(event)?;
                assert_eq!(ran, WAIT_OBJECT_0, "the card has not run it in 20 s");
                self.device.GetDeviceRemovedReason()?;
                let mut at = std::ptr::null_mut();
                self.back.Map(0, None, Some(&mut at))?;
                let [from, to] = at.cast::<[u64; 2]>().read_volatile();
                self.back.Unmap(0, Some(&D3D12_RANGE::default()));
                assert!(to > from, "no times: {from} to {to}");
                least = least.min((to - from) as f64 * 1e6 / self.queue.GetTimestampFrequency()? as f64);
            }
        }
        Ok(least)
    }

    /// The least time of one list of what `f` records.
    fn one(&self, f: impl FnOnce(&List)) -> Result<f64> {
        self.least(&[self.record(true, true, f)?], |lists, _| {
            // SAFETY: as there.
            unsafe { self.queue.ExecuteCommandLists(lists) };
            Ok(())
        })
    }

    fn global(&self, list: &List, g: Global) {
        let barrier = D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(g.sync[0] as i32),
            SyncAfter: D3D12_BARRIER_SYNC(g.sync[1] as i32),
            AccessBefore: D3D12_BARRIER_ACCESS(g.access[0] as i32),
            AccessAfter: D3D12_BARRIER_ACCESS(g.access[1] as i32),
        };
        let group = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &barrier },
        };
        // SAFETY: an open list, and the barrier outlives the call.
        unsafe { list.Barrier(&[group]) };
    }

    fn moved(&self, list: &List, from: Side, to: Side) {
        let barrier = D3D12_TEXTURE_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(from.0 as i32),
            SyncAfter: D3D12_BARRIER_SYNC(to.0 as i32),
            AccessBefore: D3D12_BARRIER_ACCESS(from.1 as i32),
            AccessAfter: D3D12_BARRIER_ACCESS(to.1 as i32),
            LayoutBefore: D3D12_BARRIER_LAYOUT(from.2 as i32),
            LayoutAfter: D3D12_BARRIER_LAYOUT(to.2 as i32),
            // SAFETY: lent for the call.
            pResource: unsafe { std::mem::transmute_copy(&self.picture) },
            Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
            Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
        };
        let group = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: 1,
            Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: &barrier },
        };
        // SAFETY: an open list, and the barrier outlives the call.
        unsafe { list.Barrier(&[group]) };
    }

    /// Each way of a barrier ahead of [`TIMES`] dispatches, over that of none.
    fn barriers(&self) -> Result<()> {
        const NOTHING: u32 = 0x8000_0000;
        const CS: u32 = SYNC_COMPUTE_SHADING;
        const UAV: u32 = ACCESS_UNORDERED_ACCESS;
        const SRV: u32 = ACCESS_SHADER_RESOURCE;
        const ORDER: Global = Global { sync: [CS; 2], access: [UAV, SRV] };
        const SHADERS: Global = Global { sync: [SYNC_ALL_SHADING; 2], access: [UAV, SRV] };
        const INDIRECT: Global =
            Global { sync: [CS, CS | SYNC_EXECUTE_INDIRECT], access: [UAV, SRV | ACCESS_INDIRECT_ARGUMENT] };
        const WRITTEN: Side = (CS, UAV, LAYOUT_UNORDERED_ACCESS);
        const READ: Side = (CS, SRV, 1);
        const COPIED: Side = (CS | SYNC_COPY, SRV | ACCESS_COPY_SOURCE, 1);
        const GONE: Side = (SYNC_NONE, NOTHING, LAYOUT_UNDEFINED);
        const GONE_ALL: Side = (SYNC_ALL, NOTHING, LAYOUT_UNDEFINED);
        // (There and back in turns, so each stands for the mean of the two.)
        let turns = |there: [Side; 2], back: [Side; 2]| {
            move |list: &List, n: u32| {
                let [from, to] = if n % 2 == 0 { there } else { back };
                self.moved(list, from, to);
            }
        };
        let ways: [(&str, &dyn Fn(&List, u32)); 11] = [
            ("nothing", &|_, _| {}),
            ("compute's writes for compute", &|l, _| self.global(l, ORDER)),
            ("all shaders' writes for all shaders", &|l, _| self.global(l, SHADERS)),
            ("compute's writes for an indirect call", &|l, _| self.global(l, INDIRECT)),
            ("everything for everything", &|l, _| self.global(l, FULL)),
            ("a texture written, then read, as named", &turns([WRITTEN, READ], [READ, WRITTEN])),
            ("  with our copy beside the read", &turns([WRITTEN, COPIED], [COPIED, WRITTEN])),
            ("a texture let go, then taken, as the title says (NONE)", &turns([WRITTEN, GONE], [GONE, WRITTEN])),
            ("  as we pass it on (ALL for each NONE)", &turns([WRITTEN, GONE_ALL], [GONE_ALL, WRITTEN])),
            ("  ALL where it is taken alone", &turns([WRITTEN, GONE], [GONE_ALL, WRITTEN])),
            ("nothing, once more", &|_, _| {}),
        ];
        for groups in [1, 256] {
            println!("a barrier ahead of each of {TIMES} dispatches of {groups} groups, us each:");
            let mut bare = None;
            for (name, way) in &ways {
                let us = self.one(|list| {
                    for n in 0..TIMES {
                        way(list, n);
                        // SAFETY: an open list with everything set.
                        unsafe { list.Dispatch(groups, 1, 1) };
                    }
                })? / f64::from(TIMES);
                let bare = *bare.get_or_insert(us);
                println!("  {us:7.2} ({:+6.2})  {name}", us - bare);
            }
        }
        Ok(())
    }

    /// One indirect dispatch as the title made it, and in parts as `draw.rs` runs those of [`super::OVER`].
    fn parts(&self) -> Result<()> {
        let clamp = make_for(&self.device)?;
        let shaders = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let title = made(&self.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, D3D12_RESOURCE_FLAG_NONE)?;
        let ours = made(&self.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, shaders)?;
        let budget = made(&self.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, shaders)?;
        let upload = made(&self.device, D3D12_HEAP_TYPE_UPLOAD, 1 << 16, D3D12_RESOURCE_FLAG_NONE)?;
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let desc = D3D12_COMMAND_SIGNATURE_DESC {
            ByteStride: PART_BYTES as u32,
            NumArgumentDescs: 1,
            pArgumentDescs: &argument,
            NodeMask: 0,
        };
        let mut signature: Option<ID3D12CommandSignature> = None;
        // SAFETY: a plain creation, and the buffer's own first bytes. An upload buffer may stay mapped.
        let record = unsafe {
            self.device.CreateCommandSignature(&desc, None, &mut signature)?;
            let mut at = std::ptr::null_mut();
            upload.Map(0, None, Some(&mut at))?;
            at.cast::<[u32; 3]>()
        };
        let order = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
        // (`Wait::ClampAfter`.)
        let fetch = Global {
            sync: [SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT],
            access: [ACCESS_UNORDERED_ACCESS, ACCESS_INDIRECT_ARGUMENT],
        };
        for groups in [256u32, 14_400] {
            // SAFETY: the card reads it in the lists below only.
            unsafe { record.write_volatile([groups, 1, 1]) };
            let mut us = [0.0; 2];
            for (split, us) in [false, true].into_iter().zip(&mut us) {
                let copy = self.record(false, false, |list| {
                    // (And the budget's zeros, or the clamp has the last records run empty.)
                    // SAFETY: an open list and live buffers.
                    unsafe {
                        list.CopyBufferRegion(&title, 0, &upload, 0, PART_BYTES);
                        list.CopyBufferRegion(&budget, 0, &upload, 4096, 256);
                    }
                    self.global(list, FULL);
                })?;
                let run = self.record(true, true, |list| {
                    for n in 0..TIMES {
                        self.global(list, order);
                        // SAFETY: an open list, live buffers, a place of its own for each clamp's records.
                        unsafe {
                            if !split {
                                list.ExecuteIndirect(signature.as_ref(), 1, &title, 0, None, 0);
                                continue;
                            }
                            let at = u64::from(n) * u64::from(SPLIT) * PART_BYTES;
                            let words = budget.GetGPUVirtualAddress();
                            assert!(record_clamp_at(&clamp, list, (&ours, at), words, (&title, 0), None, (2, 12, 1), IN_PARTS));
                            self.global(list, fetch);
                            self.bind(list);
                            for part in 0..SPLIT {
                                list.SetComputeRoot32BitConstant(0, part * PART, 0);
                                let at = at + u64::from(part) * PART_BYTES;
                                list.ExecuteIndirect(signature.as_ref(), 1, &ours, at, None, 0);
                            }
                        }
                    }
                })?;
                *us = self.least(&[copy, run], |lists, _| {
                    // SAFETY: as there.
                    unsafe { self.queue.ExecuteCommandLists(lists) };
                    Ok(())
                })? / f64::from(TIMES);
            }
            let [whole, parts] = us;
            println!("an indirect dispatch of {groups} groups, us: {whole:.2} whole, {parts:.2} in {SPLIT} parts ({:+.2})", parts - whole);
        }
        Ok(())
    }

    /// The same work in one list, in lists of one call, and in calls.
    fn ends(&self) -> Result<()> {
        let order = Global { sync: [SYNC_COMPUTE_SHADING; 2], access: [ACCESS_UNORDERED_ACCESS; 2] };
        let some = |list: &List| {
            for _ in 0..4 {
                self.global(list, order);
                // SAFETY: an open list with everything set.
                unsafe { list.Dispatch(1024, 1, 1) };
            }
        };
        let whole = self.one(|list| (0..ROW).for_each(|_| some(list)))?;
        let lists: Vec<Recorded> =
            (0..ROW).map(|n| self.record(n == 0, n + 1 == ROW, |list| some(list))).collect::<Result<_>>()?;
        println!("{ROW} pieces of work, {:.1} us each, all with the card before it begins, us more for each end:", whole / ROW as f64);
        // SAFETY: as in `least`.
        let run = |lists: &[Option<ID3D12CommandList>]| unsafe { self.queue.ExecuteCommandLists(lists) };
        let each = |lists: &[Option<ID3D12CommandList>], behind: &dyn Fn()| {
            for list in lists.chunks(1) {
                run(list);
                behind();
            }
            Ok(())
        };
        for (name, us) in [
            ("of a list in one call", self.least(&lists, |lists, _| { run(lists); Ok(()) })?),
            ("of a call", self.least(&lists, |lists, _| each(lists, &|| {}))?),
            ("of a call with a signal, as ours", self.least(&lists, |lists, next| each(lists, &|| next(false)))?),
            ("of a call with a signal and a wait that is met", self.least(&lists, |lists, next| each(lists, &|| next(true)))?),
        ] {
            println!("  {:7.2}  {name}", (us - whole) / (ROW - 1) as f64);
        }
        Ok(())
    }
}

#[test]
#[ignore = "measures a card on Windows, by itself with the game closed"]
fn what_stands_between_the_cards_work() {
    // SAFETY: a device of the test's own on the adapter the game takes.
    let device = match unsafe { crate::host::create_host_device() } {
        Ok((device, _)) => device,
        Err(e) => return println!("nothing measured: no D3D12 device ({e})"),
    };
    let bench = Bench::new(&device).unwrap();
    bench.barriers().unwrap();
    bench.parts().unwrap();
    bench.ends().unwrap();
}
