//! `JAXE_HEAPS_APART=1`: the memory of a new heap is asked for apart from the card's work.
//!
//! `CreateHeap` gives a heap its memory as its last step, inside the call. Another port saw the
//! card stand still for as long as that took, also where nobody waited for the heap: four long
//! frames of 66 to 110 ms, in each of which a thread of its own made one of 128 MiB ahead, on a
//! full card and on a PC short of RAM. So a heap that no frame's thread waits for can still be a
//! long frame.
//!
//! With the switch the heap is made without its memory (`D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT`),
//! which `EnqueueMakeResident` then asks for with a fence of ours, and only the thread that makes
//! the heap waits for that fence. Nobody sees the heap before: it goes into no pool, nothing is
//! placed in it and no list names it until [`make`] returns. What is returned is what
//! `CreateHeap` alone returns, a heap with its memory, held in place by one ask for it. So the
//! two ways may follow each other in one run.
//!
//! **Where memory is short:**
//! - The heap is refused without its memory: whoever asked hears that, as from `CreateHeap`
//!   alone, which asks for more. His pool pauses as before.
//! - Its memory is refused: the heap goes, and `CreateHeap` alone decides, as without the switch.
//!   Until a pause as [`crate::oom::Pause`] has it is over, no other is asked for apart, so a full
//!   card is not asked twice for each heap. A refusal that is not for want of memory ends it for
//!   the run.
//! - Its memory comes late: the thread waits as long as it takes, as it did inside the call. The
//!   heap could not be used sooner. The automatic memory management is not told, as it is of a
//!   texture's late memory (`crate::paging`): it would thin out textures, which nothing did for a
//!   heap before. A lost device ends every wait.
//! - The card is nearly full: nothing here asks for more than before or gives anybody's memory
//!   away sooner. Whether there is room for a heap that nobody needs yet is asked before ([`super::ahead`]).
//!
//! After Coroq (GPL-3.0-or-later), `engine/crates/coroq-gpu/src/memory/heaps/later.rs`, 325da95e
//! and 9a78eca0. There the card going on meanwhile was "a guess until it is measured", and it is
//! here. [`line`] says in every build what the heaps cost and whether the card stood, with the
//! switch or without.

use std::fmt::Debug;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{Interface, Result};

use crate::turns::Feature;

/// `JAXE_HEAPS_APART` (read once): off unless `1`, `on`, `true` or `yes`.
fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var("JAXE_HEAPS_APART").ok().as_deref());
        if on {
            tracing::info!("heaps: the memory of a new one is asked for apart from the card's work (JAXE_HEAPS_APART)");
        }
        on
    })
}

fn parse(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        ["1", "on", "true", "yes"]
            .iter()
            .any(|on| v.trim().eq_ignore_ascii_case(on))
    })
}

/// Whether the next heap's memory is asked for apart.
pub(crate) fn on() -> bool {
    crate::turns::on(Feature::HeapsApart, wanted())
}

/// A heap as `CreateHeap` makes it from `desc`, for `kind` (named in the log if it takes long).
pub(crate) fn make(device: &ID3D12Device, desc: &D3D12_HEAP_DESC, kind: &dyn Debug) -> Result<ID3D12Heap> {
    let _at = crate::freeze::work(crate::freeze::Work::HostMemory, desc.SizeInBytes);
    let landed = crate::host::finished();
    let flying = crate::host::started().saturating_sub(landed);
    let began = Instant::now();
    let (made, apart) = if on()
        && let Some(made) = asked_apart(device, desc)
    {
        crate::turns::acted("heaps-apart");
        (made, true)
    } else {
        (at_once(device, desc), false)
    };
    let took = Took {
        us: began.elapsed().as_micros() as u64,
        apart,
        flying,
        landed: crate::host::finished().saturating_sub(landed),
    };
    ALL.add(&took);
    if desc.Properties.Type == D3D12_HEAP_TYPE_UPLOAD {
        UPLOADS.fetch_add(1, Relaxed);
    }
    took.tell(kind, desc.SizeInBytes);
    made
}

