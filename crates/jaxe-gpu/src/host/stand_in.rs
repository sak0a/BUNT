//! A [`Host`] of stand-ins for tests: its queues run nothing and write down what they were
//! told, so a test sees which work is ordered behind which with no device.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{E_NOINTERFACE, S_OK};
use windows::core::{GUID, HRESULT, IUnknown_Vtbl};

use super::*;
use crate::queues::{COMPUTE, GRAPHICS};

/// The copy queue and its fence, beside `crate::queues`' two host queues and theirs.
pub(crate) const COPY: usize = 2;
/// The fence of [`Host::geometry_tiles_sent`].
const TILES: usize = 3;

/// What a queue was told.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Told {
    Lists,
    /// A fence and its value.
    Wait(usize, u64),
    Signal(usize, u64),
    /// A buffer and one of its tiles, mapped or taken out.
    Tile(usize, u32, bool),
}

/// Everything the queues were told, in order, each with its queue.
static LOG: Mutex<Vec<(usize, Told)>> = Mutex::new(Vec::new());
/// Asked at every call of a queue or a fence.
static EACH: Mutex<Option<fn()>> = Mutex::new(None);
/// Calls with the line of flights locked.
static LINE_LOCKED: AtomicU64 = AtomicU64::new(0);

/// A queue or a fence, and the value the fence has reached.
#[repr(C)]
struct Object {
    table: *const c_void,
    name: usize,
    reached: AtomicU64,
}

const METHODS: usize = size_of::<ID3D12CommandQueue_Vtbl>() / size_of::<usize>();
struct Table([usize; METHODS]);

static QUEUE: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = counted();
    // SAFETY: room for a queue's table; the entries have its types.
    unsafe {
        let table = methods.0.as_mut_ptr().cast::<ID3D12CommandQueue_Vtbl>();
        (*table).UpdateTileMappings = tiles;
        (*table).Signal = signal;
        (*table).Wait = wait;
        (*table).ExecuteCommandLists = execute;
        (*table).GetClockCalibration = clocks;
        (*table).GetTimestampFrequency = ticks_a_second;
    }
    methods
});
static FENCE: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
    let mut methods = counted();
    // SAFETY: as above, a fence's table being the shorter.
    unsafe {
        let table = methods.0.as_mut_ptr().cast::<ID3D12Fence_Vtbl>();
        (*table).GetCompletedValue = reached;
        (*table).SetEventOnCompletion = awaited;
    }
    methods
});

/// The lists of each `ExecuteCommandLists` call, with the place of the call in the log.
static CALLS: Mutex<Vec<(usize, Vec<usize>)>> = Mutex::new(Vec::new());

unsafe extern "system" fn execute(this: *mut c_void, n: u32, lists: *const *mut c_void) {
    told(called(this).name, Told::Lists);
    let place = LOG.lock().unwrap().len() - 1;
    // SAFETY: the caller's array.
    let lists = unsafe { std::slice::from_raw_parts(lists, n as usize) };
    CALLS.lock().unwrap().push((place, lists.iter().map(|&l| l as usize).collect()));
}

fn counted() -> Table {
    let mut methods = Table([unexpected as unsafe extern "system" fn() as usize; METHODS]);
    let unknown = IUnknown_Vtbl { QueryInterface: query, AddRef: held, Release: held };
    // SAFETY: every table begins so.
    unsafe { methods.0.as_mut_ptr().cast::<IUnknown_Vtbl>().write(unknown) };
    methods
}

unsafe extern "system" fn unexpected() {
    let from = std::backtrace::Backtrace::force_capture();
    eprintln!("a call the stand-ins do not have\n{from}");
    std::process::abort();
}

unsafe extern "system" fn query(_: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = std::ptr::null_mut() };
    E_NOINTERFACE
}

/// They are never let go of.
unsafe extern "system" fn held(_: *mut c_void) -> u32 {
    1
}

/// The object at `this`, called.
fn called(this: *mut c_void) -> &'static Object {
    if let Some(each) = *EACH.lock().unwrap() {
        each();
    }
    if LINE.try_lock().is_err() {
        LINE_LOCKED.fetch_add(1, Ordering::Relaxed);
    }
    object_at(this)
}

fn object_at(this: *mut c_void) -> &'static Object {
    // SAFETY: one of ours, which live for ever.
    unsafe { &*this.cast::<Object>() }
}

fn told(queue: usize, what: Told) {
    LOG.lock().unwrap().push((queue, what));
}

unsafe extern "system" fn reached(this: *mut c_void) -> u64 {
    object_at(this).reached.load(Ordering::Acquire)
}

