//! Title memory by address, for translated shaders that read and write
//! through raw 40-bit addresses (`jaxe_shader::emit::SLOT_MEMORY`: the
//! title's programs that walk the console's ray-tracing structures, the
//! only ones whose translations do; the structures lie in plain title
//! memory, in no buffer object, and nothing builds them).
//!
//! The copies are the ones every other access uses ([`crate::shadow`]: a
//! title buffer's copy, or the 4 MiB window of memory outside buffers), so
//! a root view and a raw address reach the same host bytes. This module
//! keeps what a shader needs to find them:
//!
//! - the **directory**: per 64 KiB page of title address space the number
//!   of the copy that holds the page (0: none) and the page's byte offset
//!   in it; one buffer for all lists, entries only ever go from empty to
//!   filled;
//! - per view heap a run of slots with a raw unordered access view of each
//!   numbered copy (slot 0 of the run: a null view, for pages without a
//!   copy). A new copy's view is in the run of every heap before the
//!   directory shows its number ([`Memory::adopt`]);
//! - the **faults**: the page numbers shaders found empty, read back here
//!   once a frame, so the copies exist from the next frame on. A pointer a
//!   shader takes out of memory cannot be known before it runs; the
//!   addresses a dispatch is given as root views are made ready before it.
//!
//! **A page that is not there when a shader touches it is a lost access**:
//! the read gives 0, the store is dropped, and the fault note only helps
//! the next frame. So before a dispatch the host makes ready everything it
//! can see the dispatch name: the whole copy around each root view, around
//! each pair of root constants that is a title address and around each
//! root constant that is one in 256-byte units, and the 4 MiB after each
//! (a structure may cross a window's end).
//!
//! shortcut: a copy that is numbered is kept until nothing named it for
//! [`IDLE_FRAMES`] frames, and there are at most [`COPIES`] of them (4 MiB
//! windows mostly: 4 GiB at most). Every list of such a shader brings up
//! to date the numbered copies something named in the last [`IDLE_FRAMES`]
//! frames and, if it can store by address, declares them written (the
//! bytes are compared on the CPU afterwards, as for any unordered access
//! view): a dirty-page mask written by the shader would bound both.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jaxe_shader::emit::{MEMORY_FAULTS, MEMORY_PAGES};
use windows::Win32::Graphics::Direct3D12::*;

use crate::askwhy::{Ask, Who};
use crate::descriptor::host::HostHeap;
use crate::host::{HostList, host};
use crate::shadow::Shadow;

/// Copies that can be numbered (the run of heap slots is one longer). A
/// listed frame of the opening cutscene names about 50 windows.
const COPIES: u32 = 1023;
type CopyNumber = u16;
const _: () = assert!(COPIES <= CopyNumber::MAX as u32);
/// A window of memory outside buffers (`shadow.rs`).
const CELL: u64 = 4 << 20;
/// A directory page.
const PAGE: u64 = 1 << 16;
/// A buffer of pieces (`crate::pieces`) is numbered in sections of this
/// size (a large one is one section): a raw view reaches 2^27 dwords at
/// most, and a directory offset is 32 bits.
const SECTION: u64 = crate::pieces::LARGE;

struct Memory {
    /// Buffer, its mapping, its GPU address.
    directory: (ID3D12Resource, *mut u32, u64),
    /// CPU mirror of directory copy numbers only. Zero means no copy;
    /// page offsets live only in the GPU-facing directory.
    copy_numbers: Vec<CopyNumber>,
    faults: (ID3D12Resource, *mut u32, u64),
    /// Copy `n` is `copies[n - 1]`; None: a number given back
    /// ([`Memory::give_back`]), free for the next copy.
    copies: Vec<Option<Numbered>>,
    /// Numbered copies by their `Arc` (its address while numbered) and
    /// section ([`Numbered::section`]; `u64::MAX` for a whole copy).
    by_shadow: HashMap<(usize, u64), CopyNumber>,
    /// Zero-based copy indices given back, free.
    free: Vec<CopyNumber>,
    /// Numbers handed out so far: each hand-out's id (`Numbered::id`).
    handed: u64,
    /// How often a copy nothing had named for [`IDLE_FRAMES`] frames was named
    /// again so far. With `handed`, what a list compares to know that it has
    /// to look over the copies once more ([`ready`]).
    woken: u64,
    /// Per host view heap (by address): the first slot of its run, the
    /// hand-out whose view each slot shows (0: the null view), and
    /// `handed` when the run was last brought up to date.
    heaps: HashMap<usize, HeapRun>,
    /// The frame the faults were last read in.
    frame: u64,
    /// The frame now, for `Numbered::used`.
    now: u64,
    /// Pages asked for this frame that are not the title's memory.
    refused: std::collections::HashSet<u64>,
}

/// A numbered copy.
struct Numbered {
    shadow: Arc<Shadow>,
    /// Which hand-out of its number this is (unique over the run).
    id: u64,
    /// The last frame something named one of its pages (a root view, a
    /// constant, a fault).
    used: std::cell::Cell<u64>,
    /// The directory pages that show it.
    pages: Vec<u32>,
    /// Of a buffer of pieces: the section numbered, as its offset in the
    /// copy and its bytes; the directory's offsets and the
    /// raw view are the section's.
    section: Option<(u64, u64)>,
}

impl Numbered {
    /// Whether nothing has named it for [`IDLE_FRAMES`] frames at frame `now`.
    fn idle(&self, now: u64) -> bool {
        self.used.get() + IDLE_FRAMES <= now
    }

    /// The title memory the number stands for: the copy's, or its section's.
    fn span(&self) -> (u64, u64) {
        let (start, len) = self.shadow.span();
        self.section.map_or((start, len), |(at, n)| (start + at, n))
    }

