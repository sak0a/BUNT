//! Host buffers cut from heaps of ours, for the buffers a frame makes and
//! lets go.
//!
//! A committed buffer is an allocation of the graphics kernel's on
//! Microsoft's runtime (`crate::made`): made and freed every frame by the
//! hundred, they keep the card at paging work. A placed buffer is a piece of
//! a heap that stays: making one maps nothing, and letting it go gives its
//! piece back for the next. vkd3d-proton cuts its buffers so by itself.
//!
//! Pieces use 64 KiB placement except for the dedicated tight copy pools.
//! A normal piece is given back when the host destroys the buffer, by a
//! private-data object of the buffer's that the host releases then (as
//! `crate::host`'s `Gone`). The layer lets a buffer go only once the
//! submissions that name it have finished (`crate::host::retire`, a list's
//! reset), so a piece is never taken again while the card may use it.
//!
//! What a piece holds when it is taken again is what the buffer before it
//! held: a committed buffer starts zeroed, a placed one does not (and a new
//! heap of [`Kind::Shared`] is not zeroed either, [`unzeroed`]). So only
//! buffers whose taker writes every byte it reads later are cut here: upload
//! memory the CPU fills, read-back buffers a copy fills, ray tracing's
//! structures, scratch, decoded inputs, instance arrays and compacted sizes
//! (zeroed by their maker), and a list's indirect arguments. Host copies of
//! title memory can read unwritten padding. Only the dedicated pools in
//! [`copies`] accept those, with a clear before a range becomes free again.
//!
//! A piece may also be taken with no buffer in it ([`Tiles`]): the memory
//! that tiles of a reserved buffer are mapped to, ray tracing's structure
//! memory and positions' pool (`crate::sparse`), whose takers write every
//! byte before it is read too.
//!
//! **Heaps go back.** A piece is taken from the fullest heap that has room
//! for it, so that pieces gather in few heaps and the others empty. A heap
//! with every piece free is released, but for one spare of each kind kept
//! empty for the next buffers: made and let go every frame, they would
//! otherwise make and release a heap at the boundary, also while the card's
//! use is past the layer's target, where it stays on a small card. So
//! memory the reserved buffers give back is the card's again, but for one
//! heap for up to a minute. Low system RAM shortens the wait for RAM-backed heaps
//! (idle spare release ported from a fork of this layer, GPL-3.0-or-later).
//! Those for uploads are small, and up to four empty ones stay for the run ([`upload`]).
//! A heap's number stays its own while it lives (pieces name it); a released
//! one's number is taken by the next heap made. Releasing is safe once every
//! piece is free: a buffer's piece is given back when the host destroys the
//! buffer, and a [`Tiles`] only once no tile is mapped to it and no
//! submission may use it.
//!
//! **The lock.** `POOLS` protects the table of heaps and their free pieces.
//! The driver call that makes a heap ([`apart::make`]) is made with no lock
//! held; the heap is installed under the lock afterwards, its number looked
//! for again there ([`take`]). A heap is released after the lock is let go ([`put_back`]).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

pub(crate) mod ahead;
pub(crate) mod apart;
pub(crate) mod copies;
#[cfg(test)]
pub(crate) mod stand_in;
mod upload;

/// A heap's size, and the largest buffer cut from one (larger ones are
/// committed, as before).
const HEAP: u64 = 128 << 20;
const MOST: u64 = 32 << 20;
/// What a buffer is placed on (`D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT`).
const STEP: u64 = 64 << 10;
/// Fixed-tile heap size for [`Kind::CardTilesFixed`] when compact heaps are
/// enabled: isolates immovable RT structure/position sparse tiles (64 KiB and
/// 1 MiB) from transient frame buffer heaps so `Kind::Card` heaps can empty
/// (upstream PR #5692 via victory-bogdy V2.4 `vb-engine` `heaps.rs`,
/// GPL-3.0-or-later).
const FIXED_TILE_HEAP: u64 = 4 << 20;
/// A heap of [`Kind::Shared`] ([`quick_shared`]): room for 512 calls' sizes of
/// compacted structures at once. The largest buffer cut from one still fits.
const SHARED_HEAP: u64 = MOST;

/// `BUNT_COMPACT_HEAPS=1` splits out fixed RT tiles and selects five
/// size-segregated texture pools. `BUNT_TEX_BLOCK_MB=8..256` can set
/// the texture block size independently. Ported from victory-bogdy V2.4
/// (`vb-engine` `heaps.rs`, `texheap.rs`, `d3d12ma/shim.cpp`, GPL-3.0-or-later).
pub(crate) fn compact_heaps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("BUNT_COMPACT_HEAPS").is_ok_and(|v| {
            matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "1" | "on" | "true" | "yes"
            )
        });
        if on {
            tracing::info!(
                "heaps: fixed RT tiles and size-segregated texture pools (BUNT_COMPACT_HEAPS=1)"
            );
        }
        on
    })
}

/// Ordinary card buffers start at 8 MiB on every profile. Set
/// `BUNT_CARD_HEAP_MB=0` for the previous compact or regular minimum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CardHeap {
    minimum: u64,
    split_tiles: bool,
}

impl CardHeap {
    fn select(compact: bool, value: Option<&str>) -> Self {
        // Keep the existing RT tile routing. Only the original manual
        // overrides opt non-compact profiles into the fixed tile pool.
        let value = value.map(str::trim);
        let (minimum, split_tiles) = match value {
            None | Some("8") => (8 << 20, compact),
            Some("32") => (32 << 20, true),
            Some("64") => (64 << 20, true),
            Some("128") => (HEAP, true),
            Some(raw) => {
                if raw != "0" {
                    tracing::warn!(
                        "BUNT_CARD_HEAP_MB expects 0, 8, 32, 64 or 128, using legacy sizing"
                    );
                }
                (if compact { 32 << 20 } else { HEAP }, compact)
            }
        };
        Self {
            minimum,
            split_tiles,
        }
    }

    fn size_for(self, len: u64) -> u64 {
        // Both callers cap len at MOST. Keep larger requests placeable
        // and round new heaps to reusable 8, 16 or 32 MiB sizes.
        if len > self.minimum {
            len.next_power_of_two()
        } else {
            self.minimum
        }
    }
}

fn configured_card_heap() -> CardHeap {
    static CARD: std::sync::OnceLock<CardHeap> = std::sync::OnceLock::new();
    *CARD.get_or_init(|| {
        let raw = std::env::var("BUNT_CARD_HEAP_MB").ok();
        let card = CardHeap::select(compact_heaps(), raw.as_deref());
        tracing::info!(
            minimum_mib = card.minimum >> 20,
            fixed_rt_tiles = card.split_tiles,
            "card buffer heap policy (BUNT_CARD_HEAP_MB)"
        );
        card
    })
}

