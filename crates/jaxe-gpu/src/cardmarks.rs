//! What the card stands in when it is lost (`JAXE_CARD_MARKS=1`, off), in every build.
//!
//! Before and after each dispatch, each run of draws with one pipeline and each pass of the layer's
//! in a list the card writes a number into memory of ours: the one before once the work begins, the
//! one after once it and all before it has ended. The memory is the process's own, handed to the
//! card, so what it holds outlives the device. When the device is removed the log says for each
//! queue which list of which submission the card stands in, and of the last ten such pieces of work
//! which have begun and which have ended, by their programs ([`say`]).
//!
//! **What it changes.** Nothing of the title's is left out, moved or made to wait: the writes are
//! `WriteBufferImmediate` with `MARKER_IN` and `MARKER_OUT`, which wait for the work ahead of them
//! and let the work behind them go on. But the card's command processor has more to read, and a
//! driver may write its caches back for a `MARKER_OUT`. So with this a frame takes a little longer,
//! and a fault that rests on a missing wait may come more rarely.
//!
//! **What it does not say.** Copies, clears and barriers have no mark, nor have the lists of the
//! layer's own between the title's: a card that stands in one of those is told as standing behind
//! the piece before it. Pieces with no barrier between them run side by side, so several can have
//! begun and not ended. One of them holds the others up, and which it is can be told by nobody.
//!
//! The runtime's own data (`JAXE_D3D12_DRED=1`) tells more, and sometimes nothing at all.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// The memory for the lists of one kind, what an address handed to the card is a multiple of.
const BYTES: usize = 1 << 16;
/// A list's place in it: the number begun last, the one ended last, whether the list was run to its
/// end, and nothing.
const CELL: usize = 16;
/// So many lists submitted are kept in mind. Some 300 are on their way at once.
const SENT: usize = 1024;
/// So many pieces of work are told of a list, up to so many if more have begun and not ended, and
/// so many lists of a queue.
const TOLD: usize = 10;
const MOST: usize = 64;
const LISTS: usize = 3;

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("JAXE_CARD_MARKS").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("card marks: the card writes down what it begins and ends (JAXE_CARD_MARKS)");
        }
        on
    })
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Memory the card writes into, and the places in it that no list has.
struct Memory {
    at: usize,
    gpu: u64,
    free: Mutex<Vec<u32>>,
    _buffer: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded, and the memory is never let go of.
unsafe impl Send for Memory {}
// SAFETY: as above.
unsafe impl Sync for Memory {}

/// One for the lists of each kind of queue: no buffer is written from two at once.
static MEMORY: [OnceLock<Option<Memory>>; 2] = [const { OnceLock::new() }; 2];

impl Memory {
    fn of(kind: usize) -> Option<&'static Memory> {
        let compute = kind == crate::allocators::COMPUTE;
        MEMORY[usize::from(compute)]
            .get_or_init(|| {
                let host = crate::host::host()?;
                if !host.writes_immediates(kind) {
                    tracing::warn!(compute, "card marks: the card takes none in lists of this kind");
                    return None;
                }
                let own = Self::ours(&host.device);
                if let Err(error) = &own {
                    tracing::info!(%error, "card marks: no memory of the process's for them, the system's is taken");
                }
                let ours = own.is_ok();
                let made = own.or_else(|_| Self::systems(&host.device));
                match &made {
                    Ok(_) => tracing::info!(compute, ours, "card marks: there is memory for them"),
                    Err(error) => tracing::warn!(compute, %error, "card marks: there is no memory for them"),
                }
                made.ok()
            })
            .as_ref()
    }

    fn new(at: usize, buffer: ID3D12Resource) -> Self {
        // SAFETY: a plain query of a buffer.
        let gpu = unsafe { buffer.GetGPUVirtualAddress() };
        let free = Mutex::new((0..(BYTES / CELL) as u32).rev().collect());
        Memory { at, gpu, free, _buffer: buffer }
    }

