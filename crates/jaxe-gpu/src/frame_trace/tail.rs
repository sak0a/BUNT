//! What a long frame had more of than those beside it: with `JAXE_FRAME_TRACE` a number of
//! milliseconds ([`super::Mode::From`]) each row of the trace has a second line, `frame tail`.
//!
//! The first line says which of the engine's own stages took long. It does not say whether the
//! card was late or the processor, how much was copied for the frame, or what the title's own
//! threads did. All of that is counted somewhere, once a second or in no build a player has. Here
//! it is read once a frame, on the presenting thread, from counts that go up:
//!
//! - the card's clock (`crate::host::trace_clock`, with `JAXE_CARD_CLOCK=1` or the panel): how
//!   long each queue had nothing of ours, and how long it stood at a wait for the other;
//! - what was sent: submissions, calls, lists, waits, the bytes of textures and of buffers;
//! - the processor time of the frame's threads, by the cycles Windows counts for each. No thread
//!   is stopped or waited for;
//! - what the meter itself did: once a second it asks Windows for the memory in use and writes
//!   its lines, on this same thread, and the frame after that has it.
//!
//! Without such a number nothing here runs but one look at a word at each place that counts.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

use crate::freeze::KEYS;

/// Counts that go up, in the order of [`Tail`]'s line.
#[derive(Clone, Copy)]
#[repr(usize)]
pub(crate) enum What {
    GraphicsCalls = 0,
    GraphicsLists,
    GraphicsWaits,
    ComputeCalls,
    ComputeLists,
    ComputeWaits,
    /// Uploads into textures, and their bytes in upload memory.
    Textures,
    TextureBytes,
    /// Levels copied from one texture on the card to another.
    MipCopies,
    BufferBytes,
    /// Microseconds of the meter's work once a second.
    Meter,
    /// Submissions sent ahead that found nothing of ours in the air.
    Empty,
    /// Microseconds of what the stages `sweep` and `begin` are made of: staged
    /// views let go, the work once a second, the views of superseded pools;
    /// then slots that waited for a texture, freed slots given back, the
    /// order of the queues, uploads into texture objects and what shaders
    /// write of the copies.
    SweepViews,
    SweepRest,
    SweepPools,
    WaitingViews,
    ReturnedSlots,
    Order,
    Objects,
    Shadows,
    /// Freed slots given back, and the time they left to the textures' part.
    Slots,
    Lingers,
    /// Textures made for the title on any thread, and the time it took.
    Made,
    MakingUs,
}

const WHATS: usize = What::MakingUs as usize + 1;
static COUNTED: [AtomicU64; WHATS] = [const { AtomicU64::new(0) }; WHATS];

/// Whether long frames are told so.
#[inline]
pub(crate) fn on() -> bool {
    matches!(super::MODE.get(), Some(super::Mode::From(_)))
}

#[inline]
pub(crate) fn add(what: What, n: u64) {
    if on() {
        COUNTED[what as usize].fetch_add(n, Relaxed);
    }
}

/// Host queue `queue` was given `lists` lists in one call.
#[inline]
pub(crate) fn sent(queue: usize, lists: usize) {
    if on() {
        let graphics = queue == crate::queues::GRAPHICS;
        let (calls, all) = if graphics {
            (What::GraphicsCalls, What::GraphicsLists)
        } else {
            (What::ComputeCalls, What::ComputeLists)
        };
        add(calls, 1);
        add(all, lists as u64);
    }
}

/// It was told to wait for the other.
#[inline]
pub(crate) fn waits(queue: usize) {
    add(if queue == crate::queues::GRAPHICS { What::GraphicsWaits } else { What::ComputeWaits }, 1);
}

/// What a submission sends into textures: `ops` of the mip handles, and the texture events' of
/// these sizes.
pub(crate) fn textures(ops: &[crate::mips::Op], uploads: impl Iterator<Item = u64>) {
    use crate::mips::Op;
    let (mut made, mut bytes, mut copies) = (0, 0, 0);
    for size in uploads {
        (made, bytes) = (made + 1, bytes + size);
    }
    for op in ops {
        match op {
            Op::Upload { copies, .. } => {
                made += 1;
                bytes += copies.iter().map(|(_, f)| level_bytes(&f.Footprint)).sum::<u64>();
            }
            Op::Copy { subresources, .. } => copies += subresources.len() as u64,
            Op::Shows { .. } => {}
        }
    }
    for (what, n) in [(What::Textures, made), (What::TextureBytes, bytes), (What::MipCopies, copies)] {
        add(what, n);
    }
}

