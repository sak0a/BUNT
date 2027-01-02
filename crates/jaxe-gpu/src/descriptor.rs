//! Descriptor heaps: zeroed memory, with handles that are plain addresses
//! (CPU and GPU alike, as on the console).
//!
//! Descriptor sizes: views 32 bytes and samplers 16, the size of RDNA 2's
//! image and sampler descriptors, so a title that copies descriptors itself
//! moves whole ones. Render target and depth views are ours alone; 128 bytes
//! leaves room for whatever stride a title assumes.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::object::{self, DESCRIPTOR_HEAP, E_INVALIDARG, HRESULT, Iid, Object, Table, This, guid};
use crate::resource::{Memory, PAGEABLE_IIDS};

pub mod copies;
pub(crate) mod host;
#[cfg(test)]
mod recorded_lists;
mod levels;
mod slots;
pub(crate) mod stage;

/// Offline translation as on a host whose view heap ends in the null slot
/// `null_slot`: the translator gets the two clamps the game sets from its
/// heap (`host::probe_view_limit`), the heap's null slot and the end of the
/// title's slots.
pub fn translate_as_host(null_slot: u32) {
    jaxe_shader::emit::set_view_heap_limit(null_slot);
    jaxe_shader::emit::set_view_title_limit(host::title_end(null_slot.saturating_add(1)));
}

const HEAP_IIDS: [Iid; 4] = [
    guid(
        0x8efb471d,
        0x616c,
        0x4f49,
        [0x90, 0xf7, 0x12, 0x7b, 0xb7, 0x63, 0xfa, 0x51],
    ),
    PAGEABLE_IIDS[0],
    PAGEABLE_IIDS[1],
    PAGEABLE_IIDS[2],
];

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct HeapDesc {
    kind: u32,
    count: u32,
    flags: u32,
    nodes: u32,
}

/// Newer titles (the title) pass the description followed by
/// memory of their own for the descriptors: an address and its size in
/// bytes, or a null address to have the heap allocate (inferred from the
/// title's call sites; older titles pass the plain description).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct Placement {
    address: u64,
    size: u64,
}

#[repr(C)]
pub(crate) struct Heap {
    object: Object,
    desc: HeapDesc,
    /// [`Heap::number`].
    number: usize,
    /// The first descriptor: in `memory`, or in the title's own memory.
    pub(crate) start: u64,
    memory: Option<Memory>,
    /// Shader-visible view and sampler heaps get a host heap with the same
    /// descriptor order when a draw first uses them (decision 0007, step
    /// 3); slots written before wait in `pending`. `None` once a refusal of
    /// the host's stands ([`Heap::made_host`]).
    host: std::sync::OnceLock<Option<host::HostHeap>>,
    pending: std::sync::Mutex<Pending>,
}

/// What a title heap keeps until its host heap is made.
#[derive(Default)]
struct Pending {
    /// The slots the title wrote.
    slots: Vec<u32>,
    /// The host refused the heap for want of memory: when it is asked again.
    refused: crate::oom::Pause,
}

impl Pending {
    /// Slot `index` of a heap of `count` was written. The slots' records are
    /// read when the host heap is made, so each is needed once: while the host
    /// refuses the heap the title writes on, and past twice the heap's slots
    /// the doubles go.
    fn note(&mut self, count: u32, index: u32) {
        self.slots.push(index);
        if self.slots.len() as u64 > 2 * u64::from(count) {
            self.slots.sort_unstable();
            self.slots.dedup();
        }
    }
}

pub(crate) fn heap<'a>(this: This) -> &'a Heap {
    // SAFETY: called from descriptor heap methods only.
    unsafe { &*this.cast::<Heap>() }
}

/// A number no heap had before.
fn heap_number() -> usize {
    static LAST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl Heap {
    /// Which heap of the title's this is, from 1, never given twice: what is
    /// noted of a heap past its life goes by this. Its address may be another
    /// heap's by then.
    pub(crate) fn number(&self) -> usize {
        self.number
    }

    /// Whether this is a sampler heap.
    pub(crate) fn samplers(&self) -> bool {
        self.desc.kind == SAMPLERS
    }

    /// The host heap, made on first use from what the title wrote so far.
    /// Made late because a host view heap the size of the title's
    /// costs over 100 MB of commit, which its boot needs for its page pool.
    pub(crate) fn host(&self) -> Option<&host::HostHeap> {
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        if self.desc.flags & SHADER_VISIBLE == 0 || !matches!(self.desc.kind, VIEWS_KIND | SAMPLERS)
        {
            return None;
        }
        self.made_host(crate::host::now_ms, || {
            host::HostHeap::new(self.samplers(), self.desc.count)
        })
    }

    /// [`Heap::host`] where there is none yet: made with `make`, from the
    /// slots written so far. Refused for want of memory it is asked for again
    /// at the times of [`crate::oom::Pause`], as every draw with this heap is
    /// dropped without it: kept for the run, as any other refusal is, one bad
    /// moment would leave the picture without them. (After LarpCity 983cd0a,
    /// `crates/larp-gpu/src/descriptor.rs`, GPL-3.0-or-later.)
    fn made_host(
        &self,
        now: impl Fn() -> u64,
        make: impl FnOnce() -> Result<host::HostHeap, windows::core::HRESULT>,
    ) -> Option<&host::HostHeap> {
        let step = u64::from(increment(self.desc.kind)?);
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        // (Another thread made it, or its refusal stands.)
        if let Some(h) = self.host.get() {
            return h.as_ref();
        }
        if pending.refused.on(now()) {
            return None;
        }
        let made = match make() {
            Ok(h) => {
                for &i in &pending.slots {
                    h.mirror(i, self.start + u64::from(i) * step, false);
                }
                Some(h)
            }
            Err(code) => {
                // (From the end of a slow try on.)
                if let Some(pause_ms) = pending.refused.refused(code, now()) {
                    tracing::warn!(
                        count = self.desc.count,
                        sampler = self.samplers(),
                        pause_ms,
                        "host descriptor heap: asked for again later, its draws are dropped meanwhile (JAXE_OOM_RETRY)"
                    );
                    return None;
                }
                None
            }
        };
        pending.slots = Vec::new();
        // A recorder can take the fast path as soon as the OnceLock is
        // initialized. Publish only after replaying the queued writes.
        self.host.get_or_init(|| made).as_ref()
    }

    /// Whether this heap has no host heap and may have one at the next ask:
    /// its making was refused for want of memory. Asked after [`Heap::host`]
    /// gave none.
    pub(crate) fn waits_for_host(&self) -> bool {
        self.desc.flags & SHADER_VISIBLE != 0
            && matches!(self.desc.kind, VIEWS_KIND | SAMPLERS)
            && !matches!(self.host.get(), Some(None))
    }

    /// The handle of descriptor `index` of this heap.
    pub(crate) fn handle(&self, index: u32) -> Option<u64> {
        let step = u64::from(increment(self.desc.kind)?);
        (index < self.desc.count).then(|| self.start + u64::from(index) * step)
    }

    /// The descriptor index of `handle` in this heap, if it lies in it.
    pub(crate) fn index(&self, handle: u64) -> Option<u32> {
        let step = u64::from(increment(self.desc.kind)?);
        let at = handle.checked_sub(self.start)?;
        let index = at / step;
        (index < u64::from(self.desc.count)).then_some(index as u32)
    }

    /// The handle past this heap's last descriptor (its start for a kind
    /// with no step, where [`Heap::index`] finds none). A handle at or past
    /// the start lies in the heap exactly when it is below this: for
    /// integers, floor((handle - start) / step) < count is
    /// handle - start < step * count. A run of handles from one that lies in
    /// the heap is so tested with no division.
    pub(crate) fn end(&self) -> u64 {
        increment(self.desc.kind).map_or(self.start, |step| {
            self.start + u64::from(step) * u64::from(self.desc.count)
        })
    }
}

const VIEWS_KIND: u32 = 0;
const SAMPLERS: u32 = 1;
const SHADER_VISIBLE: u32 = 1;

#[cfg(test)]
pub(crate) fn test_view_heap() -> Box<Heap> {
    Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc: HeapDesc {
            kind: VIEWS_KIND,
            count: 32,
            flags: SHADER_VISIBLE,
            nodes: 0,
        },
        number: heap_number(),
        start: 0,
        memory: None,
        host: Default::default(),
        pending: Default::default(),
    })
}

#[cfg(test)]
pub(crate) fn test_view_heap_with_records() -> Box<Heap> {
    test_view_heap_records(32)
}

#[cfg(test)]
pub(crate) fn test_view_heap_records(count: u32) -> Box<Heap> {
    test_heap_records(count, VIEWS_KIND)
}

#[cfg(test)]
pub(crate) fn test_sampler_heap(count: u32) -> Box<Heap> {
    test_heap_records(count, SAMPLERS)
}

#[cfg(test)]
fn test_heap_records(count: u32, kind: u32) -> Box<Heap> {
    let mut heap = test_view_heap();
    heap.desc.kind = kind;
    heap.desc.count = count;
    let memory = Memory::zeroed(heap.end() - heap.start, 64).unwrap();
    heap.start = memory.address();
    heap.memory = Some(memory);
    test_registered(&heap);
    heap
}

#[cfg(test)]
fn test_registered(heap: &Heap) {
    let at = std::ptr::from_ref(heap) as usize;
    shader_heaps_change(|heaps| heaps.push((heap.start, heap.end(), at)));
}

/// A view heap whose host heap has as many dynamic slots as it has slots.
#[cfg(test)]
pub(crate) fn test_view_heap_with_host() -> Box<Heap> {
    let heap = test_view_heap_with_records();
    assert!(heap.host.set(Some(host::HostHeap::stand_in(heap.desc.count))).is_ok());
    heap
}

/// Makes view heaps of `count` slots, one after another, whose records lie in
/// the same place of the title's memory, which stays when a heap goes.
#[cfg(test)]
pub(crate) fn test_view_heaps_in_one_place(count: u32) -> impl Fn() -> Box<Heap> {
    let first = test_view_heap_records(count);
    let start = first.start;
    let memory = Box::leak(first).memory.take();
    std::mem::forget(memory);
    shader_heaps_change(|heaps| heaps.retain(|&(from, _, _)| from != start));
    move || {
        let mut heap = test_view_heap();
        heap.desc.count = count;
        heap.start = start;
        assert!(heap.host.set(Some(host::HostHeap::stand_in(count))).is_ok());
        test_registered(&heap);
        heap
    }
}

/// The title releases `heap`, and the next one it makes is given its address.
#[cfg(test)]
pub(crate) fn test_next_heap_at(heap: &mut Heap) {
    let mut next = test_view_heap_with_host();
    let elsewhere = std::ptr::from_ref(next.as_ref()) as usize;
    shader_heaps_change(|heaps| heaps.retain(|&(_, _, at)| at != elsewhere));
    // (What was `heap` is dropped from `next`'s place, unregistered there.)
    let here = std::ptr::from_ref(&*heap) as usize;
    shader_heaps_change(|heaps| heaps.retain(|&(_, _, at)| at != here));
    std::mem::swap(heap, &mut *next);
    test_registered(heap);
}

/// Shader-visible heaps by address range, for mirroring descriptor writes:
/// start, end, heap. Changed when a heap is made or dropped, and held by
/// [`release_dynamic`] over its use of one.
static SHADER_HEAPS: std::sync::RwLock<Vec<(u64, u64, usize)>> = std::sync::RwLock::new(Vec::new());

/// [`SHADER_HEAPS`] as of its last change, for [`shader_slot`]: every
/// recording thread asks at every descriptor the title writes, and a lock's
/// count, even one only read, is a line of memory they pass between them. A
/// list is published whole and stays for the run (a reader may be in it):
/// one for each heap made or dropped, a few a run. A reader in an older
/// list may find a heap dropped since, where the lock had the drop wait for
/// it: only for a descriptor the title writes into a heap it is releasing,
/// whose callers used the heap past the lock as well.
static SHADER_HEAPS_READ: std::sync::atomic::AtomicPtr<Vec<(u64, u64, usize)>> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Changes [`SHADER_HEAPS`] by `f` and publishes it.
fn shader_heaps_change(f: impl FnOnce(&mut Vec<(u64, u64, usize)>)) {
    let mut heaps = SHADER_HEAPS.write().unwrap_or_else(|e| e.into_inner());
    f(&mut heaps);
    let read = Box::leak(Box::new(heaps.clone()));
    SHADER_HEAPS_READ.store(read, std::sync::atomic::Ordering::Release);
}

/// The shader-visible heap holding `handle`, and the descriptor's index.
fn shader_slot<'a>(handle: u64) -> Option<(&'a Heap, u32)> {
    // SAFETY: null, or a list published for the run.
    let heaps = unsafe {
        SHADER_HEAPS_READ
            .load(std::sync::atomic::Ordering::Acquire)
            .as_ref()
    }?;
    let &(_, _, at) = heaps
        .iter()
        .find(|&&(start, end, _)| (start..end).contains(&handle))?;
    // SAFETY: a heap is in the list until it is dropped, and the title
    // writes no descriptor into a heap it is releasing ([`SHADER_HEAPS_READ`]).
    let heap = unsafe { &*(at as *const Heap) };
    Some((heap, heap.index(handle)?))
}

/// Makes the host descriptor for what the title wrote at `handle`, if it
/// is in a shader-visible heap.
fn mirror(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    // The host heap is there (it is published once, after the writes that
    // waited were replayed, [`Heap::host`]): nothing waits, and the lock
    // over the waiting writes is not taken.
    if let Some(host) = heap.host.get() {
        if let Some(host) = host {
            host.mirror_by(index, handle, by);
        }
        return;
    }
    let mut pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        None => pending.note(heap.desc.count, index),
        Some(host) => {
            drop(pending);
            if let Some(host) = host {
                host.mirror_by(index, handle, by);
            }
        }
    }
}

/// Makes the host slot for the record at `handle` now, inside a
/// submission's drain (`crate::texevents`: after the copy of what it shows
/// is submitted, or once a slot held on what it showed may show it, or its
/// hold ended), or, on the thread that does it, as `crate::slotfree` gives
/// a freed slot back to the title's pool
/// (`crate::texevents::slot_returning`: its record names no view, and the
/// slot is made null).
pub(crate) fn mirror_now(handle: u64) {
    mirror(handle, host::By::Drain);
}

/// The title is about to give the view slot at `handle` back to its pool
/// of single views (`desc_view_pool_free`), which has not run yet: what the
/// slot showed of the texture registry is over (`crate::texevents`
/// `slot_freed`), told before the free because the pool gives the slot to
/// the next view made on any thread.
pub fn view_slot_freeing(handle: u64) {
    crate::texevents::slot_freed(handle);
}

/// The title gave the view slot at `handle` back to its pool of single
/// views (`desc_view_pool_free`), with no device call, and the first word
/// of the slot's record, where our tag is, was cleared for it
/// (`crate::slotfree`, which holds the slot back from the pool and lets the
/// title's function store the free list's link there later). The record
/// names no view from there on ([`view`]), and this is the only word of
/// it: what keeps, from pass to pass, what a slot
/// holding a buffer view reads (`crate::draw`'s pass over the buffer views
/// shaders pick by index) is told the slot changed. But not while the slot is
/// held back: lists that run, or are written and not yet sent, still pick it,
/// and it keeps what it shows for them until [`view_slot_returning`].
pub fn view_slot_freed(handle: u64) {
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        if !crate::slotfree::active() {
            host.buffer_slot_freed(index);
        }
    }
}

