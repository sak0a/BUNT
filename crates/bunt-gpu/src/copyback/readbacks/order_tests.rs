//! What stands between the writes of a submission's lists and the copies
//! behind them, read from the calls made on a command list that records
//! them in place of a device's.

use super::*;
use std::ffi::c_void;
use windows::Win32::Foundation::S_OK;
use windows::core::{GUID, HRESULT, IUnknown_Vtbl};

const UAV: u32 = 0x10;
const COPY_DEST: u32 = 0x400;
const COPY_SOURCE: u32 = 0x800;

#[derive(Clone, Debug, PartialEq)]
enum Call {
    /// A legacy barrier's type.
    Legacy(i32),
    /// A global barrier: sync before and after, access before and after.
    Global([u32; 4]),
    /// Destination, source, offset, bytes.
    Copy(usize, usize, u64, u64),
}

impl Call {
    /// Whether D3D12 orders a write of access `before` ahead of a copy's read
    /// behind it, and makes the write visible to it, by this call.
    fn orders_copy_read(&self, before: u32) -> bool {
        match *self {
            // Unordered access to unordered access, nothing else.
            Call::Legacy(_) | Call::Copy(..) => false,
            Call::Global([from, to, wrote, reads]) => {
                from & 1 != 0
                    && to & (1 | 0x200) != 0
                    && wrote & before == before
                    && reads & COPY_SOURCE != 0
            }
        }
    }
}

/// A command list that keeps the calls [`record_ranges`] makes.
#[repr(C)]
struct List {
    table: *const ID3D12GraphicsCommandList7_Vtbl,
    list7: bool,
    calls: Vec<Call>,
}

unsafe extern "system" fn query(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: called through the table of a live `List`; `out` is the caller's.
    unsafe {
        if *iid == ID3D12GraphicsCommandList7::IID && !(*this.cast::<List>()).list7 {
            *out = std::ptr::null_mut();
            return windows::Win32::Foundation::E_NOINTERFACE;
        }
        *out = this;
    }
    S_OK
}