/// Somebody waits for a value: the card has run what it is behind.
unsafe extern "system" fn awaited(this: *mut c_void, value: u64, event: windows::Win32::Foundation::HANDLE) -> HRESULT {
    object_at(this).reached.fetch_max(value, Ordering::AcqRel);
    if !event.is_invalid() {
        // SAFETY: the waiter's event.
        unsafe { windows::Win32::System::Threading::SetEvent(event) }.unwrap();
    }
    S_OK
}

unsafe extern "system" fn signal(this: *mut c_void, fence: *mut c_void, value: u64) -> HRESULT {
    told(called(this).name, Told::Signal(object_at(fence).name, value));
    S_OK
}

/// The card's clock is at 1, which is long ago, and ticks a million times a second.
unsafe extern "system" fn clocks(_: *mut c_void, card: *mut u64, ours: *mut u64) -> HRESULT {
    // SAFETY: the caller's pointers.
    unsafe { (*card, *ours) = (1, 1) };
    S_OK
}

unsafe extern "system" fn ticks_a_second(_: *mut c_void, out: *mut u64) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = 1_000_000 };
    S_OK
}

unsafe extern "system" fn wait(this: *mut c_void, fence: *mut c_void, value: u64) -> HRESULT {
    told(called(this).name, Told::Wait(object_at(fence).name, value));
    S_OK
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn tiles(
    this: *mut c_void,
    resource: *mut c_void,
    regions: u32,
    starts: *const D3D12_TILED_RESOURCE_COORDINATE,
    _: *const D3D12_TILE_REGION_SIZE,
    heap: *mut c_void,
    _: u32,
    _: *const D3D12_TILE_RANGE_FLAGS,
    _: *const u32,
    _: *const u32,
    _: D3D12_TILE_MAPPING_FLAGS,
) {
    let queue = called(this).name;
    // SAFETY: the caller's array.
    for start in unsafe { std::slice::from_raw_parts(starts, regions as usize) } {
        told(queue, Told::Tile(resource as usize, start.X, !heap.is_null()));
    }
}

fn object<T: Interface>(table: &'static Table, name: usize) -> T {
    let table = table.0.as_ptr().cast();
    let object = Box::leak(Box::new(Object { table, name, reached: AtomicU64::new(0) }));
    // SAFETY: an object whose table is a `T`'s.
    unsafe { test_card::stand_in((&raw mut *object).cast()) }
}

/// A flight of the line on `queue` whose lists write the buffers `written`.
pub(super) fn flight(queue: usize, fence: u64, written: &[usize]) -> Late {
    Late::Run(Flight {
        number: fence,
        queue,
        fence,
        lists: vec![],
        order: vec![],
        card: None,
        back: vec![],
        closed: vec![],
        backs: vec![],
        touch: Some(Box::new(Touch {
            held_written: written.iter().copied().collect(),
            ..Touch::default()
        })),
        layers: vec![],
        sent_at: Default::default(),
    })
}

/// A fence the card reaches 20 ms after somebody waits for it.
pub(super) fn slow_fence() -> ID3D12Fence {
    static SLOW: std::sync::LazyLock<Table> = std::sync::LazyLock::new(|| {
        let mut methods = counted();
        // SAFETY: as for [`FENCE`].
        unsafe {
            let table = methods.0.as_mut_ptr().cast::<ID3D12Fence_Vtbl>();
            (*table).GetCompletedValue = reached;
            (*table).SetEventOnCompletion = awaited_later;
        }
        methods
    });
    unsafe extern "system" fn awaited_later(this: *mut c_void, value: u64, event: HANDLE) -> HRESULT {
        let (this, event) = (this as usize, event.0 as usize);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            // SAFETY: the fence lives for ever, and the waiter's event until it is set.
            unsafe { awaited(this as *mut c_void, value, HANDLE(event as *mut c_void)) }
        });
        S_OK
    }
    object(&SLOW, TILES)
}

/// The line of flights is these, each a queue and its fence value, in a
/// process of the test's own: nothing lands them.
pub(crate) fn in_the_air(flights: &[(usize, u64)]) {
    assert!(test_card::is_apart(), "other tests would find its flights");
    let mut line = line();
    line.line.clear();
    line.line.extend(flights.iter().map(|&(queue, fence)| flight(queue, fence, &[])));
}

/// The host, and what its lists of the title's would do.
pub(crate) struct Played {
    pub(crate) host: Host,
}