fn heap_size_of(kind: Kind, len: u64) -> u64 {
    match kind {
        Kind::CardTilesFixed => FIXED_TILE_HEAP,
        Kind::OwnedCopy | Kind::UploadedCopy | Kind::TightOwned | Kind::TightUploaded => copies::capacity(),
        Kind::Card => configured_card_heap().size_for(len),
        Kind::Shared if quick_shared() => SHARED_HEAP,
        Kind::Upload => upload::heap(),
        Kind::ReadBack | Kind::Shared => HEAP,
    }
}

/// How many empty heaps of `kind` stay beside each other, the spare among them.
fn kept_empty(kind: usize) -> usize {
    if kind == Kind::Upload as usize { upload::spares() } else { ahead::wanted_of(kind) }
}

/// `BUNT_PC_HEAPS_QUICK` (on by default, `0` or `off` turns it off): a heap
/// of the PC's memory that shaders write ([`Kind::Shared`]) is small
/// ([`SHARED_HEAP`]) and not zeroed ([`unzeroed`]), as its maker, a thread
/// that records the world's first structures, waits for it, and other
/// threads' creations wait behind it. (After recompdev's tequila 19edd851,
/// `crates/larp-gpu/src/heaps.rs`, GPL-3.0-or-later: 6 to 50 ms for the
/// zeroed heap of 128 MiB in 88 runs, of which 2 MiB were used.)
fn quick_shared() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(
        &ON,
        "BUNT_PC_HEAPS_QUICK",
        "heaps of the PC's memory shaders write are small and not zeroed",
    )
}

/// What a heap of `kind` is made with beside [`D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS`]:
/// for [`Kind::Shared`] the leave not to zero it. Its one user, ray tracing's
/// compacted sizes (`crate::rt` `post_build`), zeroes every byte before the
/// card or the CPU reads one.
///
/// Every other kind stays zeroed, as somebody may read a byte of a new heap
/// before it is written:
/// - [`Kind::Upload`]: a streamed piece whose system copy cannot be read is
///   sent up all the same (`crate::pieces` `go_up`);
/// - [`Kind::ReadBack`]: a texture read back through a box lands the whole
///   footprint, also what the box left out (`crate::list` `read_back`);
/// - the copy pools rely on it ([`copies`]);
/// - the card's heaps took no longer zeroed where it was measured (tequila's
///   commit above), and their users were not gone through here.
fn unzeroed(kind: Kind) -> D3D12_HEAP_FLAGS {
    if kind == Kind::Shared && quick_shared() {
        D3D12_HEAP_FLAG_CREATE_NOT_ZEROED
    } else {
        D3D12_HEAP_FLAG_NONE
    }
}

fn tile_kind(
    kind: Kind,
    pool: crate::hostmem::Pool,
    len: u64,
    split_tiles: bool,
) -> Kind {
    if split_tiles
        && kind == Kind::Card
        && matches!(pool, crate::hostmem::Pool::RayTracing)
        && len <= FIXED_TILE_HEAP
    {
        Kind::CardTilesFixed
    } else {
        kind
    }
}

fn is_card_kind(kind: usize) -> bool {
    kind == Kind::Card as usize
        || kind == Kind::CardTilesFixed as usize
        || kind == Kind::OwnedCopy as usize
        || kind == Kind::UploadedCopy as usize
        || kind == Kind::TightOwned as usize
        || kind == Kind::TightUploaded as usize
}

/// Where a buffer's memory is and how it is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
pub(crate) enum Kind {
    /// The card's memory; shaders may write it.
    Card = 0,
    /// Upload memory, mapped for writing.
    Upload = 1,
    /// Read-back memory.
    ReadBack = 2,
    /// System memory the CPU maps (write-back) and shaders read and write
    /// (`Host::shared_buffer`'s).
    Shared = 3,
    /// Card memory for immovable [`Tiles`] (RT structures and positions pool)
    /// in [`FIXED_TILE_HEAP`] heaps when compact heaps are enabled.
    CardTilesFixed = 4,
    /// Keep long-lived GPU-owned copies apart from uploaded buffer objects.
    OwnedCopy = 5,
    UploadedCopy = 6,
    /// Separate page pools keep every ordinary allocation on 64 KiB.
    TightOwned = 7,
    TightUploaded = 8,
}

const KINDS: usize = 9;

impl Kind {
    const ALL: [Kind; KINDS] = [
        Kind::Card,
        Kind::Upload,
        Kind::ReadBack,
        Kind::Shared,
        Kind::CardTilesFixed,
        Kind::OwnedCopy,
        Kind::UploadedCopy,
        Kind::TightOwned,
        Kind::TightUploaded,
    ];

    fn tight(self) -> bool {
        matches!(self, Kind::TightOwned | Kind::TightUploaded)
    }

    fn copy_pool(self) -> bool {
        matches!(self, Kind::OwnedCopy | Kind::UploadedCopy) || self.tight()
    }

    /// Whether its heaps are in the card's own memory.
    fn on_card(self) -> bool {
        is_card_kind(self as usize)
    }

    /// Where its heaps lie, for `crate::hostmem`.
    fn place(self) -> crate::hostmem::Place {
        if self.on_card() {
            crate::hostmem::Place::Card
        } else {
            crate::hostmem::Place::Pc
        }
    }
}

struct Heap {
    heap: ID3D12Heap,
    /// Actual capacity in bytes. Heaps of the same kind can differ in size.
    size: u64,
    /// Free pieces: offset to length, none touching another.
    free: BTreeMap<u64, u64>,
    /// Their bytes.
    free_bytes: u64,
    /// Excludes the guard at the end of a tight copy heap.
    usable: u64,
    /// Follows the heap through deferred release, including driver teardown.
    reservation: Option<copies::Reservation>,
}

impl Heap {
    fn empty(&self) -> bool {
        self.free_bytes == self.usable
    }
}

#[derive(Default)]
struct Pool {
    /// By number; `None`: released, the number free for the next heap made.
    heaps: Vec<Option<Heap>>,
    /// No heaps of this kind are asked for: the host refused one, a while
    /// for want of memory or for good.
    refused: crate::oom::Pause,
    /// The one empty spare heap and the timestamp (`now_ms`) when its final piece was returned.
    spare: Option<(usize, u64)>,
    /// Empty heaps beside the spare that are kept ready for ray tracing's chunks ([`ahead`]) or,
    /// where they are small, for uploads ([`upload`]), each with the time it was made or emptied at.
    ahead: Vec<(usize, u64)>,
}
// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Pool {}