/// The rows of a level as they lie in upload memory, a row of blocks for each four of the height
/// where the format has blocks (every one the title streams).
fn level_bytes(f: &windows::Win32::Graphics::Direct3D12::D3D12_SUBRESOURCE_FOOTPRINT) -> u64 {
    use windows::Win32::Graphics::Dxgi::Common as dxgi;
    let blocks = (dxgi::DXGI_FORMAT_BC1_TYPELESS.0..=dxgi::DXGI_FORMAT_BC5_SNORM.0).contains(&f.Format.0)
        || (dxgi::DXGI_FORMAT_BC6H_TYPELESS.0..=dxgi::DXGI_FORMAT_BC7_UNORM_SRGB.0).contains(&f.Format.0);
    let rows = if blocks { f.Height.div_ceil(4) } else { f.Height };
    u64::from(f.RowPitch) * u64::from(rows) * u64::from(f.Depth)
}

/// The time until this is dropped goes to a count.
pub(crate) struct Timed(Option<(What, Instant)>);

pub(crate) fn timed(what: What) -> Timed {
    Timed(on().then(|| (what, Instant::now())))
}

impl Drop for Timed {
    fn drop(&mut self) {
        if let Some((what, since)) = self.0 {
            add(what, since.elapsed().as_micros() as u64);
        }
    }
}

/// A thread of the frame's, open to be asked for its cycles.
struct Kept {
    id: u32,
    handle: HANDLE,
}
// SAFETY: a handle to a thread, used from whichever thread presents.
unsafe impl Send for Kept {}

impl Kept {
    fn open(id: u32) -> Option<Self> {
        use windows_sys::Win32::System::Threading::{OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
        if id == 0 {
            return None;
        }
        // SAFETY: opens a thread; closed on drop.
        let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id) };
        (!handle.is_null()).then_some(Self { id, handle })
    }

    fn cycles(&self) -> Option<u64> {
        use windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime;
        let mut cycles = 0;
        // SAFETY: an open thread and a number of ours.
        (unsafe { QueryThreadCycleTime(self.handle, &mut cycles) } != 0).then_some(cycles)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        // SAFETY: opened in [`Kept::open`].
        unsafe { CloseHandle(self.handle) };
    }
}

/// All counts at one present.
#[derive(Clone, Copy, Default)]
struct Counts {
    at_us: u64,
    /// The processor's own clock, in which cycles are counted.
    ticks: u64,
    clock: Option<[u64; 8]>,
    submissions: [u64; 2],
    counted: [u64; WHATS],
    /// By thread, with its number: another one's cycles are not a frame's.
    cycles: [Option<(u32, u64)>; KEYS],
    /// The threads, and how long they have waited ([`crate::titlewaits`]).
    ids: [u32; KEYS],
    waited: [u64; KEYS],
}

/// What one frame had of each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tail {
    /// As `crate::host::trace_clock` has them.
    clock: Option<[u64; 8]>,
    /// Its fourth to sixth were measured ([`crate::host::clock_has_held_times`]).
    held: bool,
    submissions: [u64; 2],
    counted: [u64; WHATS],
    /// Processor time (us), by [`crate::freeze::Role`]. None where the part is another's too, or
    /// went to another thread meanwhile, or the system does not say (Wine).
    threads: [Option<u64>; KEYS],
    tick_ago_us: Option<u64>,
    /// What reading all this took at the frame before.
    read_us: u64,
    /// Timed calls within it, of a long one alone.
    work: String,
    /// The time its threads waited, by the same parts. None where nobody notes it.
    waited: [Option<u64>; KEYS],
    /// The long waits in it, and whether each is told: of a long one alone.
    waits: Option<(crate::titlewaits::Taken, bool)>,
    /// The title's texture jobs that ended in it.
    jobs: Vec<super::jobs::Job>,
}

impl Counts {
    /// From `before` until this.
    fn since(&self, before: &Counts) -> Tail {
        let less = |a: u64, b: u64| a.saturating_sub(b);
        let us = less(self.at_us, before.at_us);
        let ticks = less(self.ticks, before.ticks).max(1);
        Tail {
            clock: self.clock.zip(before.clock).map(|(a, b)| std::array::from_fn(|i| less(a[i], b[i]))),
            submissions: std::array::from_fn(|i| less(self.submissions[i], before.submissions[i])),
            counted: std::array::from_fn(|i| less(self.counted[i], before.counted[i])),
            threads: std::array::from_fn(|i| {
                let ((id, now), (was, then)) = self.cycles[i].zip(before.cycles[i])?;
                let worked = u128::from(less(now, then)) * u128::from(us) / u128::from(ticks);
                (id == was).then_some(worked as u64)
            }),
            waited: std::array::from_fn(|i| {
                (self.ids[i] != 0 && self.ids[i] == before.ids[i]).then(|| less(self.waited[i], before.waited[i]))
            }),
            ..Tail::default()
        }
    }
}