    fn key(&self) -> (usize, u64) {
        (
            Arc::as_ptr(&self.shadow) as usize,
            self.section.map_or(u64::MAX, |s| s.0),
        )
    }
}

struct HeapRun {
    /// The heap it is in, which takes the run out as it goes
    /// ([`forget_heap`]).
    heap: *const HostHeap,
    base: u32,
    shown: Vec<u64>,
    handed: u64,
}

/// A number is given back only if nothing named its copy for this many
/// frames: lists recorded since have run by then, and none of those after
/// reaches the copy through the directory (they find the page empty, note
/// a fault, and it gets a number again).
const IDLE_FRAMES: u64 = 8;

/// Per frame: numbers given back, pages left without a copy for want of a
/// number (diagnostics).
static GIVEN_BACK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static NO_NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Copies let go because only this table still held them
/// ([`Memory::orphans`]), since the start, and their bytes.
static ORPHANS: [std::sync::atomic::AtomicU64; 2] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 2];

/// Whether a numbered copy is let go: only this table holds it (`holders`,
/// the strong count of its `Arc`, is 1) and nothing named it for
/// [`IDLE_FRAMES`] frames. Every table that hands a copy out holds it (a
/// title buffer's entry, the windows', the pieces', the fed heap), and so
/// does every list that reads or writes it until its reset: held by none,
/// its title buffer was released or replaced, no ask finds it again and
/// nothing brings it up to date. Its pages are emptied as for any number
/// given back, so a shader that still reaches one notes a fault and the
/// page gets the copy that answers for the memory now.
fn orphaned(holders: usize, used: u64, now: u64) -> bool {
    holders == 1 && used + IDLE_FRAMES <= now
}

/// Whether [`Memory::orphans`] runs: `JAXE_MEMORY_ORPHANS=1`, off unless
/// set. A shader that reaches such a copy's pages after it is let go reads
/// zeros for a frame where it read the copy's last contents, which no run
/// in the world has been checked for yet (#468).
fn orphans_let_go() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("JAXE_MEMORY_ORPHANS").is_some_and(|v| v == "1"))
}

/// What [`Memory::orphans`] gave, let go when dropped: declared before the
/// table's guard, so with its lock let go, and once no submission running
/// now may still read them (`crate::host::retire`).
struct LetGo(Vec<Arc<Shadow>>);

impl Drop for LetGo {
    fn drop(&mut self) {
        for shadow in self.0.drain(..) {
            crate::host::retire(shadow);
        }
    }
}

/// For the memory line (`crate::shadow::memory_line`): the copies numbered
/// now and their bytes, of them those nothing named in the last
/// [`IDLE_FRAMES`] frames and their bytes, and [`ORPHANS`].
pub(crate) fn held() -> [u64; 6] {
    use std::sync::atomic::Ordering::Relaxed;
    let mut out = [0u64; 6];
    if let Some(m) = memory().as_ref() {
        let now = crate::frame::current();
        for c in m.copies.iter().flatten() {
            let (_, len) = c.span();
            out[0] += 1;
            out[1] += len;
            if c.idle(now) {
                out[2] += 1;
                out[3] += len;
            }
        }
    }
    out[4] = ORPHANS[0].load(Relaxed);
    out[5] = ORPHANS[1].load(Relaxed);
    out
}

/// Per frame, what the lists of shaders that read title memory by address
/// asked of the refreshes ([`ready`]): lists that looked over the numbered
/// copies, then copies and bytes brought up to date, and left out as idle.
static WHOLE: [std::sync::atomic::AtomicU64; 5] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 5];
const W_LISTS: usize = 0;
const W_REFRESHED: usize = 1;
const W_IDLE: usize = 3;

// SAFETY: the mappings are of buffers the struct owns; all access is under
// the mutex.
unsafe impl Send for Memory {}

static MEMORY: Mutex<Option<Memory>> = Mutex::new(None);

/// What a draw binds.
pub(crate) struct Ready {
    pub(crate) directory: u64,
    pub(crate) faults: u64,
    /// The view heap slot of the null view; copy `n`'s view is `n` further.
    pub(crate) base: u32,
}

impl HeapRun {
    /// Slot `n` of the run (an index into the copies) shows `copy`'s bytes, or
    /// nothing, if it does not yet.
    fn show(&mut self, n: usize, copy: Option<&Numbered>) {
        if self.shown.len() <= n {
            self.shown.resize(n + 1, 0);
        }
        let id = copy.map_or(0, |c| c.id);
        if self.shown[n] == id {
            return;
        }
        // SAFETY: the heap stands while its run is in the table, whose lock the
        // caller holds: `forget_heap` takes the run out first.
        let heap = unsafe { &*self.heap };
        let slot = self.base + 1 + n as u32;
        match copy {
            Some(c) => {
                let (_, len) = c.span();
                heap.raw_uav_at(slot, &c.shadow.buffer, c.section.map_or(0, |s| s.0), len);
            }
            None => heap.null_raw_uav_at(slot),
        }
        self.shown[n] = id;
    }
}