static POOLS: Mutex<[Pool; KINDS]> = Mutex::new(
    [const {
        Pool {
            heaps: Vec::new(),
            refused: crate::oom::Pause::new(),
            spare: None,
            ahead: Vec::new(),
        }
    }; KINDS],
);

/// Buffers placed, buffers given back, pieces lost (a buffer that took no
/// private data), heaps released.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn pools() -> std::sync::MutexGuard<'static, [Pool; KINDS]> {
    POOLS.lock().unwrap_or_else(|e| e.into_inner())
}

impl Pool {
    /// Prefer the fullest suitable heap, then the first contiguous hole in it.
    fn try_take(&mut self, len: u64) -> Option<(ID3D12Heap, usize, u64)> {
        let mut best = None;
        let mut least = u64::MAX;
        for (i, entry) in self.heaps.iter().enumerate() {
            let Some(h) = entry else { continue };
            if h.free_bytes < len || h.free_bytes >= least {
                continue;
            }
            if let Some((&at, &n)) = h.free.iter().find(|&(_, &n)| n >= len) {
                best = Some((i, at, n));
                least = h.free_bytes;
                if least == len {
                    break;
                }
            }
        }
        let (i, at, n) = best?;
        let h = self.heaps[i].as_mut()?;
        h.free.remove(&at);
        if n > len {
            h.free.insert(at + len, n - len);
        }
        h.free_bytes -= len;
        let taken = (h.heap.clone(), i, at);
        self.no_spare(i);
        Some(taken)
    }

    /// The empty heaps it keeps.
    fn empties(&self) -> usize {
        usize::from(self.spare.is_some()) + self.ahead.len()
    }

    /// Since when heap `i` has been kept empty, if it is.
    fn empty_since(&self, i: usize) -> Option<u64> {
        let mut kept = self.spare.iter().chain(&self.ahead);
        kept.find(|(slot, _)| *slot == i).map(|&(_, since)| since)
    }

    /// The one of them that has been empty longest.
    fn oldest_empty(&self) -> Option<(usize, u64)> {
        self.spare.iter().chain(&self.ahead).min_by_key(|(_, since)| *since).copied()
    }

    /// Heap `i` is not one kept empty any more.
    fn no_spare(&mut self, i: usize) {
        if self.spare.is_some_and(|(slot, _)| slot == i) {
            self.spare = None;
        } else if !self.ahead.is_empty() {
            self.ahead.retain(|(slot, _)| *slot != i);
        }
    }

    /// Puts a heap made into the table; its number.
    fn install(&mut self, made: Heap) -> usize {
        match self.heaps.iter().position(Option::is_none) {
            Some(i) => {
                RECREATED.fetch_add(1, Ordering::Relaxed);
                self.heaps[i] = Some(made);
                i
            }
            None => {
                self.heaps.push(Some(made));
                self.heaps.len() - 1
            }
        }
    }
}

/// A heap of `size` bytes of `kind` from the host, in no table yet; or why it refused.
#[track_caller]
fn create(device: &ID3D12Device, kind: Kind, size: u64) -> Result<ID3D12Heap, HRESULT> {
    let mut desc = D3D12_HEAP_DESC {
        SizeInBytes: size,
        Properties: match kind {
            Kind::Card | Kind::CardTilesFixed | Kind::OwnedCopy | Kind::UploadedCopy
            | Kind::TightOwned | Kind::TightUploaded => {
                D3D12_HEAP_PROPERTIES {
                    Type: D3D12_HEAP_TYPE_DEFAULT,
                    ..Default::default()
                }
            }
            Kind::Upload => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_UPLOAD,
                ..Default::default()
            },
            Kind::ReadBack => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_READBACK,
                ..Default::default()
            },
            Kind::Shared => D3D12_HEAP_PROPERTIES {
                Type: D3D12_HEAP_TYPE_CUSTOM,
                CPUPageProperty: D3D12_CPU_PAGE_PROPERTY_WRITE_BACK,
                MemoryPoolPreference: D3D12_MEMORY_POOL_L0,
                ..Default::default()
            },
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | unzeroed(kind),
    };
    let mut made = apart::make(device, &desc, &kind);
    // (A system that does not know the flag.)
    if unzeroed(kind) != D3D12_HEAP_FLAG_NONE
        && made.as_ref().is_err_and(|e| e.code() == E_INVALIDARG)
    {
        desc.Flags = D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS;
        made = apart::make(device, &desc, &kind);
    }
    let heap = made.map_err(|e| e.code())?;
    crate::made::at("heap of placed buffers", size);
    crate::hostmem::heap_of_pieces(kind.place(), size);
    crate::residency::set_heap(
        device,
        &heap,
        if kind.copy_pool() {
            crate::residency::Priority::Elevated
        } else if kind.on_card() {
            crate::residency::Priority::Critical
        } else {
            crate::residency::Priority::Low
        },
    );
    crate::host::name(&heap, || "a heap of placed buffers".into());
    Ok(heap)
}

/// Reserve copy capacity before calling the driver with POOLS unlocked.
/// A concurrent take or return can open a hole while creation is in flight.
/// The time of a creation is counted in `waited`.
#[track_caller]
fn take(
    device: &ID3D12Device,
    kind: Kind,
    len: u64,
    waited: &ahead::Waited,
) -> Option<(ID3D12Heap, usize, u64)> {
    let copy_heap = kind.copy_pool();
    // The first budget lookup can acquire the card memory lock.
    let heap_bytes = heap_size_of(kind, len);
    let usable = heap_bytes - if kind.tight() { STEP } else { 0 };
    if len > usable {
        return None;
    }
    let reservation = {
        let mut pools = pools();
        let pool = &mut pools[kind as usize];
        if let Some(piece) = pool.try_take(len) {
            return Some(piece);
        }
        if pool.refused.on(crate::host::now_ms()) {
            return None;
        }
        if copy_heap {
            Some(copies::reserve(len, heap_bytes)?)
        } else {
            None
        }
    };
    let began = std::time::Instant::now();
    let made = create(device, kind, heap_bytes);
    let us = began.elapsed().as_micros() as u64;
    waited.add(us);
    let heap = match made {
        Ok(heap) => heap,
        Err(code) => {
            let mut pools = pools();
            let pool = &mut pools[kind as usize];
            if copy_heap && let Some(piece) = pool.try_take(len) {
                return Some(piece);
            }
            let now = crate::host::now_ms();
            // (Another thread's refusal of the same moment counts once.)
            if !pool.refused.on(now) {
                let pause_ms = pool.refused.refused(code, now);
                tracing::warn!(
                    kind = kind as usize,
                    error = ?code,
                    ?pause_ms,
                    "no heap for placed buffers: buffers of this kind are committed meanwhile (no pause_ms: for the run)"
                );
            }
            return None;
        }
    };
    let mut free = BTreeMap::new();
    if usable > len {
        free.insert(len, usable - len);
    }
    let mut made = Heap {
        heap: heap.clone(),
        size: heap_bytes,
        free,
        free_bytes: usable - len,
        usable,
        reservation,
    };
    let mut pools = pools();
    let pool = &mut pools[kind as usize];
    pool.refused.made();
    if let Some(book) = &mut made.reservation {
        if let Some(piece) = pool.try_take(len) {
            drop(pools);
            drop(heap);
            release(kind as usize, made);
            return Some(piece);
        }
        book.publish();
    }
    let number = pool.install(made);
    Some((heap, number, 0))
}

