//! A device that stands in for the host's in tests: it makes heaps that are a count of their
//! holders and tells of every heap made and let go of. With [`Bench::paging`] it also knows heaps
//! without their memory, which it brings later.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_NOINTERFACE, S_OK};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, IUnknown_Vtbl, Interface};

/// Heaps made and gone again.
pub(crate) static MADE: AtomicUsize = AtomicUsize::new(0);
pub(crate) static GONE: AtomicUsize = AtomicUsize::new(0);
/// The flags and sizes of the heaps asked for.
pub(crate) static ASKED: Mutex<Vec<(i32, u64)>> = Mutex::new(Vec::new());

/// Run by the thread that has a heap made or let go of, as the driver.
static DRIVER: Mutex<Option<fn()>> = Mutex::new(None);

/// What the next heap's making does first, and what it answers.
type Step = Box<dyn FnOnce() -> HRESULT + Send>;
static NEXT: Mutex<Option<Step>> = Mutex::new(None);

/// The device answers to `ID3D12Device3`.
static PAGING: AtomicBool = AtomicBool::new(false);
/// How often the memory of a heap was asked for apart.
pub(crate) static PAGED: AtomicUsize = AtomicUsize::new(0);
/// What the next such ask does first and what it answers; what is done until its memory is there.
static MEMORY: Mutex<Option<Step>> = Mutex::new(None);
/// Every fence made, held for the run.
static FENCES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static COMES: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);

pub(crate) fn next_memory(step: impl FnOnce() -> HRESULT + Send + 'static) {
    *MEMORY.lock().unwrap() = Some(Box::new(step));
}

pub(crate) fn memory_comes_after(wait: impl FnOnce() + Send + 'static) {
    *COMES.lock().unwrap() = Some(Box::new(wait));
}

/// One of these tests at a time: they share the heaps' pool and the counts.
static ALONE: Mutex<()> = Mutex::new(());

pub(crate) fn next(step: impl FnOnce() -> HRESULT + Send + 'static) {
    *NEXT.lock().unwrap() = Some(Box::new(step));
}

fn driver() {
    let run = *DRIVER.lock().unwrap();
    if let Some(run) = run {
        run();
    }
}

/// A heap, a buffer, a fence or the device: a count of its holders.
#[repr(C)]
struct Object {
    table: *const c_void,
    holders: AtomicU32,
    heap: bool,
    /// Of a fence: how far it came. Of a heap: 1 with its memory.
    at: AtomicU64,
}

const METHODS: usize = size_of::<ID3D12Device3_Vtbl>() / size_of::<usize>();

/// A table of methods, those of [`Object`] first: the device's and its heaps', and a buffer's.
struct Table([usize; METHODS]);
static DEVICE: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = counted();
    let table = methods.0.as_mut_ptr();
    // SAFETY: room for a device's table; the entries have their types.
    unsafe {
        (*table.cast::<ID3D12Device_Vtbl>()).CreateHeap = create_heap;
        (*table.cast::<ID3D12Device_Vtbl>()).CreateFence = create_fence;
        (*table.cast::<ID3D12Device_Vtbl>()).CreateReservedResource = create_reserved;
        (*table.cast::<ID3D12Device_Vtbl>()).CreateCommittedResource = no_committed;
        (*table.cast::<ID3D12Device3_Vtbl>()).EnqueueMakeResident = make_resident;
    }
    methods
});
static FENCE: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = counted();
    // SAFETY: as above, a fence's table being the shorter.
    unsafe {
        let table = &mut *methods.0.as_mut_ptr().cast::<ID3D12Fence_Vtbl>();
        table.GetCompletedValue = completed;
        table.SetEventOnCompletion = wait;
    }
    methods
});
static BUFFER: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = counted();
    // SAFETY: as above, a buffer's table being the shorter.
    unsafe { (*methods.0.as_mut_ptr().cast::<ID3D12Resource_Vtbl>()).GetGPUVirtualAddress = gpu_address };
    methods
});

fn counted() -> Table {
    let mut methods = Table([unexpected as unsafe extern "system" fn() as usize; METHODS]);
    let unknown = IUnknown_Vtbl { QueryInterface: query, AddRef: add, Release: let_go };
    // SAFETY: every table begins so.
    unsafe { methods.0.as_mut_ptr().cast::<IUnknown_Vtbl>().write(unknown) };
    methods
}

unsafe extern "system" fn gpu_address(this: *mut c_void) -> u64 {
    this as u64
}

unsafe extern "system" fn unexpected() {
    eprintln!("a device call no taking of a piece makes");
    std::process::abort();
}