impl Played {
    /// On `device`, with a copy queue of its own unless the uploads are `direct`. The log and
    /// the line start empty; they are the process's, so the test runs apart.
    pub(crate) fn new(device: ID3D12Device, direct: bool, each: fn()) -> Self {
        assert!(test_card::is_apart(), "other tests would find its flights");
        LOG.lock().unwrap().clear();
        line().line.clear();
        LINE_LOCKED.store(0, Ordering::Relaxed);
        *EACH.lock().unwrap() = Some(each);
        let queues = [GRAPHICS, COMPUTE].map(|name| object::<ID3D12CommandQueue>(&QUEUE, name));
        let copy_queue = if direct { queues[GRAPHICS].clone() } else { object(&QUEUE, COPY) };
        let host = Host {
            dynamic_depth_bias: false,
            immediate_writes: if crate::cardmarks::on() {
                D3D12_COMMAND_LIST_SUPPORT_FLAG_DIRECT | D3D12_COMMAND_LIST_SUPPORT_FLAG_COMPUTE
            } else {
                D3D12_COMMAND_LIST_SUPPORT_FLAG_NONE
            },
            device,
            queues,
            fences: [GRAPHICS, COMPUTE].map(|name| object(&FENCE, name)),
            submitted: Mutex::new([0; 2]),
            signalled: Default::default(),
            waited: Mutex::new([0; 2]),
            ordered: Default::default(),
            sends_made: Default::default(),
            sends_at: Default::default(),
            upload_pressure: UploadPressure::default(),
            direct_uploads: direct,
            copy_queue,
            copy_fence: object(&FENCE, COPY),
            copy_sent: Default::default(),
            copy_waited: Mutex::new([0; 2]),
            tiles_fence: object(&FENCE, TILES),
            tiles_sent: Default::default(),
            tiles_waited: Default::default(),
            writer_waits: WriterWaits::default(),
            event: HANDLE::default(),
            rtv_size: 0,
            messages: None,
            first_validation_error: Mutex::default(),
            presenter: Mutex::new(None),
            adapter: None,
        };
        Self { host }
    }

    /// A submission to host queue `queue`, sent as [`Host::submit`] sends one, whose lists write
    /// the buffers `written`: their place in the log.
    pub(crate) fn run(&self, queue: usize, written: &[&ID3D12Resource]) -> usize {
        let mut submitted = self.host.submitted.lock().unwrap();
        self.host.behind_copies(queue);
        told(queue, Told::Lists);
        let place = LOG.lock().unwrap().len() - 1;
        let fence = self.host.signal(&mut submitted, queue).unwrap();
        let written: Vec<usize> = written.iter().map(|b| b.as_raw() as usize).collect();
        line().line.push(flight(queue, fence, &written));
        place
    }

    /// The card has run everything it was told so far; the relay has landed none of it.
    pub(crate) fn finish(&self) {
        for (_, what) in LOG.lock().unwrap().iter() {
            if let Told::Signal(name, value) = *what {
                let h = &self.host;
                let fence = [&h.fences[0], &h.fences[1], &h.copy_fence, &h.tiles_fence][name];
                object_at(fence.as_raw()).reached.fetch_max(value, Ordering::AcqRel);
            }
        }
    }

    /// What an upload into the piece's buffer `to` asks of its queue ahead of its list.
    pub(crate) fn upload(&self, to: &ID3D12Resource) {
        let to = to.as_raw() as usize;
        self.host.order_uploads(CopyClass::Pieces, |t| t.held_written.contains(&to));
    }
}

/// A texture barrier: the resource, its layouts before and after, its flags, and what it waits for.
pub(crate) type Layouts = (usize, [u32; 2], u32, u32);

/// A device of which command lists and allocators can be had. The lists keep their barriers and nothing else may be
/// recorded into them.
#[repr(C)]
struct List {
    table: *const c_void,
    kind: D3D12_COMMAND_LIST_TYPE,
    globals: Mutex<Vec<crate::barriers::Global>>,
    textures: Mutex<Vec<Layouts>>,
    /// Timestamps taken, each a thousand ticks after the one before, by their place in the heap.
    stamps: Mutex<Vec<(u32, u64)>>,
    /// The dispatches, by their groups in x, and the values written at once: the address, the value and the mode.
    told: Mutex<Vec<Command>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Command {
    Dispatch(u32),
    Write(u64, u32, i32),
}

unsafe extern "system" fn list_dispatches(this: *mut c_void, x: u32, _: u32, _: u32) {
    // SAFETY: one of our lists, which live for ever.
    unsafe { &*this.cast::<List>() }.told.lock().unwrap().push(Command::Dispatch(x));
}

unsafe extern "system" fn list_writes(
    this: *mut c_void,
    n: u32,
    values: *const D3D12_WRITEBUFFERIMMEDIATE_PARAMETER,
    modes: *const D3D12_WRITEBUFFERIMMEDIATE_MODE,
) {
    // SAFETY: as above, and the caller's two arrays.
    unsafe {
        let mut told = (*this.cast::<List>()).told.lock().unwrap();
        told.extend((0..n as usize).map(|i| {
            let (value, mode) = (*values.add(i), if modes.is_null() { 0 } else { (*modes.add(i)).0 });
            Command::Write(value.Dest, value.Value, mode)
        }));
    }
}

/// What was recorded into `list` since it was opened.
pub(crate) fn commands(list: &ID3D12GraphicsCommandList) -> Vec<Command> {
    // SAFETY: a list of ours.
    unsafe { &*list.as_raw().cast::<List>() }.told.lock().unwrap().clone()
}

const LARGEST: usize = 256;
struct Large([usize; LARGEST]);

fn large() -> Large {
    let mut methods = Large([unexpected as unsafe extern "system" fn() as usize; LARGEST]);
    let unknown = IUnknown_Vtbl { QueryInterface: itself, AddRef: held, Release: held };
    // SAFETY: every table begins so.
    unsafe { methods.0.as_mut_ptr().cast::<IUnknown_Vtbl>().write(unknown) };
    methods
}

unsafe extern "system" fn itself(this: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = this };
    S_OK
}

