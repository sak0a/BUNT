//! Memory that is there already for texture objects made in play
//! (`JAXE_TEXTURE_SLAB`, off by default).
//!
//! A texture object's host copy is a committed texture made at its first use
//! (`crate::resource`), on the thread that records the list: an allocation of
//! the graphics kernel's, which takes its turn with those of every other
//! thread. Tequila logged single ones of 5 to 59 ms in play for tables of 256
//! texels and pictures of 256x256, and 38 and 41 ms for pictures of 2048x2048,
//! each time the longest frame of its seconds (on a GeForce card). What it
//! costs on the machine at hand is `crate::resource`'s line. A texture placed
//! in a heap that is there asks the kernel for nothing.
//!
//! Nothing else about the texture changes: the same thread makes it at the
//! same moment, in the same layout and castable to the same formats, and it is
//! retired as before. No heap is made or waited for on that thread: where none
//! has room the texture is committed, as without the switch, and
//! [`Stock::tend`] makes the next heap on a thread of this module's.
//!
//! **Which textures.** Only what nothing on the card writes: no target, depth
//! or unordered access flag. D3D12 wants the others cleared, discarded or
//! copied whole at a new place before their first use, and their contents have
//! no other source; they stay committed. What is left needs no such first use,
//! and no aliasing barrier, as a place goes to its next texture in a later
//! submission only (`crate::heaps` `Tiles` has the same rule for buffers).
//!
//! **Small ones**, up to [`MOST`] pieces of 64 KiB (1 MiB): pieces of heaps of
//! [`HEAP`] that stay. 64 KiB is the default alignment of a texture and the
//! least a committed one takes, so none takes more than it did. (The host's
//! tight alignment has to be asked for by a flag of the description's, which
//! none of ours has.) A piece comes back once the host destroyed its texture
//! and the submissions running then have finished.
//!
//! **Larger ones**, of 4 to 8 MiB: [`READY`] heaps of [`WHOLE`] stand ready
//! once the world has been drawn for a while. Each takes one texture, never a
//! second. What the texture leaves of it is lost meanwhile, so one that fills
//! no more than half stays committed.
//!
//! **What a place holds.** A committed texture is zeros until something is
//! written, and `crate::texevents` relies on it: an object used before the
//! title said its memory written shows zeros until it does. A new heap is
//! zeros too; a piece a texture has lain in is not. So a caller says what the
//! texture may start as ([`Holds`]). Only one whose making fills all of it
//! takes a used piece ([`Slab::used`]).
//!
//! Heaps are made while the card's budget allows (`crate::cardmem`), and the
//! small ones only while those kept stay within twice the textures in them and
//! [`SLACK`], so textures that outlive their neighbours cannot pin heap after
//! heap. One empty heap stays; the rest, and those that stand ready once
//! memory is short, go back on this module's thread.
//!
//! After Tequila's `texslab.rs` (recompdev/tequila d87e27e3 and 86202cf7,
//! GPL-3.0-or-later): the sizes, the bits of a heap and the heaps that stand
//! ready are from there. What a place holds, the bound on heaps kept, making
//! none on the asking thread and giving heaps back when memory is short are
//! this tree's.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::{GUID, HRESULT, IUnknown, Interface};

/// What small textures take whole ones of.
const PIECE: u64 = 64 << 10;
/// A heap of theirs: a piece for each bit of [`Slab::free`].
const HEAP: u64 = 64 * PIECE;
/// The most pieces one takes (1 MiB).
const MOST: u32 = 16;
/// The next heap is made while fewer runs of [`MOST`] pieces of zeros than
/// this are left.
const AHEAD: usize = 2;
/// What the heaps kept may hold past twice the textures in them.
const SLACK: u64 = 8 * HEAP;

/// A heap for one larger texture, and so the largest of those.
const WHOLE: u64 = 8 << 20;
/// How many of them stand ready.
const READY: usize = 2;
/// The most there are, with those a texture is in (128 MiB).
const WHOLES: u64 = 16;
/// The least budget they stand ready at.
const READY_FROM: u64 = 10 << 30;
/// The world has been drawn for so long before the first is made: what a load
/// makes is not to use them up.
const SETTLED: Duration = Duration::from_secs(20);