    fn described(flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: BYTES as u64,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: flags,
            ..Default::default()
        }
    }

    /// Pages of the process's own, which the card is let into.
    fn ours(device: &ID3D12Device) -> windows::core::Result<Self> {
        use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let device3: ID3D12Device3 = device.cast()?;
        // SAFETY: fresh pages, let go of again only if the card never had them.
        unsafe {
            let at = VirtualAlloc(None, BYTES, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
            if at.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let made = (|| {
                let heap: ID3D12Heap = device3.OpenExistingHeapFromAddress(at)?;
                // (Such a heap is shared across adapters, and then so is what lies in it.)
                let across = heap.GetDesc().Flags.0 & D3D12_HEAP_FLAG_SHARED_CROSS_ADAPTER.0 != 0;
                let flags = if across { D3D12_RESOURCE_FLAG_ALLOW_CROSS_ADAPTER } else { D3D12_RESOURCE_FLAG_NONE };
                let mut buffer: Option<ID3D12Resource> = None;
                device.CreatePlacedResource(&heap, 0, &Self::described(flags), D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)?;
                buffer.ok_or_else(|| windows::Win32::Foundation::E_POINTER.into())
            })();
            match made {
                Ok(buffer) => Ok(Self::new(at as usize, buffer)),
                Err(error) => {
                    let _ = VirtualFree(at, 0, MEM_RELEASE);
                    Err(error)
                }
            }
        }
    }

    /// A buffer for reading back. It stays mapped, and what was written stays readable.
    fn systems(device: &ID3D12Device) -> windows::core::Result<Self> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let mut buffer: Option<ID3D12Resource> = None;
        let mut at = std::ptr::null_mut();
        // SAFETY: plain object creation; a read-back buffer may stay mapped.
        unsafe {
            let desc = Self::described(D3D12_RESOURCE_FLAG_NONE);
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)?;
            let buffer = buffer.ok_or(windows::Win32::Foundation::E_POINTER)?;
            buffer.Map(0, None, Some(&mut at))?;
            Ok(Self::new(at as usize, buffer))
        }
    }
}

/// A list's place in the memory.
struct Cell {
    memory: &'static Memory,
    index: u32,
}

impl Cell {
    fn of(kind: usize) -> Option<Cell> {
        let memory = Memory::of(kind)?;
        let index = lock(&memory.free).pop();
        if index.is_none() {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!("card marks: there are more lists than places, some have none (said once)");
            }
        }
        Some(Cell { memory, index: index? })
    }

    fn words(&self) -> &[AtomicU32; 4] {
        // SAFETY: inside the memory, which is never let go of; the card writes whole words.
        unsafe { &*((self.memory.at + self.index as usize * CELL) as *const [AtomicU32; 4]) }
    }

    fn gpu(&self) -> u64 {
        self.memory.gpu + u64::from(self.index) * CELL as u64
    }
}

impl Drop for Cell {
    fn drop(&mut self) {
        lock(&self.memory.free).push(self.index);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    what: &'static str,
    /// Its program, or the pass's name.
    name: &'static str,
}

/// One recording of a list: its marks, and where the card writes how far it came.
struct Kept {
    cell: Arc<Cell>,
    /// Mark `i` has the number `i + 1`.
    marks: Mutex<Vec<Mark>>,
    sent: AtomicU64,
    /// What the card had written as the list was taken into use again.
    left: OnceLock<[u32; 3]>,
}

impl Kept {
    /// The number begun last, the one ended last, and 1 once the list has run to its end.
    fn came(&self) -> [u32; 3] {
        let words = self.cell.words();
        let now = [0, 1, 2].map(|i| words[i].load(Relaxed));
        // (Asked behind the words: then they were still this recording's.)
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        self.left.get().copied().unwrap_or(now)
    }
}

/// What began last in a list and has no end yet.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Nothing,
    /// A run of draws, by their pipeline's address.
    Draws(usize),
    /// A pass of the layer's, which goes up to the next piece of work.
    Pass,
}

struct Recording {
    kept: Arc<Kept>,
    begun: u32,
    open: Open,
}

/// What a host list has here.
#[derive(Default)]
pub(crate) struct OnList {
    cell: OnceLock<Option<Arc<Cell>>>,
    now: Mutex<Option<Recording>>,
}

const BEGUN: u64 = 0;
const ENDED: u64 = 4;
const THROUGH: u64 = 8;
const IN: D3D12_WRITEBUFFERIMMEDIATE_MODE = D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_IN;
const OUT: D3D12_WRITEBUFFERIMMEDIATE_MODE = D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT;

/// Has the card write into the list's place, each value where and when it says.
fn write(list: &HostList, kept: &Kept, values: &[(u64, u32, D3D12_WRITEBUFFERIMMEDIATE_MODE)]) {
    let at = kept.cell.gpu();
    let mut words = [D3D12_WRITEBUFFERIMMEDIATE_PARAMETER::default(); 2];
    let mut modes = [IN; 2];
    for (i, &(word, value, mode)) in values.iter().enumerate() {
        words[i] = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: at + word, Value: value };
        modes[i] = mode;
    }
    // SAFETY: an open list, and words of a buffer that is never let go of. It is in the common
    // state at the beginning of every list and taken to be written by this.
    unsafe { list.list7.WriteBufferImmediate(values.len() as u32, words.as_ptr(), Some(modes.as_ptr())) };
}