static LIST: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    let table = methods.0.as_mut_ptr().cast::<ID3D12GraphicsCommandList7_Vtbl>();
    // SAFETY: room for a list's table; the entries have its types.
    unsafe {
        let base = &raw mut (*table).base__.base__.base__.base__.base__.base__.base__;
        (*base).Close = list_close;
        (*base).Reset = list_reset;
        (*base).ResourceBarrier = list_waits;
        (*base).SetPipelineState = list_takes;
        (*base).OMSetRenderTargets = list_targets;
        (*base).RSSetScissorRects = list_scissors;
        (*base).SetGraphicsRootSignature = list_takes;
        (*base).EndQuery = list_stamp;
        (*base).ResolveQueryData = list_stamps_back;
        (*base).CopyTextureRegion = list_copies_part;
        (*base).ClearRenderTargetView = list_clears_colour;
        (*base).ClearDepthStencilView = list_clears_depth;
        (*base).Dispatch = list_dispatches;
        (*table).base__.base__.base__.base__.base__.WriteBufferImmediate = list_writes;
        (*base).base__.GetType = list_kind;
        (*table).base__.base__.base__.BuildRaytracingAccelerationStructure = list_builds;
        (*table).base__.base__.base__.CopyRaytracingAccelerationStructure = list_copies;
        (*table).Barrier = list_barrier;
    }
    methods
});
static ALLOCATOR: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    // SAFETY: as above.
    unsafe { (*methods.0.as_mut_ptr().cast::<ID3D12CommandAllocator_Vtbl>()).Reset = allocator_reset };
    methods
});
static DEVICE: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    let table = methods.0.as_mut_ptr().cast::<ID3D12Device4_Vtbl>();
    // SAFETY: as above.
    unsafe {
        (*table).base__.base__.base__.base__.CreateCommandList = create_list;
        (*table).base__.base__.base__.base__.GetDeviceRemovedReason = there;
        (*table).base__.base__.base__.base__.CreateShaderResourceView = create_view;
        let base = &raw mut (*table).base__.base__.base__.base__;
        (*base).CreateQueryHeap = create_queries;
        (*base).CreateCommittedResource = create_committed;
        (*base).CreateDescriptorHeap = create_descriptors;
        (*base).CreateRenderTargetView = target_view;
        (*base).CreateDepthStencilView = depth_view;
        (*base).CreatePlacedResource = create_placed;
        (*table).base__.OpenExistingHeapFromAddress = let_into;
        (*table).CreateCommandList1 = create_closed_list;
    }
    methods
});

/// Memory of the process's that the device was let into: a heap is its address.
unsafe extern "system" fn let_into(
    _: *mut c_void,
    at: *const c_void,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let heap = Box::leak(Box::new((HEAP.0.as_ptr().cast::<c_void>(), at as u64)));
    // SAFETY: the caller's pointer.
    unsafe { *out = std::ptr::from_mut(heap).cast() };
    S_OK
}

static HEAP: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    // SAFETY: as above.
    unsafe { (*methods.0.as_mut_ptr().cast::<ID3D12Heap_Vtbl>()).GetDesc = heap_described };
    methods
});

unsafe extern "system" fn heap_described(_: *mut c_void, out: *mut D3D12_HEAP_DESC) {
    // SAFETY: the caller's pointer.
    unsafe { *out = D3D12_HEAP_DESC { Flags: D3D12_HEAP_FLAG_SHARED | D3D12_HEAP_FLAG_SHARED_CROSS_ADAPTER, ..Default::default() } };
}

/// A buffer in such memory. Its card address is the processor's.
unsafe extern "system" fn create_placed(
    _: *mut c_void,
    heap: *mut c_void,
    offset: u64,
    desc: *const D3D12_RESOURCE_DESC,
    _: D3D12_RESOURCE_STATES,
    _: *const D3D12_CLEAR_VALUE,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: one of [`let_into`]'s, and the caller's pointers.
    unsafe {
        assert_eq!((*desc).Flags, D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER, "as its heap asks for");
        *out = placed_at((*heap.cast::<(*const c_void, u64)>()).1 + offset);
    }
    S_OK
}