fn at_once(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Result<ID3D12Heap> {
    let mut heap: Option<ID3D12Heap> = None;
    // SAFETY: plain creation.
    unsafe { device.CreateHeap(desc, &mut heap) }?;
    heap.ok_or_else(|| E_FAIL.into())
}

/// Not asked for apart again: a while after a refusal for want of memory, for the run after any other.
static PAUSE: Mutex<crate::oom::Pause> = Mutex::new(crate::oom::Pause::new());

fn pause() -> std::sync::MutexGuard<'static, crate::oom::Pause> {
    PAUSE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The heap made without its memory, and that asked for and waited for. None: to be made at once,
/// nothing is left of it.
fn asked_apart(device: &ID3D12Device, desc: &D3D12_HEAP_DESC) -> Option<Result<ID3D12Heap>> {
    if pause().on(crate::host::now_ms()) {
        return None;
    }
    // (Windows 10 1709 and later.)
    let paging = device.cast::<ID3D12Device3>().ok()?;
    let bare = D3D12_HEAP_DESC {
        Flags: desc.Flags | D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT,
        ..*desc
    };
    let heap = match at_once(&paging, &bare) {
        Ok(heap) => heap,
        // Refused though it asks for no memory of the card's yet: the answer.
        Err(e) if crate::oom::short(e.code()) => return Some(Err(e)),
        // (A flag the system does not know: the caller's own, or this one.)
        Err(_) => return None,
    };
    match resident(&paging, &heap) {
        Ok(()) => {
            pause().made();
            Some(Ok(heap))
        }
        Err(e) => {
            // Its place goes back before the same is asked for again.
            drop(heap);
            ALL.0[REFUSED].fetch_add(1, Relaxed);
            let pause_ms = pause().refused(e.code(), crate::host::now_ms());
            tracing::warn!(
                error = %e,
                ?pause_ms,
                "a heap's memory was refused apart from the card's work: made at once instead (no pause_ms: for the run)"
            );
            None
        }
    }
}

/// A fence, and the last value asked of it.
type Signal = (ID3D12Fence, u64);

/// Fences whose last signal came. One for each heap on its way: nobody waits for another's memory.
static SIGNALS: Mutex<Vec<Signal>> = Mutex::new(Vec::new());

fn signals() -> std::sync::MutexGuard<'static, Vec<Signal>> {
    SIGNALS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks for `heap`'s memory and waits until it is there.
fn resident(device: &ID3D12Device3, heap: &ID3D12Heap) -> Result<()> {
    let heap: ID3D12Pageable = heap.cast()?;
    let kept = signals().pop();
    let (fence, last) = match kept {
        Some(signal) => signal,
        // SAFETY: plain creation.
        None => (unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }?, 0),
    };
    let value = last + 1;
    // SAFETY: a live heap, and a fence no other ask has a signal to come on. (The default policy,
    // as `CreateHeap`'s: past the budget it still may.)
    let asked = unsafe { device.EnqueueMakeResident(D3D12_RESIDENCY_FLAG_NONE, &[Some(heap)], &fence, value) };
    if asked.is_ok() {
        crate::paging::wait_as_long_as_it_takes(&fence, value);
        signals().push((fence, value));
    }
    // (Refused: the fence goes too, whatever became of its signal.)
    asked
}

/// From here on a heap is told by itself: a frame may have stood for it.
const LONG_US: u64 = 16_000;
/// So many of them at most; [`line`] counts them all.
const LONG_SAID: u64 = 100;

/// By kind of heap as the log names it: when the last one was let go of (host ms), by which thread,
/// and how many were.
static LET_GO: Mutex<Vec<(String, u64, String, u64)>> = Mutex::new(Vec::new());

fn thread() -> String {
    std::thread::current().name().unwrap_or("of the title's").to_owned()
}

/// A heap of `kind` is about to be let go of. Told with the next one that is long to make: made
/// again soon after, it need not have gone.
pub(super) fn gone(kind: &dyn Debug) {
    let (kind, now) = (format!("{kind:?}"), crate::host::now_ms());
    let mut all = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|g| g.0 == kind) {
        Some(g) => (g.1, g.2, g.3) = (now, thread(), g.3 + 1),
        None => all.push((kind, now, thread(), 1)),
    }
}