/// `crate::slotfree` is about to give the view slot at `handle` back to
/// the title's pool: a host slot that still holds a host resource is made
/// from its record, which names no view (null), and lets the resource go.
/// The lists that could pick the slot by an index have run by then, which
/// is all the slot held the resource for, and no view is written in it
/// until the pool has it again. Registry holds refresh the slot before
/// releasing their texture. Otherwise a texture object could stay held until the pool handed the
/// slot out again. The title releases every render-size target at a change
/// of its settings and makes the new ones while the old slots still wait
/// here, so in other slots, and the old targets' memory stayed.
pub(crate) fn view_slot_returning(handle: u64) {
    if crate::texevents::slot_returning(handle) {
        return;
    }
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        // The published host is already known here. Also a slot without a
        // retained resource: a buffer view in it leaves the sets with it.
        host.mirror_by(index, handle, host::By::Drain);
    }
}

/// [`view_slot_returning`] for a caller that may hold any lock of the
/// layer's: `false`, and nothing was done, where that would mean to wait for
/// the heap's ([`host::HostHeap::try_return`]). `returning` comes first if it
/// is done.
pub(crate) fn view_slot_returning_now(handle: u64, returning: impl FnOnce()) -> bool {
    let Some((heap, index)) = shader_slot(handle) else {
        // Its heap is gone.
        returning();
        crate::texevents::slot_returning_by(handle, || {});
        return true;
    };
    let host = heap.host.get().and_then(Option::as_ref);
    host.is_some_and(|host| host.try_return(index, handle, returning))
}

/// Makes the host slot for the record at `handle` again, whatever it was
/// made from (`crate::rt`: a structure view whose top level was built
/// since; a submission's drain: a slot that shows a loaded handle whose
/// levels it sent), as `by` makes it.
pub(crate) fn remake(handle: u64, by: host::By) {
    let Some((heap, index)) = shader_slot(handle) else {
        return;
    };
    if let Some(Some(host)) = heap.host.get() {
        host.remake(index, handle, by);
    }
}

/// The title address of the top level that the structure view at `handle`
/// names, if a shader-visible heap holds one there.
pub(crate) fn structure_view_at(handle: u64) -> Option<u64> {
    shader_slot(handle)?;
    view(handle).as_ref().and_then(structure_address)
}

/// The title address of the top level a structure view (a shader view of
/// dimension 11, `D3D12_SRV_DIMENSION_RAYTRACING_ACCELERATION_STRUCTURE`)
/// names: description words 4 and 5.
pub(crate) fn structure_address(view: &View) -> Option<u64> {
    match view {
        View::Shader(_, Some(d)) if d[1] == 11 => Some(u64::from(d[4]) | u64::from(d[5]) << 32),
        _ => None,
    }
}

/// Makes the host slot behind `handle` null if it shows `texture`, a
/// texture whose memory the title released, at the end of the slot's
/// linger (`crate::texevents::lingered`), and the linger is still over
/// (`host::HostHeap::unmake_shown`). True if it did.
pub(crate) fn unmake_shown(
    handle: u64,
    texture: &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
) -> bool {
    let Some((heap, index)) = shader_slot(handle) else {
        return false;
    };
    match heap.host.get() {
        Some(Some(host)) => {
            host.unmake_shown(index, handle, texture) && !placed_again(host, index, handle)
        }
        _ => false,
    }
}

/// Makes slot `index` (title slot `handle`), null since the end of its linger,
/// of the texture the title placed meanwhile where its record says; whether
/// there is one. `JAXE_COPIED_VIEW_REMAKE=0`: never.
///
/// A record of placed memory names its description and address alone. A
/// texture released and placed again there, streamed out and in, has the
/// record it had, so a copy of it into this slot, from a heap of the title's
/// own, is no change ([`host::HostHeap::mirror_by`]) and the slot goes on
/// showing the released texture. The console's shows what lies there. Null,
/// it stayed so until the title wrote another record in it: a texture shaders
/// pick by its index was black. (A record the title creates in the slot is
/// made in any case, [`placed_record`], [`event_record`]. After recompdev,
/// tequila c0c52ee5, `crates/larp-gpu/src/descriptor.rs`, GPL-3.0-or-later.)
///
/// As any slot that shows nothing it is held until the texture's copy has
/// run (`crate::texevents::hold`), and the drain makes it then.
fn placed_again(host: &host::HostHeap, index: u32, handle: u64) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let label = "slots of a released texture are made of the one placed there since";
    if !crate::perf_flags::env_bool(&ON, "JAXE_COPIED_VIEW_REMAKE", label) {
        return false;
    }
    let there = view(handle)
        .is_some_and(|v| crate::texevents::takes(&v) && crate::texevents::lookup(&v).is_ok());
    if there {
        host.mirror_by(index, handle, host::By::Drain);
        static MADE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n.is_power_of_two() {
            tracing::info!(
                n,
                slot = format_args!("{handle:#x}"),
                "views: a slot of a released texture made of the one placed there since (said at 1, 2, 4, 8 ...)"
            );
        }
    }
    there
}

/// The heap of that [`Heap::number`] in `heaps` ([`SHADER_HEAPS`], locked by
/// the caller), if the title has it still.
fn numbered(heaps: &[(u64, u64, usize)], number: usize) -> Option<&Heap> {
    heaps
        .iter()
        // SAFETY: registered heaps are live (removed when dropped, which waits
        // for the caller's lock).
        .map(|&(_, _, at)| unsafe { &*(at as *const Heap) })
        .find(|heap| heap.number() == number)
}

/// Gives back dynamic slots, `(heap, first, count)` each, of the host heaps
/// behind the title heaps of those numbers ([`Heap::number`]). Those of a heap
/// that is gone went with it: a later one, wherever it lies, numbers its own.
pub(crate) fn release_dynamic_batch(ranges: &[(usize, u32, u32)]) {
    if ranges.is_empty() {
        return;
    }
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    // Fast path: 1 heap is by far the common case.
    let mut handled: [usize; 4] = [0; 4];
    let mut handled_len = 0usize;
    let mut overflow: Vec<usize> = Vec::new();
    for &(heap, _, _) in ranges {
        if handled[..handled_len].contains(&heap) || overflow.contains(&heap) {
            continue;
        }
        if handled_len < handled.len() {
            handled[handled_len] = heap;
            handled_len += 1;
        } else {
            overflow.push(heap);
        }
        if let Some(Some(host)) = numbered(&heaps, heap).and_then(|h| h.host.get()) {
            host.release_batch(ranges, heap);
        }
    }
}

/// [`release_dynamic_batch`] of one range.
pub(crate) fn release_dynamic(heap: usize, first: u32, n: u32) {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    if let Some(Some(host)) = numbered(&heaps, heap).and_then(|h| h.host.get()) {
        host.release(first, n);
    }
}

/// Drops the mirrors of released views into a superseded alias pool. The
/// submitter has drained the previous flights and holds the submission lock.
pub(crate) fn reclaim_pool_views(before: u64, ended: Option<&[u32]>) -> usize {
    let heaps = SHADER_HEAPS.read().unwrap_or_else(|e| e.into_inner());
    heaps
        .iter()
        .filter_map(|&(_, _, h)| {
            // SAFETY: registered heaps are live under the registry's read lock.
            unsafe { &*(h as *const Heap) }.host.get()?.as_ref()
        })
        .map(|host| host.reclaim_pool_views(before, ended))
        .sum()
}

impl Drop for Heap {
    fn drop(&mut self) {
        let at = std::ptr::from_ref::<Heap>(self) as usize;
        shader_heaps_change(|heaps| heaps.retain(|&(_, _, h)| h != at));
        // Both caches are keyed by the host heap's address, which a later
        // heap may be given: they go with this one (upstream #1836). Kept, a
        // new heap at the address would read this one's passes and slots,
        // and a stale run base could write past a smaller heap's end.
        if let Some(Some(host)) = self.host.get() {
            crate::draw::forget_heap(host);
            crate::memory::forget_heap(host);
        }
        if heap_retired()
            && let Some(Some(host)) = self.host.take()
        {
            crate::host::retire(host);
        }
    }
}

/// `JAXE_HEAP_RETIRE` (on by default; `0`: off): the host heap of a title heap
/// that goes is let go once the submissions running have finished. The lists
/// hold the descriptors themselves, but not what its slots show: shaders index
/// the heap, and nothing says which slots a list on the card reads. Let go at
/// once, a texture or a buffer shown nowhere else went under its reads. (After
/// Mandy 1507ab17 and ea023368, `crates/leonida-gpu/src/descriptor.rs`, by way
/// of DismalWraps' Palmline 3877a16, GPL-3.0-or-later.)
fn heap_retired() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "JAXE_HEAP_RETIRE", "view heaps let go behind the submissions running")
}

/// Bytes per descriptor, by heap type (views, samplers, render targets,
/// depth).
fn increment(kind: u32) -> Option<u32> {
    [32, 16, 128, 128].get(kind as usize).copied()
}

/// Device method.
pub(crate) extern "system" fn increment_size(_: This, kind: u32) -> u32 {
    increment(kind).unwrap_or(0)
}

/// What our render target views hold: the resource and the view
/// description, turned into a host view when a command uses them.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct RtvRecord {
    tag: u32,
    described: u32,
    pub(crate) resource: This,
    desc: [u32; 6],
}
// SAFETY: plain words; `resource` is a title object's address, never
// followed through the record itself (a draw state keeps the records of
// the targets it set, and spare states are shared between threads).
unsafe impl Send for RtvRecord {}
const RTV_TAG: u32 = u32::from_le_bytes(*b"vRTV");
const _: () = assert!(size_of::<RtvRecord>() <= 112);

impl RtvRecord {
    /// A recorded view as plain words, zeros for none.
    pub(crate) fn words(view: Option<Self>) -> [u64; 5] {
        // SAFETY: plain words of the same size, no padding.
        view.map_or([0; 5], |v| unsafe { std::mem::transmute::<Self, [u64; 5]>(v) })
    }

    /// The view [`Self::words`] was given.
    pub(crate) fn from_words(words: [u64; 5]) -> Option<Self> {
        // SAFETY: plain words of the same size.
        let view = unsafe { std::mem::transmute::<[u64; 5], Self>(words) };
        (view.tag != 0).then_some(view)
    }

    /// The view description in the host's type (the same layout).
    pub(crate) fn desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_RENDER_TARGET_VIEW_DESC> {
        const TEXTURE_2D: u32 = 4;
        self.host_desc(TEXTURE_2D)
    }

    /// The depth view description in the host's type (the same layout).
    pub(crate) fn depth_desc(
        &self,
    ) -> Option<windows::Win32::Graphics::Direct3D12::D3D12_DEPTH_STENCIL_VIEW_DESC> {
        const TEXTURE_2D: u32 = 3;
        self.host_desc(TEXTURE_2D)
    }

    /// What the view shows, as the title described it: its format (0: not said), the level and the
    /// array slices or depth slices (all of them without a description). `depth`: a depth view.
    pub(crate) fn shows(&self, depth: bool) -> (i32, u32, u32) {
        if self.described == 0 {
            let format = crate::resource::view_format(self.resource).unwrap_or(0);
            return (format as i32, 0, 1);
        }
        // (A depth view has its flags ahead of the level. Kinds of a render target view: 4 a texture,
        // 5 an array, 6 and 7 the same in samples, which have no level, 8 a volume; of a depth view
        // one less.)
        let kind = self.desc[1] + u32::from(depth);
        let at = &self.desc[2 + usize::from(depth)..];
        let (level, slices) = match kind {
            5 | 8 => (at[0], at[2]),
            7 => (0, at[1]),
            6 => (0, 1),
            _ => (at[0], 1),
        };
        (crate::resource::pc_format(self.desc[0]) as i32, level, slices)
    }

    /// The description words as a host type, the format as the host has it.
    /// Without one, a typeless host copy gets a 2D view (`dimension`) in
    /// the title's format, which the host needs spelled out.
    fn host_desc<T>(&self, dimension: u32) -> Option<T> {
        assert!(size_of::<T>() <= size_of::<[u32; 6]>());
        let mut words = if self.described != 0 {
            self.desc
        } else {
            [
                crate::resource::view_format(self.resource)?,
                dimension,
                0,
                0,
                0,
                0,
            ]
        };
        // A target or depth view: of a target, in its stand-in format.
        words[0] = crate::resource::target_format(crate::resource::pc_format(words[0]));
        // SAFETY: both host view descriptions are 24 bytes in this layout.
        Some(unsafe { (&raw const words).cast::<T>().read_unaligned() })
    }
}

/// Device method: records the view at `handle` (descriptor memory).
pub(crate) extern "system" fn create_rtv(
    _: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    if handle == 0 {
        return;
    }
    // SAFETY: the title passes a description or null.
    let described = unsafe { desc.as_ref() };
    let record = RtvRecord {
        tag: RTV_TAG,
        described: u32::from(described.is_some()),
        resource,
        desc: described.copied().unwrap_or_default(),
    };
    // SAFETY: the handle is a descriptor slot, at least 112 bytes.
    unsafe { (handle as *mut RtvRecord).write_unaligned(record) };
}

/// Device method: a depth view, recorded as render target views are.
pub(crate) extern "system" fn create_dsv(
    this: This,
    resource: This,
    desc: *const [u32; 6],
    handle: u64,
) {
    create_rtv(this, resource, desc, handle);
    if handle != 0 {
        // SAFETY: just written by `create_rtv`.
        unsafe { (handle as *mut u32).write_unaligned(DSV_TAG) };
    }
}
const DSV_TAG: u32 = u32::from_le_bytes(*b"vDSV");

/// A shader view or sampler as the title described it (descriptions in the
/// host's layout, kept as words), for the host to build its own from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum View {
    /// Constant buffer: GPU address and size.
    Constant(u64, u32),
    /// Shader resource: resource, description (none: the resource's own).
    Shader(usize, Option<[u32; 10]>),
    /// Unordered access: resource, counter resource, description.
    Unordered(usize, usize, Option<[u32; 10]>),
    Sampler([u32; 13]),
    /// The console's own sampler description: flags, filters per axis,
    /// addressing, LOD and anisotropy settings, border color, then
    /// console-only tuning words.
    ConsoleSampler([u32; 27]),
    /// A view of memory without a resource object: whether it is unordered
    /// access, the resource description, then the view's (the plain one
    /// followed by the memory address and console fields).
    Placed(bool, [u32; 14], [u32; 16]),
}

impl View {
    /// Whether the view reads buffer memory (constant buffers, buffer views
    /// of resources or of memory): such views get host slots only for
    /// draws. So does an unordered-access view of a texture the title
    /// placed, which gets no host view on any path (`host::make`).
    pub(crate) fn is_buffer(&self) -> bool {
        const BUFFER: u32 = 1;
        match self {
            // A shader view of a texture the title placed has its host
            // texture whenever its record is there: the registry's
            // (`crate::texevents`), or the texture of the object at its
            // memory (`host::placed_texture`), whose bytes come at that
            // object's statements or from the card. Its slot is made at
            // the write.
            View::Placed(unordered, resource, _) => *unordered || resource[0] == BUFFER,
            View::Constant(..) => true,
            View::Shader(r, _) | View::Unordered(r, _, _) => {
                crate::resource::buffer_bytes(*r as This).is_some()
            }
            View::Sampler(_) | View::ConsoleSampler(_) => false,
        }
    }
}