pub(crate) fn ticks() -> u64 {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: reads the time stamp counter, which every x86-64 has.
    unsafe {
        std::arch::x86_64::_rdtsc()
    }
    #[cfg(not(target_arch = "x86_64"))]
    0
}

/// Reads them at each present.
#[derive(Default)]
pub(super) struct Reader {
    before: Option<Counts>,
    threads: [Option<Kept>; KEYS],
    read_us: u64,
}

impl Reader {
    /// The frame that ends now after `interval` (us); `long`: it is told by itself.
    pub(super) fn frame(&mut self, interval: u32, long: bool) -> Option<Box<Tail>> {
        let now = self.counts();
        let jobs = super::jobs::taken(now.at_us);
        let tail = self.before.replace(now).map(|before| {
            let mut tail = Box::new(now.since(&before));
            tail.read_us = self.read_us;
            tail.held = crate::host::clock_has_held_times();
            if !crate::titlewaits::on() {
                tail.waited = [None; KEYS];
            }
            tail.tick_ago_us = crate::freeze::tick_ago_us(now.at_us);
            let begin = now.at_us.saturating_sub(interval.into());
            tail.waits = crate::titlewaits::on().then(|| (crate::titlewaits::taken(begin, now.at_us), long));
            tail.jobs = jobs;
            if long {
                tail.work = crate::freeze::worked_in(begin, now.at_us);
            }
            tail
        });
        self.read_us = crate::host::now_us().saturating_sub(now.at_us);
        tail
    }

    fn counts(&mut self) -> Counts {
        let (at_us, ticks) = (crate::host::now_us(), ticks());
        let ids = crate::freeze::threads();
        for (kept, id) in self.threads.iter_mut().zip(ids) {
            if kept.as_ref().map_or(0, |k| k.id) != id {
                *kept = Kept::open(id);
            }
        }
        // (In this order: none is landed that is not begun.)
        let landed = crate::host::finished();
        Counts {
            at_us,
            ticks,
            clock: crate::host::trace_clock(),
            submissions: [crate::host::started(), landed],
            counted: COUNTED.each_ref().map(|n| n.load(Relaxed)),
            cycles: self.threads.each_ref().map(|k| k.as_ref().and_then(|k| Some((k.id, k.cycles()?)))),
            ids,
            waited: crate::titlewaits::waited(at_us),
        }
    }
}

impl Tail {
    pub(super) fn log(&self, frame: u64) {
        let clock = |i: usize| self.clock.map(|c| c[i]);
        let held = |i: usize| clock(i).filter(|_| self.held);
        let n = |what: What| self.counted[what as usize];
        let [update, render, submit, events, queues] = self.threads;
        tracing::info!(
            frame,
            card_idle_us = clock(0),
            behind_us = clock(1),
            stood_us = clock(2),
            both_us = held(3),
            graphics_held_us = held(4),
            compute_held_us = held(5),
            graphics_idle_us = clock(6),
            compute_idle_us = clock(7),
            submissions = self.submissions[0],
            landed = self.submissions[1],
            graphics_calls = n(What::GraphicsCalls),
            graphics_lists = n(What::GraphicsLists),
            graphics_waits = n(What::GraphicsWaits),
            compute_calls = n(What::ComputeCalls),
            compute_lists = n(What::ComputeLists),
            compute_waits = n(What::ComputeWaits),
            textures = n(What::Textures),
            texture_bytes = n(What::TextureBytes),
            mip_copies = n(What::MipCopies),
            buffer_bytes = n(What::BufferBytes),
            update_us = update,
            render_us = render,
            submit_us = submit,
            events_us = events,
            queues_us = queues,
            tick_ago_us = self.tick_ago_us,
            meter_us = n(What::Meter),
            read_us = self.read_us,
            work_ms = self.work.as_str(),
            "frame tail"
        );
        tracing::info!(
            frame,
            empty = n(What::Empty),
            sweep_views_us = n(What::SweepViews),
            sweep_rest_us = n(What::SweepRest),
            sweep_pools_us = n(What::SweepPools),
            waiting_views_us = n(What::WaitingViews),
            returned_us = n(What::ReturnedSlots),
            order_us = n(What::Order),
            objects_us = n(What::Objects),
            shadows_us = n(What::Shadows),
            slots = n(What::Slots),
            lingers_us = n(What::Lingers),
            made = n(What::Made),
            making_us = n(What::MakingUs),
            update_waited_us = self.waited[0],
            render_waited_us = self.waited[1],
            submit_waited_us = self.waited[2],
            events_waited_us = self.waited[3],
            queues_waited_us = self.waited[4],
            "frame begin"
        );
        super::jobs::log(&self.jobs, self.waits.as_ref().map(|w| &w.0), frame);
        if let Some((waits, each)) = &self.waits {
            waits.log(frame, *each);
        }
    }
}

#[cfg(test)]
mod tests;