/// Gives a placed buffer's piece back ([`put_back`]), counted.
fn give(kind: usize, heap: usize, at: u64, len: u64) {
    put_back(kind, heap, at, len);
    COUNT[1].fetch_add(1, Ordering::Relaxed);
}

/// A piece free again: joined with the free pieces beside it. A heap it
/// leaves empty is released unless it is its kind's spare (module comment,
/// "Heaps go back") or kept for ray tracing's next chunks ([`ahead`]).
fn put_back(kind: usize, heap: usize, mut at: u64, mut len: u64) {
    let released = {
        let mut pools = pools();
        let pool = &mut pools[kind];
        let Some(Some(h)) = pool.heaps.get_mut(heap) else {
            return;
        };
        h.free_bytes += len;
        if let Some((&before, &n)) = h.free.range(..at).next_back()
            && before + n == at
        {
            h.free.remove(&before);
            at = before;
            len += n;
        }
        if let Some(&n) = h.free.get(&(at + len)) {
            h.free.remove(&(at + len));
            len += n;
        }
        h.free.insert(at, len);
        if !h.empty() {
            return;
        }
        let now = crate::host::now_ms();
        if pool.spare.is_none() {
            pool.spare = Some((heap, now));
            None
        } else if pool.empties() < kept_empty(kind) {
            pool.ahead.push((heap, now));
            None
        } else {
            pool.heaps[heap].take()
        }
    };
    // Dropped outside the lock: the host's release of the heap.
    if let Some(h) = released {
        retire(kind, h);
    }
}

/// `BUNT_HEAP_RELEASE_THREAD=1`: an emptied heap is released on a thread of its
/// own at below-normal priority, so the driver's teardown of 128 MiB does not
/// stall the thread that gave the last piece back (ported from victory-bogdy
/// V2.4 / vodka 0.7.3, GPL-3.0-or-later). Off by default; the launcher turns it
/// on per card series.
fn release_thread() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("BUNT_HEAP_RELEASE_THREAD")
            .is_ok_and(|v| matches!(v.trim(), "1" | "on" | "true" | "yes"));
        if on {
            tracing::info!("heaps: emptied heaps released on a background thread (BUNT_HEAP_RELEASE_THREAD)");
        }
        on
    })
}

/// Lowers the calling thread's priority: one of ours that makes or releases heaps.
fn below_normal() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: lowers this thread's own priority only.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Card bytes handed to the release thread and not yet gone.
static DEFERRED: AtomicU64 = AtomicU64::new(0);
/// The most card bytes that may wait for the release thread.
const MAX_DEFERRED: u64 = 256 << 20;

/// Whether `bytes` more may wait: under [`MAX_DEFERRED`] in all and the card
/// under its target (past it, memory goes back at once).
fn may_defer(bytes: u64, pending: &AtomicU64, card: Option<crate::cardmem::Figures>) -> bool {
    if card.is_some_and(|f| f.budget != 0 && f.used >= f.target()) {
        return false;
    }
    pending
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
            n.checked_add(bytes).filter(|&t| t <= MAX_DEFERRED)
        })
        .is_ok()
}