unsafe extern "system" fn query(this: *mut c_void, name: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: the caller's pointers, `this` a live `Object`.
    let (object, name) = unsafe { (&*this.cast::<Object>(), *name) };
    let device = std::ptr::eq(object.table, DEVICE.0.as_ptr().cast()) && !object.heap;
    let known = PAGING.load(Ordering::Relaxed)
        && (device && name == ID3D12Device3::IID || object.heap && name == ID3D12Pageable::IID);
    if known {
        object.holders.fetch_add(1, Ordering::Relaxed);
    }
    // SAFETY: as above.
    unsafe { *out = if known { this } else { std::ptr::null_mut() } };
    if known { S_OK } else { E_NOINTERFACE }
}

unsafe extern "system" fn create_fence(
    _: *mut c_void,
    from: u64,
    _: D3D12_FENCE_FLAGS,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let fence = object(&FENCE, false);
    // SAFETY: a live `Object`, and the caller's pointer.
    unsafe {
        (*fence.cast::<Object>()).at.store(from, Ordering::Release);
        add(fence);
        *out = fence;
    }
    FENCES.lock().unwrap().push(fence as usize);
    S_OK
}

/// The reserved buffers made.
pub(crate) static RESERVED: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn create_reserved(
    _: *mut c_void,
    _: *const D3D12_RESOURCE_DESC,
    _: D3D12_RESOURCE_STATES,
    _: *const D3D12_CLEAR_VALUE,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    driver();
    RESERVED.fetch_add(1, Ordering::Relaxed);
    // SAFETY: the caller's pointer.
    unsafe { *out = object(&BUFFER, false) };
    S_OK
}

/// It has no memory for a resource of its own.
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn no_committed(
    _: *mut c_void,
    _: *const D3D12_HEAP_PROPERTIES,
    _: D3D12_HEAP_FLAGS,
    _: *const D3D12_RESOURCE_DESC,
    _: D3D12_RESOURCE_STATES,
    _: *const D3D12_CLEAR_VALUE,
    _: *const GUID,
    _: *mut *mut c_void,
) -> HRESULT {
    driver();
    windows::Win32::Foundation::E_OUTOFMEMORY
}

unsafe extern "system" fn completed(this: *mut c_void) -> u64 {
    // SAFETY: called on a live `Object`.
    unsafe { &*this.cast::<Object>() }.at.load(Ordering::Acquire)
}

unsafe extern "system" fn wait(
    this: *mut c_void,
    value: u64,
    event: windows::Win32::Foundation::HANDLE,
) -> HRESULT {
    assert!(event.is_invalid(), "only the wait with no event is played");
    // SAFETY: as above.
    while unsafe { completed(this) } < value {
        std::thread::sleep(Duration::from_millis(1));
    }
    S_OK
}

unsafe extern "system" fn make_resident(
    _: *mut c_void,
    flags: D3D12_RESIDENCY_FLAGS,
    count: u32,
    heaps: *const *mut c_void,
    fence: *mut c_void,
    value: u64,
) -> HRESULT {
    assert_eq!((flags, count), (D3D12_RESIDENCY_FLAG_NONE, 1));
    PAGED.fetch_add(1, Ordering::Relaxed);
    let answer = MEMORY.lock().unwrap().take().map_or(S_OK, |step| step());
    if answer != S_OK {
        return answer;
    }
    // SAFETY: the caller's pointers to live objects. (Addresses, for the thread.)
    let (heap, fence) = unsafe { (*heaps as usize, fence as usize) };
    for held in [heap, fence] {
        // SAFETY: as above; the runtime holds what it brings memory for.
        unsafe { add(held as *mut c_void) };
    }
    let comes = COMES.lock().unwrap().take();
    std::thread::spawn(move || {
        if let Some(wait) = comes {
            wait();
        }
        // SAFETY: held above.
        unsafe {
            (*(heap as *mut Object)).at.store(1, Ordering::Release);
            let_go(heap as *mut c_void);
            (*(fence as *mut Object)).at.fetch_max(value, Ordering::AcqRel);
            let_go(fence as *mut c_void);
        }
    });
    S_OK
}

unsafe extern "system" fn add(this: *mut c_void) -> u32 {
    // SAFETY: called on a live `Object`.
    unsafe { &*this.cast::<Object>() }.holders.fetch_add(1, Ordering::Relaxed) + 1
}

unsafe extern "system" fn let_go(this: *mut c_void) -> u32 {
    // SAFETY: as above.
    let object = unsafe { &*this.cast::<Object>() };
    let left = object.holders.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        if object.heap {
            driver();
            GONE.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: its last holder, made by `object`.
        drop(unsafe { Box::from_raw(this.cast::<Object>()) });
    }
    left
}