/// Every distinct view in use; a descriptor holds a tag, an index into it
/// and the entry's generation, which survive titles copying descriptors as
/// bytes. A view of a resource lives as long as the resource: when the
/// title releases it, its entries are freed for reuse under a new
/// generation, so descriptors (and host slots made from them) naming the
/// old one go stale instead of naming whatever is made at the same address
/// next.
///
/// Views without a resource object have nothing that releases them, and a
/// title copies descriptors as bytes, so nothing says when the last
/// descriptor naming an entry is gone: such entries were kept for the run.
/// The title writes some 14,000 constant buffer views a frame,
/// each at the address its constants have that frame: 2,450,139 entries
/// after four minutes of play, 1,047 MB with the index, and 11,000 more
/// every second. So the two kinds that carry an address are not
/// entries any more: their records name them whole ([`constant_words`],
/// [`placed_words`]), and the table holds only what is bounded: views of
/// resource objects (freed with the resource), samplers (as many as there
/// are sampler states), and the shapes of placed views (their descriptions
/// without the address: as many as the title has kinds of textures and
/// sizes of buffers, however often it moves them).
struct Views {
    /// Each entry's view and generation.
    list: Vec<(View, u32)>,
    index: std::collections::BTreeMap<View, u32>,
    /// Entries naming each resource.
    by_resource: std::collections::BTreeMap<usize, Vec<u32>>,
    free: Vec<u32>,
    /// Table entries of views with no resource, oldest first
    /// ([`Views::entry`]). A placed view that no longer fits in a record
    /// becomes one of these, and nothing else ever frees it.
    ownerless: std::collections::VecDeque<(u32, u32)>,
    /// How many shapes of views of placed memory there are
    /// ([`SHAPE_PAGES`]; the number of each: [`SHAPE_INDEX`]).
    shapes: usize,
}

static VIEWS: std::sync::Mutex<Views> = std::sync::Mutex::new(Views {
    list: Vec::new(),
    index: std::collections::BTreeMap::new(),
    by_resource: std::collections::BTreeMap::new(),
    free: Vec::new(),
    ownerless: std::collections::VecDeque::new(),
    shapes: 0,
});
const VIEW_TAG: u32 = u32::from_le_bytes(*b"vVIE");

/// A record is the tag and two words, `i` and `generation` (the host keeps
/// them as one 64-bit key per slot). The top two bits of `generation` say
/// what the other 62 bits are: 0, entry `i` of the table at that
/// generation; [`CONSTANT`], a constant buffer view, whole; [`PLACED`], a
/// view of placed memory: its address and the number of its shape; [`MIP`],
/// a view of a mip handle (`crate::mips`): the handle's generation and
/// index ([`crate::mips::RECORD_BITS`], in the place of the address) and
/// the number of its shape.
const KIND_SHIFT: u32 = 30;
/// Table generations stay below the kind bits (and above 0).
const GENERATIONS: u32 = (1 << KIND_SHIFT) - 1;
const CONSTANT: u32 = 1;
const PLACED: u32 = 2;
const MIP: u32 = 3;
/// Bits of a constant buffer view's address in its record: any address a
/// program can have. The 15 bits above them are its size.
const CONSTANT_ADDRESS_BITS: u32 = 47;
/// Bits of a placed view's address in its record: placed memory is title
/// memory, which lies below 1 TiB. The 22 bits above them number its shape.
const PLACED_ADDRESS_BITS: u32 = 40;
const SHAPES: usize = 1 << (62 - PLACED_ADDRESS_BITS);

/// A view of placed memory without its address: whether it is unordered
/// access, the resource description, and the view's words but the two that
/// hold the address (10 and 11).
type Shape = (bool, [u32; 14], [u32; 14]);

/// The shapes by number, in pages made as the numbers reach them. A shape
/// is written once, under [`VIEWS`]' lock, before any record names its
/// number, and stays: a record's shape is read with no lock ([`shape_at`]).
static SHAPE_PAGES: [std::sync::OnceLock<Box<[std::sync::OnceLock<Shape>]>>; SHAPES / SHAPE_PAGE] =
    [const { std::sync::OnceLock::new() }; SHAPES / SHAPE_PAGE];
const SHAPE_PAGE: usize = 1 << 10;

/// The generation of each entry of [`Views::list`], for who asks with no
/// lock whether a record still names a view ([`entry_lives`]). In pages made
/// as the numbers reach them, and written under [`VIEWS`]' lock at every
/// change. An entry past the last page has none here: nothing is known of it.
static ENTRY_PAGES: [std::sync::OnceLock<Box<[std::sync::atomic::AtomicU32]>>; 1 << 10] =
    [const { std::sync::OnceLock::new() }; 1 << 10];
const ENTRY_PAGE: usize = 1 << 12;

/// Entry `i` is of `generation` from now on. Called with [`VIEWS`] locked.
fn entry_is(i: u32, generation: u32) {
    use std::sync::atomic::{AtomicU32, Ordering};
    let (page, at) = (i as usize / ENTRY_PAGE, i as usize % ENTRY_PAGE);
    if let Some(page) = ENTRY_PAGES.get(page) {
        let page = page.get_or_init(|| (0..ENTRY_PAGE).map(|_| AtomicU32::new(0)).collect());
        page[at].store(generation, Ordering::Release);
    }
}

/// Whether the record words `i` and `generation` name a view ([`view_at`] finds
/// one), asked with no lock. `false` also where that is not known.
fn entry_lives(i: u32, generation: u32) -> bool {
    match generation >> KIND_SHIFT {
        0 => ENTRY_PAGES
            .get(i as usize / ENTRY_PAGE)
            .and_then(|page| page.get())
            .is_some_and(|page| {
                page[i as usize % ENTRY_PAGE].load(std::sync::atomic::Ordering::Acquire) == generation
            }),
        CONSTANT => true,
        _ => shape_at((payload(i, generation) >> PLACED_ADDRESS_BITS) as usize).is_some(),
    }
}

/// Whether the record of that `generation` may be a view of placed memory or of
/// a mip handle.
fn may_be_placed(generation: u32) -> bool {
    generation >> KIND_SHIFT >= PLACED
}

/// The shape numbered `n`.
fn shape_at(n: usize) -> Option<&'static Shape> {
    SHAPE_PAGES
        .get(n / SHAPE_PAGE)?
        .get()?
        .get(n % SHAPE_PAGE)?
        .get()
}

/// The shapes' numbers by their words' hash ([`shape_hash`]), read with no
/// lock: at the place a hash begins and the places after it, a shape's
/// number and one; 0 ends the search. A place is stored once, under
/// [`VIEWS`]' lock, after its shape is in its page. Twice as many places as
/// shapes, so a search ends. (The shapes are as many as the title has sizes
/// of buffers bound by address, hundreds of thousands in a session, and a
/// thread's own list holds few of them: what it does not hold is found
/// here, without the lock every recording thread would wait for.)
static SHAPE_INDEX: [std::sync::atomic::AtomicU32; SHAPES * 2] =
    [const { std::sync::atomic::AtomicU32::new(0) }; SHAPES * 2];

/// A shape's hash: its low bits place it in a thread's [`SHAPE_NUMBERS`],
/// its high bits in [`SHAPE_INDEX`]. Four words a step, as it is made at
/// every view of placed memory the title creates.
fn shape_hash(shape: &Shape) -> u64 {
    let mut words = [0u32; 28];
    words[..14].copy_from_slice(&shape.1);
    words[14..].copy_from_slice(&shape.2);
    let two = |lo: u32, hi: u32| u64::from(lo) | u64::from(hi) << 32;
    let mut h = u64::from(shape.0);
    for &[a, b, c, d] in words.as_chunks::<4>().0 {
        let product = u128::from(two(a, b) ^ 0x9E37_79B9_7F4A_7C15)
            * u128::from(two(c, d) ^ h ^ 0xC2B2_AE3D_27D4_EB4F);
        h = product as u64 ^ (product >> 64) as u64;
    }
    h
}

/// The number of `shape`, whose hash is `h`, from [`SHAPE_INDEX`]; the
/// place for its number if it has none.
fn shape_indexed(shape: &Shape, h: u64) -> Result<u32, usize> {
    const _: () = assert!((SHAPES * 2).is_power_of_two());
    let mut at = (h >> (64 - (SHAPES * 2).trailing_zeros())) as usize;
    loop {
        match SHAPE_INDEX[at].load(std::sync::atomic::Ordering::Acquire) {
            0 => return Err(at),
            n if shape_at(n as usize - 1) == Some(shape) => return Ok(n - 1),
            _ => at = (at + 1) % (SHAPES * 2),
        }
    }
}

/// Places of a thread's [`SHAPE_NUMBERS`].
const SHAPE_NUMBERS_KEPT: usize = 1 << 9;

/// Shapes numbered, by where the number was had: the thread's own list,
/// [`SHAPE_INDEX`], under [`VIEWS`]' lock (diagnostics builds).
#[cfg(feature = "diagnostics")]
static SHAPES_NUMBERED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// The report's line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn shapes_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    let [own, indexed, locked] =
        [0, 1, 2].map(|i| SHAPES_NUMBERED[i].swap(0, Relaxed) as f64 / frames);
    tracing::debug!(
        "  placed views' shapes numbered per frame: {own:.0} from the thread's own list, {indexed:.0} from the index, \
         {locked:.1} under the views' lock"
    );
}

thread_local! {
    /// The numbers of the shapes the thread named last, each at the place
    /// its words hash to: a shape's number never changes, so the title's
    /// creates of placed views mostly find it here, with no lock.
    static SHAPE_NUMBERS: std::cell::RefCell<Vec<Option<(Shape, u32)>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The number of `shape` ([`Views::shape`]): from the thread's own list
/// where it is there, else from [`SHAPE_INDEX`], and under [`VIEWS`]' lock
/// only for a shape that has none yet.
fn shape_number(shape: Shape) -> Option<u32> {
    #[cfg(feature = "diagnostics")]
    let had = |by: usize| SHAPES_NUMBERED[by].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let h = shape_hash(&shape);
    let at = h as usize % SHAPE_NUMBERS_KEPT;
    let known = SHAPE_NUMBERS.with_borrow(|kept| match kept.get(at) {
        Some(Some((s, n))) if *s == shape => Some(*n),
        _ => None,
    });
    if known.is_some() {
        #[cfg(feature = "diagnostics")]
        had(0);
        return known;
    }
    let n = match shape_indexed(&shape, h) {
        Ok(n) => {
            #[cfg(feature = "diagnostics")]
            had(1);
            n
        }
        Err(_) => {
            #[cfg(feature = "diagnostics")]
            had(2);
            VIEWS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .shape(shape, h)?
        }
    };
    SHAPE_NUMBERS.with_borrow_mut(|kept| {
        if kept.is_empty() {
            kept.resize(SHAPE_NUMBERS_KEPT, None);
        }
        kept[at] = Some((shape, n));
    });
    Some(n)
}

/// Views named whole in their records since the start: constant buffer
/// views, views of placed memory (for the memory line of a diagnostics
/// build; the title's recording threads name tens of thousands a frame,
/// and a count all of them write is a line of memory they pass between
/// them).
#[cfg(feature = "diagnostics")]
static NAMED_WHOLE: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// The two record words of the 62 bits `payload` of kind `kind`.
fn kind_words(kind: u32, payload: u64) -> [u32; 2] {
    [payload as u32, kind << KIND_SHIFT | (payload >> 32) as u32]
}

/// The 62 bits two record words carry beside their kind.
fn payload(i: u32, generation: u32) -> u64 {
    u64::from(generation & GENERATIONS) << 32 | u64::from(i)
}

/// The record words that name the constant buffer view of `size` bytes at
/// `address` whole; `None` if they cannot: an address past 47 bits, or a
/// size of 16 KiB or more that is no multiple of 256 or reaches 4 MiB (the
/// size has 15 bits: bytes below 16 KiB, else units of 256 bytes). Such a
/// view is a table entry.
fn constant_words(address: u64, size: u32) -> Option<[u32; 2]> {
    if address >> CONSTANT_ADDRESS_BITS != 0 {
        return None;
    }
    let code = if size < 1 << 14 {
        u64::from(size)
    } else if size.is_multiple_of(256) && size >> 8 < 1 << 14 {
        1 << 14 | u64::from(size >> 8)
    } else {
        return None;
    };
    Some(kind_words(
        CONSTANT,
        code << CONSTANT_ADDRESS_BITS | address,
    ))
}

/// The constant buffer view [`constant_words`] named.
fn constant_of(i: u32, generation: u32) -> View {
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 {
        code
    } else {
        (code & 0x3fff) << 8
    };
    View::Constant(payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size)
}

/// Zeroes struct padding and unused union tail words in a placed view
/// description so uninitialized stack bytes from the title do not create
/// distinct [`Shape`] entries for identical views.
fn normalize_placed_desc(unordered: bool, desc: &[u32; 16]) -> [u32; 16] {
    let mut out = [0u32; 16];
    let used = if unordered {
        match desc[1] {
            1 => 9,  // Buffer (words 0..9; word 9 is tail padding)
            2 => 3,  // Texture1D
            3 => 5,  // Texture1DArray
            4 => 4,  // Texture2D
            5 => 6,  // Texture2DArray
            8 => 5,  // Texture3D
            _ => 10, // Unknown dimension: keep all 10 view words
        }
    } else {
        match desc[1] {
            1 => 9,  // Buffer (word 3 padding, words 4..9 fields, word 9 tail padding)
            2 => 7,  // Texture1D
            3 => 9,  // Texture1DArray
            4 => 8,  // Texture2D
            5 => 10, // Texture2DArray
            6 => 4,  // Texture2DMS
            7 => 6,  // Texture2DMSArray
            8 => 7,  // Texture3D
            9 => 7,  // TextureCube
            10 => 9, // TextureCubeArray
            11 => 6, // RaytracingAccelerationStructure
            _ => 10, // Unknown dimension: keep all 10 view words
        }
    };
    out[..used].copy_from_slice(&desc[..used]);
    if !unordered {
        // Alignment padding between Shader4ComponentMapping (offset 8) and the 8-byte-aligned union (offset 16).
        out[3] = 0;
    }
    out[10] = desc[10];
    out[11] = desc[11];
    // Words 12..16 are console-only trailing fields never read by the host layer.
    out
}

/// A placed view's shape and its address.
fn shape_of(unordered: bool, resource: &[u32; 14], desc: &[u32; 16]) -> (Shape, u64) {
    let resource = crate::resource::placed_desc_key(resource);
    let desc = normalize_placed_desc(unordered, desc);
    let mut rest = [0u32; 14];
    rest[..10].copy_from_slice(&desc[..10]);
    rest[10..].copy_from_slice(&desc[12..]);
    (
        (unordered, resource, rest),
        u64::from(desc[10]) | u64::from(desc[11]) << 32,
    )
}

/// The record words that name the view of placed memory at `address` with
/// shape number `shape`.
fn placed_words(shape: u32, address: u64) -> [u32; 2] {
    kind_words(PLACED, u64::from(shape) << PLACED_ADDRESS_BITS | address)
}

/// The view of placed memory [`placed_words`] named, or of a mip handle
/// [`mip_words`] named.
fn placed_of(i: u32, generation: u32) -> Option<View> {
    let payload = payload(i, generation);
    let bits = payload & ((1 << PLACED_ADDRESS_BITS) - 1);
    let address = if generation >> KIND_SHIFT == MIP {
        crate::mips::from_record(bits)
    } else {
        bits
    };
    let &(unordered, resource, rest) = shape_at((payload >> PLACED_ADDRESS_BITS) as usize)?;
    let mut desc = [0u32; 16];
    desc[..10].copy_from_slice(&rest[..10]);
    (desc[10], desc[11]) = (address as u32, (address >> 32) as u32);
    desc[12..].copy_from_slice(&rest[10..]);
    Some(View::Placed(unordered, resource, desc))
}

/// The record words that name the view of the mip handle `handle` with
/// shape number `shape`: the handle's [`crate::mips::RECORD_BITS`] bits
/// where a placed view has its address.
fn mip_words(shape: u32, handle: u64) -> [u32; 2] {
    const _: () = assert!(crate::mips::RECORD_BITS == PLACED_ADDRESS_BITS);
    kind_words(
        MIP,
        u64::from(shape) << PLACED_ADDRESS_BITS | crate::mips::to_record(handle),
    )
}

/// How many table entries of views without a resource are kept
/// ([`Views::ownerless`]). Once the shapes of placed views are full (the
/// title makes far more of them than it has kinds of textures when their
/// padding is left as the stack held it: 4,194,304 after half an hour),
/// every placed view it writes becomes such an entry, some 15,000 a second.
/// Kept for the run they took 16.7 GB after 70 minutes and the frame time
/// doubled, which is the slowdown and the stuttering sound after long play.
/// A descriptor names the view it was written with for a frame or a few, so
/// the oldest of a million are long out of use. `JAXE_OWNERLESS_VIEWS=<n>`
/// keeps `n` (0: all, as before).
fn ownerless_cap() -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| {
        std::env::var("JAXE_OWNERLESS_VIEWS")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(1 << 20)
    })
}