/// Releases `heap` on the release thread when [`release_thread`] is on and
/// it may wait; here otherwise (no thread, its queue full, or no headroom).
fn retire(kind: usize, heap: Heap) {
    use std::sync::{OnceLock, mpsc};
    if !release_thread() {
        return release(kind, heap);
    }
    let card = is_card_kind(kind);
    let bytes = heap.size;
    if card && !may_defer(bytes, &DEFERRED, crate::cardmem::figures()) {
        return release(kind, heap);
    }
    static REAPER: OnceLock<Option<mpsc::SyncSender<(usize, Heap)>>> = OnceLock::new();
    let tx = REAPER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<(usize, Heap)>(8);
        std::thread::Builder::new()
            .name("bunt-heap-release".into())
            .spawn(move || {
                below_normal();
                for (kind, heap) in rx {
                    let bytes = heap.size;
                    release(kind, heap);
                    if is_card_kind(kind) {
                        DEFERRED.fetch_sub(bytes, Ordering::Relaxed);
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    let sent = match tx {
        Some(tx) => tx.try_send((kind, heap)),
        None => Err(mpsc::TrySendError::Disconnected((kind, heap))),
    };
    if let Err(mpsc::TrySendError::Full((kind, heap)) | mpsc::TrySendError::Disconnected((kind, heap))) = sent {
        let bytes = heap.size;
        release(kind, heap);
        if card {
            DEFERRED.fetch_sub(bytes, Ordering::Relaxed);
        }
    }
}

/// The regular sweep releases empty heaps after their idle interval. An urgent
/// request can also release empty card heaps between sweeps or before that interval.
/// Ported from a fork of this layer, GPL-3.0-or-later.
pub(crate) fn trim_empty(now: u64, regular_idle_ms: Option<u64>, urgent: bool) -> (usize, u64) {
    trim(now, regular_idle_ms, urgent, false)
}

/// [`trim_empty`] for a card that runs short. One with memory of its own (`discrete`) wins nothing
/// by the empty heaps for uploads, which lie in the PC's: they stay, for the next street would
/// make them again, and a card that stays at its target took them every 2 s.
pub(crate) fn trim_for_card(
    now: u64,
    regular_idle_ms: Option<u64>,
    urgent: bool,
    discrete: bool,
) -> (usize, u64) {
    trim(now, regular_idle_ms, urgent, discrete && upload::stay_beside_a_card())
}

fn trim(now: u64, regular_idle_ms: Option<u64>, urgent: bool, uploads_stay: bool) -> (usize, u64) {
    let mut released = Vec::new();
    {
        let mut pools = pools();
        for (kind, pool) in pools.iter_mut().enumerate() {
            let min_idle_ms = if urgent && is_card_kind(kind) {
                0
            } else if kind == Kind::Upload as usize && uploads_stay {
                continue;
            } else if let Some(idle) = regular_idle_ms {
                idle
            } else {
                continue;
            };
            for i in 0..pool.heaps.len() {
                // Keep recently returned upload and card heaps warm on early trims.
                if (pool.empty_since(i)).is_some_and(|since| now.saturating_sub(since) < min_idle_ms)
                {
                    continue;
                }
                if pool.heaps[i].as_ref().is_some_and(Heap::empty)
                    && let Some(h) = pool.heaps[i].take()
                {
                    pool.no_spare(i);
                    released.push((kind, h));
                }
            }
        }
    }
    let count = released.len();
    let mut bytes = 0u64;
    for (kind, h) in released {
        bytes += h.size;
        release(kind, h);
    }
    (count, bytes)
}

fn release(kind: usize, heap: Heap) {
    let place = if is_card_kind(kind) {
        crate::hostmem::Place::Card
    } else {
        crate::hostmem::Place::Pc
    };
    crate::hostmem::heap_of_pieces_gone(place, heap.size);
    COUNT[3].fetch_add(1, Ordering::Relaxed);
    apart::gone(&Kind::ALL[kind]);
    let _at = crate::freeze::work(crate::freeze::Work::HostMemory, heap.size);
    drop(heap);
}

static IDLE_RELEASES: AtomicU64 = AtomicU64::new(0);
static RECREATED: AtomicU64 = AtomicU64::new(0);

/// New physical buffer heaps installed in slots vacated by a released heap of the same kind.
#[allow(dead_code)]
pub(crate) fn recreated() -> u64 {
    RECREATED.load(Ordering::Relaxed)
}

#[allow(dead_code)]
pub(crate) fn idle_releases() -> u64 {
    IDLE_RELEASES.load(Ordering::Relaxed)
}

/// Fast non-blocking check called from the submission sweep.
/// If `POOLS` is busy, returns `true` so the background worker checks on its own thread.
pub(crate) fn may_have_spare() -> bool {
    POOLS
        .try_lock()
        .map_or(true, |pools| {
            // (Those kept ready for ray tracing stay. Small ones for uploads go one by one, and
            // the spare need not be the last.)
            pools.iter().any(|pool| pool.spare.is_some()) || !pools[Kind::Upload as usize].ahead.is_empty()
        })
}

const NORMAL_SPARE_MS: u64 = 60_000;

/// How long the empty heaps of the PC's memory stay with enough of it.
fn normal_spare_ms() -> u64 {
    ram_spare_ms(None)
}

fn ram_spare_ms(headroom: Option<(u64, u64)>) -> u64 {
    // Physical pages can still be plentiful when Windows refuses another
    // commit (1455). Use the same emergency threshold as cardmem::auto.
    if headroom.is_some_and(|(_, commit)| commit < 512 << 20) {
        return 0;
    }
    let available = headroom.map(|(ram, commit)| ram.min(commit));
    let timeouts = if crate::memory_saver::enabled() {
        [20_000, 5_000, 2_000]
    } else {
        [NORMAL_SPARE_MS, 10_000, 2_000]
    };
    crate::host::ram_idle_ms(available, timeouts)
}

/// Releases empty spare heaps whose idle age exceeds their timeout, one of each kind at a call
/// while there is enough memory.
/// RAM-backed heaps (`Upload`, `ReadBack`, `Shared`) track RAM and commit headroom, and those for
/// uploads the switch for them ([`upload`]); `Card` keeps the 60 s timeout. Called from the
/// background pipeline-blobs worker thread.
pub(crate) fn release_idle(now: u64, available: Option<(u64, u64)>) {
    let ram_ms = ram_spare_ms(available);
    // Where memory is short all the small ones for uploads go at once, as one large heap would.
    while release_oldest(now, ram_ms) && ram_ms < normal_spare_ms() {}
}

/// One of each kind; whether one for uploads was among them.
fn release_oldest(now: u64, ram_ms: u64) -> bool {
    let released = {
        let mut pools = pools();
        std::array::from_fn::<_, KINDS, _>(|kind| {
            let pool = &mut pools[kind];
            // (Kept ready for ray tracing: the thread would make it again.)
            if pool.empties() <= ahead::wanted_of(kind) {
                return None;
            }
            let (index, since) = if kind == Kind::Upload as usize {
                pool.oldest_empty()?
            } else {
                pool.spare?
            };
            let timeout = if is_card_kind(kind) {
                NORMAL_SPARE_MS
            } else if kind == Kind::Upload as usize {
                upload::idle_ms(ram_ms, normal_spare_ms())?
            } else {
                ram_ms
            };
            if now.saturating_sub(since) < timeout {
                return None;
            }
            pool.no_spare(index);
            pool.heaps[index].take()
        })
    };
    let upload = released[Kind::Upload as usize].is_some();
    for (kind, heap) in released.into_iter().enumerate() {
        if let Some(heap) = heap {
            release(kind, heap);
            IDLE_RELEASES.fetch_add(1, Ordering::Relaxed);
        }
    }
    upload
}

/// The piece a placed buffer lies in, given back when the host destroys the
/// buffer: private data of the buffer, a minimal COM object (its first
/// field the table of `IUnknown`'s three methods). Its bytes are counted in
/// `pool` (`crate::hostmem`) while it is taken.
#[repr(C)]
struct Piece {
    methods: &'static Methods,
    refs: AtomicU32,
    pool: crate::hostmem::Pool,
    kind: Kind,
    heap: usize,
    at: u64,
    len: u64,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

static METHODS: Methods = Methods {
    query: Piece::query,
    add_ref: Piece::add_ref,
    release: Piece::release,
};

/// The key of a [`Piece`] in a buffer's private data.
const KEY: GUID = GUID::from_u128(0x8f3a_2c51_6d0b_4e7a_9c14_5b2e_71d8_a6f3);

impl Piece {
    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        if out.is_null() {
            return windows::Win32::Foundation::E_POINTER;
        }
        // SAFETY: the caller's pointers; `this` is a live `Piece`.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Piece::add_ref(this);
                *out = this;
                return windows::Win32::Foundation::S_OK;
            }
            *out = std::ptr::null_mut();
        }
        windows::Win32::Foundation::E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live `Piece`.
        let left = unsafe { &*this.cast::<Piece>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `buffer`.
            let piece = unsafe { Box::from_raw(this.cast::<Piece>()) };
            crate::hostmem::piece_back(piece.pool, piece.kind.place(), piece.len);
            give(piece.kind as usize, piece.heap, piece.at, piece.len);
        }
        left
    }
}

/// A buffer of `size` bytes of `kind` for `pool`, placed in a heap of ours,
/// starting in `state` with `flags`; `None` where it is too large for one
/// or no heap can be made (the caller makes a committed one, as before).
/// Its bytes are not zeroed.
#[track_caller]
pub(crate) fn buffer(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    size: u64,
    state: D3D12_RESOURCE_STATES,
    flags: D3D12_RESOURCE_FLAGS,
) -> Option<ID3D12Resource> {
    let len = size.max(1).next_multiple_of(STEP);
    if len > MOST {
        return None;
    }
    let (heap, number, at) = take(device, kind, len, &ahead::OTHERS)?;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size.max(1),
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a heap of ours and a piece of it nothing else lies in.
    let placed = unsafe { device.CreatePlacedResource(&heap, at, &desc, state, None, &mut made) };
    let Some(buffer) = placed.as_ref().ok().and(made) else {
        give(kind as usize, number, at, len);
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(
                error = ?placed.err(),
                size,
                kind = kind as usize,
                "a buffer could not be placed in a heap of ours: committed instead (said once)"
            );
        });
        return None;
    };
    let piece = Box::into_raw(Box::new(Piece {
        methods: &METHODS,
        refs: AtomicU32::new(1),
        pool,
        kind,
        heap: number,
        at,
        len,
    }));
    // SAFETY: a COM object of ours, its first field its method table; the
    // `IUnknown` made here owns the reference it was made with.
    let unknown = unsafe { IUnknown::from_raw(piece.cast()) };
    // SAFETY: a plain call on a live buffer; the host takes a reference of
    // its own, and releases it when it destroys the buffer.
    if unsafe { buffer.SetPrivateDataInterface(&KEY, &unknown) }.is_err() {
        // The piece is given back when `unknown` goes, right here: keep it
        // out of the heap instead, so that nothing else is placed in it
        // while this buffer lives.
        std::mem::forget(unknown);
        COUNT[2].fetch_add(1, Ordering::Relaxed);
    }
    // Counted while taken; a lost piece stays counted, as it stays taken.
    crate::hostmem::piece(pool, kind.place(), len);
    COUNT[0].fetch_add(1, Ordering::Relaxed);
    Some(buffer)
}