/// A piece of work begins in `list`, and what was open there ends.
fn begin(list: &HostList, what: &'static str, name: &'static str, open: Open) {
    let mut now = lock(&list.marks.now);
    if now.is_none() {
        let Some(cell) = list.marks.cell.get_or_init(|| Cell::of(list.kind).map(Arc::new)) else { return };
        // (The card is through with the list's last recording, which has said what it came to.)
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        cell.words().iter().for_each(|w| w.store(0, Relaxed));
        let kept = Kept { cell: cell.clone(), marks: Mutex::default(), sent: AtomicU64::new(0), left: OnceLock::new() };
        *now = Some(Recording { kept: Arc::new(kept), begun: 0, open: Open::Nothing });
    }
    let Some(r) = now.as_mut() else { return };
    if matches!(r.open, Open::Draws(_)) && r.open == open {
        return;
    }
    lock(&r.kept.marks).push(Mark { what, name });
    let before = r.begun;
    r.begun += 1;
    let begun = (BEGUN, r.begun, IN);
    if r.open == Open::Nothing {
        write(list, &r.kept, &[begun]);
    } else {
        write(list, &r.kept, &[(ENDED, before, OUT), begun]);
    }
    r.open = open;
}

/// What is open in `list` ends here, if `which` says so.
fn end(list: &HostList, which: impl FnOnce(Open) -> bool) {
    if let Some(r) = lock(&list.marks.now).as_mut()
        && r.open != Open::Nothing
        && which(r.open)
    {
        write(list, &r.kept, &[(ENDED, r.begun, OUT)]);
        r.open = Open::Nothing;
    }
}

/// A dispatch with `p` comes next in `list`, in one part or several, up to [`dispatched`].
#[inline(always)]
pub(crate) fn dispatch(list: &HostList, p: &HostPipeline, what: &'static str) {
    if on() {
        begin(list, what, named(p), Open::Pass);
    }
}

/// The step `step` of a mesh draw that runs as compute comes next, up to the next piece of work.
#[inline(always)]
pub(crate) fn mesh(list: &HostList, p: &HostPipeline, step: &'static str) {
    if on() {
        begin(list, step, named(p), Open::Pass);
    }
}

#[inline(always)]
pub(crate) fn dispatched(list: &HostList) {
    if on() {
        end(list, |_| true);
    }
}

/// A draw with `p` comes next in `list`, its counts given or read from memory (`indirect`).
#[inline(always)]
pub(crate) fn draw<'a>(list: &HostList, p: impl Fn() -> Option<&'a HostPipeline>, indirect: bool) {
    if on() {
        let p = p();
        begin(list, if indirect { "indirect draws" } else { "draws" }, p.map_or("no pipeline", named), Open::Draws(p.map_or(0, |p| std::ptr::from_ref(p) as usize)));
    }
}

/// A pass of the layer's comes next in `list`, up to the next piece of work there.
#[inline(always)]
pub(crate) fn pass(list: &HostList, name: &'static str) {
    // (Only a bench build names the title's own commands this way.)
    if on() && !name.starts_with("title") && name != crate::cardzones::START {
        begin(list, "pass", name, Open::Pass);
    }
}

/// Something that is no draw comes next in `list`.
#[inline(always)]
pub(crate) fn no_draw(list: &HostList) {
    if on() {
        end(list, |open| matches!(open, Open::Draws(_)));
    }
}

/// A barrier of the title's comes next in `list`.
#[inline(always)]
pub(crate) fn barrier(list: &HostList) {
    if on() {
        end(list, |_| true);
    }
}

/// `list` closes.
pub(crate) fn close(list: &HostList) {
    if !on() {
        return;
    }
    end(list, |_| true);
    if let Some(r) = lock(&list.marks.now).as_ref() {
        write(list, &r.kept, &[(THROUGH, 1, OUT)]);
    }
}

fn named(p: &HostPipeline) -> &'static str {
    match crate::cardzones::pipeline(p) {
        std::borrow::Cow::Borrowed(name) => name,
        std::borrow::Cow::Owned(name) => name.leak(),
    }
}

/// Lists that came back with every mark begun and ended, and others.
static BACK: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