/// An object of its own; a `heap` is counted in [`GONE`] as it goes.
fn object(table: &'static Table, heap: bool) -> *mut c_void {
    let table = table.0.as_ptr().cast();
    let at = AtomicU64::new(0);
    Box::into_raw(Box::new(Object { table, holders: AtomicU32::new(1), heap, at })).cast()
}

/// Whether `heap`, one of the device's, has its memory.
pub(crate) fn has_memory(heap: &ID3D12Heap) -> bool {
    // SAFETY: a live `Object`.
    unsafe { &*heap.as_raw().cast::<Object>() }.at.load(Ordering::Acquire) == 1
}

/// How many hold `heap`, one of the device's.
pub(crate) fn heap_holders(heap: &ID3D12Heap) -> u32 {
    // SAFETY: a live `Object`.
    unsafe { &*heap.as_raw().cast::<Object>() }.holders.load(Ordering::Acquire)
}

/// The device is lost: every fence is at its end.
pub(crate) fn lose_device() {
    for fence in FENCES.lock().unwrap().iter() {
        // SAFETY: held by the list.
        unsafe { &*(*fence as *const Object) }.at.store(u64::MAX, Ordering::Release);
    }
}

/// A buffer or a texture nothing asks for more than its holders and its address.
pub(crate) fn buffer() -> ID3D12Resource {
    // SAFETY: an object whose table is a resource's.
    unsafe { crate::host::test_card::stand_in(object(&BUFFER, false)) }
}

/// How many hold `buffer`, one of [`buffer`]'s.
pub(crate) fn holders(buffer: &ID3D12Resource) -> u32 {
    // SAFETY: a live `Object`.
    unsafe { &*buffer.as_raw().cast::<Object>() }.holders.load(Ordering::Acquire)
}

/// A descriptor heap nothing asks for more than its holders.
pub(crate) fn descriptors() -> ID3D12DescriptorHeap {
    // SAFETY: an object whose table begins as a descriptor heap's does.
    unsafe { crate::host::test_card::stand_in(object(&BUFFER, false)) }
}

unsafe extern "system" fn create_heap(
    _: *mut c_void,
    desc: *const D3D12_HEAP_DESC,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    driver();
    // SAFETY: the caller's pointer.
    let desc = unsafe { &*desc };
    ASKED.lock().unwrap().push((desc.Flags.0, desc.SizeInBytes));
    let step = NEXT.lock().unwrap().take();
    let answer = step.map_or(S_OK, |step| step());
    if answer == S_OK {
        MADE.fetch_add(1, Ordering::Relaxed);
        let heap = object(&DEVICE, true);
        let with_memory = (desc.Flags & D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT).0 == 0;
        // SAFETY: a live `Object`, and the caller's pointer.
        unsafe {
            (*heap.cast::<Object>()).at.store(u64::from(with_memory), Ordering::Release);
            *out = heap;
        }
    }
    answer
}

/// Holds the tests apart, and starts with no empty heap in the pools.
pub(crate) struct Bench {
    pub(crate) device: ID3D12Device,
    _alone: std::sync::MutexGuard<'static, ()>,
}

impl Bench {
    /// Its heaps lie in the pools of the process, so the test runs apart
    /// (`crate::host::test_card::apart`).
    pub(crate) fn new() -> Self {
        assert!(crate::host::test_card::is_apart(), "other tests would find its heaps");
        let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        *DRIVER.lock().unwrap() = None;
        let bench = Self {
            // SAFETY: an object whose table is a device's.
            device: unsafe { crate::host::test_card::stand_in(object(&DEVICE, false)) },
            _alone: alone,
        };
        // After a test that had a heap refused the pool asks for none for a while.
        let until = Instant::now() + Duration::from_secs(20);
        let pool = crate::hostmem::Pool::RayTracing;
        while super::tiles(&bench.device, super::Kind::Card, pool, super::MOST).is_none() {
            assert!(Instant::now() < until, "no heap is asked for");
            std::thread::sleep(Duration::from_millis(20));
        }
        bench.no_heaps();
        for count in [&MADE, &GONE] {
            count.store(0, Ordering::Relaxed);
        }
        ASKED.lock().unwrap().clear();
        bench
    }

    /// Has `run` run at every making and end of a heap from here on.
    pub(crate) fn driver(&self, run: fn()) {
        *DRIVER.lock().unwrap() = Some(run);
    }

    /// The device knows `ID3D12Device3` from here on: heaps can be made without their memory.
    pub(crate) fn paging(&self) {
        PAGING.store(true, Ordering::Relaxed);
    }

    /// Lets the pools' empty heaps go.
    pub(crate) fn no_heaps(&self) {
        super::trim_empty(u64::MAX, Some(0), true);
    }
}