fn placed_at(at: u64) -> *mut c_void {
    static PLACED: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
        let mut methods = large();
        // SAFETY: as above.
        unsafe { (*methods.0.as_mut_ptr().cast::<ID3D12Resource_Vtbl>()).GetGPUVirtualAddress = address_of_placed };
        methods
    });
    unsafe extern "system" fn address_of_placed(this: *mut c_void) -> u64 {
        // SAFETY: one of ours, which live for ever.
        unsafe { (*this.cast::<(*const c_void, u64)>()).1 }
    }
    std::ptr::from_mut(Box::leak(Box::new((PLACED.0.as_ptr().cast::<c_void>(), at)))).cast()
}

/// A resource of a description, or a heap of none.
#[repr(C)]
struct Thing {
    table: *const c_void,
    desc: D3D12_RESOURCE_DESC,
    /// What a buffer holds.
    words: Box<[AtomicU64]>,
}

static THING: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    let table = methods.0.as_mut_ptr().cast::<ID3D12Resource_Vtbl>();
    // SAFETY: as above.
    unsafe {
        (*table).GetDesc = described;
        (*table).Map = mapped_at;
        (*table).base__.base__.base__.SetPrivateDataInterface = kept;
    }
    methods
});
static DESCRIPTORS: std::sync::LazyLock<Large> = std::sync::LazyLock::new(|| {
    let mut methods = large();
    // SAFETY: as above.
    unsafe {
        (*methods.0.as_mut_ptr().cast::<ID3D12DescriptorHeap_Vtbl>()).GetCPUDescriptorHandleForHeapStart = first_slot;
    }
    methods
});

fn thing(table: &'static Large, desc: D3D12_RESOURCE_DESC) -> *mut c_void {
    let words = if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER { desc.Width as usize / 8 } else { 0 };
    let words = (0..words).map(|_| AtomicU64::new(0)).collect();
    Box::into_raw(Box::new(Thing { table: table.0.as_ptr().cast(), desc, words })).cast()
}

/// A texture that answers what it was made as.
pub(crate) fn picture(format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT, width: u64, height: u32) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width,
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        ..Default::default()
    };
    // SAFETY: an object whose table is a resource's.
    unsafe { test_card::stand_in(thing(&THING, desc)) }
}

unsafe extern "system" fn described(this: *mut c_void, out: *mut D3D12_RESOURCE_DESC) {
    // SAFETY: one of ours, which live for ever, and the caller's pointer.
    unsafe { *out = (*this.cast::<Thing>()).desc };
}

unsafe extern "system" fn mapped_at(this: *mut c_void, _: u32, _: *const D3D12_RANGE, out: *mut *mut c_void) -> HRESULT {
    // SAFETY: as above.
    unsafe { *out = (*this.cast::<Thing>()).words.as_ptr().cast_mut().cast() };
    S_OK
}

unsafe extern "system" fn kept(_: *mut c_void, _: *const GUID, _: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn first_slot(_: *mut c_void, out: *mut D3D12_CPU_DESCRIPTOR_HANDLE) {
    // SAFETY: the caller's pointer.
    unsafe { *out = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: 0x1000 } };
}

unsafe extern "system" fn create_queries(
    _: *mut c_void,
    _: *const D3D12_QUERY_HEAP_DESC,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = thing(&THING, D3D12_RESOURCE_DESC::default()) };
    S_OK
}

unsafe extern "system" fn create_committed(
    _: *mut c_void,
    _: *const D3D12_HEAP_PROPERTIES,
    _: D3D12_HEAP_FLAGS,
    desc: *const D3D12_RESOURCE_DESC,
    _: D3D12_RESOURCE_STATES,
    _: *const D3D12_CLEAR_VALUE,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's pointers.
    unsafe { *out = thing(&THING, *desc) };
    S_OK
}

unsafe extern "system" fn create_descriptors(
    _: *mut c_void,
    _: *const D3D12_DESCRIPTOR_HEAP_DESC,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: the caller's pointer.
    unsafe { *out = thing(&DESCRIPTORS, D3D12_RESOURCE_DESC::default()) };
    S_OK
}

unsafe extern "system" fn target_view(
    _: *mut c_void,
    _: *mut c_void,
    _: *const D3D12_RENDER_TARGET_VIEW_DESC,
    _: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
}

unsafe extern "system" fn depth_view(
    _: *mut c_void,
    _: *mut c_void,
    _: *const D3D12_DEPTH_STENCIL_VIEW_DESC,
    _: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
}

unsafe extern "system" fn list_targets(
    _: *mut c_void,
    _: u32,
    _: *const D3D12_CPU_DESCRIPTOR_HANDLE,
    _: windows::core::BOOL,
    _: *const D3D12_CPU_DESCRIPTOR_HANDLE,
) {
}