/// A heap goes back this long after its last texture, ms: the host may still be
/// inside that texture's destruction, which is what gives the place back.
const GRACE: u64 = 100;
/// No heap is asked for again for this long after one was not to be had, ms.
const PAUSE: u64 = 1_000;

/// What a texture may start as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    /// Zeros, as a committed one: some of it may be read before it is written.
    Zeros,
    /// Anything: its making fills all of it.
    Anything,
}

/// `JAXE_TEXTURE_SLAB`: `1` (`on`, `true`, `yes`) for both, `small` for the
/// small ones alone, `ready` for the larger ones alone. Anything else: off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct On {
    small: bool,
    ready: bool,
}

impl On {
    fn parse(asked: Option<&str>) -> Self {
        let (small, ready) = match asked.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("1" | "on" | "true" | "yes") => (true, true),
            Some("small") => (true, false),
            Some("ready") => (false, true),
            _ => (false, false),
        };
        Self { small, ready }
    }

    fn any(self) -> bool {
        self.small || self.ready
    }
}

fn asked() -> On {
    static ON: OnceLock<On> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = On::parse(std::env::var("JAXE_TEXTURE_SLAB").ok().as_deref());
        tracing::info!(
            small = on.small,
            ready = on.ready,
            "texture objects: placed in heaps that are there (JAXE_TEXTURE_SLAB)"
        );
        on
    })
}

/// Whether any texture may be placed here.
pub(crate) fn on() -> bool {
    asked().any()
}

/// `count` pieces from `piece` on, as bits of [`Slab::free`].
fn bits(piece: u32, count: u32) -> u64 {
    debug_assert!((1..=MOST).contains(&count) && piece + count <= 64);
    ((1 << count) - 1) << piece
}

/// The first of `count` pieces in a row that are all set in `of`.
fn run(of: u64, count: u32) -> Option<u32> {
    let starts = (1..count).fold(of, |starts, by| starts & (of >> by));
    (starts != 0).then(|| starts.trailing_zeros())
}

/// How many runs of [`MOST`] pieces `of` holds, none in two.
fn runs(mut of: u64) -> usize {
    std::iter::from_fn(|| {
        let piece = run(of, MOST)?;
        of &= !bits(piece, MOST);
        Some(())
    })
    .count()
}

struct Slab<H> {
    heap: H,
    /// A set bit: no texture is in the piece.
    free: AtomicU64,
    /// A set bit: a texture has been in the piece, so it may hold its texels.
    /// Under the lock of [`Slabs`].
    used: AtomicU64,
    /// When a texture last left it, ms (`crate::host::now_ms`).
    left: AtomicU64,
}

impl<H> Slab<H> {
    fn new(heap: H) -> Arc<Self> {
        Arc::new(Self {
            heap,
            free: AtomicU64::new(u64::MAX),
            used: AtomicU64::new(0),
            left: AtomicU64::new(0),
        })
    }

    /// The pieces that are free and hold zeros.
    fn zeros(&self) -> u64 {
        self.free.load(Relaxed) & !self.used.load(Relaxed)
    }
}

/// Pieces in a row taken, given back when dropped. It holds the heap.
struct Lease<H> {
    slab: Arc<Slab<H>>,
    piece: u32,
    count: u32,
    /// A texture has been in one of them before.
    used: bool,
}

impl<H> Drop for Lease<H> {
    fn drop(&mut self) {
        // Release: what the last user of the pieces did is before their next
        // taker's acquire. No lock: this runs where the host lets a texture go.
        let bits = bits(self.piece, self.count);
        self.slab.left.store(crate::host::now_ms(), Relaxed);
        let was = self.slab.free.fetch_or(bits, Ordering::Release);
        debug_assert!(was & bits == 0, "a piece given back twice");
    }
}

struct Slabs<H>(Vec<Arc<Slab<H>>>);