impl Memory {
    fn new() -> Option<Memory> {
        let host = host()?;
        let make = |dwords: u64, what: &str| {
            let (buffer, data) = host.shared_buffer(crate::hostmem::Pool::Bind, dwords * 4)?;
            crate::host::name(&buffer, || format!("title memory by address: {what}"));
            // SAFETY: a fresh mapping of at least that many bytes.
            unsafe { std::ptr::write_bytes(data, 0, (dwords * 4) as usize) };
            // SAFETY: a live buffer.
            let gpu = unsafe { buffer.GetGPUVirtualAddress() };
            Some((buffer, data.cast::<u32>(), gpu))
        };
        tracing::debug!("title memory by address: a shader reads or writes through raw addresses");
        let dwords = u64::from(MEMORY_PAGES) * 2;
        // The directory is in the card's memory where the host can map it
        // there: every access of a shader that walks a structure reads it
        // first, and the next node's address waits for the read. In the
        // PC's memory each was a trip over the bus.
        let directory = match host.card_mapped_buffer(crate::hostmem::Pool::Bind, dwords * 4) {
            Some((buffer, data)) => {
                crate::host::name(&buffer, || {
                    "title memory by address: directory, in the card's memory".into()
                });
                // SAFETY: a fresh mapping of that many bytes.
                unsafe { std::ptr::write_bytes(data, 0, (dwords * 4) as usize) };
                // SAFETY: a live buffer.
                let gpu = unsafe { buffer.GetGPUVirtualAddress() };
                tracing::debug!("title memory by address: the directory is in the card's memory");
                (buffer, data.cast::<u32>(), gpu)
            }
            None => {
                tracing::debug!(
                    "title memory by address: the host maps no buffer in the card's memory; the directory is in the PC's"
                );
                make(dwords, "directory")?
            }
        };
        #[cfg(feature = "diagnostics")]
        DIRECTORY_ON_CARD.store(
            if crate::host::heap_kind(&directory.0).contains("PC memory") {
                1
            } else {
                2
            },
            std::sync::atomic::Ordering::Relaxed,
        );
        // The faults: in the PC's memory. Shaders store to them only for a
        // page that has no copy, and the host reads them once a frame (16
        // KiB; from the card's write-combined memory that is a read over the
        // bus).
        let fault_dwords = u64::from(MEMORY_FAULTS);
        let faults = make(fault_dwords, "faults")?;
        Some(Memory {
            directory,
            copy_numbers: vec![0; MEMORY_PAGES as usize],
            faults,
            copies: Vec::new(),
            by_shadow: HashMap::new(),
            free: Vec::new(),
            handed: 0,
            woken: 0,
            heaps: HashMap::new(),
            frame: u64::MAX,
            now: crate::frame::current(),
            refused: Default::default(),
        })
    }