unsafe extern "system" fn count(_: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn legacy_barrier(
    this: *mut c_void,
    n: u32,
    barriers: *const D3D12_RESOURCE_BARRIER,
) {
    // SAFETY: as above; `n` barriers stand at `barriers`.
    unsafe {
        for b in std::slice::from_raw_parts(barriers, n as usize) {
            (*this.cast::<List>()).calls.push(Call::Legacy(b.Type.0));
        }
    }
}

unsafe extern "system" fn barrier(this: *mut c_void, n: u32, groups: *const D3D12_BARRIER_GROUP) {
    // SAFETY: as above; `n` groups stand at `groups`, each of its own count.
    unsafe {
        for g in std::slice::from_raw_parts(groups, n as usize) {
            assert_eq!(g.Type, D3D12_BARRIER_TYPE_GLOBAL);
            for b in std::slice::from_raw_parts(g.Anonymous.pGlobalBarriers, g.NumBarriers as usize)
            {
                (*this.cast::<List>()).calls.push(Call::Global([
                    b.SyncBefore.0 as u32,
                    b.SyncAfter.0 as u32,
                    b.AccessBefore.0 as u32,
                    b.AccessAfter.0 as u32,
                ]));
            }
        }
    }
}

unsafe extern "system" fn copy(
    this: *mut c_void,
    to: *mut c_void,
    to_at: u64,
    from: *mut c_void,
    from_at: u64,
    n: u64,
) {
    assert_eq!(to_at, from_at);
    // SAFETY: as above.
    unsafe {
        (*this.cast::<List>())
            .calls
            .push(Call::Copy(to as usize, from as usize, to_at, n))
    };
}

unsafe extern "system" fn unexpected() {
    eprintln!("a command list call no readback copy makes");
    std::process::abort();
}

/// Something to name in a copy, which nothing looks into.
#[repr(C)]
struct Buffer(*const IUnknown_Vtbl);

/// The calls of `record_ranges` for two objects, on a list with or without
/// `ID3D12GraphicsCommandList7`; and the objects' (card, read-back) buffers.
fn calls(
    legacy: bool,
    list7: bool,
    ranges: [&[(usize, usize)]; 2],
) -> (Vec<Call>, [(usize, usize); 2]) {
    const METHODS: usize = size_of::<ID3D12GraphicsCommandList7_Vtbl>() / size_of::<usize>();
    let mut methods = [unexpected as unsafe extern "system" fn() as usize; METHODS];
    let table = methods
        .as_mut_ptr()
        .cast::<ID3D12GraphicsCommandList7_Vtbl>();
    let unknown = IUnknown_Vtbl {
        QueryInterface: query,
        AddRef: count,
        Release: count,
    };
    // SAFETY: `methods` has the table's size and every entry is a function
    // pointer; the entries below take their own types.
    unsafe {
        let l0 = &raw mut (*table).base__.base__.base__.base__.base__.base__.base__;
        table
            .cast::<IUnknown_Vtbl>()
            .write(IUnknown_Vtbl { ..unknown });
        (*l0).ResourceBarrier = legacy_barrier;
        (*l0).CopyBufferRegion = copy;
        (*table).Barrier = barrier;
    }
    let mut list = List {
        table,
        list7,
        calls: Vec::new(),
    };
    let mut buffers: [Buffer; 4] = std::array::from_fn(|_| Buffer(&unknown));
    let at: [*mut c_void; 4] = std::array::from_fn(|i| (&raw mut buffers[i]).cast());
    {
        // SAFETY: both stand for COM objects whose first word is their
        // table, and outlive what borrows them here.
        let (taken, resources) = unsafe {
            (
                crate::host::test_card::stand_in::<ID3D12GraphicsCommandList>((&raw mut list).cast()),
                at.map(|a| crate::host::test_card::stand_in::<ID3D12Resource>(a)),
            )
        };
        record_ranges(
            &taken,
            legacy,
            [
                (&resources[1], &resources[0], ranges[0]),
                (&resources[3], &resources[2], ranges[1]),
            ]
            .into_iter(),
        );
    }
    (
        list.calls,
        [
            (at[0] as usize, at[1] as usize),
            (at[2] as usize, at[3] as usize),
        ],
    )
}

#[test]
fn readback_copies_wait_for_shader_writes_and_copies_ahead_of_them() {
    let (calls, [first, second]) = calls(false, true, [&[(0, 4), (0xfffc, 0x1_0000)], &[(16, 48)]]);
    let copies = [
        Call::Copy(first.1, first.0, 0, 4),
        Call::Copy(first.1, first.0, 0xfffc, 4),
        Call::Copy(second.1, second.0, 16, 32),
    ];
    let start = calls
        .iter()
        .position(|c| matches!(c, Call::Copy(..)))
        .expect("copies");
    assert_eq!(calls[start..], copies, "the copies themselves");
    for (before, what) in [(UAV, "a shader's write"), (COPY_DEST, "a copy's write")] {
        assert!(
            calls[..start].iter().any(|c| c.orders_copy_read(before)),
            "nothing orders {what} ahead of the copies: {:x?}",
            &calls[..start]
        );
    }
    // One wait for all of them, whose access before is not any: D3D12 has
    // no global barrier from COMMON to a named access.
    assert_eq!(start, 1);
}

#[test]
fn legacy_barriers_keep_the_uav_barrier_alone() {
    // The writing lists ended with their own transitions to the common state.
    for list7 in [false, true] {
        let (calls, [first, _]) = calls(true, list7, [&[(8, 12)], &[]]);
        assert_eq!(
            calls,
            [
                Call::Legacy(D3D12_RESOURCE_BARRIER_TYPE_UAV.0),
                Call::Copy(first.1, first.0, 8, 4)
            ]
        );
    }
}