unsafe extern "system" fn list_scissors(_: *mut c_void, _: u32, _: *const RECT) {}

unsafe extern "system" fn list_takes(_: *mut c_void, _: *mut c_void) {}

unsafe extern "system" fn list_stamp(this: *mut c_void, _: *mut c_void, _: D3D12_QUERY_TYPE, at: u32) {
    // SAFETY: one of our lists, which live for ever.
    let mut stamps = unsafe { &*this.cast::<List>() }.stamps.lock().unwrap();
    let ticks = stamps.last().map_or(1000, |s| s.1 + 1000);
    stamps.push((at, ticks));
}

/// At once, as if the card had run the list.
unsafe extern "system" fn list_stamps_back(
    this: *mut c_void,
    _: *mut c_void,
    _: D3D12_QUERY_TYPE,
    from: u32,
    count: u32,
    to: *mut c_void,
    offset: u64,
) {
    // SAFETY: as above, and a buffer of ours.
    let (list, to) = unsafe { (&*this.cast::<List>(), &*to.cast::<Thing>()) };
    for &(at, ticks) in list.stamps.lock().unwrap().iter().filter(|s| (from..from + count).contains(&s.0)) {
        to.words[offset as usize / 8 + (at - from) as usize].store(ticks, Ordering::SeqCst);
    }
}

/// How many timestamps list `list` took since it was opened.
pub(crate) fn stamps(list: usize) -> usize {
    // SAFETY: a list of ours.
    unsafe { &*(list as *const List) }.stamps.lock().unwrap().len()
}

unsafe extern "system" fn list_copies_part(
    _: *mut c_void,
    _: *const D3D12_TEXTURE_COPY_LOCATION,
    _: u32,
    _: u32,
    _: u32,
    _: *const D3D12_TEXTURE_COPY_LOCATION,
    _: *const D3D12_BOX,
) {
}

unsafe extern "system" fn list_clears_colour(
    _: *mut c_void,
    _: D3D12_CPU_DESCRIPTOR_HANDLE,
    _: *const f32,
    _: u32,
    _: *const windows::Win32::Foundation::RECT,
) {
}

unsafe extern "system" fn list_clears_depth(
    _: *mut c_void,
    _: D3D12_CPU_DESCRIPTOR_HANDLE,
    _: D3D12_CLEAR_FLAGS,
    _: f32,
    _: u8,
    _: u32,
    _: *const windows::Win32::Foundation::RECT,
) {
}