    /// Gives the page of `address` its copy, if it has none and the memory
    /// is the title's; why not, if it has none after. A page that has one is
    /// noted used this frame.
    fn map(&mut self, address: u64) -> Result<(), &'static str> {
        let page = address / PAGE;
        // The last entry stays empty: addresses past the directory read it.
        if page >= u64::from(MEMORY_PAGES) - 1 {
            return Err("past the directory");
        }
        let n = self.copy_number(page);
        if n != 0 {
            if let Some(Some(c)) = self.copies.get(usize::from(n) - 1) {
                self.woken += u64::from(c_used(c, self.now));
            }
            return Ok(());
        }
        let start = page * PAGE;
        // A shader's pointer, or a constant taken for an address, may be
        // anything: only memory the title has.
        if self.refused.contains(&page) {
            return Err("not the title's memory");
        }
        // A piece's address is no memory of the process's (`crate::pieces`).
        if !crate::pieces::holds(start, PAGE)
            && !crate::texture::committed(start as *const u8, PAGE as usize)
        {
            self.refused.insert(page);
            return Err("not the title's memory");
        }
        // The copy a root view at that address would get; a buffer that
        // ends inside the page is passed over for what holds all of it.
        let whole = |s: &Arc<Shadow>| s.offset_in(start).is_some_and(|_| s.left(start) >= PAGE);
        let Some(shadow) = crate::shadow::find(start, 1)
            .filter(whole)
            .or_else(|| crate::shadow::find(start, PAGE).filter(whole))
        else {
            return Err("no copy holds the page");
        };
        // SAFETY: a live buffer.
        let flags = unsafe { shadow.buffer.GetDesc() }.Flags;
        if flags.0 & D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS.0 == 0 {
            return Err("its copy cannot be written by shaders");
        }
        // A buffer of pieces: the section around the page.
        let section = shadow.pieces_buffer().then(|| {
            let (first, len) = shadow.span();
            let at = (start - first) / SECTION * SECTION;
            (at, SECTION.min(len - at))
        });
        let key = (
            Arc::as_ptr(&shadow) as usize,
            section.map_or(u64::MAX, |s| s.0),
        );
        let n = match self.by_shadow.get(&key) {
            Some(&n) => usize::from(n),
            None => {
                let Some(n) = self.number() else {
                    NO_NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    static ONCE: std::sync::Once = std::sync::Once::new();
                    ONCE.call_once(|| {
                        tracing::warn!(
                            COPIES,
                            "title memory by address: no number left for another copy (none given back: every \
                             numbered copy was named in the last frames); its pages read zeros"
                        )
                    });
                    return Err("no number left for another copy");
                };
                self.adopt(n, shadow.clone(), section);
                n
            }
        };
        let offset = shadow.offset_in(start).unwrap_or(0) - section.map_or(0, |s| s.0);
        if self.copy_number(page) == 0 {
            self.fill(
                page,
                CopyNumber::try_from(n + 1).expect("copy number is bounded by COPIES"),
                offset as u32,
            );
            if let Some(Some(c)) = self.copies.get_mut(n) {
                c.pages.push(page as u32);
            }
        }
        if let Some(Some(c)) = self.copies.get(n) {
            self.woken += u64::from(c_used(c, self.now));
        }
        Ok(())
    }

    /// Gives the free number `n` (an index) to `shadow`, or to a `section` of
    /// it: its view goes into every heap's run, then its pages into the
    /// directory. All lists read the one directory, also those on the card now
    /// and those recorded with another heap than the caller's: shown first, a
    /// number led them to a slot that held whatever was in it last. (After
    /// faisalkindi's VODKA change, by way of LarpCity 2874455,
    /// `crates/larp-gpu/src/memory.rs`, GPL-3.0-or-later.)
    fn adopt(&mut self, n: usize, shadow: Arc<Shadow>, section: Option<(u64, u64)>) {
        self.handed += 1;
        let mut copy = Numbered {
            shadow,
            id: self.handed,
            used: std::cell::Cell::new(self.now),
            pages: Vec::new(),
            section,
        };
        let number = CopyNumber::try_from(n + 1).expect("copy number is bounded by COPIES");
        self.by_shadow.insert(copy.key(), number - 1);
        for run in self.heaps.values_mut() {
            run.show(n, Some(&copy));
        }
        // Every page the copy holds whole, not only the one asked
        // for: a structure is more than 64 KiB.
        // shortcut: a page of a title buffer inside this one that
        // has a copy of its own is given this copy too.
        let (first, len) = copy.span();
        let mut at = first.next_multiple_of(PAGE);
        while at + PAGE <= first + len && at / PAGE < u64::from(MEMORY_PAGES) - 1 {
            if self.copy_number(at / PAGE) == 0 {
                debug_assert!(self.heaps.values().all(|run| run.shown.get(n) == Some(&copy.id)));
                self.fill(at / PAGE, number, (at - first) as u32);
                copy.pages.push((at / PAGE) as u32);
            }
            at += PAGE;
        }
        self.copies[n] = Some(copy);
    }

    /// Copy number for a directory page (0: no copy).
    fn copy_number(&self, page: u64) -> CopyNumber {
        self.copy_numbers[page as usize]
    }

    /// The numbered copies whose pages the directory shows for title memory `[from, to)`, each once for a run of them:
    /// what a shader reaches there by address.
    fn shown(&self, from: u64, to: u64) -> impl Iterator<Item = &Numbered> {
        let pages = from / PAGE..to.div_ceil(PAGE).min(self.copy_numbers.len() as u64);
        let mut last = 0;
        pages.filter_map(move |page| {
            let n = self.copy_number(page);
            (std::mem::replace(&mut last, n) != n && n != 0).then(|| self.copies.get(usize::from(n) - 1)?.as_ref())?
        })
    }

    /// Fills directory entry `page`: the offset first, then the number, so
    /// that a shader that sees the number sees the offset too (the fence
    /// keeps the order for a directory in the card's memory, whose mapping
    /// combines writes).
    fn fill(&mut self, page: u64, n: CopyNumber, offset: u32) {
        let page = page as usize;
        let at = page * 2;
        self.copy_numbers[page] = n;
        // SAFETY: inside the directory's mapping.
        unsafe {
            let entry = self.directory.1.add(at);
            entry.add(1).write_volatile(offset);
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            entry.write_volatile(u32::from(n));
        }
    }

    /// Empties directory entry `page`: the number first, so that a shader
    /// that sees no number reads no offset.
    fn empty(&mut self, page: u64) {
        let page = page as usize;
        let at = page * 2;
        self.copy_numbers[page] = 0;
        // SAFETY: inside the directory's mapping.
        unsafe {
            let entry = self.directory.1.add(at);
            entry.write_volatile(0);
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            entry.add(1).write_volatile(0);
        }
    }

    /// A free number (index into `copies`, whose entry is then None): a
    /// new one while there are, else one given back, else the one whose
    /// copy was named longest ago, if that was [`IDLE_FRAMES`] or more ago.
    fn number(&mut self) -> Option<usize> {
        if let Some(n) = self.free.pop() {
            return Some(usize::from(n));
        }
        if self.copies.len() < COPIES as usize {
            self.copies.push(None);
            return Some(self.copies.len() - 1);
        }
        let n = self
            .copies
            .iter()
            .enumerate()
            .filter_map(|(n, c)| c.as_ref().map(|c| (n, c)))
            .filter(|(_, c)| c.idle(self.now))
            .min_by_key(|(_, c)| c.used.get())
            .map(|(n, _)| n)?;
        self.give_back(n);
        self.free.pop().map(usize::from)
    }

    /// Takes number `n` (an index) from its copy: the directory pages that
    /// show it are emptied (a shader that reaches one notes a fault), the
    /// view heaps' slots show the next copy given the number when they are
    /// next brought up to date, and the copy is let go by its other holders
    /// in their time.
    fn give_back(&mut self, n: usize) {
        drop(self.take_back(n));
    }

    /// [`Memory::give_back`], with the copy that had the number.
    fn take_back(&mut self, n: usize) -> Option<Numbered> {
        let c = self.copies.get_mut(n).and_then(Option::take)?;
        let number = CopyNumber::try_from(n + 1).expect("copy number is bounded by COPIES");
        for &page in &c.pages {
            if self.copy_number(u64::from(page)) == number {
                self.empty(u64::from(page));
            }
        }
        self.by_shadow.remove(&c.key());
        self.free
            .push(CopyNumber::try_from(n).expect("copy index is bounded by COPIES"));
        GIVEN_BACK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(c)
    }

    /// Takes the numbers from the copies only this table still holds
    /// ([`orphaned`]) and gives the copies to the caller, who lets them go
    /// with the table's lock let go. A number was given back only for
    /// another copy once all [`COPIES`] were out: until then the copy of a
    /// buffer the title released long ago stayed here, with its host
    /// buffers, and no other holder was left to free it.
    fn orphans(&mut self) -> Vec<Arc<Shadow>> {
        let now = self.now;
        let numbers: Vec<usize> = self
            .copies
            .iter()
            .enumerate()
            .filter_map(|(n, c)| c.as_ref().map(|c| (n, c)))
            .filter(|(_, c)| orphaned(Arc::strong_count(&c.shadow), c.used.get(), now))
            .map(|(n, _)| n)
            .collect();
        let gone: Vec<Arc<Shadow>> = numbers
            .into_iter()
            .filter_map(|n| self.take_back(n))
            .map(|c| c.shadow)
            .collect();
        if !gone.is_empty() {
            // No number was handed out, but the view heaps' slots of these
            // show the null view from their next look on (`ready`): a slot
            // keeps the buffer it views.
            self.handed += 1;
            ORPHANS[0].fetch_add(gone.len() as u64, std::sync::atomic::Ordering::Relaxed);
            ORPHANS[1].fetch_add(
                gone.iter().map(|s| s.span().1).sum::<u64>(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        gone
    }

    /// The pages shaders found empty since the last frame: each gets its
    /// copy now.
    fn take_faults(&mut self) {
        let mut pages = Vec::new();
        for i in 1..MEMORY_FAULTS as usize {
            // SAFETY: inside the faults' mapping; the GPU may be writing, a
            // number missed now is written again next frame.
            let at = unsafe { self.faults.1.add(i) };
            // SAFETY: as above.
            let page = unsafe { at.read_volatile() };
            if page != 0 {
                pages.push(page);
                // SAFETY: as above.
                unsafe { at.write_volatile(0) };
            }
        }
        if !pages.is_empty() {
            // Each is an access that read 0 or was dropped.
            static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 50 {
                tracing::warn!(
                    pages = pages.len(),
                    first = format_args!("{:#x}", u64::from(pages[0]) * PAGE),
                    "title memory by address: shaders touched pages that had no copy (those accesses read 0 or were dropped); the copies are made now"
                );
            }
        }
        for page in pages {
            let _ = self.map(u64::from(page) * PAGE);
        }
    }

    /// What a dispatch names: the copy around `address` and the 4 MiB
    /// after it.
    fn name(&mut self, address: u64) {
        let _ = self.map(address);
        let _ = self.map((address & !(CELL - 1)) + CELL);
    }
}

/// Notes copy `c` named in frame `now`: whether it was idle until then.
fn c_used(c: &Numbered, now: u64) -> bool {
    let idle = c.idle(now);
    c.used.set(c.used.get().max(now));
    idle
}

/// `JAXE_MEMORY_NAMED_LATE=0`: a copy that was idle as a list first looked over the copies, and that a later dispatch
/// of the list names, is not brought up to date for that list, nor looked at for what its shaders store there if the
/// first could store too (as from v2026.12.07.2 on). Those are counted either way ([`LATE`]).
fn named_late() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::perf_flags::env_bool(&ON, "JAXE_MEMORY_NAMED_LATE", "title memory by address: idle copies a list names late")
}

/// Since the last frame line, the copies [`named_late`] is about: refreshes of them and the bytes they span, and
/// declared writes.
static LATE: [std::sync::atomic::AtomicU64; 3] = [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// Dispatches by address, and of them those behind a copy of the title's ([`crate::host::title_copies`]), by its `Kind`
/// with the bytes copied, since the last frame line. Then the copies that were too many to look at.
static BY_ADDRESS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BEHIND: [[std::sync::atomic::AtomicU64; 2]; 4] = [const { [const { std::sync::atomic::AtomicU64::new(0) }; 2] }; 4];
static NOT_LOOKED_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// The first such dispatch's shader of the run, by `Kind`.
static FIRST: Mutex<[Option<Arc<str>>; 4]> = Mutex::new([None, None, None, None]);

/// Of a submission's lists.
pub(crate) fn behind_copies((found, left_out): ([crate::host::title_copies::Found; 4], u64)) {
    use std::sync::atomic::Ordering::Relaxed;
    NOT_LOOKED_AT.fetch_add(left_out, Relaxed);
    for (kind, found) in found.into_iter().enumerate() {
        if found.dispatches == 0 {
            continue;
        }
        BEHIND[kind][0].fetch_add(found.dispatches, Relaxed);
        BEHIND[kind][1].fetch_add(found.bytes, Relaxed);
        let mut first = FIRST.lock().unwrap_or_else(|e| e.into_inner());
        if first[kind].is_none() {
            first[kind] = found.shader;
        }
    }
}

/// [`BEHIND`] beside the frame line. A line without any comes as well, at the first dispatches by address and then
/// seldom, and so does one where there are no such dispatches at all: nothing found is an answer too.
fn behind_line(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    static QUIET: [std::sync::atomic::AtomicU64; 2] = [const { std::sync::atomic::AtomicU64::new(0) }; 2];
    static ALL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    const SELDOM: u64 = 60;
    let dispatches = BY_ADDRESS.swap(0, Relaxed);
    let so_far = ALL.fetch_add(dispatches, Relaxed) + dispatches;
    let counts = BEHIND.each_ref().map(|k| k.each_ref().map(|c| c.swap(0, Relaxed)));
    let not_looked_at = NOT_LOOKED_AT.swap(0, Relaxed);
    if counts == [[0; 2]; 4] && not_looked_at == 0 {
        if QUIET[usize::from(dispatches != 0)].fetch_add(1, Relaxed).is_multiple_of(SELDOM) {
            tracing::info!(
                so_far,
                "title memory by address: {dispatches} dispatches by address over {frames:.0} frames, none found behind a \
                 copy of the title's into bytes it can reach, in its list or an earlier one of the submission. (One ahead \
                 of such a copy can find the later bytes: that is not looked for)"
            );
        }
        return;
    }
    let first = FIRST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let [no_store, in_list, earlier, list_before] = std::array::from_fn(|kind| {
        let [n, bytes] = counts[kind];
        format!("{n} dispatches, {bytes} bytes, first shader {}", first[kind].as_deref().unwrap_or("none"))
    });
    tracing::info!(
        dispatches,
        so_far,
        not_looked_at,
        "title memory by address, over {frames:.0} frames: dispatches behind a copy of the title's, made on the CPU, into \
         bytes they can reach. They are LEFT AS THEY ARE and find the bytes from before the copy. The copy in the same list, \
         no store declared ahead: {no_store}; a store ahead in the list: {in_list}; a store in an earlier list of the \
         submission: {earlier}. The copy in an earlier list, behind a store: {list_before}"
    );
}

/// Beside the frame line, where there were any.
pub(crate) fn line(frames: f64) {
    behind_line(frames);
    let [refreshes, bytes, writes] = LATE.each_ref().map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed));
    if refreshes + writes == 0 {
        return;
    }
    tracing::info!(
        refreshes,
        span_mb = bytes >> 20,
        writes,
        "title memory by address, over {frames:.0} frames: copies that no shader's arguments had named for \
         {IDLE_FRAMES} frames or more, named by a list that had looked over the copies already: {} \
         (JAXE_MEMORY_NAMED_LATE)",
        if named_late() {
            "brought up to date for it, and declared written where its shaders can store"
        } else {
            "NOT brought up to date for it, or not declared written"
        },
    );
}