impl Views {
    /// The number of `shape`, a new one if it is not there yet; `None` when
    /// the shapes are full (the view is then a table entry).
    fn shape(&mut self, shape: Shape, h: u64) -> Option<u32> {
        // (Another thread may have numbered it since the caller looked.)
        let place = match shape_indexed(&shape, h) {
            Ok(n) => return Some(n),
            Err(place) => place,
        };
        if self.shapes >= SHAPES {
            return None;
        }
        let at = self.shapes;
        let page = SHAPE_PAGES[at / SHAPE_PAGE].get_or_init(|| {
            (0..SHAPE_PAGE)
                .map(|_| std::sync::OnceLock::new())
                .collect()
        });
        let _ = page[at % SHAPE_PAGE].set(shape);
        self.shapes += 1;
        // Every 2^16 new shapes, said (they should level off; a count that keeps climbing to the cap is the leak).
        if self.shapes % (1 << 16) == 0 {
            tracing::info!(
                shapes = self.shapes,
                cap = SHAPES,
                table = self.list.len(),
                "views: placed view shapes kept"
            );
        }
        SHAPE_INDEX[place].store(at as u32 + 1, std::sync::atomic::Ordering::Release);
        Some(at as u32)
    }

    /// The record words of `view` as a table entry: its entry (a new or a
    /// freed one if the view is not there yet) and that entry's generation.
    fn entry(&mut self, view: View) -> [u32; 2] {
        self.entry_kept(view, ownerless_cap())
    }

    /// [`entry`](Self::entry), keeping at most `cap` entries of views
    /// without a resource (0: all).
    fn entry_kept(&mut self, view: View, cap: usize) -> [u32; 2] {
        let ownerless =
            view.resources() == [0, 0] && matches!(view, View::Constant(..) | View::Placed(..));
        let fresh = !self.index.contains_key(&view);
        let words = self.entry_made(view);
        if ownerless && fresh {
            self.ownerless.push_back((words[0], words[1]));
            while cap != 0 && self.ownerless.len() > cap {
                let (i, generation) = self.ownerless.pop_front().expect("longer than cap");
                self.free_ownerless(i, generation);
            }
        }
        words
    }

    /// Frees entry `i` if it still holds the view it had at `generation`
    /// (it may have been freed and made again for another view since).
    /// A slot still naming that generation reads as no view. The host
    /// descriptor stays until the title writes the slot again: these are
    /// the oldest of a million, and a placed view is rewritten within a
    /// frame, so telling the heap pass to remake them would null a slot
    /// the title has not replaced yet.
    fn free_ownerless(&mut self, i: u32, generation: u32) {
        let Some((view, current)) = self.list.get(i as usize).cloned() else {
            return;
        };
        if current != generation || self.index.get(&view) != Some(&i) {
            return;
        }
        self.index.remove(&view);
        self.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
        entry_is(i, self.list[i as usize].1);
        self.free.push(i);
    }

    fn entry_made(&mut self, view: View) -> [u32; 2] {
        let i = match self.index.get(&view) {
            Some(&i) => i,
            None => {
                let i = match self.free.pop() {
                    Some(i) => {
                        self.list[i as usize].0 = view.clone();
                        i
                    }
                    None => {
                        self.list.push((view.clone(), 1));
                        let i = self.list.len() as u32 - 1;
                        entry_is(i, 1);
                        i
                    }
                };
                for r in view.resources().into_iter().filter(|&r| r != 0) {
                    self.by_resource.entry(r).or_default().push(i);
                }
                self.index.insert(view, i);
                i
            }
        };
        [i, self.list[i as usize].1]
    }
}

/// The two words that name `view` in a record: the view itself where its
/// kind allows ([`Views`]), else its table entry.
fn words_for(view: View) -> [u32; 2] {
    match &view {
        View::Constant(address, size) => {
            if let Some(words) = constant_words(*address, *size) {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return words;
            }
        }
        View::Placed(unordered, resource, desc) => {
            let (shape, address) = shape_of(*unordered, resource, desc);
            if crate::mips::is_handle(address)
                && let Some(shape) = shape_number(shape)
            {
                return mip_words(shape, address);
            }
            if address >> PLACED_ADDRESS_BITS == 0
                && let Some(shape) = shape_number(shape)
            {
                #[cfg(feature = "diagnostics")]
                NAMED_WHOLE[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return placed_words(shape, address);
            }
        }
        _ => {}
    }
    VIEWS.lock().unwrap_or_else(|e| e.into_inner()).entry(view)
}

/// For the memory line: the distinct views kept ([`Views`]), those of them
/// free for reuse, and the bytes the table and its index hold for them (an
/// estimate: an entry of the table, and one of the index with its share of
/// a tree node; the shapes, and the pages of their index); then the entries that are constant
/// buffer views and views of placed memory (those that did not fit a
/// record), the shapes of
/// placed views kept, and the views named whole in their records since the
/// start: constant buffer views, views of placed memory.
#[cfg(feature = "diagnostics")]
pub(crate) fn views_kept() -> [u64; 8] {
    use std::sync::atomic::Ordering::Relaxed;
    let views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let each = size_of::<(View, u32)>() as u64;
    let shape = size_of::<Shape>() as u64;
    let (mut constants, mut placed) = (0, 0);
    for (view, _) in &views.list {
        match view {
            View::Constant(..) => constants += 1,
            View::Placed(..) => placed += 1,
            _ => {}
        }
    }
    [
        views.list.len() as u64,
        views.free.len() as u64,
        views.list.capacity() as u64 * each
            + views.index.len() as u64 * each * 3 / 2
            + views.shapes.next_multiple_of(SHAPE_PAGE) as u64 * shape
            // (The index: a page for each shape until all its pages are touched.)
            + (views.shapes as u64 * 4096).min(SHAPES as u64 * 8),
        constants,
        placed,
        views.shapes as u64,
        NAMED_WHOLE[0].load(Relaxed),
        NAMED_WHOLE[1].load(Relaxed),
    ]
}

impl View {
    /// The resource objects the view names.
    fn resources(&self) -> [usize; 2] {
        match *self {
            View::Shader(r, _) => [r, 0],
            View::Unordered(r, counter, _) => [r, counter],
            _ => [0, 0],
        }
    }

    /// The texture object the view is of, if that texture has no host copy
    /// yet (`crate::resource::host_waits`): a slot written with such a
    /// view is left null until the texture is first used.
    fn waiting_texture(&self) -> Option<usize> {
        match *self {
            View::Shader(r, _) | View::Unordered(r, _, _)
                if crate::resource::host_waits(r as This) =>
            {
                Some(r)
            }
            _ => None,
        }
    }
}

/// Title slots (their handles) written with a view of a texture object
/// that had no host copy then, by texture. A title texture gets its host
/// copy on first use (`resource.rs` `Hosted`), and the title
/// writes each texture's views into its view heap when it creates the
/// texture: making those host slots would make every host copy at once.
/// They are made when the texture is: translated shaders index the heap
/// directly, so a slot is not always made again by the draw that reads it.
/// A texture the title fills gets its copy for them when it has both a
/// statement of the title's and a slot here, whichever comes second: at the
/// view's write if the statement stands (`host::HostHeap::mirror_by`), at
/// the statement if slots wait (`crate::texevents` `feed`). With no
/// statement its slots stay null, which read the zeros its copy would hold.
static WAITING: std::sync::Mutex<std::collections::BTreeMap<usize, Vec<u64>>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Textures given their host copy since [`make_waiting`] last ran.
static MADE_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// Textures the title fills and has stated written whose view a slot made
/// inside a submission's drain was found to hold, with no host copy
/// ([`stated_late`]): the next submission makes their copies.
static STATED_LATE: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// A slot made inside a submission's drain holds a view of `resource`, a
/// texture the title fills and has stated written, which has no host copy.
/// Made there, the copy's fill (`crate::texevents` `object_made`) would be
/// sent with the next submission, behind the lists this one sends: the slot
/// waits ([`wait_for`]) and the next submission makes the copy, then the
/// slot, then sends the fill ([`make_waiting`], `Host::object_send`).
/// So does a slot whose write found no statement and whose texture was
/// stated written before the slot was waiting: that statement found no slot
/// (`host::HostHeap::mirror_by`).
pub(crate) fn stated_late(resource: usize) {
    STATED_LATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(resource);
}

/// Whether slots wait for the host copy of texture `resource` ([`WAITING`]).
pub(crate) fn waits(resource: usize) -> bool {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&resource)
        .is_some_and(|slots| !slots.is_empty())
}

/// Diagnostics, since the start: what the title's statements made.
/// Slots made at
/// the write of a shader view the title placed at an object's memory, and
/// those of them the host made no view for; host copies of textures the
/// title fills made at a view's write because the title had stated them
/// written, and such views found by a slot made inside a drain (left to
/// the next submission); host copies made at a statement because slots
/// waited for them.
#[cfg(feature = "diagnostics")]
pub(crate) static MAKINGS: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const PLACED_AT_WRITE_NULL: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_WRITE: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_LEFT_BY_DRAIN: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const COPY_AT_STATEMENT: usize = 4;

/// The report's line of [`MAKINGS`] (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn makings_line() {
    let [placed, null, write, drain, statement] = MAKINGS
        .each_ref()
        .map(|c| c.load(std::sync::atomic::Ordering::Relaxed));
    tracing::debug!(
        "texture views made at the title's statements since the start: {placed} slots made at the write of a view \
         placed at an object's memory ({null} of them null: the host made no view); host copies of textures the \
         title fills made because the title had stated them written: {write} at a view's write ({drain} more found \
         by a slot made inside a drain and left to the next submission), {statement} at the statement for slots \
         that waited"
    );
}

/// Title texture `resource` was given its host copy (called under that
/// texture's own lock: nothing else is locked here).
pub(crate) fn texture_made(resource: usize) {
    MADE_LATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(resource);
}

/// The slot at `handle` was written with a view of texture `resource`,
/// which has no host copy: it waits for one.
fn wait_for(resource: usize, handle: u64) {
    /// A texture with more slots waiting than this is in use for all we
    /// know (its views are being copied about): its host copy is made.
    const MOST: usize = 64;
    let many = {
        let mut waiting = WAITING.lock().unwrap_or_else(|e| e.into_inner());
        let slots = waiting.entry(resource).or_default();
        if !slots.contains(&handle) {
            slots.push(handle);
        }
        slots.len() > MOST
    };
    if many {
        // Makes it, and notes it made.
        let _ = crate::resource::host_copy(resource as This);
    } else if !crate::resource::host_waits(resource as This) {
        // Made by another thread since the slot was looked at: that making
        // may have been taken by `make_waiting` before this slot was noted.
        texture_made(resource);
    }
}

/// Makes the host slots that waited for a texture's host copy, for the
/// textures made since the last call. Called before a submission runs, by
/// the thread that submits: a slot is read when a list runs.
pub(crate) fn make_waiting() {
    // The copies a drain left to this submission ([`stated_late`]), first:
    // each making notes its texture made, for the slots below.
    let stated = std::mem::take(&mut *STATED_LATE.lock().unwrap_or_else(|e| e.into_inner()));
    for resource in stated {
        crate::resource::host_copy_stated(resource as This);
    }
    let made = std::mem::take(&mut *MADE_LATE.lock().unwrap_or_else(|e| e.into_inner()));
    for resource in made {
        let handles = WAITING
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&resource);
        for handle in handles.into_iter().flatten() {
            // Only if the slot still holds a view of that texture: the
            // title may have written it since (and a view of another
            // texture without a host copy must go on waiting).
            // (Looked up first: the handle is read only while its heap is
            // there.)
            let Some((heap, index)) = shader_slot(handle) else {
                continue;
            };
            let same = match view(handle) {
                Some(View::Shader(r, _) | View::Unordered(r, _, _)) => r == resource,
                _ => false,
            };
            if same && let Some(Some(host)) = heap.host.get() {
                host.mirror(index, handle, true);
            }
        }
    }
}

fn record(handle: u64, view: View) {
    if write_record(handle, view) {
        mirror(handle, host::By::Write);
    }
}

/// Writes `view`'s record at `handle` without making the host slot. False
/// for no slot.
fn write_record(handle: u64, view: View) -> bool {
    if handle == 0 {
        return false;
    }
    // A sampler's slot is 16 bytes; a view's 32, whose words past the
    // record carry nothing.
    let carried = (!matches!(view, View::Sampler(_) | View::ConsoleSampler(_))).then_some([0; 5]);
    let [i, generation] = words_for(view);
    write_words(handle, i, generation, carried);
    true
}

/// Writes the record words of view entry `i` of `generation` at `handle`
/// (not 0); in a view's slot (32 bytes) with the five words `carried`
/// after them ([`Record::carried`]).
fn write_words(handle: u64, i: u32, generation: u32, carried: Option<[u32; 5]>) {
    let _writing = writing(handle);
    crate::uploadjournal::note(
        4,
        handle,
        if carried.is_some() { 32 } else { 12 },
        (u64::from(generation) << 32) | u64::from(i),
    );
    match carried {
        Some([a, b, c, d, e]) => {
            // SAFETY: the handle is a view's descriptor slot, 32 bytes.
            unsafe {
                (handle as *mut [u32; 8]).write_unaligned([VIEW_TAG, i, generation, a, b, c, d, e])
            };
        }
        // SAFETY: the handle is a descriptor slot, at least 16 bytes.
        None => unsafe { (handle as *mut [u32; 3]).write_unaligned([VIEW_TAG, i, generation]) },
    }
}