impl<H> Slabs<H> {
    /// `count` pieces in a row of the first heap that has them, so that the
    /// later ones empty. Used ones first for a texture that may start as
    /// anything: those of zeros are for the ones that may not.
    /// Callers hold the lock: beside this only [`Lease::drop`] changes `free`,
    /// and it only adds pieces.
    fn take(&self, count: u32, holds: Holds) -> Option<Lease<H>> {
        let find = |of: fn(u64, u64) -> u64| {
            self.0.iter().find_map(|slab| {
                let free = slab.free.load(Ordering::Acquire);
                let piece = run(of(free, slab.used.load(Relaxed)), count)?;
                Some((slab, piece))
            })
        };
        let (slab, piece) = match holds {
            Holds::Zeros => find(|free, used| free & !used),
            Holds::Anything => find(|free, used| free & used).or_else(|| find(|free, _| free)),
        }?;
        let bits = bits(piece, count);
        slab.free.fetch_and(!bits, Ordering::Acquire);
        let used = slab.used.fetch_or(bits, Relaxed) & bits != 0;
        Some(Lease {
            slab: slab.clone(),
            piece,
            count,
            used,
        })
    }

    /// Whether the next heap is due: few runs of zeros are left for the
    /// largest texture.
    fn short(&self) -> bool {
        self.0.iter().map(|slab| runs(slab.zeros())).sum::<usize>() < AHEAD
    }

    /// The bytes of the pieces textures are in.
    fn live(&self) -> u64 {
        self.0
            .iter()
            .map(|slab| u64::from(slab.free.load(Relaxed).count_zeros()) * PIECE)
            .sum()
    }

    /// Whether one more heap stays within the bound on what is kept.
    fn may_grow(&self) -> bool {
        (self.0.len() as u64 + 1) * HEAP <= 2 * self.live() + SLACK
    }

    /// Whether no texture is in `slab`, for [`GRACE`] at `now`.
    fn empty(slab: &Arc<Slab<H>>, now: u64) -> bool {
        slab.free.load(Ordering::Acquire) == u64::MAX
            && Arc::strong_count(slab) == 1
            && now.saturating_sub(slab.left.load(Relaxed)) >= GRACE
    }

    /// The heaps no texture is in at `now`, but for `keep` of those with the
    /// most zeros: the caller drops them with the lock let go.
    fn spare(&mut self, keep: usize, now: u64) -> Vec<H> {
        let mut empty: Vec<(u32, usize)> = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, slab)| Self::empty(slab, now))
            .map(|(i, slab)| (slab.zeros().count_ones(), i))
            .collect();
        empty.sort_unstable_by_key(|&(zeros, i)| (std::cmp::Reverse(zeros), i));
        let mut gone: Vec<usize> = empty.into_iter().skip(keep).map(|(_, i)| i).collect();
        gone.sort_unstable();
        // (Alone: whoever would take a reference to one needs this lock.)
        gone.into_iter()
            .rev()
            .filter_map(|i| Arc::into_inner(self.0.remove(i)))
            .map(|slab| slab.heap)
            .collect()
    }
}

/// Counts since the start.
#[derive(Clone, Copy)]
#[repr(usize)]
enum Count {
    /// Small textures placed, those of them where another was before, and
    /// those that found no room.
    Small,
    SmallUsed,
    SmallMissed,
    /// Larger ones placed, and those made in play that found no heap ready.
    Larger,
    LargerMissed,
    /// Placed, and refused by the host at that place or unable to carry it.
    Refused,
    /// Made again on zeros: their making did not fill all of them after all.
    Again,
    /// Heaps made, those not to be had, and those given back.
    Heaps,
    NoHeap,
    Back,
}
const COUNTS: usize = Count::Back as usize + 1;

/// The heaps, of `H` (a host heap; a stand-in in the tests).
struct Stock<H: 'static> {
    slabs: Mutex<Slabs<H>>,
    /// Heaps of [`WHOLE`] that stand ready.
    standing: Mutex<Vec<H>>,
    /// The heaps of [`WHOLE`] there are, with those a texture is in.
    wholes: AtomicU64,
    /// Heaps of [`WHOLE`] whose texture is gone, and since when ([`GRACE`]).
    gone: Mutex<Vec<(u64, H)>>,
    /// No heap of [`HEAP`], and none of [`WHOLE`], is asked for before this
    /// ([`PAUSE`]): a card with no room for the larger still has some for the
    /// smaller.
    from: [AtomicU64; 2],
    counts: [AtomicU64; COUNTS],
}

