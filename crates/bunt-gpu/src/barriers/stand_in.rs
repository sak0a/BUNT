//! A command list that keeps the barriers and copies made on it, in place of a device's.

use super::{Global, Texture};
use std::ffi::c_void;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown_Vtbl, Interface};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Call {
    /// A legacy transition: the resource, its states before and after.
    Transition(usize, i32, i32),
    /// A legacy UAV barrier.
    Uav,
    Global(Global),
    /// A texture barrier: the resource, sync, access and layout before and after.
    Texture(usize, [u32; 2], [u32; 2], [u32; 2]),
    /// A buffer's or a texture's copy: destination and source.
    Copy(usize, usize),
}

impl Call {
    /// Whether D3D12 has a write of access `wrote` done and seen by this call before an access
    /// `reads` of a copy behind it.
    pub(crate) fn orders_copy_behind(&self, wrote: u32, reads: u32) -> bool {
        match self {
            Call::Global(g) => orders(g.sync, g.access, wrote, reads),
            // A UAV barrier is between unordered accesses alone; a transition is of its resource.
            _ => false,
        }
    }
}

/// Whether a barrier of these scopes holds back a copy's access `then` until a write of access
/// `first` is done and seen. COMMON before stands for every write, COMMON after for every access
/// ("Access Transitions", D3D12EnhancedBarriers.md).
pub(crate) fn orders(sync: [u32; 2], access: [u32; 2], first: u32, then: u32) -> bool {
    let named = |a: u32, of: u32| a == super::ACCESS_COMMON || a & of == of;
    sync[0] & super::SYNC_ALL != 0
        && sync[1] & (super::SYNC_ALL | super::SYNC_COPY) != 0
        && named(access[0], first)
        && named(access[1], then)
}

#[repr(C)]
struct List {
    table: *const ID3D12GraphicsCommandList7_Vtbl,
    calls: Vec<Call>,
}

fn note(this: *mut c_void, call: Call) {
    // SAFETY: called through the table of a live `List` alone.
    unsafe { (*this.cast::<List>()).calls.push(call) };
}

unsafe extern "system" fn query(this: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: the caller's.
    unsafe { *out = this };
    HRESULT(0)
}

unsafe extern "system" fn count(_: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn legacy_barrier(this: *mut c_void, n: u32, at: *const D3D12_RESOURCE_BARRIER) {
    // SAFETY: `n` barriers stand at `at`, each of the member its type says.
    for b in unsafe { std::slice::from_raw_parts(at, n as usize) } {
        let call = if b.Type == D3D12_RESOURCE_BARRIER_TYPE_TRANSITION {
            // SAFETY: as above.
            let t = unsafe { &b.Anonymous.Transition };
            let of = t.pResource.as_ref().map_or(0, |r| r.as_raw() as usize);
            Call::Transition(of, t.StateBefore.0, t.StateAfter.0)
        } else {
            Call::Uav
        };
        note(this, call);
    }
}

unsafe extern "system" fn barrier(this: *mut c_void, n: u32, groups: *const D3D12_BARRIER_GROUP) {
    // SAFETY: `n` groups stand at `groups`, each of its own count and kind; `Global` and
    // `Texture` have the layouts of D3D12's.
    unsafe {
        for g in std::slice::from_raw_parts(groups, n as usize) {
            let count = g.NumBarriers as usize;
            if g.Type == D3D12_BARRIER_TYPE_GLOBAL {
                let of = std::slice::from_raw_parts(g.Anonymous.pGlobalBarriers.cast::<Global>(), count);
                of.iter().for_each(|&g| note(this, Call::Global(g)));
            } else {
                assert_eq!(g.Type, D3D12_BARRIER_TYPE_TEXTURE);
                let of = std::slice::from_raw_parts(g.Anonymous.pTextureBarriers.cast::<Texture>(), count);
                of.iter()
                    .for_each(|t| note(this, Call::Texture(t.resource as usize, t.sync, t.access, t.layout)));
            }
        }
    }
}

unsafe extern "system" fn copy_buffer(
    this: *mut c_void,
    to: *mut c_void,
    _: u64,
    from: *mut c_void,
    _: u64,
    _: u64,
) {
    note(this, Call::Copy(to as usize, from as usize));
}

unsafe extern "system" fn copy_texture(
    this: *mut c_void,
    to: *const D3D12_TEXTURE_COPY_LOCATION,
    _: u32,
    _: u32,
    _: u32,
    from: *const D3D12_TEXTURE_COPY_LOCATION,
    _: *const D3D12_BOX,
) {
    // SAFETY: both locations are the caller's.
    let [to, from] = [to, from].map(|l| unsafe { (*l).pResource.as_ref() }.map_or(0, |r| r.as_raw() as usize));
    note(this, Call::Copy(to, from));
}

unsafe extern "system" fn unexpected() {
    eprintln!("a command list call the test does not know");
    std::process::abort();
}

/// Something to name in a barrier or a copy, which nothing looks into.
#[repr(C)]
struct Object(*const IUnknown_Vtbl);

/// The calls `record` makes on a list, given `N` resources to name.
pub(crate) fn calls<const N: usize>(
    record: impl FnOnce(&ID3D12GraphicsCommandList7, &[ID3D12Resource; N]),
) -> (Vec<Call>, [usize; N]) {
    const METHODS: usize = size_of::<ID3D12GraphicsCommandList7_Vtbl>() / size_of::<usize>();
    let mut methods = [unexpected as unsafe extern "system" fn() as usize; METHODS];
    let table = methods.as_mut_ptr().cast::<ID3D12GraphicsCommandList7_Vtbl>();
    let unknown = || IUnknown_Vtbl {
        QueryInterface: query,
        AddRef: count,
        Release: count,
    };
    // SAFETY: `methods` has the table's size and every entry is a function pointer; the entries
    // below take their own types.
    unsafe {
        table.cast::<IUnknown_Vtbl>().write(unknown());
        let base = &raw mut (*table).base__.base__.base__.base__.base__.base__.base__;
        (*base).ResourceBarrier = legacy_barrier;
        (*base).CopyBufferRegion = copy_buffer;
        (*base).CopyTextureRegion = copy_texture;
        (*table).Barrier = barrier;
    }
    let mut list = List {
        table,
        calls: Vec::new(),
    };
    let named = unknown();
    let mut objects: [Object; N] = std::array::from_fn(|_| Object(&named));
    let at: [*mut c_void; N] = std::array::from_fn(|i| (&raw mut objects[i]).cast());
    {
        // SAFETY: each stands for a COM object whose first word is its table, and outlives what
        // borrows it here.
        let (taken, resources) = unsafe {
            (
                crate::host::test_card::stand_in::<ID3D12GraphicsCommandList7>((&raw mut list).cast()),
                at.map(|a| crate::host::test_card::stand_in::<ID3D12Resource>(a)),
            )
        };
        record(&taken, &resources);
    }
    (list.calls, at.map(|a| a as usize))
}