/// A slot's record is read by threads other than the one that writes it:
/// the title writes records on its threads (view creation, descriptor
/// copies) while recording threads make host slots from them at binds and
/// the submitting thread at its drain ([`read_record`]). A record is
/// several words, and a read that met a write half done would take the
/// index of one record with the generation of another: a lookup that
/// misses, or names another view.
///
/// So every write of a record the layer makes is counted in a stripe of
/// record addresses ([`writing`]): the low bits of the stripe's word count
/// the writes under way, the bits above ([`STRIPE_DONE`]) the writes done.
/// A reader reads the stripe's word, the record, and the word again, and
/// keeps what it read only if no write was under way and none finished
/// meanwhile; else it reads again. The reader pays two loads and takes no
/// lock; writers in a stripe count with no lock either, and the stripes
/// are a line of memory each, so writers of slots apart do not share one.
/// Eight slots in a row share a stripe: a copied table then counts one write
/// for each eight records (as Vodka 0.9 does, GPL-3.0).
///
/// The title's own stores into records are not counted: the pool's push
/// of a freed slot (`crate::slotfree`) stores one word, the free list's
/// link, over the tag, and the transient tables' fill
/// (`descriptor_table_fill`) copies each record as one 32-byte store. A
/// reader reads a record's first 16 bytes, which hold the tag, index and
/// generation, as one aligned 16-byte load ([`read_words`]), which the
/// processors with AVX the title needs carry out whole; against those
/// stores it reads the record before or after, never a mix.
#[repr(align(128))]
struct Stripe(std::sync::atomic::AtomicU64);
const STRIPES: usize = 4096;
static STRIPE: [Stripe; STRIPES] =
    [const { Stripe(std::sync::atomic::AtomicU64::new(0)) }; STRIPES];
/// A stripe's word: the writes under way below this, the writes done in
/// units of it.
const STRIPE_DONE: u64 = 1 << 16;

/// A stripe's slots in a row, in bytes.
const STRIPE_SPAN: u64 = 8 * 32;

/// The stripe of the record at `handle`: by its [`STRIPE_SPAN`].
fn stripe(handle: u64) -> &'static std::sync::atomic::AtomicU64 {
    // Fold in the page bits so the same offset in different descriptor
    // heaps does not always wait on the same writer.
    let slot = (handle / STRIPE_SPAN) as usize;
    &STRIPE[(slot ^ (slot >> 12) ^ (slot >> 24)) % STRIPES].0
}

/// A write of the record at a handle under way ([`writing`]).
pub(crate) struct Writing(&'static std::sync::atomic::AtomicU64);

impl Drop for Writing {
    fn drop(&mut self) {
        // The record's words are stored before the write counts done.
        self.0
            .fetch_add(STRIPE_DONE - 1, std::sync::atomic::Ordering::Release);
    }
}

/// The layer is about to write the record at `handle` (its stores follow,
/// and end when the guard goes): readers of the stripe read again until it
/// is done ([`Stripe`]). Holds no lock; nothing is to be waited for while
/// a guard is held.
pub(crate) fn writing(handle: u64) -> Writing {
    use std::sync::atomic::{Ordering, fence};
    let stripe = stripe(handle);
    stripe.fetch_add(1, Ordering::Relaxed);
    // The count is seen before any of the record's words.
    fence(Ordering::Release);
    Writing(stripe)
}

/// Default spin iterations in [`read_record`] before sleeping 1 ms.
const DEFAULT_READ_SPINS: u32 = 32;

/// Opt-in spin budget for [`read_record`] (`JAXE_READ_RECORD_SPINS`, default 32).
/// Raising this (e.g. to 2048) avoids 1 ms kernel sleeps when recording threads
/// collide briefly with unpreempted descriptor writes in the same stripe.
fn read_record_spins() -> u32 {
    static SPINS: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SPINS.get_or_init(|| {
        let spins = std::env::var("JAXE_READ_RECORD_SPINS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .map_or(DEFAULT_READ_SPINS, |n| n.clamp(1, 65_536));
        if spins != DEFAULT_READ_SPINS {
            tracing::info!(
                spins,
                "descriptor: read_record spin budget set (JAXE_READ_RECORD_SPINS)"
            );
        }
        spins
    })
}

/// The first `N` words of the record at `handle` (3: tag, index,
/// generation; 8: a view's whole record), never parts of two writes
/// ([`Stripe`]).
pub(crate) fn read_record<const N: usize>(handle: u64) -> [u32; N] {
    use std::sync::atomic::{Ordering, fence};
    let stripe = stripe(handle);
    let mut spins_left = read_record_spins();
    #[cfg(feature = "diagnostics")]
    let mut again = false;
    loop {
        let before = stripe.load(Ordering::Acquire);
        if before.is_multiple_of(STRIPE_DONE) {
            let words = read_words::<N>(handle);
            // The words are read before the stripe is read again.
            fence(Ordering::Acquire);
            if stripe.load(Ordering::Relaxed) == before {
                #[cfg(feature = "diagnostics")]
                if again {
                    RECORDS[READS_RETRIED].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                return words;
            }
        }
        #[cfg(feature = "diagnostics")]
        {
            again = true;
        }
        // A preempted lower-priority writer needs a runnable CPU to finish.
        // Yielding only to other runnable peers can keep all cores busy.
        if spins_left > 0 {
            spins_left -= 1;
            std::hint::spin_loop();
        } else {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// [`read_record`] tried once: `None` if a write is under way or came between.
fn read_record_once<const N: usize>(handle: u64) -> Option<[u32; N]> {
    use std::sync::atomic::{Ordering, fence};
    let stripe = stripe(handle);
    let before = stripe.load(Ordering::Acquire);
    if !before.is_multiple_of(STRIPE_DONE) {
        return None;
    }
    let words = read_words::<N>(handle);
    // The words are read before the stripe is read again, and before whatever
    // the caller asks next.
    fence(Ordering::Acquire);
    (stripe.load(Ordering::Relaxed) == before).then_some(words)
}

/// The first `N` words at `handle`: at a 16-byte boundary (a slot of the
/// title's heaps) by 16-byte loads, each one access.
fn read_words<const N: usize>(handle: u64) -> [u32; N] {
    #[cfg(target_arch = "x86_64")]
    if handle.is_multiple_of(16) {
        let mut words = [0; N];
        for (k, part) in words.chunks_mut(4).enumerate() {
            // SAFETY: inside the slot (16 bytes at least, 32 for a view's
            // whole record), aligned; volatile, so one load of the 16 bytes.
            let four: [u32; 4] = unsafe {
                std::mem::transmute(
                    ((handle + 16 * k as u64) as *const core::arch::x86_64::__m128i)
                        .read_volatile(),
                )
            };
            part.copy_from_slice(&four[..part.len()]);
        }
        return words;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    unsafe { (handle as *const [u32; N]).read_unaligned() }
}

/// Diagnostics, per frame: record reads that read again for a write of the
/// layer's under way in their stripe ([`read_record`]); records of texture
/// events written ([`event_record`]), and of them those that waited for a
/// making of their slot; ends of a linger refused at the null because the
/// slot was held, shown or made again since (`host::HostHeap::unmake_shown`);
/// slots made again whatever their record ([`remake`]), and of them those
/// kept on what they showed (`host::HostHeap::remake`).
#[cfg(feature = "diagnostics")]
pub(crate) static RECORDS: [std::sync::atomic::AtomicU64; 6] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 6];
#[cfg(feature = "diagnostics")]
pub(crate) const READS_RETRIED: usize = 0;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES: usize = 1;
#[cfg(feature = "diagnostics")]
pub(crate) const EVENT_WRITES_WAITED: usize = 2;
#[cfg(feature = "diagnostics")]
pub(crate) const LINGER_REFUSED: usize = 3;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE: usize = 4;
#[cfg(feature = "diagnostics")]
pub(crate) const REMADE_KEPT: usize = 5;

/// The report's line of [`RECORDS`] (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn records_line(frames: f64) {
    let [retried, events, waited, refused, remade, kept] = RECORDS
        .each_ref()
        .map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed) as f64 / frames);
    tracing::debug!(
        "  view records per frame: {retried:.2} reads read again for a write under way; {events:.1} written by \
         texture events, {waited:.2} of them after a making of their slot; {refused:.2} ends of a linger refused at \
         the null (the slot held, shown or made again since); {remade:.1} slots made again whatever their record, \
         {kept:.2} of them kept on what they showed"
    );
}

/// Table entries whose view a release ended ([`forget`]): the last
/// [`ENDED_LOG`] of them as (count after it, entry), and in [`ENDED_COUNT`]
/// how many there were. For what keeps, from one frame to the next, what a
/// slot's view reads without a draw naming the slot (`crate::draw`'s pass
/// over the buffer views shaders pick by index): it hears of a release
/// here. A table's entry hears of it at once (`stage::forgot`).
static ENDED: std::sync::Mutex<std::collections::VecDeque<(u64, u32)>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());
static ENDED_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Entries [`ENDED`] keeps: after more releases than this between two asks,
/// the asker is told that it does not have them all, and the pass over the
/// buffer views picked by index looks at every slot of its heap (0.1 s at
/// best). A frame of aiming ends 34,000 to 42,000 views (counted by s3lverd
/// and vanya890; the length of the log is LarpCity's, f8713db,
/// `crates/larp-gpu/src/descriptor.rs`, GPL-3.0-or-later). 4 MiB.
const ENDED_LOG: usize = 1 << 18;

/// How many table entries releases have ended so far. A record read after
/// this count names a view a later release ends only with a later count.
pub(crate) fn ended_count() -> u64 {
    ENDED_COUNT.load(std::sync::atomic::Ordering::SeqCst)
}

/// The table entries whose views releases ended with counts in
/// `(after, upto]`; `None` if the log no longer has them all.
pub(crate) fn ended_in(after: u64, upto: u64) -> Option<Vec<u32>> {
    if upto <= after {
        return Some(Vec::new());
    }
    ended_from(&ENDED.lock().unwrap_or_else(|e| e.into_inner()), after, upto)
}

/// [`ended_in`] of `log`, whose counts follow one another with none left out:
/// the entry of a count is found by its place, so that a release does not wait
/// for a walk over a long log.
fn ended_from(
    log: &std::collections::VecDeque<(u64, u32)>,
    after: u64,
    upto: u64,
) -> Option<Vec<u32>> {
    let first = log.front()?.0;
    let from = usize::try_from((after + 1).checked_sub(first)?).ok()?;
    let to = usize::try_from(upto + 1 - first).ok()?.min(log.len());
    Some(log.range(from.min(to)..to).map(|e| e.1).collect())
}

/// The table entry the record at `handle` names, if it names one: a view of
/// a resource object, which that resource's release ends ([`forget`]). A
/// view its record holds whole is of no resource object.
pub(crate) fn entry_at(handle: u64) -> Option<u32> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    (tag == VIEW_TAG && generation >> KIND_SHIFT == 0).then_some(i)
}

/// The title released `resource`: the views naming it go stale.
pub(crate) fn forget(resource: usize) {
    WAITING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&resource);
    let mut views = VIEWS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entries) = views.by_resource.remove(&resource) else {
        return;
    };
    // Under the views' lock, after the generation is changed: a record read
    // after a count names no view this release ended at or before it.
    let mut ended = ENDED.lock().unwrap_or_else(|e| e.into_inner());
    for i in entries {
        let (view, generation) = views.list[i as usize].clone();
        // Entries freed through a view's other resource may hold another
        // view by now.
        if views.index.get(&view) != Some(&i) || !view.resources().contains(&resource) {
            continue;
        }
        views.index.remove(&view);
        // (Below the bits that say a record is no table entry.)
        views.list[i as usize].1 = ((generation + 1) & GENERATIONS).max(1);
        entry_is(i, views.list[i as usize].1);
        // The view's other resource (a counter) keeps a stale entry, which
        // `forget` of that resource skips.
        views.free.push(i);
        if ended.len() == ENDED_LOG {
            ended.pop_front();
        } else if ended.capacity() == 0 {
            // (Its memory at once: grown, it would be copied under both locks.)
            ended.reserve_exact(ENDED_LOG);
        }
        // (The count is given under the log's lock: the log's are in order.)
        ended.push_back((
            ENDED_COUNT.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1,
            i,
        ));
        // Under the lock: a staged view made of the entry after this asks
        // for its generation and finds the new one.
        stage::forgot(i, generation);
    }
}

/// The view the record words `i` and `generation` name: the one they hold
/// whole, or the view of entry `i` if `generation` is still its own.
fn view_at(i: u32, generation: u32) -> Option<View> {
    view_for(i, generation, copies::Who::Others)
}

/// [`view_at`], asked by `who`.
fn view_for(i: u32, generation: u32, who: copies::Who) -> Option<View> {
    match generation >> KIND_SHIFT {
        0 => {
            let views = copies::lock(&VIEWS, copies::Lock::Views, who);
            let (view, current) = views.list.get(i as usize)?;
            (*current == generation).then(|| view.clone())
        }
        CONSTANT => Some(constant_of(i, generation)),
        PLACED | MIP => placed_of(i, generation),
        _ => None,
    }
}

/// Diagnostics: what the record at a handle names ([`named`]).
#[cfg(feature = "diagnostics")]
pub(crate) enum Named {
    /// The handle is no slot of a shader-visible view heap.
    Outside,
    /// No record of ours: the record's first word (0 from the title's free
    /// of the slot until its pool has it back, `crate::slotfree`).
    None(u32),
    /// A record of a view that has ended (its resource was released).
    Ended,
    View(View),
}

/// Diagnostics: what the record at `handle` names, for a reader of slot
/// numbers the title wrote into data (`crate::tableslots`).
#[cfg(feature = "diagnostics")]
pub(crate) fn named(handle: u64) -> Named {
    if !shader_slot(handle).is_some_and(|(heap, _)| !heap.samplers()) {
        return Named::Outside;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return Named::None(tag);
    }
    view_at(i, generation).map_or(Named::Ended, Named::View)
}

/// Decodes `(address, size)` of a `View::Constant` directly from 4 already-read 64-bit words.
#[inline(always)]
pub(crate) fn constant_record_words(words: [u64; 4]) -> Option<(u64, u32)> {
    let tag = words[0] as u32;
    let generation = words[1] as u32;
    if tag != VIEW_TAG || generation >> KIND_SHIFT != CONSTANT {
        return None;
    }
    let i = (words[0] >> 32) as u32;
    let payload = payload(i, generation);
    let code = (payload >> CONSTANT_ADDRESS_BITS) as u32;
    let size = if code >> 14 == 0 {
        code
    } else {
        (code & 0x3fff) << 8
    };
    Some((payload & ((1 << CONSTANT_ADDRESS_BITS) - 1), size))
}

/// The view recorded at `handle`, if one is (and its resource is alive).
pub(crate) fn view(handle: u64) -> Option<View> {
    if handle == 0 {
        return None;
    }
    let [tag, i, generation] = read_record::<3>(handle);
    if tag != VIEW_TAG {
        return None;
    }
    view_at(i, generation)
}