/// What makes the heaps, and says whether it may.
trait Card<H> {
    /// Whether a heap of `bytes` fits the card's budget now.
    fn room(&self, bytes: u64) -> bool;
    fn heap(&self, bytes: u64) -> Option<H>;
}

/// Whether a texture of `bytes` gets a heap of its own.
fn takes_whole(bytes: u64) -> bool {
    bytes > WHOLE / 2 && bytes <= WHOLE
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl<H> Stock<H> {
    const fn new() -> Self {
        Self {
            slabs: Mutex::new(Slabs(Vec::new())),
            standing: Mutex::new(Vec::new()),
            wholes: AtomicU64::new(0),
            gone: Mutex::new(Vec::new()),
            from: [const { AtomicU64::new(0) }; 2],
            counts: [const { AtomicU64::new(0) }; COUNTS],
        }
    }

    fn count(&self, what: Count) {
        self.counts[what as usize].fetch_add(1, Relaxed);
    }

    /// Memory that is there for a texture of `bytes`, or none. No heap is
    /// made here. `play`: the world is drawn, so a larger one that finds no
    /// heap ready is counted.
    fn take(&'static self, bytes: u64, holds: Holds, on: On, play: bool) -> Option<Held<H>> {
        if bytes == 0 {
            None
        } else if bytes <= PIECE * u64::from(MOST) {
            if !on.small {
                return None;
            }
            let lease = lock(&self.slabs).take(bytes.div_ceil(PIECE) as u32, holds);
            self.count(if lease.is_some() {
                Count::Small
            } else {
                Count::SmallMissed
            });
            if lease.as_ref().is_some_and(|l| l.used) {
                self.count(Count::SmallUsed);
            }
            lease.map(Held::Pieces)
        } else if on.ready && takes_whole(bytes) {
            let heap = lock(&self.standing).pop();
            if heap.is_some() {
                self.count(Count::Larger);
            } else if play {
                self.count(Count::LargerMissed);
            }
            heap.map(|heap| {
                Held::Whole(Whole {
                    heap: ManuallyDrop::new(heap),
                    stock: self,
                })
            })
        } else {
            None
        }
    }

    /// When a heap of `bytes` may be asked for.
    fn from(&self, bytes: u64) -> u64 {
        self.from[usize::from(bytes == WHOLE)].load(Relaxed)
    }

    fn wants_ready(&self, on: On, play: bool) -> bool {
        on.ready && play && lock(&self.standing).len() < READY && self.wholes.load(Relaxed) < WHOLES
    }

    /// Whether [`Stock::tend`] has a heap to make or give back.
    fn wants(&self, on: On, play: bool, now: u64) -> bool {
        if self.from(WHOLE) <= now && self.wants_ready(on, play) {
            return true;
        }
        let slabs = lock(&self.slabs);
        if on.small && self.from(HEAP) <= now && slabs.short() && slabs.may_grow() {
            return true;
        }
        slabs
            .0
            .iter()
            .filter(|s| Slabs::empty(s, now))
            .nth(1)
            .is_some()
    }

    /// `heaps`, which nothing uses, go back to the system.
    fn back(&self, heaps: Vec<H>) {
        self.counts[Count::Back as usize].fetch_add(heaps.len() as u64, Relaxed);
        drop(heaps);
    }

    /// The heaps that stand ready, to give back.
    fn stand_down(&self) -> Vec<H> {
        let standing = std::mem::take(&mut *lock(&self.standing));
        self.wholes.fetch_sub(standing.len() as u64, Relaxed);
        standing
    }

    /// What this module's thread does when asked: heaps nothing uses any more
    /// go back, and one is made of each sort that is short. The host is called
    /// for none of it with a lock of these held, so no texture waits for it.
    /// Whether heaps wait for their [`GRACE`].
    fn tend(&self, on: On, play: bool, now: u64, card: &impl Card<H>) -> bool {
        let spare = lock(&self.slabs).spare(1, now);
        self.back(spare);
        let make = |bytes: u64| {
            if now < self.from(bytes) {
                return None;
            }
            let heap = card.room(bytes).then(|| card.heap(bytes)).flatten();
            if heap.is_some() {
                self.count(Count::Heaps);
            } else {
                self.count(Count::NoHeap);
                self.from[usize::from(bytes == WHOLE)].store(now + PAUSE, Relaxed);
            }
            heap
        };
        let grow = on.small && {
            let slabs = lock(&self.slabs);
            slabs.short() && slabs.may_grow()
        };
        if grow && let Some(heap) = make(HEAP) {
            lock(&self.slabs).0.push(Slab::new(heap));
        }
        // Those that stand ready are the first thing to do without.
        let standing = lock(&self.standing).len();
        if standing != 0 && !card.room(0) {
            self.back(self.stand_down());
        }
        while self.wants_ready(on, play)
            && let Some(heap) = make(WHOLE)
        {
            self.wholes.fetch_add(1, Relaxed);
            lock(&self.standing).push(heap);
        }
        let (done, waiting) = {
            let mut gone = lock(&self.gone);
            let (done, wait): (Vec<_>, Vec<_>) = std::mem::take(&mut *gone)
                .into_iter()
                .partition(|&(at, _)| now.saturating_sub(at) >= GRACE);
            let waiting = !wait.is_empty();
            *gone = wait;
            (done, waiting)
        };
        self.back(done.into_iter().map(|(_, heap)| heap).collect());
        waiting
    }

    /// Memory was refused to something the title needs: every heap no texture
    /// is in goes back, on this thread. Their bytes.
    fn give_back(&self, now: u64) -> u64 {
        let small = lock(&self.slabs).spare(0, now);
        let ready = self.stand_down();
        let bytes = small.len() as u64 * HEAP + ready.len() as u64 * WHOLE;
        self.back(small);
        self.back(ready);
        bytes
    }
}

/// A heap of [`WHOLE`] for one texture, never for a second.
struct Whole<H: 'static> {
    heap: ManuallyDrop<H>,
    stock: &'static Stock<H>,
}