impl OnList {
    /// The list is taken into use again, or let go of: the card is through with it.
    pub(crate) fn reset(&self) {
        if !on() {
            return;
        }
        let Some(r) = lock(&self.now).take() else { return };
        let came = r.kept.came();
        let _ = r.kept.left.set(came);
        let submission = r.kept.sent.load(Relaxed);
        if submission == 0 {
            return;
        }
        let whole = came == [r.begun, r.begun, 1];
        let before = BACK[usize::from(!whole)].fetch_add(1, Relaxed);
        if whole && before == 0 {
            tracing::info!(submission, marks = r.begun, "card marks: the first list came back, all of it begun and ended");
        } else if !whole && before < 8 {
            let [begun, ended, through] = came;
            tracing::warn!(submission, marks = r.begun, begun, ended, through, "card marks: a list came back without all of it begun and ended");
        }
    }
}

/// A list submitted.
struct Sent {
    submission: u64,
    queue: usize,
    /// Which of the submission's it is, from 0, and how many those are.
    list: usize,
    of: usize,
    kept: Arc<Kept>,
}

static LINE: Mutex<VecDeque<Sent>> = Mutex::new(VecDeque::new());

/// `lists` go to host queue `queue` as `submission`, in this order.
pub(crate) fn submitted(lists: &[&HostList], submission: u64, queue: usize) {
    if !on() {
        return;
    }
    let mut line = lock(&LINE);
    for (list, l) in lists.iter().enumerate() {
        let Some(kept) = lock(&l.marks.now).as_ref().map(|r| r.kept.clone()) else { continue };
        kept.sent.store(submission, Relaxed);
        line.push_back(Sent { submission, queue, list, of: lists.len(), kept });
    }
    let over = line.len().saturating_sub(SENT);
    line.drain(..over);
}

/// What the log says of `sent`, a list the card is not through with: where it stands, and a line for each of the
/// last pieces of work.
fn told(sent: &Sent, queue: &str) -> Vec<String> {
    let [begun, ended, _] = sent.kept.came();
    let marks = lock(&sent.kept.marks);
    let at = format!(
        "card marks, {queue} queue: submission {}, list {} ({} of {}), {} pieces of work: {begun} begun, {ended} ended",
        sent.submission,
        sent.list,
        sent.list + 1,
        sent.of,
        marks.len()
    );
    let stands = match begun.saturating_sub(ended) {
        0 if begun == 0 => "nothing of it has begun".to_owned(),
        0 if begun as usize == marks.len() => "all of it ended, it stands behind the last one".to_owned(),
        0 => format!("it stands behind number {ended}, in what has no mark"),
        1 => "one has begun and not ended".to_owned(),
        n => format!("{n} have begun and not ended"),
    };
    let (begun, ended) = (begun as usize, ended as usize);
    let first = (ended + 1).min((begun + 1).saturating_sub(TOLD)).max((begun + 1).saturating_sub(MOST)).max(1);
    let lines = (first..=begun).filter_map(|n| {
        let Mark { what, name } = marks.get(n - 1)?;
        let state = if n > ended { "begun, not ended" } else { "ended" };
        Some(format!("  number {n}, {what}: {name}: {state}"))
    });
    std::iter::once(format!("{at}; {stands}")).chain(lines).collect()
}

/// The device is removed: says for each queue where the card stands.
pub(crate) fn say() {
    if on() {
        report().iter().for_each(|line| tracing::error!("{line}"));
    }
}

fn report() -> Vec<String> {
    let line = lock(&LINE);
    let mut out = Vec::new();
    for queue in [crate::queues::GRAPHICS, crate::queues::COMPUTE] {
        let name = crate::queues::name(queue);
        let open: Vec<&Sent> = line.iter().filter(|s| s.queue == queue && s.kept.came()[2] == 0).collect();
        let begun = open.iter().filter(|s| s.kept.came()[0] != 0).count();
        if begun == 0 {
            let next = open.first().map_or(String::new(), |s| format!(", the next is list {} of submission {}", s.list, s.submission));
            out.push(format!("card marks, {name} queue: the card stands in none of its {} lists with marks{next}", open.len()));
            continue;
        }
        for sent in open.iter().filter(|s| s.kept.came()[0] != 0).take(LISTS) {
            out.extend(told(sent, name));
        }
        out.push(format!("card marks, {name} queue: {} lists begun and not through, {} not begun", begun, open.len() - begun));
    }
    let [whole, not] = BACK.each_ref().map(|n| n.load(Relaxed));
    out.push(format!("card marks: {whole} lists had come back whole before, {not} had not"));
    out
}

#[cfg(test)]
mod tests;