unsafe extern "system" fn list_close(_: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn list_reset(this: *mut c_void, _: *mut c_void, _: *mut c_void) -> HRESULT {
    // SAFETY: one of our lists, which live for ever.
    let list = unsafe { &*this.cast::<List>() };
    list.globals.lock().unwrap().clear();
    list.textures.lock().unwrap().clear();
    list.stamps.lock().unwrap().clear();
    list.told.lock().unwrap().clear();
    S_OK
}

/// The addresses of the ray tracing structures that views were made of, each with its slot.
static STRUCTURE_VIEWS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

unsafe extern "system" fn create_view(
    _: *mut c_void,
    _: *mut c_void,
    desc: *const D3D12_SHADER_RESOURCE_VIEW_DESC,
    at: D3D12_CPU_DESCRIPTOR_HANDLE,
) {
    // SAFETY: the caller's description, whose kind says which of the union it is.
    unsafe {
        let desc = &*desc;
        if desc.ViewDimension == D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE {
            let of = desc.Anonymous.RaytracingAccelerationStructure.Location;
            STRUCTURE_VIEWS.lock().unwrap().push((at.ptr, of));
        }
    }
}

pub(crate) fn structure_views() -> Vec<(usize, u64)> {
    STRUCTURE_VIEWS.lock().unwrap().clone()
}

unsafe extern "system" fn list_waits(_: *mut c_void, _: u32, _: *const D3D12_RESOURCE_BARRIER) {}

/// The ray tracing structures recorded: the list, the address built at and the instances.
static BUILDS: Mutex<Vec<(usize, u64, u32)>> = Mutex::new(Vec::new());

unsafe extern "system" fn list_builds(
    this: *mut c_void,
    desc: *const D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC,
    _: u32,
    _: *const D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC,
) {
    // SAFETY: the caller's description.
    let desc = unsafe { &*desc };
    BUILDS.lock().unwrap().push((this as usize, desc.DestAccelerationStructureData, desc.Inputs.NumDescs));
}

pub(crate) fn builds() -> Vec<(usize, u64, u32)> {
    BUILDS.lock().unwrap().clone()
}

/// The ray tracing structures copied: the list, the address written and the one read.
static STRUCTURE_COPIES: Mutex<Vec<(usize, u64, u64)>> = Mutex::new(Vec::new());

unsafe extern "system" fn list_copies(
    this: *mut c_void,
    to: u64,
    from: u64,
    _: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_COPY_MODE,
) {
    STRUCTURE_COPIES.lock().unwrap().push((this as usize, to, from));
}

pub(crate) fn structure_copies() -> Vec<(usize, u64, u64)> {
    STRUCTURE_COPIES.lock().unwrap().clone()
}

unsafe extern "system" fn list_kind(this: *mut c_void) -> D3D12_COMMAND_LIST_TYPE {
    // SAFETY: one of our lists, which live for ever.
    unsafe { &*this.cast::<List>() }.kind
}

unsafe extern "system" fn list_barrier(this: *mut c_void, n: u32, groups: *const D3D12_BARRIER_GROUP) {
    // SAFETY: as above; `n` groups stand at `groups`, each of its own count and kind.
    unsafe {
        let list = &*this.cast::<List>();
        for g in std::slice::from_raw_parts(groups, n as usize) {
            let count = g.NumBarriers as usize;
            if g.Type == D3D12_BARRIER_TYPE_TEXTURE {
                let of = std::slice::from_raw_parts(g.Anonymous.pTextureBarriers, count);
                list.textures.lock().unwrap().extend(of.iter().map(|t| {
                    let resource = t.pResource.as_ref().map_or(0, |r| r.as_raw() as usize);
                    (resource, [t.LayoutBefore.0 as u32, t.LayoutAfter.0 as u32], t.Flags.0 as u32, t.SyncBefore.0 as u32)
                }));
                continue;
            }
            assert_eq!(g.Type, D3D12_BARRIER_TYPE_GLOBAL, "a barrier the test does not know");
            let of = g.Anonymous.pGlobalBarriers.cast::<crate::barriers::Global>();
            list.globals.lock().unwrap().extend_from_slice(std::slice::from_raw_parts(of, count));
        }
    }
}

unsafe extern "system" fn there(_: *mut c_void) -> HRESULT {
    S_OK
}

unsafe extern "system" fn allocator_reset(_: *mut c_void) -> HRESULT {
    S_OK
}

fn new_list(kind: D3D12_COMMAND_LIST_TYPE, out: *mut *mut c_void) -> HRESULT {
    let list = Box::leak(Box::new(List { table: LIST.0.as_ptr().cast(), kind, globals: Mutex::default(), textures: Mutex::default(), stamps: Mutex::default(), told: Mutex::default() }));
    // SAFETY: the caller's pointer.
    unsafe { *out = (&raw mut *list).cast() };
    S_OK
}

unsafe extern "system" fn create_list(
    _: *mut c_void,
    _: u32,
    kind: D3D12_COMMAND_LIST_TYPE,
    _: *mut c_void,
    _: *mut c_void,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    new_list(kind, out)
}

unsafe extern "system" fn create_closed_list(
    _: *mut c_void,
    _: u32,
    kind: D3D12_COMMAND_LIST_TYPE,
    _: D3D12_COMMAND_LIST_FLAGS,
    _: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    new_list(kind, out)
}

/// The host of this process, for a test of its own.
static INSTALLED: OnceLock<Host> = OnceLock::new();

pub(super) fn installed() -> Option<&'static Host> {
    INSTALLED.get()
}

/// Makes [`host`] answer with stand-ins for the rest of the process: queues that write down what they are told, and a
/// device that makes lists. What is sent stays in the air, as nothing lands it.
pub(crate) fn install() -> &'static Host {
    let plain = |table: &'static Large| -> *mut c_void {
        Box::leak(Box::new([table.0.as_ptr() as usize])).as_mut_ptr().cast()
    };
    for kind in [crate::allocators::DIRECT, crate::allocators::COMPUTE] {
        for _ in 0..8 {
            // SAFETY: an object whose table is an allocator's.
            crate::allocators::stock(kind, unsafe { test_card::stand_in(plain(&ALLOCATOR)) });
        }
    }
    // SAFETY: an object whose table is a device's.
    let played = Played::new(unsafe { test_card::stand_in(plain(&DEVICE)) }, false, || {});
    CALLS.lock().unwrap().clear();
    assert!(INSTALLED.set(played.host).is_ok(), "one host a process");
    INSTALLED.get().unwrap()
}

/// [`install`], or the host that is there.
pub(crate) fn install_once() -> &'static Host {
    installed().unwrap_or_else(install)
}

/// Scratch memory for the next `lists` lists that ask for some. Its card address is the processor's.
pub(crate) fn scratch(lists: usize) {
    for _ in 0..lists {
        let memory = Vec::leak(vec![[0u64; 32]; SCRATCH_FIRST as usize / 256 + 1]);
        let data = (memory.as_mut_ptr() as usize).next_multiple_of(256);
        let chunk = Chunk { buffer: crate::heaps::stand_in::buffer(), data, gpu: data as u64, card: false };
        SPARE.lock().unwrap().give(chunk, SCRATCH_FIRST, u64::MAX);
    }
}