impl<H> Drop for Whole<H> {
    /// Often on the thread that lands submissions, which the driver's release
    /// of the memory is not to hold.
    fn drop(&mut self) {
        self.stock.wholes.fetch_sub(1, Relaxed);
        // SAFETY: taken here alone, as the heap's owner goes.
        let heap = unsafe { ManuallyDrop::take(&mut self.heap) };
        lock(&self.stock.gone).push((crate::host::now_ms(), heap));
        wake();
    }
}

/// What a placed texture lies in.
enum Held<H: 'static> {
    Pieces(Lease<H>),
    Whole(Whole<H>),
}

impl<H> Held<H> {
    fn place(&self) -> (&H, u64) {
        match self {
            Held::Pieces(lease) => (&lease.slab.heap, u64::from(lease.piece) * PIECE),
            Held::Whole(whole) => (&whole.heap, 0),
        }
    }

    /// Whether another texture's texels may be there.
    fn used(&self) -> bool {
        matches!(self, Held::Pieces(lease) if lease.used)
    }
}

static STOCK: Stock<ID3D12Heap> = Stock::new();

/// The thread that tends the heaps was asked to, and it, once one was needed.
static ASKED: AtomicBool = AtomicBool::new(false);
static THREAD: OnceLock<Option<std::thread::Thread>> = OnceLock::new();

/// Asks that thread to look at the heaps, if there is one. No lock, no wait.
fn wake() {
    if let Some(Some(thread)) = THREAD.get()
        && !ASKED.swap(true, Ordering::AcqRel)
    {
        thread.unpark();
    }
}

fn tend_when_asked() {
    loop {
        let now = crate::host::now_ms();
        if STOCK.tend(asked(), settled(), now, &HostCard) {
            std::thread::park_timeout(Duration::from_millis(GRACE));
        } else {
            while !ASKED.load(Relaxed) {
                std::thread::park();
            }
        }
        // Acquire: what was asked for is seen below.
        ASKED.swap(false, Ordering::AcqRel);
    }
}