/// How long ago the last of `kind` went (ms), by which thread, and how many went so far.
fn last_gone(kind: &dyn Debug) -> Option<(u64, String, u64)> {
    let kind = format!("{kind:?}");
    let all = LET_GO.lock().unwrap_or_else(|e| e.into_inner());
    let (_, at, by, count) = all.iter().find(|g| g.0 == kind)?;
    Some((crate::host::now_ms().saturating_sub(*at), by.clone(), *count))
}

/// What one heap's making took, and what the card did meanwhile.
struct Took {
    us: u64,
    /// Its memory was asked for apart.
    apart: bool,
    /// Submissions the card had when it began, and how many of them, or of later ones, were seen
    /// finished by its end.
    flying: u64,
    landed: u64,
}

impl Took {
    /// The card had work and nothing of it was finished. (By itself no proof: one submission may
    /// be that long. Again and again, and without the switch alone, it is.)
    fn stood(&self) -> bool {
        self.flying > 0 && self.landed == 0
    }

    /// Tells a heap that took long: its kind and size, whether the card went on, and whether one
    /// of the frame's threads waited for it.
    fn tell(&self, kind: &dyn Debug, bytes: u64) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if self.us > LONG_US && SAID.fetch_add(1, Relaxed) < LONG_SAID {
            let gone = last_gone(kind);
            tracing::info!(
                ?kind,
                mib = bytes >> 20,
                ms = self.us / 1000,
                apart = self.apart,
                flying = self.flying,
                landed = self.landed,
                thread = std::thread::current().name().unwrap_or("of the title's"),
                frame_thread = crate::freeze::in_the_frame(),
                last_released_ms_ago = gone.as_ref().map(|g| g.0),
                released_by = gone.as_ref().map(|g| g.1.as_str()),
                released = gone.as_ref().map_or(0, |g| g.2),
                "a heap was long to make"
            );
        }
    }
}

/// Heaps made or refused, by any thread, since the start: how many, their time, the longest
/// (microseconds), those over 16 ms, and of those the ones the card stood for ([`Took::stood`]);
/// how many had their memory asked for apart, the longest of them, those over 16 ms, those the
/// card stood for, and how often it was refused.
struct All([AtomicU64; 10]);

const REFUSED: usize = 9;

static ALL: All = All([const { AtomicU64::new(0) }; 10]);

/// Heaps of upload memory among them.
static UPLOADS: AtomicU64 = AtomicU64::new(0);

impl All {
    fn add(&self, took: &Took) {
        let long = took.us > LONG_US;
        let [made, all, most, over, stood, apart, apart_most, apart_over, apart_stood, _] = &self.0;
        made.fetch_add(1, Relaxed);
        all.fetch_add(took.us, Relaxed);
        most.fetch_max(took.us, Relaxed);
        over.fetch_add(u64::from(long), Relaxed);
        stood.fetch_add(u64::from(long && took.stood()), Relaxed);
        if took.apart {
            apart.fetch_add(1, Relaxed);
            apart_most.fetch_max(took.us, Relaxed);
            apart_over.fetch_add(u64::from(long), Relaxed);
            apart_stood.fetch_add(u64::from(long && took.stood()), Relaxed);
        }
    }

    fn get(&self) -> [u64; 10] {
        self.0.each_ref().map(|n| n.load(Relaxed))
    }
}

/// Called once a second: says every five what heaps cost, if any was made since the last time. In
/// every build and with the switch off: it sizes what the switch can win.
pub(crate) fn line() {
    static CALLS: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !crate::work::fifth(&CALLS) {
        return;
    }
    let all = ALL.get();
    if SAID.swap(all[0], Relaxed) == all[0] {
        return;
    }
    let ms = |us: u64| us as f64 / 1e3;
    let [made, us, most, over, stood, apart, apart_most, apart_over, apart_stood, refused] = all;
    tracing::info!(
        made,
        ms = ms(us),
        longest_ms = ms(most),
        over_16_ms = over,
        card_stood = stood,
        apart,
        apart_longest_ms = ms(apart_most),
        apart_over_16_ms = apart_over,
        apart_card_stood = apart_stood,
        apart_refused = refused,
        upload_made = UPLOADS.load(Relaxed),
        upload_released = last_gone(&super::Kind::Upload).map_or(0, |g| g.2),
        "heaps made by any thread, since the start (JAXE_HEAPS_APART)"
    );
}

#[cfg(test)]
mod tests;