/// A piece of a heap of ours with no buffer placed in it: memory that tiles of a reserved
/// resource are mapped to (`crate::sparse`). Counted in its pool (`crate::hostmem`) while it is
/// held, and given back when it is dropped: its holder drops it only once no tile is mapped to
/// it and no submission that may use it is running, so a piece is never another buffer's while
/// the card may reach it through a mapping.
/// A piece that was one buffer's is another's only in a later submission: D3D12 needs no
/// aliasing barrier there ("the synchronization definition of ExecuteCommandLists is equivalent
/// to an aliasing barrier", `CreatePlacedResource`), and a buffer needs no initialization.
pub(crate) struct Tiles {
    heap: ID3D12Heap,
    number: usize,
    at: u64,
    len: u64,
    kind: Kind,
    pool: crate::hostmem::Pool,
}

// SAFETY: D3D12 heaps are free-threaded.
unsafe impl Send for Tiles {}
// SAFETY: as above.
unsafe impl Sync for Tiles {}

impl Tiles {
    /// The heap it lies in.
    pub(crate) fn heap(&self) -> &ID3D12Heap {
        &self.heap
    }

    /// Its offset in bytes. Only tight copies may start between 64 KiB tiles.
    pub(crate) fn at(&self) -> u64 {
        self.at
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        crate::hostmem::piece_back(self.pool, self.kind.place(), self.len);
        put_back(self.kind as usize, self.number, self.at, self.len);
    }
}

/// A piece of whole 64 KiB tiles (4 KiB pages for dedicated tight copies)
/// of a heap of `kind` for `pool`, with no buffer in it; `None` where it is larger or no heap
/// has room and none can be made.
pub(crate) fn tiles(
    device: &ID3D12Device,
    kind: Kind,
    pool: crate::hostmem::Pool,
    len: u64,
) -> Option<Tiles> {
    let step = if kind.tight() { copies::PAGE } else { STEP };
    if len == 0 || !len.is_multiple_of(step) || len > MOST {
        return None;
    }
    let kind = tile_kind(kind, pool, len, configured_card_heap().split_tiles);
    let rt = matches!(pool, crate::hostmem::Pool::RayTracing);
    let waited = if rt { &ahead::RT } else { &ahead::OTHERS };
    let (heap, number, at) = take(device, kind, len, waited)?;
    if rt && ahead::wanted_of(kind as usize) > 0 {
        ahead::ask(device, kind, ahead::wanted());
    }
    crate::hostmem::piece(pool, kind.place(), len);
    Some(Tiles {
        heap,
        number,
        at,
        len,
        kind,
        pool,
    })
}

/// For the line of `crate::made`: buffers placed and given back since the
/// start, pieces lost, heaps held, heaps released since the start.
pub(crate) fn counts() -> [u64; 5] {
    let heaps = pools()
        .iter()
        .map(|p| p.heaps.iter().flatten().count() as u64)
        .sum();
    [
        COUNT[0].load(Ordering::Relaxed),
        COUNT[1].load(Ordering::Relaxed),
        COUNT[2].load(Ordering::Relaxed),
        heaps,
        COUNT[3].load(Ordering::Relaxed),
    ]
}

#[cfg(test)]
mod refusal_tests {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
    use windows::core::{GUID, HRESULT};

    /// A device that refuses every heap with `code`.
    #[repr(C)]
    struct Device {
        table: *const ID3D12Device_Vtbl,
        code: HRESULT,
        asked: usize,
    }

    unsafe extern "system" fn create_heap(
        this: *mut c_void,
        _: *const D3D12_HEAP_DESC,
        _: *const GUID,
        _: *mut *mut c_void,
    ) -> HRESULT {
        // SAFETY: called through the table of a live `Device`.
        unsafe {
            (*this.cast::<Device>()).asked += 1;
            (*this.cast::<Device>()).code
        }
    }