/// [`wake`], and the thread is started at the first call.
fn look() {
    let started = THREAD.get_or_init(|| {
        std::thread::Builder::new()
            .name("texture-heaps".into())
            .spawn(tend_when_asked)
            .inspect_err(|e| {
                tracing::warn!(error = %e, "texture objects: no thread to make heaps for them: committed as before")
            })
            .ok()
            .map(|t| t.thread().clone())
    });
    if started.is_some() {
        wake();
    }
}

/// Whether the world has been drawn for [`SETTLED`].
fn settled() -> bool {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    crate::capture::first_world_frame().is_some()
        && SINCE.get_or_init(Instant::now).elapsed() >= SETTLED
}

struct HostCard;

impl Card<ID3D12Heap> for HostCard {
    fn room(&self, bytes: u64) -> bool {
        crate::cardmem::may_grow(bytes)
            && (bytes == HEAP || crate::cardmem::figures().is_some_and(|f| f.budget >= READY_FROM))
    }

    fn heap(&self, bytes: u64) -> Option<ID3D12Heap> {
        make_heap(&crate::host::host()?.device, bytes)
    }
}

/// A new heap of `bytes` for textures nothing on the card writes, zeroed: not
/// `D3D12_HEAP_FLAG_CREATE_NOT_ZEROED`, which [`Holds::Zeros`] rests on.
fn make_heap(device: &ID3D12Device, bytes: u64) -> Option<ID3D12Heap> {
    let _zone = jaxe_tracy::zone!("texture objects: a heap made ahead");
    let desc = D3D12_HEAP_DESC {
        SizeInBytes: bytes,
        Properties: D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        },
        Alignment: 0,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_NON_RT_DS_TEXTURES,
    };
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: a plain creation on a live device.
    let made = unsafe { device.CreateHeap(&desc, &mut heap) };
    let Some(heap) = made.as_ref().ok().and(heap) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(error = ?made.err(), bytes, "texture objects: a heap for them was refused: committed meanwhile (said once; counted)")
        });
        return None;
    };
    crate::host::name(&heap, || "heap of texture objects".to_owned());
    crate::hostmem::heap(crate::hostmem::Pool::Textures, &heap);
    Some(heap)
}

/// `crate::oom`: memory was refused. The heaps no texture is in go back now.
/// Their bytes.
pub(crate) fn give_back() -> u64 {
    if on() {
        STOCK.give_back(crate::host::now_ms())
    } else {
        0
    }
}

/// Whether a texture so described may be placed here, as far as its
/// description says.
fn may_place(desc: &D3D12_RESOURCE_DESC) -> bool {
    let texels = desc
        .Width
        .saturating_mul(u64::from(desc.Height))
        .saturating_mul(u64::from(desc.DepthOrArraySize));
    desc.Flags == D3D12_RESOURCE_FLAG_NONE
        && desc.Dimension != D3D12_RESOURCE_DIMENSION_BUFFER
        && desc.Layout == D3D12_TEXTURE_LAYOUT_UNKNOWN
        && desc.SampleDesc.Count <= 1
        && desc.Alignment <= PIECE
        // Half a byte a texel is the least any format takes.
        && texels <= WHOLE * 2
}

/// The bytes a texture takes at the default alignment, castable to `casts`;
/// none where the host does not say, or wants more than a piece's alignment.
fn takes(
    host: &crate::host::Host,
    desc: &D3D12_RESOURCE_DESC,
    desc1: &D3D12_RESOURCE_DESC1,
    casts: &[DXGI_FORMAT],
) -> Option<u64> {
    // SAFETY: plain questions to a live device: one description, with its one
    // list of formats.
    let info = unsafe {
        if casts.is_empty() {
            host.device.GetResourceAllocationInfo(0, &[*desc])
        } else {
            static DEVICE12: OnceLock<Option<ID3D12Device12>> = OnceLock::new();
            let device = DEVICE12.get_or_init(|| host.device.cast().ok()).as_ref()?;
            let (count, formats) = (casts.len() as u32, casts.as_ptr());
            device.GetResourceAllocationInfo3(0, 1, desc1, Some(&count), Some(&formats), None)
        }
    };
    (info.SizeInBytes != 0 && info.SizeInBytes != u64::MAX && (1..=PIECE).contains(&info.Alignment))
        .then_some(info.SizeInBytes)
}