/// [`LATE`], for tests.
#[cfg(test)]
fn late_so_far() -> [u64; 3] {
    LATE.each_ref().map(|c| c.load(std::sync::atomic::Ordering::Relaxed))
}

/// Drops the run record of a title descriptor heap's host heap that goes
/// (`crate::descriptor::Heap::drop`; upstream #1836): a later heap at the same
/// address would otherwise take its base. Rare, so the lock is no cost.
pub(crate) fn forget_heap(host: &HostHeap) {
    let gone = memory()
        .as_mut()
        .and_then(|m| m.heaps.remove(&(std::ptr::from_ref(host) as usize)));
    drop(gone);
}

fn memory() -> std::sync::MutexGuard<'static, Option<Memory>> {
    MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Where the directory is (diagnostics): 0 not made yet, 1 the PC's
/// memory, 2 the card's.
#[cfg(feature = "diagnostics")]
static DIRECTORY_ON_CARD: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the directory of title memory by address is in the PC's memory
/// (diagnostics; `None` before it is made).
#[cfg(feature = "diagnostics")]
pub(crate) fn directory_in_pc() -> Option<bool> {
    match DIRECTORY_ON_CARD.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// What a program that reads title memory by address may reach, for the
/// timing run's report on the slowest programs (diagnostics): the heaps of
/// the directory and the fault notes, and the numbered copies by
/// placement (how many, MB), with those named this frame apart.
#[cfg(feature = "diagnostics")]
pub(crate) fn where_text() -> String {
    let guard = memory();
    let Some(m) = guard.as_ref() else {
        return "directory not made yet".into();
    };
    let mut by: Vec<(&'static str, u64, u64, u64, u64)> = Vec::new();
    for c in m.copies.iter().flatten() {
        let (_, len) = c.span();
        let now = c.used.get() == m.now;
        let place = c.shadow.placement();
        match by.iter_mut().find(|b| b.0 == place) {
            Some(b) => {
                b.1 += 1;
                b.2 += len;
                b.3 += u64::from(now);
                b.4 += if now { len } else { 0 };
            }
            None => by.push((place, 1, len, u64::from(now), if now { len } else { 0 })),
        }
    }
    let copies: Vec<String> = by
        .iter()
        .map(|(p, n, len, n_now, len_now)| {
            format!(
                "{p} {n} ({:.1} MB; named this frame {n_now}, {:.1} MB)",
                *len as f64 / 1e6,
                *len_now as f64 / 1e6
            )
        })
        .collect();
    format!(
        "directory {}, fault notes {}, numbered copies by placement: {}",
        crate::host::heap_kind(&m.directory.0),
        crate::host::heap_kind(&m.faults.0),
        copies.join(", ")
    )
}

/// Copies numbered now, of them named in the last [`IDLE_FRAMES`] frames,
/// how many can be, and since the last call: numbers given back, pages
/// left without a copy for want of a number (diagnostics).
#[cfg(feature = "diagnostics")]
pub(crate) fn numbered() -> (usize, usize, u32, u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    let (now, recent) = memory().as_ref().map_or((0, 0), |m| {
        let now = crate::frame::current();
        let live = m.copies.iter().flatten();
        (
            live.clone().count(),
            live.filter(|c| c.used.get() + IDLE_FRAMES > now).count(),
        )
    });
    (
        now,
        recent,
        COPIES,
        GIVEN_BACK.swap(0, Relaxed),
        NO_NUMBER.swap(0, Relaxed),
    )
}

/// The report's line of title memory by address (diagnostics): the numbered copies and what
/// the lists of shaders that read it asked of the refreshes ([`WHOLE`]) since the last call.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    use std::sync::atomic::Ordering::Relaxed;
    if memory().is_none() {
        return;
    }
    let (copies, recent, cap, given_back, no_number) = numbered();
    let w: [u64; 5] = std::array::from_fn(|i| WHOLE[i].swap(0, Relaxed));
    let per = |v: u64| v as f64 / frames;
    let mb = |v: u64| v as f64 / frames / (1 << 20) as f64;
    tracing::debug!(
        "  title memory by address: numbered copies {copies} of {cap}, {recent} of them named in the last \
         {IDLE_FRAMES} frames; per frame {:.1} numbers given back, {:.1} pages left without a copy for want of a \
         number, {:.1} lists looked over the numbered copies and brought {:.0} copies up to date ({:.1} MB), left \
         out {:.0} named by none in the last {IDLE_FRAMES} frames ({:.1} MB)",
        per(given_back),
        per(no_number),
        per(w[W_LISTS]),
        per(w[W_REFRESHED]),
        mb(w[W_REFRESHED + 1]),
        per(w[W_IDLE]),
        mb(w[W_IDLE + 1]),
    );
}

/// Before a draw whose shader reads title memory by address: what its
/// root arguments name gets its copies (`addresses`: its root views;
/// `constants`: its root constants, see the module), every numbered copy
/// has its view in `heap`'s run and is brought up to date when `list` is
/// submitted (and, with `writes`, copied back after). None if the host
/// cannot hold it; the draw is then dropped.
pub(crate) fn ready(
    list: &HostList,
    heap: &HostHeap,
    addresses: &[u64],
    constants: &[u32],
    writes: bool,
    shader: &str,
) -> Option<Ready> {
    // Declared before the table's guard: dropped after it.
    let mut let_go = LetGo(Vec::new());
    let mut guard = memory();
    if guard.is_none() {
        *guard = Memory::new();
    }
    let m = guard.as_mut()?;
    let frame = crate::frame::current();
    m.now = frame;
    if m.frame != frame {
        m.frame = frame;
        m.refused.clear();
        m.take_faults();
        if orphans_let_go() {
            let_go.0.extend(m.orphans());
        }
    }
    for &address in addresses {
        m.name(address);
    }
    // A title address in two constants (low dword, then bits 32 to 39), or
    // in one in 256-byte units. A constant that only looks like one names
    // memory nothing reads; one that is not the title's memory is refused.
    for (i, &c) in constants.iter().enumerate() {
        if let Some(&high) = constants.get(i + 1)
            && (1..=0xFF).contains(&high)
            && c >= 0x1_0000
        {
            m.name(u64::from(c) | u64::from(high) << 32);
        }
        if c >= 0x0100_0000 {
            m.name(u64::from(c) << 8);
        }
    }
    let key = std::ptr::from_ref(heap) as usize;
    if !m.heaps.contains_key(&key) {
        // Held for the heap's life: not given back with a list's slots.
        let base = heap.dynamic(COPIES + 1)?;
        heap.null_raw_uav_at(base);
        m.heaps.insert(
            key,
            HeapRun {
                heap: std::ptr::from_ref(heap),
                base,
                shown: Vec::new(),
                handed: 0,
            },
        );
    }
    let (handed, copies) = (m.handed, &m.copies);
    let run = m.heaps.get_mut(&key)?;
    if run.handed != handed {
        // Slots of numbers given back since, or handed out before the heap
        // had its run: the copy that has the number now, or the null view.
        for (n, c) in copies.iter().enumerate() {
            run.show(n, c.as_ref());
        }
        run.handed = handed;
    }
    let base = run.base;
    const READ: usize = usize::MAX - 0x6d;
    let first_read = list.first_use(READ);
    // Each copy once per list, whichever list numbered it. The title records
    // its lists on several threads, so a copy can be numbered by another list
    // (or by the frame's fault notes) after this list's first dispatch: this
    // list's shaders reach it through the directory all the same, and a copy
    // it has not brought up to date, or not declared written, would be read
    // as it stands and its stores never looked for. Keyed by hand-out (a
    // number given back and handed out again is another copy), and looked
    // over only when numbers were handed out since the list last looked.
    // Keys: bits 63 and 62 set, then the kind in bits 61..59, apart from
    // textures' and the others'.
    //
    // Not every numbered copy: not one nothing named in the last
    // [`IDLE_FRAMES`] frames (by a root view, a constant or a fault). Before,
    // every list with such a shader brought all of them up to date: the 1,023
    // copies of one run, over 4 GB a list, most of the 31 GB a frame asked of
    // the refreshes.
    // shortcut: a shader that reaches a page of an idle copy through a
    // pointer it read (no root view, no constant, no fault: the page has its
    // copy) reads it as it stands; the copy is brought up to date again once
    // something names it.
    //
    // So a list looks again as well when an idle copy was named since, by a
    // dispatch of its own or of another list ([`Memory::woken`]), and one it
    // finds idle is not marked as done (kinds 2 and 3) but, at its first look
    // of each sort (6), as passed over (4 and 5). Marked as done, it had neither refresh nor declared write in the
    // rest of the list: the shaders the title named it for read old bytes, and
    // what they stored never came back into title memory.
    let key = |kind: usize, value: u64| 3 << 62 | kind << 59 | (value as usize & ((1 << 59) - 1));
    let looks = [(0, 2, true), (1, 3, writes)];
    let now = m.now;
    for (epoch, each, wanted) in looks {
        if !wanted || !list.first_use(key(epoch, m.handed + m.woken)) {
            continue;
        }
        let first_look = list.first_use(key(6, each as u64));
        let count = |w: usize, bytes: u64| {
            WHOLE[w].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            WHOLE[w + 1].fetch_add(bytes, std::sync::atomic::Ordering::Relaxed);
        };
        if each == 2 {
            WHOLE[W_LISTS].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        for c in m.copies.iter().flatten() {
            if c.idle(now) {
                if first_look && list.first_use(key(each + 2, c.id)) && each == 2 {
                    count(W_IDLE, c.span().1);
                }
                continue;
            }
            if !list.first_use(key(each, c.id)) {
                continue;
            }
            let (start, len) = c.span();
            if !first_look && list.used_before(key(each + 2, c.id)) {
                // (Memory the card owns has no bytes to bring or to look for.)
                if !c.shadow.only_held() {
                    let add = |i: usize, n| LATE[i].fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                    if each == 2 {
                        add(0, 1);
                        add(1, len);
                    } else {
                        add(2, 1);
                    }
                }
                if !named_late() {
                    continue;
                }
            }
            if each == 2 {
                count(W_REFRESHED, len);
                c.shadow
                    .refresh(list, start, len, Ask::sizeless(Who::RtWhole));
            } else if c.shadow.uploaded() {
                // A buffer object the title made for the CPU to write and the
                // GPU to read: that a program storing by address could reach
                // its copy through the directory is not a write of it
                // (counted).
                crate::bufobj::directory_declared();
            } else {
                c.shadow.gpu_writes(list, start, len);
            }
        }
    }
    BY_ADDRESS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let copied = list.dispatched_by_address(shader);
    if !copied.is_empty() {
        let shader = std::sync::Arc::from(shader);
        for of in &copied {
            for c in m.shown(of.from as u64, of.to as u64) {
                let (start, len) = c.span();
                let (from, to) = (of.from.max(start as usize), of.to.min((start + len) as usize));
                // (Not one the list has passed over as idle: its bytes are as old as they were. Nor one of the card's own
                // memory, which no copy on the CPU goes into.)
                if from < to && list.used_before(key(2, c.id)) && !c.shadow.only_held() {
                    list.behind_title_copy(&c.shadow, [from, to], of, &shader);
                }
            }
        }
    }
    if first_read {
        list.keep(&m.directory.0);
        list.keep(&m.faults.0);
    }
    Some(Ready {
        directory: m.directory.2,
        faults: m.faults.2,
        base,
    })
}

#[cfg(test)]
mod idle_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Two heaps' lists read the one directory: the copy the second heap's list
    /// meets is in the first one's run as its pages appear, whole or a section.
    #[test]
    fn a_new_copy_is_in_every_view_heap_as_its_pages_show_it() {
        if crate::host::test_card::apart() {
            return;
        }
        use crate::heaps::stand_in;
        let heaps = [(); 2].map(|()| Box::new(HostHeap::stand_in(1)));
        let mut directory = vec![0u32; 64];
        let mapped = directory.as_mut_ptr();
        let mut m = Memory {
            directory: (stand_in::buffer(), mapped, 0),
            copy_numbers: vec![0; 32],
            faults: (stand_in::buffer(), std::ptr::null_mut(), 0),
            copies: vec![None, None],
            by_shadow: HashMap::new(),
            free: Vec::new(),
            handed: 0,
            woken: 0,
            heaps: heaps
                .iter()
                .map(|heap| {
                    let heap = std::ptr::from_ref::<HostHeap>(heap);
                    (heap as usize, HeapRun { heap, base: 1, shown: Vec::new(), handed: 0 })
                })
                .collect(),
            frame: 0,
            now: 5,
            refused: Default::default(),
        };
        let shown = |m: &Memory, n: usize| heaps.each_ref().map(|heap| {
            let run = &m.heaps[&(std::ptr::from_ref::<HostHeap>(heap) as usize)];
            run.shown.get(n).copied().unwrap_or(0)
        });
        // SAFETY: the directory above, with no other reader.
        let entry = |page: usize| unsafe { [*mapped.add(2 * page), *mapped.add(2 * page + 1)] };
        let copy = |start: u64, pages: u64| Arc::new(Shadow::pieces(stand_in::buffer(), start * PAGE, pages * PAGE));

        m.adopt(1, copy(4, 3), None);
        assert_eq!(shown(&m, 1), [1, 1], "a heap whose list did not meet the copy");
        assert_eq!([3, 4, 5, 6, 7].map(entry), [[0, 0], [2, 0], [2, 1 << 16], [2, 2 << 16], [0, 0]]);
        m.adopt(0, copy(10, 4), Some((2 * PAGE, PAGE)));
        assert_eq!((shown(&m, 0), shown(&m, 1)), ([2, 2], [1, 1]));
        assert_eq!([11, 12, 13].map(entry), [[0, 0], [1, 0], [0, 0]]);
        assert_eq!(m.copies[0].as_ref().unwrap().pages, [12]);

        // Given back, the slots keep it until a list looks; the next copy with the number is in both.
        m.give_back(1);
        assert_eq!((entry(4), shown(&m, 1)), ([0, 0], [1, 1]));
        assert_eq!(m.number(), Some(1));
        m.adopt(1, copy(20, 1), None);
        assert_eq!((entry(20), shown(&m, 1)), ([2, 0], [3, 3]));
        m.give_back(1);
        for run in m.heaps.values_mut() {
            run.show(1, None);
        }
        assert_eq!(shown(&m, 1), [0, 0]);
    }

    /// A numbered copy another holder still has (the table that hands it
    /// out, a list that reads it) keeps its number however long ago it was
    /// named: its pages stay as shaders reach them.
    #[test]
    fn a_numbered_copy_another_holder_has_keeps_its_number() {
        for holders in [2, 3, 64] {
            assert!(
                !orphaned(holders, 0, 0),
                "{holders} holders, named this frame"
            );
            assert!(
                !orphaned(holders, 0, IDLE_FRAMES),
                "{holders} holders, idle"
            );
            assert!(
                !orphaned(holders, 0, u64::from(u32::MAX)),
                "{holders} holders, idle for a run"
            );
        }
    }

    /// One only the table holds goes once nothing named it for
    /// [`IDLE_FRAMES`] frames, and not a frame earlier: the lists recorded
    /// while it was named have run by then.
    #[test]
    fn a_numbered_copy_only_the_table_holds_goes_once_idle() {
        let used = 100;
        for now in used..used + IDLE_FRAMES {
            assert!(
                !orphaned(1, used, now),
                "named in frame {used}, asked in frame {now}"
            );
        }
        assert!(orphaned(1, used, used + IDLE_FRAMES));
        assert!(orphaned(1, used, used + 10 * IDLE_FRAMES));
        // Named in a frame after the one asked about (another thread moved
        // the frame on): not idle.
        assert!(!orphaned(1, used, used - 1));
    }
}