    unsafe extern "system" fn unexpected() {
        eprintln!("a device call no taking of a piece makes");
        std::process::abort();
    }

    #[test]
    fn a_kind_of_heap_refused_for_want_of_memory_is_asked_for_again_later() {
        if crate::host::test_card::apart() {
            return;
        }
        const METHODS: usize = size_of::<ID3D12Device_Vtbl>() / size_of::<usize>();
        let mut methods = [unexpected as unsafe extern "system" fn() as usize; METHODS];
        let table = methods.as_mut_ptr().cast::<ID3D12Device_Vtbl>();
        // SAFETY: `methods` has the table's size, and every entry is a function.
        unsafe { (*table).CreateHeap = create_heap };
        // (A kind no other test takes pieces of.)
        let kind = Kind::ReadBack;
        for (code, asked_again) in [(E_OUTOFMEMORY, true), (E_INVALIDARG, false)] {
            let mut device = Device { table, code, asked: 0 };
            let at = (&raw mut device).cast::<c_void>();
            // A frame's buffers, all of which are committed.
            let burst = || {
                for _ in 0..500 {
                    // SAFETY: `at` stands for a device for this call.
                    let host = unsafe { ID3D12Device::from_raw_borrowed(&at) }.unwrap();
                    assert!(take(host, kind, STEP, &ahead::OTHERS).is_none());
                }
                // SAFETY: a plain read of the live `device`.
                unsafe { (*at.cast::<Device>()).asked }
            };
            assert_eq!(burst(), 1, "{code:?}");
            std::thread::sleep(std::time::Duration::from_millis(600));
            assert_eq!(burst(), 1 + usize::from(asked_again), "{code:?}");
            pools()[kind as usize].refused.made();
        }
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn ram_spares_retire_on_critical_commit_with_free_physical_memory() {
        let plenty = 12 << 30;
        assert_eq!(ram_spare_ms(Some((plenty, (512 << 20) - 1))), 0);
        assert_eq!(ram_spare_ms(Some((plenty, 512 << 20))), 2_000);
        assert_eq!(ram_spare_ms(Some((1 << 30, plenty))), 2_000);
        assert_eq!(ram_spare_ms(Some((plenty, plenty))), ram_spare_ms(None));
    }

    #[test]
    #[ignore = "isolated WARP device and process-wide heap pools"]
    fn critical_commit_releases_only_unused_ram_heaps() -> windows::core::Result<()> {
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::*;
        // SAFETY: create a local software adapter and device.
        let device = unsafe {
            let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))?
                .EnumWarpAdapter::<IDXGIAdapter1>()?;
            let mut warp: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut warp)?;
            warp.unwrap()
        };
        let (upload, slot, at) = take(&device, Kind::Upload, STEP, &ahead::OTHERS).unwrap();
        let (card, other, offset) = take(&device, Kind::Card, STEP, &ahead::OTHERS).unwrap();
        drop(card);
        put_back(Kind::Card as usize, other, offset, STEP);
        let pressure = Some((12 << 30, 128 << 20));
        release_idle(crate::host::now_ms(), pressure);
        assert!(pools()[Kind::Upload as usize].heaps[slot].is_some());
        drop(upload);
        put_back(Kind::Upload as usize, slot, at, STEP);
        let now = crate::host::now_ms();
        release_idle(now, Some((12 << 30, 8 << 30)));
        assert!(pools()[Kind::Upload as usize].heaps[slot].is_some());
        release_idle(now, pressure);
        assert!(pools()[Kind::Upload as usize].heaps[slot].is_none());
        assert!(pools()[Kind::Card as usize].heaps[other].is_some());
        release_idle(now + NORMAL_SPARE_MS, pressure);
        assert!(pools()[Kind::Card as usize].heaps[other].is_none());

        // Repeat across two minutes of simulated one-second sweeps. Hold
        // one piece while returning its neighbour, then release the last
        // piece. Critical pressure must not strand slots or free live data.
        for kind in [Kind::Upload, Kind::ReadBack] {
            let pool = kind as usize;
            let slots = pools()[pool].heaps.len().max(1);
            let before = IDLE_RELEASES.load(Ordering::Relaxed);
            for second in 0..120 {
                let (live, index, at) = take(&device, kind, STEP, &ahead::OTHERS).unwrap();
                let (adjacent, same, next) = take(&device, kind, STEP, &ahead::OTHERS).unwrap();
                assert_eq!(index, same);
                drop(adjacent);
                put_back(pool, same, next, STEP);
                let tick = now + second * 1_000;
                release_idle(tick, pressure);
                assert!(pools()[pool].heaps[index].is_some());
                drop(live);
                put_back(pool, index, at, STEP);
                release_idle(tick, pressure);
                assert!(pools()[pool].heaps[index].is_none());
                assert_eq!(pools()[pool].heaps.len(), slots);
            }
            assert_eq!(IDLE_RELEASES.load(Ordering::Relaxed) - before, 120);
            let (recovered, index, at) = take(&device, kind, STEP, &ahead::OTHERS).unwrap();
            drop(recovered);
            put_back(pool, index, at, STEP);
            release_idle(crate::host::now_ms(), Some((12 << 30, 8 << 30)));
            assert!(pools()[pool].heaps[index].is_some());
            release_idle(crate::host::now_ms() + NORMAL_SPARE_MS, pressure);
        }
        Ok(())
    }

    #[test]
    #[ignore = "run alone with BUNT_COMPACT_HEAPS=1 and BUNT_CARD_HEAP_MB unset"]
    fn small_card_heaps_reuse_ranges_and_fit_larger_tiles() {
        use crate::hostmem::Pool::{Geometry, RayTracing};
        use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};

        // SAFETY: WARP creation with an owned adapter and valid device output.
        let device = unsafe {
            let adapter: IDXGIAdapter = CreateDXGIFactory1::<IDXGIFactory4>()
                .unwrap()
                .EnumWarpAdapter()
                .unwrap();
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device).unwrap();
            device.unwrap()
        };
        let take_tiles = |pool, len| tiles(&device, Kind::Card, pool, len).unwrap();
        // SAFETY: GetDesc only reads the live heap held by the tiles.
        let bytes = |t: &Tiles| unsafe { t.heap().GetDesc().SizeInBytes };
        let first = take_tiles(Geometry, 4 << 20);
        assert_eq!(bytes(&first), 8 << 20);
        let second = take_tiles(Geometry, 4 << 20);
        assert_eq!(first.heap(), second.heap());
        assert_eq!(second.at(), 4 << 20);
        drop(first);
        let reused = take_tiles(Geometry, 4 << 20);
        assert_eq!(reused.heap(), second.heap());
        assert_eq!(reused.at(), 0);
        let larger = take_tiles(Geometry, (8 << 20) + STEP);
        let largest = take_tiles(Geometry, MOST);
        let fixed = take_tiles(RayTracing, STEP);
        assert_eq!(bytes(&larger), 16 << 20);
        assert_eq!(bytes(&largest), MOST);
        assert_eq!(bytes(&fixed), FIXED_TILE_HEAP);
        assert!(tiles(&device, Kind::Card, Geometry, MOST + STEP).is_none());
        // A placed buffer follows the same sizing rule after rounding to STEP.
        let placed = buffer(
            &device,
            Kind::Card,
            Geometry,
            (16 << 20) + 1,
            D3D12_RESOURCE_STATE_COMMON,
            D3D12_RESOURCE_FLAG_NONE,
        )
        .unwrap();
        let tail = take_tiles(Geometry, (16 << 20) - STEP);
        assert_eq!(bytes(&tail), MOST);
        assert_eq!(tail.at(), (16 << 20) + STEP);
        drop((placed, tail));
        drop((second, reused, larger, largest, fixed));
        trim_empty(u64::MAX, None, true);
        assert_eq!(counts()[3], 0);
    }

    #[test]
    fn deferred_releases_stop_at_the_cap_and_past_the_target() {
        use crate::cardmem::Figures;
        let pending = AtomicU64::new(0);
        assert!(may_defer(128 << 20, &pending, None));
        assert!(may_defer(128 << 20, &pending, None));
        assert!(!may_defer(1, &pending, None));
        pending.store(0, Ordering::Relaxed);
        let f = Figures { budget: 8 << 30, system: 12 << 30, used: 8 << 30 };
        assert!(!may_defer(1, &pending, Some(f)));
        assert_eq!(pending.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn small_card_heaps_preserve_manual_sizes_and_tile_policy() {
        for compact in [false, true] {
            let auto = CardHeap::select(compact, None);
            assert_eq!(auto, CardHeap::select(compact, Some("8")));
            assert_eq!(auto.split_tiles, compact);
            for (len, mib) in [
                (STEP, 8),
                (8 << 20, 8),
                ((8 << 20) + STEP, 16),
                (16 << 20, 16),
                ((16 << 20) + STEP, 32),
                (MOST, 32),
            ] {
                assert_eq!(auto.size_for(len), mib << 20);
            }
            for raw in ["0", "16", "invalid"] {
                let prior = CardHeap::select(compact, Some(raw));
                assert_eq!(prior.minimum, if compact { 32 << 20 } else { HEAP });
                assert_eq!(prior.split_tiles, compact);
            }
            for (raw, mib) in [("32", 32), (" 64 ", 64), ("128", 128)] {
                let manual = CardHeap::select(compact, Some(raw));
                assert_eq!(manual.size_for(STEP), mib << 20);
                assert_eq!(manual.size_for(MOST), mib << 20);
                assert!(manual.split_tiles);
            }
        }
        assert_eq!(heap_size_of(Kind::ReadBack, STEP), HEAP);
        assert_eq!(heap_size_of(Kind::CardTilesFixed, STEP), FIXED_TILE_HEAP);
    }

    /// The first buffer of each kind, as its users ask for it, and the heap it makes.
    #[test]
    fn only_the_shared_heap_is_small_and_not_zeroed() {
        if crate::host::test_card::apart() {
            return;
        }
        use super::stand_in::{ASKED, Bench, next};
        use windows::Win32::Foundation::E_OUTOFMEMORY;
        let bench = Bench::new();
        let asked = || std::mem::take(&mut *ASKED.lock().unwrap());
        let plain = D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS.0;
        let not_zeroed = plain | D3D12_HEAP_FLAG_CREATE_NOT_ZEROED.0;
        // (Not taken from its pool, which another test asks a device of its own for.)
        let size = heap_size_of(Kind::Shared, STEP);
        drop(create(&bench.device, Kind::Shared, size).unwrap());
        assert_eq!(asked(), [(not_zeroed, 32 << 20)]);
        // The largest buffer that is placed fits in one of that size.
        assert!(heap_size_of(Kind::Shared, MOST) >= MOST);

        for kind in [
            Kind::Card,
            Kind::Upload,
            Kind::ReadBack,
            Kind::CardTilesFixed,
            Kind::OwnedCopy,
            Kind::UploadedCopy,
            Kind::TightOwned,
            Kind::TightUploaded,
        ] {
            let size = heap_size_of(kind, STEP);
            drop(create(&bench.device, kind, size).unwrap());
            assert_eq!(asked(), [(plain, size)], "{kind:?}");
        }

        // A system that does not know the flag gets the heap without it; any
        // other refusal is one.
        next(|| E_INVALIDARG);
        assert!(create(&bench.device, Kind::Shared, SHARED_HEAP).is_ok());
        assert_eq!(asked(), [(not_zeroed, SHARED_HEAP), (plain, SHARED_HEAP)]);
        next(|| E_OUTOFMEMORY);
        assert_eq!(create(&bench.device, Kind::Shared, SHARED_HEAP).err(), Some(E_OUTOFMEMORY));
        assert_eq!(asked().len(), 1);
        next(|| E_INVALIDARG);
        assert_eq!(create(&bench.device, Kind::Upload, HEAP).err(), Some(E_INVALIDARG));
        assert_eq!(asked().len(), 1);
        bench.no_heaps();
    }

    #[test]
    fn compact_heap_sizing_and_fixed_tile_routing() {
        use crate::hostmem::Pool::{Geometry, RayTracing};
        assert_eq!(tile_kind(Kind::Card, RayTracing, STEP, false), Kind::Card);
        for size in [STEP, 1 << 20, FIXED_TILE_HEAP] {
            assert_eq!(tile_kind(Kind::Card, RayTracing, size, true), Kind::CardTilesFixed);
        }
        assert_eq!(tile_kind(Kind::Card, RayTracing, 8 << 20, true), Kind::Card);
        assert_eq!(tile_kind(Kind::Card, Geometry, 4 << 20, true), Kind::Card);
        assert!(is_card_kind(Kind::Card as usize));
        assert!(is_card_kind(Kind::CardTilesFixed as usize));
        assert!(!is_card_kind(Kind::Upload as usize));
    }
}