/// A texture placed here.
pub(crate) struct Placed {
    pub(crate) texture: ID3D12Resource,
    /// It may show another texture's texels where nothing is written.
    pub(crate) used: bool,
}

/// How a texture object is made: its description in both forms, its initial
/// layout and state, and the formats it is castable to.
pub(crate) struct Shape<'a> {
    pub(crate) desc: &'a D3D12_RESOURCE_DESC,
    pub(crate) desc1: &'a D3D12_RESOURCE_DESC1,
    pub(crate) layout: D3D12_BARRIER_LAYOUT,
    pub(crate) state: D3D12_RESOURCE_STATES,
    pub(crate) casts: &'a [DXGI_FORMAT],
}

/// The texture `shape`, in memory that is there and may hold what `holds`
/// says. None where it is not one of ours, nothing has room or the host
/// refuses it there: the caller makes it committed. `device`: none makes it
/// in its legacy state, by the plain call.
#[track_caller]
pub(crate) fn texture(
    host: &crate::host::Host,
    device: Option<&ID3D12Device10>,
    shape: &Shape,
    holds: Holds,
) -> Option<Placed> {
    let on = asked();
    if !on.any() || !may_place(shape.desc) {
        return None;
    }
    let bytes = takes(host, shape.desc, shape.desc1, shape.casts)?;
    let play = settled();
    let held = STOCK.take(bytes, holds, on, play);
    if STOCK.wants(on, play, crate::host::now_ms()) {
        look();
    }
    let held = held?;
    let used = held.used();
    let texture = place(host, device, shape, held);
    if texture.is_none() {
        STOCK.count(Count::Refused);
    } else {
        crate::made::at("texture object in a heap that was there", bytes);
    }
    texture.map(|texture| Placed { texture, used })
}

/// `shape` made at the place `held` says, which it holds from then on.
fn place(
    host: &crate::host::Host,
    device: Option<&ID3D12Device10>,
    shape: &Shape,
    held: Held<ID3D12Heap>,
) -> Option<ID3D12Resource> {
    let (heap, at) = held.place();
    let mut texture: Option<ID3D12Resource> = None;
    let _zone = jaxe_tracy::zone!("host texture: placed in a heap that was there");
    // SAFETY: a place no other texture is in, large enough and aligned for
    // this one, of a live heap for such textures; the formats are as many as
    // given and the out pointer is ours.
    let made = unsafe {
        match device {
            Some(device) => device.CreatePlacedResource2(
                heap,
                at,
                shape.desc1,
                shape.layout,
                None,
                (!shape.casts.is_empty()).then_some(shape.casts),
                &mut texture,
            ),
            None => host.device.CreatePlacedResource(
                heap,
                at,
                shape.desc,
                shape.state,
                None,
                &mut texture,
            ),
        }
    };
    let Some(texture) = made.as_ref().ok().and(texture) else {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::warn!(error = ?made.err(), desc = ?shape.desc, at, "texture objects: one could not be placed in a heap: committed instead (said once; counted)")
        });
        return None;
    };
    carry(&texture, held).then_some(texture)
}

/// The key of a [`Tracker`] in a texture's private data.
const KEY: GUID = GUID::from_u128(0x7d1e_4b90_52c8_4f3a_8e67_b0a4_19f5_c36d);

/// `held` comes back once the host destroyed `texture` and the submissions
/// running then have finished. `false` where the texture cannot carry it: its
/// place then stays taken, as nothing would say when the host is done with it.
fn carry(texture: &ID3D12Resource, held: Held<ID3D12Heap>) -> bool {
    let (unknown, tracker) = Tracker::of(held);
    // SAFETY: a plain call on a live object; the host takes a reference of its
    // own and releases it when it destroys the texture.
    match unsafe { texture.SetPrivateDataInterface(&KEY, &unknown) } {
        Ok(()) => true,
        Err(e) => {
            // SAFETY: `unknown` holds the one reference left.
            std::mem::forget(unsafe { (*tracker).held.take() });
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::warn!(error = %e, "texture objects: one could not carry its place: committed instead, the place is lost (said once; counted)")
            });
            false
        }
    }
}