/// The address in the record words `i` and `generation`, if they name a
/// view of placed memory whole ([`placed_words`]).
pub(crate) fn placed_address(i: u32, generation: u32) -> Option<u64> {
    (generation >> KIND_SHIFT == PLACED)
        .then(|| payload(i, generation) & ((1 << PLACED_ADDRESS_BITS) - 1))
}

/// A view's record as [`write_words`] wrote it into its 32-byte slot: the
/// words `i` and `generation`, and the five after them. Those carry the
/// staging slot of the host view of a view of per-frame memory, made when
/// the title made the view, or the address and length of the bytes of the
/// fed heap such a view reads (no host view made), or the entry of a shader
/// view of a placed texture or a mip handle (`stage::carry`), for a bind to
/// name without a lookup; zero for any other view. The title's table fill copies a slot's
/// 32 bytes whole (`descriptor_table_fill`) and its device calls copy slots
/// whole ([`copy_simple`]); bytes 12 to 32 are the layer's alone.
#[derive(Clone, Copy)]
pub(crate) struct Record {
    pub(crate) i: u32,
    pub(crate) generation: u32,
    pub(crate) carried: [u32; 5],
}

/// The record at `handle` (a slot of a view heap), if it names a view that
/// is no constant buffer view (those name host memory of the draw's own):
/// what a staged view is found by (`stage`).
pub(crate) fn staged_record(handle: u64) -> Option<Record> {
    // (The handle is a view's descriptor slot the title passes back, 32
    // bytes.)
    let [tag, i, generation, a, b, c, d, e] = read_record::<8>(handle);
    (tag == VIEW_TAG && generation >> KIND_SHIFT != CONSTANT).then_some(Record {
        i,
        generation,
        carried: [a, b, c, d, e],
    })
}

/// Decodes a [`Record`] from 4 already-read 64-bit words of the 32-byte slot.
#[inline(always)]
pub(crate) fn staged_record_words(words: [u64; 4]) -> Option<Record> {
    let tag = words[0] as u32;
    let i = (words[0] >> 32) as u32;
    let generation = words[1] as u32;
    if tag != VIEW_TAG || generation >> KIND_SHIFT == CONSTANT {
        return None;
    }
    Some(Record {
        i,
        generation,
        carried: [
            (words[1] >> 32) as u32,
            words[2] as u32,
            (words[2] >> 32) as u32,
            words[3] as u32,
            (words[3] >> 32) as u32,
        ],
    })
}

/// A description of `N` words, if the title passes one.
fn words<const N: usize>(desc: *const [u32; N]) -> Option<[u32; N]> {
    // SAFETY: the title passes a description or null.
    (!desc.is_null()).then(|| unsafe { desc.read_unaligned() })
}

/// Device method.
pub(crate) extern "system" fn create_cbv(_: This, desc: *const [u32; 4], handle: u64) {
    let _zone = jaxe_tracy::zone_fine!("views: the title creates a view");
    if let Some([lo, hi, size, _]) = words(desc) {
        let address = u64::from(lo) | u64::from(hi) << 32;
        record(handle, View::Constant(address, size));
    }
}

/// Device method.
pub(crate) extern "system" fn create_srv(
    _: This,
    resource: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = jaxe_tracy::zone_fine!("views: the title creates a view");
    record(handle, View::Shader(resource as usize, words(desc)));
}

/// Device method.
pub(crate) extern "system" fn create_uav(
    _: This,
    resource: This,
    counter: This,
    desc: *const [u32; 10],
    handle: u64,
) {
    let _zone = jaxe_tracy::zone_fine!("views: the title creates a view");
    let view = View::Unordered(resource as usize, counter as usize, words(desc));
    record(handle, view);
}

/// Device methods 0x230 and 0x238: shader resource and unordered access
/// views of memory the title placed itself, `(resource desc, view desc,
/// handle)`.
pub(crate) extern "system" fn create_placed_srv(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = jaxe_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let resource = crate::resource::placed_desc_key(&resource);
        let desc = normalize_placed_desc(false, &desc);
        // A mip handle where the address was: the view of the handle's
        // texture (`crate::mips`; the title's view writers call it directly).
        if crate::mips::is_handle(u64::from(desc[10]) | u64::from(desc[11]) << 32) {
            crate::mips::view_of(&resource, &desc, handle, true);
            return;
        }
        let view = View::Placed(false, resource, desc);
        // A texture of `crate::texevents`: its levels go up now, and the
        // slot is made after their copy, at the next submission.
        if crate::texevents::takes(&view) {
            crate::texevents::placed(&view);
            if handle != 0 {
                event_record(handle, view);
            }
            return;
        }
        crate::texevents::left(&view);
        placed_record(handle, view);
    }
}

/// The record of `view`, a view of a mip handle (`crate::mips`), written at
/// the title slot `handle`, as a texture event's ([`event_record`]).
pub(crate) fn write_mip_view(handle: u64, view: View) {
    event_record(handle, view);
}

/// The record of a texture event's `view` (a placed texture of
/// `crate::texevents`, [`create_placed_srv`], or a view of a mip handle,
/// [`write_mip_view`]) written at the title slot `handle`, its slot made at
/// the next drain after the texture's copies.
///
/// The record is the slot's own (`crate::texevents::slot_writing`): a
/// making judges a record of the registry by whether it is the slot's own
/// or copied into it (`crate::texevents::hold`), and so the record it reads
/// and the slot's own record it compares with must be of one time. Every
/// making holds its host heap's lock over the slot's records
/// (`host::HostHeap::mirror_by`) from its read of the record to the end of
/// its judgement; the record and its note as the slot's own are written
/// under that lock ([`apart_from_makings`]), so a making reads both before
/// the write or both after it.
fn event_record(handle: u64, view: View) {
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    #[cfg(feature = "diagnostics")]
    RECORDS[EVENT_WRITES].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    apart_from_makings(handle, || {
        crate::texevents::slot_writing(handle, u64::from(generation) << 32 | u64::from(i));
        write_words(handle, i, generation, Some(carried));
    });
    crate::texevents::slot_written(handle);
}

/// Runs `f`, a write at `handle`, while no making of the slot's host slot
/// runs: under its host heap's lock over the slots' records
/// (`host::HostHeap::apart`), or, before the host heap is made, under the
/// lock its making replays the slots written by then under ([`Heap::host`]).
/// `f` may take the texture registry's lock (after those, as every making
/// does) and no lock of this module's.
fn apart_from_makings<R>(handle: u64, f: impl FnOnce() -> R) -> R {
    let Some((heap, _)) = shader_slot(handle) else {
        return f();
    };
    if let Some(host) = heap.host.get() {
        return match host {
            Some(host) => host.apart(f),
            None => f(),
        };
    }
    let pending = heap.pending.lock().unwrap_or_else(|e| e.into_inner());
    match heap.host.get() {
        Some(Some(host)) => {
            drop(pending);
            host.apart(f)
        }
        _ => f(),
    }
}

pub(crate) extern "system" fn create_placed_uav(
    _: This,
    resource: *const [u32; 14],
    desc: *const [u32; 16],
    handle: u64,
) {
    let _zone = jaxe_tracy::zone_fine!("views: the title creates a view");
    if let (Some(resource), Some(desc)) = (words(resource), words(desc)) {
        let resource = crate::resource::placed_desc_key(&resource);
        let desc = normalize_placed_desc(true, &desc);
        placed_record(handle, View::Placed(true, resource, desc));
    }
}

/// [`record`] of a view of placed memory: a view of per-frame memory has
/// its host view made now, by the calling thread, and its record carries
/// the slot, or it reads bytes of the fed heap and its record carries their
/// place ([`Record::carried`], `stage::carry`).
fn placed_record(handle: u64, view: View) {
    if handle == 0 {
        return;
    }
    let host = view.clone();
    let [i, generation] = words_for(view);
    let carried = stage::carry(&host, i, generation);
    write_words(handle, i, generation, Some(carried));
    // With the padding normalized ([`normalize_placed_desc`]) a view of a
    // texture placed where one of the same shape was gets the record that
    // view had, so the slot would be taken for unchanged and keep the old
    // texture's copy, which the old texture's release then makes null (black
    // squares until something makes the slot again, seen at load-in). The
    // title's create always makes the slot, as every create did when the
    // padding made each record new.
    if let Some((heap, index)) = shader_slot(handle)
        && let Some(Some(host)) = heap.host.get()
    {
        host.remake(index, handle, host::By::Write);
        return;
    }
    mirror(handle, host::By::Write);
}

/// Device method.
pub(crate) extern "system" fn create_sampler(_: This, desc: *const [u32; 13], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::Sampler(desc));
    }
}

/// Device method 0x1e8.
pub(crate) extern "system" fn create_sampler_x(_: This, desc: *const [u32; 27], handle: u64) {
    if let Some(desc) = words(desc) {
        record(handle, View::ConsoleSampler(desc));
    }
}

/// Device method: `count` descriptors of `kind` from `src` to `dst`.
pub(crate) extern "system" fn copy_simple(_: This, count: u32, dst: u64, src: u64, kind: u32) {
    let _zone = jaxe_tracy::zone_fine!("views: the title copies views");
    if count != 1 || kind != VIEWS_KIND || dst == 0 || src == 0 {
        copy_slots(count, dst, src, kind, host::By::Write);
    } else if copies::counts() {
        copies::counted(dst, src, || copy_view(dst, src));
    } else {
        copy_view(dst, src);
    }
}

/// The title copies the view at `src` to `dst`. Whether that was told by the
/// record and the slot to change nothing ([`copies`]), and so was not done.
fn copy_view(dst: u64, src: u64) -> bool {
    let nothing = copies::short() && copies::changes_nothing(dst, src);
    if nothing {
        crate::turns::acted("table-copies");
        crate::tablefill::written(dst, 32);
    } else {
        copy_slots(1, dst, src, VIEWS_KIND, host::By::Copied);
    }
    nothing
}

fn copy_slots(count: u32, dst: u64, src: u64, kind: u32, by: host::By) {
    let step = u64::from(increment(kind).unwrap_or(0));
    let len = u64::from(count) * step;
    if dst != 0 && src != 0 {
        // Slot by slot, the writes to one stripe counted as one ([`writing`]);
        // from the last slot back where the destination overlaps the source
        // past its start, as a copy of the whole range would.
        let back = dst > src && dst < src + len;
        let mut guard: Option<(u64, Writing)> = None;
        for k in 0..u64::from(count) {
            let at = (if back { u64::from(count) - 1 - k } else { k }) * step;
            let span = (dst + at) / STRIPE_SPAN;
            if guard.as_ref().is_none_or(|g| g.0 != span) {
                // The one before counts done first: at most one is held.
                drop(guard.take());
                guard = Some((span, writing(dst + at)));
            }
            // SAFETY: both ranges are descriptor slots the title owns.
            unsafe {
                std::ptr::copy(
                    (src + at) as *const u8,
                    (dst + at) as *mut u8,
                    step as usize,
                )
            };
        }
        drop(guard);
        for i in 0..u64::from(count) {
            mirror(dst + i * step, by);
        }
        // The only writes into the title's persistent tables.
        if kind == VIEWS_KIND {
            crate::tablefill::written(dst, len);
        }
    }
}

/// Device method: ranges of descriptors (start and count each) gathered
/// from the sources and scattered to the destinations, in order.
#[allow(clippy::too_many_arguments)] // the method's own arguments
pub(crate) extern "system" fn copy(
    _: This,
    dst_ranges: u32,
    dst_starts: *const u64,
    dst_sizes: *const u32,
    src_ranges: u32,
    src_starts: *const u64,
    src_sizes: *const u32,
    kind: u32,
) {
    let _zone = jaxe_tracy::zone_fine!("views: the title copies views");
    let Some(step) = increment(kind) else {
        return;
    };
    if dst_starts.is_null() || src_starts.is_null() || dst_ranges == 0 || src_ranges == 0 {
        return;
    }
    let mut dst_i = 0usize;
    // SAFETY: `dst_ranges >= 1` and `dst_starts` / `dst_sizes` cover it.
    let (mut to, mut room) = unsafe {
        (
            *dst_starts,
            if dst_sizes.is_null() { 1 } else { *dst_sizes },
        )
    };
    for src_i in 0..src_ranges as usize {
        // SAFETY: `src_i < src_ranges`.
        let (mut from, mut left) = unsafe {
            (
                *src_starts.add(src_i),
                if src_sizes.is_null() {
                    1
                } else {
                    *src_sizes.add(src_i)
                },
            )
        };
        while left > 0 {
            while room == 0 {
                dst_i += 1;
                if dst_i >= dst_ranges as usize {
                    return;
                }
                // SAFETY: `dst_i < dst_ranges`.
                unsafe {
                    to = *dst_starts.add(dst_i);
                    room = if dst_sizes.is_null() {
                        1
                    } else {
                        *dst_sizes.add(dst_i)
                    };
                }
            }
            let n = left.min(room);
            copy_simple(std::ptr::null(), n, to, from, kind);
            let bytes = u64::from(n) * u64::from(step);
            (to, from, room, left) = (to + bytes, from + bytes, room - n, left - n);
        }
    }
}

/// The view recorded at `handle`, if one is.
pub(crate) fn rtv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, RTV_TAG)
}

/// The depth view recorded at `handle`, if one is.
pub(crate) fn dsv_record(handle: u64) -> Option<RtvRecord> {
    tagged_record(handle, DSV_TAG)
}

fn tagged_record(handle: u64, tag: u32) -> Option<RtvRecord> {
    if handle == 0 {
        return None;
    }
    // SAFETY: the handle is a descriptor slot the title passes back.
    let record = unsafe { (handle as *const RtvRecord).read_unaligned() };
    (record.tag == tag).then_some(record)
}

/// Device method.
pub(crate) extern "system" fn create_heap(
    _: This,
    desc_ptr: *const HeapDesc,
    iid: *const Iid,
    out: *mut This,
) -> HRESULT {
    // SAFETY: the title passes a description (null is tolerated).
    let Some(&desc) = (unsafe { desc_ptr.as_ref() }) else {
        return E_INVALIDARG;
    };
    let Some(size) = increment(desc.kind).map(|i| u64::from(i) * u64::from(desc.count.max(1)))
    else {
        return E_INVALIDARG;
    };
    // SAFETY: read only as a hint: a title that passes the plain
    // description has its own stack or data after it.
    let placement = unsafe { desc_ptr.add(1).cast::<Placement>().read_unaligned() };
    // shortcut: a placement is recognised by its size matching the count,
    // since the plain and extended descriptions share the slot and the
    // interface version; find the flag that tells them apart if a title
    // trips over this.
    let placed = placement.address != 0 && placement.size == size;
    tracing::debug!(?desc, placed, "descriptor heap: created");
    let (start, memory) = if placed {
        (placement.address, None)
    } else {
        match Memory::zeroed(size, 64) {
            Ok(memory) => (memory.address(), Some(memory)),
            Err(hr) => return hr,
        }
    };
    let visible = desc.flags & SHADER_VISIBLE != 0 && matches!(desc.kind, VIEWS_KIND | SAMPLERS);
    let heap = Box::new(Heap {
        object: Object::new(&FUNCTIONS),
        desc,
        number: heap_number(),
        start,
        memory,
        host: std::sync::OnceLock::new(),
        pending: Default::default(),
    });
    if visible {
        let at = std::ptr::from_ref::<Heap>(&heap) as usize;
        shader_heaps_change(|heaps| heaps.push((start, start + size, at)));
    }
    object::hand_out(DESCRIPTOR_HEAP, heap, iid, &HEAP_IIDS, out)
}