/// The card has run what is signalled on `queue`'s fence up to `value`.
pub(crate) fn reach(queue: usize, value: u64) {
    object_at(installed().unwrap().fences[queue].as_raw()).reached.fetch_max(value, Ordering::AcqRel);
}

/// The card has run all it was sent, and it has landed: the values it was to write are in memory, the title's fences
/// set and its lists gone.
pub(crate) fn land() {
    for (queue, value) in signalled().into_iter().enumerate() {
        reach(queue, value);
    }
    let landed = std::mem::take(&mut *line());
    for item in landed.line {
        match item {
            Late::Write(at, crate::queue::Written::Value(v), 8, _) => {
                // SAFETY: a value of the test's, which lives for ever.
                unsafe { &*(at as *const AtomicU64) }.store(v, Ordering::SeqCst);
            }
            Late::Write(..) => panic!("a write the test does not know"),
            Late::Signal(fence, value) => crate::fence::set(fence.as_this(), value),
            Late::Run(_) => {}
        }
    }
}

/// The values signalled last on the host queues' fences.
pub(crate) fn signalled() -> [u64; 2] {
    *installed().unwrap().submitted.lock().unwrap()
}

/// The value of the other queue's fence that `queue` was told to wait for last.
pub(crate) fn waited(queue: usize) -> u64 {
    installed().unwrap().waited.lock().unwrap()[queue]
}

/// The value of the other queue's fence that the title's waits have put `queue` behind.
pub(crate) fn ordered(queue: usize) -> u64 {
    installed().unwrap().ordered[queue].load(Ordering::Acquire)
}

/// The calls made on `queue` so far, each its place in the log and its lists.
pub(crate) fn calls(queue: usize) -> Vec<(usize, Vec<usize>)> {
    let calls = CALLS.lock().unwrap().clone();
    calls.into_iter().filter(|&(place, _)| queue_of(place) == queue).collect()
}

/// The global barriers list `list` was given since it was opened.
pub(crate) fn globals(list: usize) -> Vec<crate::barriers::Global> {
    // SAFETY: a list of ours, as every call's are.
    unsafe { &*(list as *const List) }.globals.lock().unwrap().clone()
}

/// The texture barriers list `list` was given since it was opened.
pub(crate) fn textures(list: usize) -> Vec<Layouts> {
    // SAFETY: as above.
    unsafe { &*(list as *const List) }.textures.lock().unwrap().clone()
}

/// The places in the log of `buffer`'s tiles, mapped or taken out.
pub(crate) fn tiles_of(buffer: &ID3D12Resource, mapped: bool) -> Vec<usize> {
    let buffer = buffer.as_raw() as usize;
    let log = LOG.lock().unwrap();
    let wanted = |t: &Told| matches!(*t, Told::Tile(b, _, m) if b == buffer && m == mapped);
    (0..log.len()).filter(|&i| wanted(&log[i].1)).collect()
}

/// The queue that was told what stands at `place`.
pub(crate) fn queue_of(place: usize) -> usize {
    LOG.lock().unwrap()[place].0
}

/// The waits `queue` was told, each a fence and its value. Every one names a signal that a
/// queue had been told already, so none stands for ever.
pub(crate) fn waits(queue: usize) -> Vec<(usize, u64)> {
    let log = LOG.lock().unwrap();
    let mut all = Vec::new();
    for (i, &(on, what)) in log.iter().enumerate() {
        let Told::Wait(fence, value) = what else { continue };
        assert!(signal_of(&log[..i], fence, value).is_some(), "a wait for a signal to come");
        if on == queue {
            all.push((fence, value));
        }
    }
    all
}

/// Calls of the queues with the line of flights locked.
pub(crate) fn line_locked() -> u64 {
    LINE_LOCKED.load(Ordering::Relaxed)
}

fn signal_of(log: &[(usize, Told)], fence: usize, value: u64) -> Option<usize> {
    log.iter().position(|&(_, t)| matches!(t, Told::Signal(f, v) if f == fence && v >= value))
}

/// Whether the card starts what stands at `later` in the log only after what stands at
/// `earlier`: that is ahead of it on its queue, or ahead of a signal that queue waits for.
pub(crate) fn behind(later: usize, earlier: usize) -> bool {
    let log = LOG.lock().unwrap();
    let mut seen = vec![false; log.len()];
    let mut open = vec![later];
    while let Some(at) = open.pop() {
        for i in (0..=at).filter(|&i| log[i].0 == log[at].0) {
            if std::mem::replace(&mut seen[i], true) {
                continue;
            }
            if let Told::Wait(fence, value) = log[i].1 {
                open.extend(signal_of(&log, fence, value));
            }
        }
    }
    later != earlier && seen[earlier]
}