/// What a placed texture carries in its private data: a minimal COM object
/// (its first field the table of `IUnknown`'s three methods) whose last
/// release, by the host as it destroys the texture, gives its place back.
#[repr(C)]
struct Tracker<T> {
    methods: &'static Methods,
    refs: AtomicU32,
    held: Option<T>,
}

#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

impl<T: 'static> Tracker<T> {
    const METHODS: &'static Methods = &Methods {
        query: Self::query,
        add_ref: Self::add_ref,
        release: Self::release,
    };

    /// One that holds `held`, with its one reference; and itself, live while a
    /// reference is.
    fn of(held: T) -> (IUnknown, *mut Self) {
        let tracker = Box::into_raw(Box::new(Self {
            methods: Self::METHODS,
            refs: AtomicU32::new(1),
            held: Some(held),
        }));
        // SAFETY: a COM object of ours, its first field its method table; the
        // `IUnknown` made here owns the reference it was made with.
        (unsafe { IUnknown::from_raw(tracker.cast()) }, tracker)
    }

    unsafe extern "system" fn query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, S_OK};
        if out.is_null() {
            return E_POINTER;
        }
        // SAFETY: the caller passes an interface id (or null) and room for a
        // pointer; `this` is a live tracker.
        unsafe {
            if !iid.is_null() && *iid == IUnknown::IID {
                Self::add_ref(this);
                out.write(this);
                return S_OK;
            }
            out.write(std::ptr::null_mut());
        }
        E_NOINTERFACE
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        // SAFETY: a live tracker.
        unsafe { &*this.cast::<Self>() }.refs.fetch_add(1, Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        // SAFETY: a live tracker, of which the caller lets go of a reference.
        let left = unsafe { &*this.cast::<Self>() }
            .refs
            .fetch_sub(1, Ordering::AcqRel)
            - 1;
        if left == 0 {
            // SAFETY: the last reference: made by `Box::into_raw` in `of`.
            let tracker = unsafe { Box::from_raw(this.cast::<Self>()) };
            crate::host::retire(tracker.held);
        }
        left
    }
}

/// A texture of ours was made again: its making left some of it unwritten.
pub(crate) fn made_again() {
    STOCK.count(Count::Again);
}

/// For the tests: small textures placed since the start, and those of them
/// where another was before.
#[cfg(test)]
pub(crate) fn placed_small() -> (u64, u64) {
    let of = |what: Count| STOCK.counts[what as usize].load(Relaxed);
    (of(Count::Small), of(Count::SmallUsed))
}

/// For `crate::resource`'s line: what was placed here since the start, and
/// what there is now. Asked now and then, it also has the heaps looked at
/// where no texture asks for one any more.
pub(crate) fn summary() -> String {
    let on = asked();
    if !on.any() {
        return "off".to_owned();
    }
    if THREAD.get().is_some() {
        look();
    }
    let c = STOCK.counts.each_ref().map(|c| c.load(Relaxed));
    let of = |what: Count| c[what as usize];
    let (heaps, live) = {
        let slabs = lock(&STOCK.slabs);
        (slabs.0.len(), slabs.live())
    };
    format!(
        "small {} placed, {} of them where another was, {} found no room; larger {} placed, {} found none ready; {} refused, {} made again on zeros; \
         now {heaps} heaps of {} MiB with {} KiB of textures, {} of {} MiB, {} of them ready; {} heaps made, {} not to \
         be had, {} given back",
        of(Count::Small),
        of(Count::SmallUsed),
        of(Count::SmallMissed),
        of(Count::Larger),
        of(Count::LargerMissed),
        of(Count::Refused),
        of(Count::Again),
        HEAP >> 20,
        live >> 10,
        STOCK.wholes.load(Relaxed),
        WHOLE >> 20,
        lock(&STOCK.standing).len(),
        of(Count::Heaps),
        of(Count::NoHeap),
        of(Count::Back),
    )
}

#[cfg(test)]
#[path = "texslab_tests.rs"]
mod tests;