extern "system" fn query(this: This, iid: *const Iid, out: *mut This) -> HRESULT {
    let found = object::is(iid, &HEAP_IIDS).then_some(this);
    object::answer(DESCRIPTOR_HEAP, iid, found, out)
}
extern "system" fn release(this: This) -> u32 {
    object::release_boxed::<Heap>(this)
}
extern "system" fn desc(this: This, out: *mut HeapDesc) {
    if !out.is_null() {
        // SAFETY: checked non-null; the title passes room for a description.
        unsafe { out.write(heap(this).desc) };
    }
}
/// The same address for the CPU and the GPU start.
extern "system" fn start(this: This) -> u64 {
    heap(this).start
}

/// IUnknown 3, object 4, device child 1, heap 3.
static FUNCTIONS: Table<24> = {
    let mut f = object::d3d12_object(object::missing_table::<DESCRIPTOR_HEAP, 24>());
    f[0] = query as *const ();
    f[2] = release as *const ();
    f[7] = object::parent_device as *const (); // 0x38
    f[8] = desc as *const (); // 0x40
    f[9] = start as *const (); // 0x48 CPU
    f[10] = start as *const (); // 0x50 GPU
    Table(f)
};

#[cfg(test)]
mod tests {
    use super::{normalize_placed_desc, shape_of};

    /// 42,000 views end between two passes over the buffer views shaders pick by index, as in a
    /// frame of aiming: the next pass is told which, and looks at their slots only.
    #[test]
    fn every_view_a_heavy_frame_ends_is_told_to_the_next_pass() {
        let resource = std::ptr::from_ref(Box::leak(Box::new(0u64))) as usize;
        let made: std::collections::BTreeSet<u32> = (0..42_000)
            .map(|n| super::words_for(super::View::Shader(resource, Some([n; 10])))[0])
            .collect();
        assert_eq!(made.len(), 42_000);
        let before = super::ended_count();
        super::forget(resource);
        let told = super::ended_in(before, super::ended_count());
        let told = told.expect("the log lost some, so every slot of the heap is looked at");
        // (Other tests' views may end meanwhile.)
        assert!(made.is_subset(&told.into_iter().collect()));
    }

    /// A title heap whose host heap is asked for with a clock and a host of the test's.
    struct Asked {
        heap: Box<super::Heap>,
        clock: std::cell::Cell<u64>,
        tries: std::cell::Cell<u32>,
    }

    impl Asked {
        fn new() -> Self {
            let heap = super::test_view_heap_with_records();
            Self { heap, clock: std::cell::Cell::new(1_000), tries: Default::default() }
        }

        /// At `at`; every try takes 200 ms and is answered with `answer`.
        fn ask(&self, at: u64, answer: windows::core::HRESULT) -> Option<&super::host::HostHeap> {
            self.clock.set(at);
            self.heap.made_host(
                || self.clock.get(),
                || {
                    self.tries.set(self.tries.get() + 1);
                    self.clock.set(self.clock.get() + 200);
                    answer.ok().map(|()| super::host::HostHeap::stand_in(32)).map_err(|e| e.code())
                },
            )
        }

        fn waiting(&self) -> Vec<u32> {
            self.heap.pending.lock().unwrap().slots.clone()
        }
    }

    #[test]
    fn a_host_heap_refused_for_want_of_memory_is_made_later_with_every_slot() {
        if crate::host::test_card::apart() {
            return;
        }
        use windows::Win32::Foundation::{E_OUTOFMEMORY, S_OK};
        let asked = Asked::new();
        // (A typed buffer view of nothing.)
        let view = [41, 1, 0, 0, 3, 0, 64, 0, 0, 0];
        let write = |slot: u64| super::create_srv(std::ptr::null(), std::ptr::null(), &view, asked.heap.start + slot * 32);
        write(3);
        assert!(asked.ask(1_000, E_OUTOFMEMORY).is_none());
        assert!(asked.heap.waits_for_host(), "the refusal is kept for the run");
        // It ended at 1,200: nothing is asked before 1,700, and the title writes on.
        write(7);
        assert!(asked.ask(1_699, S_OK).is_none());
        assert_eq!((asked.tries.get(), asked.waiting()), (1, vec![3, 7]));
        // The second in a row waits twice as long.
        assert!(asked.ask(1_700, E_OUTOFMEMORY).is_none());
        assert!(asked.ask(2_899, S_OK).is_none());
        assert_eq!(asked.tries.get(), 2);
        let made: *const _ = asked.ask(2_900, S_OK).expect("made");
        assert_eq!((asked.tries.get(), asked.waiting().len()), (3, 0));
        // Both slots' records were looked at.
        // SAFETY: the heap's own, alive.
        assert_eq!(unsafe { &*made }.buffer_slots(), [3, 7]);
        assert!(std::ptr::eq(asked.ask(9_000, E_OUTOFMEMORY).unwrap(), made), "made once");
        assert_eq!(asked.tries.get(), 3);
    }

    #[test]
    fn a_host_heap_refused_for_what_it_is_stays_refused() {
        use windows::Win32::Foundation::{E_INVALIDARG, S_OK};
        let asked = Asked::new();
        assert!(asked.ask(1_000, E_INVALIDARG).is_none());
        assert!(!asked.heap.waits_for_host());
        assert!(asked.ask(1_000_000, S_OK).is_none());
        assert_eq!(asked.tries.get(), 1);
    }

    #[test]
    fn slots_waiting_for_a_host_heap_are_bounded_and_none_is_lost() {
        let mut pending = super::Pending::default();
        for write in 0..10_000u32 {
            pending.note(8, write % 7);
            assert!(pending.slots.len() <= 17);
        }
        pending.slots.sort_unstable();
        pending.slots.dedup();
        assert_eq!(pending.slots, [0, 1, 2, 3, 4, 5, 6]);
    }

    /// `count` slots of `heap` that show a texture of the registry each, and
    /// the textures. Each lies at [`street_at`] of its number.
    fn a_street(heap: &super::Heap, count: u32) -> Vec<windows::Win32::Graphics::Direct3D12::ID3D12Resource> {
        use crate::texevents::{self, BC7_HANDLE_KEY};
        let host = heap.host.get().unwrap().as_ref().unwrap();
        let shape = std::sync::Arc::new(texevents::bc7_handle_shape(0, 0));
        (0..count)
            .map(|i| {
                let (at, slot) = (street_at(i), heap.handle(i).unwrap());
                let texture = crate::heaps::stand_in::buffer();
                let hosted = texevents::test_loaded(&shape, Some(texture.clone()));
                hosted.set_sent(1);
                texevents::handle_shows(at, BC7_HANDLE_KEY, 0, shape.clone(), hosted);
                let view = street_view(i);
                assert!(super::write_record(slot, view.clone()));
                let [_, k, generation] = super::read_record::<3>(slot);
                let key = u64::from(generation) << 32 | u64::from(k);
                assert!(matches!(texevents::hold(slot, key, &view, false), texevents::Hold::Make(..)));
                host.made_for_test(i, key, &texture);
                texture
            })
            .collect()
    }

    fn street_at(i: u32) -> u64 {
        0x12_3400_0000 + (u64::from(i) << 28)
    }

    fn street_view(i: u32) -> super::View {
        let at = street_at(i);
        let mut desc = [0; 16];
        (desc[0], desc[1], desc[5]) = (98, 4, 12);
        (desc[10], desc[11]) = (at as u32, (at >> 32) as u32);
        super::View::Placed(false, crate::texevents::BC7_HANDLE_KEY, desc)
    }

    extern "system" fn to_the_pool(_: u64) -> u64 {
        0
    }

    /// The title's free of a view slot, as its detour does it.
    fn free_slot(slot: u64) {
        super::view_slot_freeing(slot);
        crate::slotfree::defer(slot);
        super::view_slot_freed(slot);
    }

    /// What a submission does for freed and lingering slots, in its order.
    fn submission() -> usize {
        use crate::texevents;
        let sent = crate::slotfree::send();
        if let Some(drained) = texevents::take() {
            texevents::linger_batch(drained.unbind, crate::host::finished());
        }
        for (handle, hosted) in texevents::lingered(crate::host::finished()) {
            super::unmake_shown(handle, hosted.made().unwrap());
        }
        sent
    }

    /// A street goes: its slots wait for their turn over many frames. No
    /// submission looks at all of them again, and each texture stays until its
    /// own slot is back and no longer, whether the title frees the slots or
    /// the memory first.
    #[test]
    fn slots_that_wait_for_their_turn_are_not_walked_by_every_submission() {
        use crate::heaps::stand_in::holders;
        use std::sync::atomic::Ordering::Relaxed;
        if crate::host::test_card::apart() {
            return;
        }
        const N: u32 = 3000;
        const SUBMISSIONS: usize = 10;
        // (In a process of its own.)
        crate::slotfree::SHARES_ONLY.store(true, Relaxed);
        crate::cardmem::set_room(Some(4 << 30));
        crate::slotfree::placed(to_the_pool as *const () as usize);
        let heap = super::test_view_heaps_in_one_place(N)();
        let host = heap.host.get().unwrap().as_ref().unwrap();
        for memory_first in [false, true] {
            crate::texevents::WALKED.store(0, Relaxed);
            let textures = a_street(&heap, N);
            let memory = |i: u32| crate::texevents::released(street_at(i) as usize, 1 << 16);
            if memory_first {
                (0..N).for_each(memory);
                // The linger begins before the free.
                crate::host::test_finished(crate::host::test_started());
                submission();
            }
            (0..N).for_each(|i| free_slot(heap.handle(i).unwrap()));
            if !memory_first {
                (0..N).for_each(memory);
            }
            let (mut back, mut frames) = (0, 0);
            while back < N as usize {
                crate::host::test_finished(crate::host::test_started());
                for _ in 0..SUBMISSIONS {
                    back += submission();
                    // (The oldest go first.)
                    assert!(textures[..back].iter().all(|t| holders(t) == 1), "{back}: one is kept");
                    assert!(textures[back..].iter().all(|t| holders(t) > 1), "{back}: one went early");
                }
                crate::frame::pass_for_test(1);
                frames += 1;
                assert!(frames < 200);
            }
            assert!(frames > 5, "they go back in parts: {frames}");
            assert!((0..N).all(|i| host.shown_for_test(i) == (0, None)));
            // Each once at the most. It was each of those that wait, at each of
            // the submissions.
            let walked = crate::texevents::WALKED.load(Relaxed);
            assert!(walked <= u64::from(N), "{walked} looks at {N} slots in {frames} frames");
        }
    }

    /// A buffer that shaders pick by its slot's number goes while lists that pick it run. Whatever looks at
    /// the slot meanwhile leaves it, on a card of any maker. The pass over such slots hears of it as it is
    /// given back, also of one that no draw has had made.
    #[test]
    fn a_freed_slot_keeps_its_buffer_while_lists_run() {
        use super::host::By;
        use crate::heaps::stand_in::{buffer, holders};
        for amd in ["0", "1"] {
            if crate::host::test_card::apart_with(&[("SLOT_TEST_AMD", amd)]) {
                continue;
            }
            jaxe_shader::emit::set_host_amd(std::env::var("SLOT_TEST_AMD").unwrap() == "1");
            crate::slotfree::placed(to_the_pool as *const () as usize);
            let heap = super::test_view_heaps_in_one_place(2)();
            let host = heap.host.get().unwrap().as_ref().unwrap();
            let slots = [0, 1].map(|i| heap.handle(i).unwrap());
            let changes = || {
                let mut slots = host.buffer_changes();
                slots.sort_unstable();
                slots
            };
            for (i, &slot) in slots.iter().enumerate() {
                let (mut resource, mut desc) = ([0; 14], [0; 16]);
                (resource[0], resource[4]) = (1, 1 << 16);
                (desc[1], desc[6], desc[7], desc[10]) = (1, 8, 16, (i as u32 + 1) << 16);
                assert!(super::write_record(slot, super::View::Placed(false, resource, desc)));
                host.mirror_by(i as u32, slot, By::Write);
            }
            assert_eq!(changes(), [0, 1]);
            // A draw's pass has made the first.
            let vertices = buffer();
            let [_, k, generation] = super::read_record::<3>(slots[0]);
            let key = u64::from(generation) << 32 | u64::from(k);
            host.made_for_test(0, key, &vertices);
            let shown = (key, Some(vertices.clone()));

            slots.iter().for_each(|&slot| free_slot(slot));
            assert!(!host.has_buffer_changes(), "what the pass has of them stays as well");
            // The next draws' pass: what was named, and the slot whose memory the title let go as well.
            let pass = || {
                for i in changes().into_iter().chain([0]) {
                    assert!(host.mirror_by(i, slots[i as usize], By::HeapPass).is_none());
                }
            };
            pass();
            assert_eq!((host.shown_for_test(0), host.buffer_slots()), (shown.clone(), vec![0, 1]));
            crate::frame::pass_for_test(3);
            let running = crate::host::test_started();
            assert_eq!(submission(), 0);
            pass();
            assert!(host.shown_for_test(0) == shown, "a list that picks it runs");
            drop(shown);
            crate::host::test_finished(running);
            assert_eq!(submission(), 2);
            assert_eq!((host.shown_for_test(0), holders(&vertices)), ((0, None), 1));
            assert_eq!((changes(), host.buffer_slots()), (vec![0, 1], vec![]));
            return;
        }
    }

    /// A texture as `crate::texheap` and `crate::resource` make one, on a card
    /// that has room for it once none of `textures` is held any more.
    fn made_for(textures: &[windows::Win32::Graphics::Direct3D12::ID3D12Resource]) -> (bool, usize) {
        let mut tries = 0;
        let answer = crate::oom::once_more(|| {
            tries += 1;
            if textures.iter().any(|t| crate::heaps::stand_in::holders(t) > 1) {
                windows::Win32::Foundation::E_OUTOFMEMORY
            } else {
                windows::Win32::Foundation::S_OK
            }
        });
        (answer.is_ok(), tries)
    }

    /// `N` slots that the title freed, whose lists have run, with the textures
    /// they hold.
    fn a_street_that_waits<const N: u32>() -> (
        Box<super::Heap>,
        Vec<windows::Win32::Graphics::Direct3D12::ID3D12Resource>,
    ) {
        // (In a process of its own. A fast one gives them all back in 4 ms.)
        crate::slotfree::SHARES_ONLY.store(true, std::sync::atomic::Ordering::Relaxed);
        crate::cardmem::set_room(Some(0));
        crate::slotfree::placed(to_the_pool as *const () as usize);
        let heap = super::test_view_heaps_in_one_place(N)();
        let textures = a_street(&heap, N);
        (0..N).for_each(|i| crate::texevents::released(street_at(i) as usize, 1 << 16));
        crate::host::test_finished(crate::host::test_started());
        submission();
        (0..N).for_each(|i| free_slot(heap.handle(i).unwrap()));
        crate::frame::pass_for_test(3);
        crate::host::test_finished(crate::host::test_started());
        (heap, textures)
    }

    /// The card is full of what freed slots hold, and still runs a submission
    /// that may read it. The texture that found no room is made after all.
    #[test]
    fn a_texture_that_finds_no_memory_gets_that_of_the_freed_slots() {
        if crate::host::test_card::apart() {
            return;
        }
        let (heap, textures) = a_street_that_waits::<3000>();
        // (The first ask stamps them.)
        assert_eq!(crate::slotfree::waiting_for_test(), 3000);
        crate::frame::pass_for_test(1);
        submission();
        let waiting = crate::slotfree::waiting_for_test();
        assert!((1..3000).contains(&waiting), "{waiting}");
        let running = crate::host::test_started();
        let card = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(20));
            crate::host::test_finished(running);
        });
        assert_eq!(made_for(&textures), (true, 2));
        card.join().unwrap();
        assert_eq!(crate::slotfree::waiting_for_test(), 0);
        let host = heap.host.get().unwrap().as_ref().unwrap();
        assert!((0..3000).all(|i| host.shown_for_test(i) == (0, None)), "null, each of them");
    }

    /// The same as a slot of that heap is made, whose lock the thread has: it
    /// waits for nobody, and the slots go back the usual way.
    #[test]
    fn a_texture_made_for_a_slot_does_not_wait_for_its_own_heap() {
        if crate::host::test_card::apart() {
            return;
        }
        let (heap, textures) = a_street_that_waits::<100>();
        let host = heap.host.get().unwrap().as_ref().unwrap();
        assert_eq!(host.while_making(|| made_for(&textures)), (false, 1));
        assert_eq!(crate::slotfree::waiting_for_test(), 100);
        assert!(textures.iter().all(|t| crate::heaps::stand_in::holders(t) > 1), "none is let go unmade");
        for _ in 0..3 {
            submission();
            crate::frame::pass_for_test(1);
        }
        assert_eq!(crate::slotfree::waiting_for_test(), 0);
        assert!(textures.iter().all(|t| crate::heaps::stand_in::holders(t) == 1));
    }

    /// What lingers in a freed slot is not lost where its hold ends before it
    /// is over: by a view written there, or by a slot that goes back while a
    /// submission of the time still runs.
    #[test]
    fn what_lingers_in_a_freed_slot_waits_on_after_its_hold() {
        use crate::heaps::stand_in::holders;
        use crate::texevents;
        if crate::host::test_card::apart() {
            return;
        }
        let heap = super::test_view_heaps_in_one_place(2)();
        let textures = a_street(&heap, 2);
        let slot = |i: u32| heap.handle(i).unwrap();
        for i in 0..2 {
            texevents::slot_freed(slot(i));
            texevents::released(street_at(i) as usize, 1 << 16);
        }
        let last = crate::host::test_started();
        texevents::linger_batch(texevents::take().expect("two slots").unbind, last);
        crate::frame::pass_for_test(3);
        assert!(texevents::lingered(last - 1).is_empty());
        assert!(!texevents::freed_held(slot(0), Some(&street_view(0)), false));
        assert!(texevents::slot_returning(slot(1)));
        assert!(texevents::lingered(last - 1).is_empty(), "a list that may read them runs");
        assert!(textures.iter().all(|t| holders(t) > 1));
        let mut over: Vec<_> = texevents::lingered(last).into_iter().map(|(handle, _)| handle).collect();
        over.sort_unstable();
        assert_eq!(over, [slot(0), slot(1)]);
        assert!(texevents::lingered(last).is_empty());
    }

    /// A shader picks the slot by its index: no bind makes it again.
    #[test]
    fn a_copied_record_shows_the_texture_placed_again_at_its_address() {
        use crate::texevents::{self, BC7_HANDLE_KEY};
        // The registry, its queue and the held slots are the process's.
        if crate::host::test_card::apart() {
            return;
        }
        let heap = super::test_view_heap_with_records();
        assert!(heap.host.set(Some(super::host::HostHeap::stand_in(32))).is_ok());
        let host = heap.host.get().unwrap().as_ref().unwrap();
        // The title's own heap, and three of its records' textures: one that is placed again,
        // one that is not, and one with another at its address since.
        let mut own = [[0u64; 4]; 3];
        let own_at = own.as_mut_ptr() as u64;
        let shape = std::sync::Arc::new(texevents::bc7_handle_shape(0, 0));
        let address = |n: u64| 0x12_3400_0000 + (n << 28);
        let place = |n: u64, key: [u32; 14]| {
            let texture = crate::heaps::stand_in::buffer();
            let hosted = texevents::test_loaded(&shape, Some(texture.clone()));
            texevents::handle_shows(address(n), key, 0, shape.clone(), hosted.clone());
            (texture, hosted)
        };
        let copy = |n: u64| super::copy_simple(std::ptr::null(), 1, heap.start + n * 32, own_at + n * 32, super::VIEWS_KIND);
        let old = [0, 1, 2].map(|n| {
            let mut desc = [0; 16];
            (desc[0], desc[1], desc[5]) = (98, 4, 12);
            (desc[10], desc[11]) = (address(n) as u32, (address(n) >> 32) as u32);
            let view = super::View::Placed(false, BC7_HANDLE_KEY, desc);
            let (texture, hosted) = place(n, BC7_HANDLE_KEY);
            hosted.set_sent(1);
            assert!(super::write_record(own_at + n * 32, view.clone()));
            copy(n);
            // (Without a device the slot is noted as made by hand.)
            let [_, i, generation] = super::read_record::<3>(heap.start + n * 32);
            let key = u64::from(generation) << 32 | u64::from(i);
            assert!(matches!(texevents::hold(heap.start + n * 32, key, &view, false), texevents::Hold::Make(..)));
            host.made_for_test(n as u32, key, &texture);
            (texture, key)
        });
        for n in 0..3 {
            texevents::released(address(n) as usize, 1 << 16);
        }
        let (again, hosted) = place(0, BC7_HANDLE_KEY);
        let mut other = BC7_HANDLE_KEY;
        other[4] *= 2;
        place(2, other);
        // The title copies its records again. The words are the same.
        for n in 0..3 {
            copy(n);
            assert_eq!(host.shown_for_test(n as u32), (old[n as usize].1, Some(old[n as usize].0.clone())));
        }
        // Two frames on, as a submission drains: no list reads the released textures any more.
        texevents::linger_batch(texevents::take().expect("three slots").unbind, 0);
        crate::frame::pass_for_test(2);
        let slot = |n: u64| heap.start + n * 32;
        let mut over = texevents::lingered(0);
        over.sort_by_key(|(handle, _)| *handle);
        assert_eq!(over.iter().map(|o| o.0).collect::<Vec<_>>(), [slot(0), slot(1), slot(2)]);
        let gone: Vec<bool> =
            over.iter().map(|(handle, hosted)| super::unmake_shown(*handle, hosted.made().unwrap())).collect();
        for n in 0..3 {
            assert_eq!(host.shown_for_test(n), (0, None), "{n} shows the released texture");
        }
        // Where the same texture is again the slot waits for its copy, and is made then;
        // where none or another is, it reads null as the console's names nothing it can show.
        assert_eq!(gone, [false, true, true], "left null for good");
        let waits = [0, 1, 2].map(|n| !texevents::linger_over(slot(n)));
        assert_eq!(waits, [true, false, false]);
        assert!(texevents::due().is_empty());
        hosted.set_sent(1);
        assert_eq!(texevents::due(), [slot(0)]);
        drop(again);
    }

    /// A bind asks the key that is read without the lock first ([`super::host::HostHeap::mirror_by`]).
    #[test]
    fn a_slot_made_null_at_the_end_of_its_linger_is_made_by_the_next_bind() {
        use crate::texevents::{self, BC7_HANDLE_KEY};
        // The registry, its queue and the held slots are the process's.
        if crate::host::test_card::apart() {
            return;
        }
        let heap = super::test_view_heaps_in_one_place(1)();
        let host = heap.host.get().unwrap().as_ref().unwrap();
        let _textures = a_street(&heap, 1);
        let slot = heap.handle(0).unwrap();
        let (key, _) = host.shown_for_test(0);
        assert!(host.mirror(0, slot, true).is_some());
        assert_eq!(host.shown_for_test(0).0, key, "a slot that shows its record is left alone");
        texevents::released(street_at(0) as usize, 1 << 16);
        texevents::linger_batch(texevents::take().expect("the slot").unbind, 0);
        crate::frame::pass_for_test(3);
        for (handle, hosted) in texevents::lingered(0) {
            assert!(super::unmake_shown(handle, hosted.made().unwrap()));
        }
        assert_eq!(host.shown_for_test(0), (0, None));
        // The title places the same texture there again. The slot's record, a copy, is the one it had.
        let shape = std::sync::Arc::new(texevents::bc7_handle_shape(0, 0));
        let hosted = texevents::test_loaded(&shape, Some(crate::heaps::stand_in::buffer()));
        texevents::handle_shows(street_at(0), BC7_HANDLE_KEY, 0, shape, hosted);
        assert!(host.mirror(0, slot, true).is_some());
        // (It is made once the texture's copy has run. Until then it is held.)
        assert!(!texevents::linger_over(slot), "the bind took the null slot for one that shows its record");
    }

    /// What a slot shows is its slot's alone here, and a list on the card may read it.
    #[test]
    fn a_heap_let_go_keeps_what_it_shows_until_the_running_submission_ends() {
        use crate::heaps::stand_in::{buffer, holders};
        // The submissions' counts are the process's.
        if crate::host::test_card::apart() {
            return;
        }
        let shown = || {
            let heap = super::test_view_heap_with_records();
            assert!(heap.host.set(Some(super::host::HostHeap::stand_in(32))).is_ok());
            let texture = buffer();
            heap.host.get().unwrap().as_ref().unwrap().made_for_test(5, 7, &texture);
            assert_eq!(holders(&texture), 2);
            (heap, texture)
        };
        let let_go = |texture| {
            // (A thread of its own may let go of what a submission kept.)
            let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while holders(texture) > 1 {
                assert!(std::time::Instant::now() < until, "never let go");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        };
        // Nothing runs: at once.
        let (heap, texture) = shown();
        drop(heap);
        assert_eq!(holders(&texture), 1);
        crate::host::submission_for_test(true);
        let (heap, texture) = shown();
        let handle = heap.start;
        drop(heap);
        assert_eq!(holders(&texture), 2, "let go under the submission running");
        // It is no heap of the title's any more.
        assert!(super::shader_slot(handle).is_none());
        crate::host::submission_for_test(false);
        let_go(&texture);
    }

    #[test]
    fn a_window_of_the_log_is_its_own_views_or_told_to_be_incomplete() {
        let keep = 5;
        let mut log = std::collections::VecDeque::new();
        assert_eq!(super::ended_from(&log, 0, 1), None);
        for count in 1..=12u64 {
            if log.len() == keep {
                log.pop_front();
            }
            log.push_back((count, count as u32 * 7));
            for after in 0..14 {
                for upto in after + 1..16 {
                    let kept = log.front().is_some_and(|e| e.0 <= after + 1);
                    let all = (after + 1..=upto.min(count)).map(|c| c as u32 * 7).collect();
                    let asked = super::ended_from(&log, after, upto);
                    assert_eq!(asked, kept.then_some(all), "{after}..={upto} of {count}");
                }
            }
        }
    }

    #[test]
    fn stripes_separate_slots_and_repeated_heap_offsets() {
        let stripe = |span: u64| std::ptr::from_ref(super::stripe(span * super::STRIPE_SPAN));
        let group: std::collections::HashSet<_> = (0..4096).map(stripe).collect();
        assert_eq!(group.len(), 4096);
        for stride in [1, 64, 4096, 1 << 24] {
            assert_ne!(stripe(0), stripe(stride));
        }
        assert!(std::ptr::eq(super::stripe(0), super::stripe(255)));
        assert!(!std::ptr::eq(super::stripe(0), super::stripe(256)));
    }

    #[test]
    fn normalize_placed_desc_preserves_tex1d_array_srv_min_lod_clamp() {
        let mut a = [0xDEAD_BEEF; 16];
        a[0] = 28; // DXGI_FORMAT_R8G8B8A8_UNORM
        a[1] = 3; // D3D12_SRV_DIMENSION_TEXTURE1DARRAY
        a[2] = 0x1688; // Shader4ComponentMapping
        a[3] = 0xCAFE_BABE; // alignment padding (must be zeroed)
        a[4] = 0; // MostDetailedMip
        a[5] = 4; // MipLevels
        a[6] = 1; // FirstArraySlice
        a[7] = 2; // ArraySize
        a[8] = 2.0f32.to_bits(); // ResourceMinLODClamp (must survive)
        a[9] = 0xBAAD_F00D; // union tail padding (must be zeroed)
        a[10] = 0x1111_2222; // placed address lo
        a[11] = 0x0000_0001; // placed address hi
        // a[12..16] stay 0xDEAD_BEEF (console trailing fields, must be zeroed)

        let norm_a = normalize_placed_desc(false, &a);
        assert_eq!(norm_a[3], 0, "SRV alignment padding word 3 must be zeroed");
        assert_eq!(
            norm_a[8],
            2.0f32.to_bits(),
            "Texture1DArray SRV ResourceMinLODClamp (word 8) must be preserved"
        );
        assert_eq!(norm_a[9], 0, "SRV union tail word 9 must be zeroed");
        assert_eq!(norm_a[10], a[10]);
        assert_eq!(norm_a[11], a[11]);
        assert_eq!(
            &norm_a[12..],
            &[0, 0, 0, 0],
            "console trailing words 12..16 must be zeroed"
        );

        let mut b = a;
        b[8] = 3.0f32.to_bits();
        let resource = [0u32; 14];
        assert_ne!(
            shape_of(false, &resource, &a).0,
            shape_of(false, &resource, &b).0,
            "Texture1DArray SRVs with different ResourceMinLODClamp must produce distinct Shape keys"
        );

        let mut a_dirty = a;
        a_dirty[3] = 0x1234_5678;
        a_dirty[9] = 0x8765_4321;
        a_dirty[12] = 0xAAAA_BBBB;
        assert_eq!(
            shape_of(false, &resource, &a).0,
            shape_of(false, &resource, &a_dirty).0,
            "identical Texture1DArray SRVs with different padding/tail garbage must produce the same Shape key"
        );

        // UAV Texture1DArray uses 5 words (0..5); words 5..10 remain zeroed.
        let mut uav = [0xDEAD_BEEF; 16];
        uav[0] = 28;
        uav[1] = 3; // D3D12_UAV_DIMENSION_TEXTURE1DARRAY
        uav[2] = 0; // MipSlice
        uav[3] = 1; // FirstArraySlice
        uav[4] = 2; // ArraySize
        uav[10] = 0x3333_4444;
        uav[11] = 0x0000_0002;
        let norm_uav = normalize_placed_desc(true, &uav);
        assert_eq!(&norm_uav[..5], &uav[..5]);
        assert_eq!(&norm_uav[5..10], &[0; 5]);
        assert_eq!(norm_uav[10], uav[10]);
        assert_eq!(norm_uav[11], uav[11]);
        assert_eq!(&norm_uav[12..], &[0; 4]);
    }
}
