//! The size of the pages title memory comes in.
//!
//! The title asks for its large heaps in pages of 2 MiB and for the rest of its graphics memory in
//! pages of 64 KiB, as its console has them. The host gives pages of 4 KiB, and a processor
//! remembers where a few thousand of them are. A game's jobs walk over more than that, and for the
//! rest the place is looked up again. An AMD processor joins four neighbours to one entry, but only
//! while they are neighbours in physical memory too, which Windows promises for no page of 4 KiB.
//!
//! Windows has pages of 64 KiB as well, for anybody: `MEM_64K_PAGES` is a wish, such memory may
//! still be moved and written out, and where no 64 KiB in one piece are left it is made of small
//! pages. `BUNT_PAGES_64K` passes the title's wish on as that one, for:
//! - `heaps`: what the title asks for in larger pages and has committed in the same call;
//! - `arena`: the streaming arena, which [`crate::pager`] commits and gives back by 64 KiB;
//! - `sections`: the title's physical pages, which are 64 KiB each by their nature.
//!
//! `1` is all three, a list with commas some of them, `count` none. Without the variable nothing is
//! asked for. The write-combined heap is left out: [`crate::wcdemand`] commits it by 4 KiB, to the
//! edges of each allocation.
//!
//! **What it costs.** Nothing more is committed. But the first touch of a page of 64 KiB brings all
//! of it into memory, so what a block holds and nobody reads is then resident. [`second`] says how
//! much that would be, from a sample, when the variable is set.
//!
//! Whether Windows takes the wish together with what this layer needs is tried out first on memory
//! of its own ([`watched_works`], [`sections_work`], [`later_works`]): writes told page by page, views
//! put into a placeholder, memory committed in parts. If not, or where a call is refused, the memory is made as ever.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// `winnt.h`'s `MEM_64K_PAGES`: the same bits as the console's.
pub const MEM_64K_PAGES: u32 = 0x2040_0000;
/// `winnt.h`'s `SEC_64K_PAGES`.
pub const SEC_64K_PAGES: u32 = 0x8_0000;
/// The console's bit for pages of 2 MiB, and with [`PAGES_64K_BIT`] for pages of 64 KiB.
const PAGES_2M: u32 = 0x2000_0000;
const PAGES_64K_BIT: u32 = 0x40_0000;
const MEM_COMMIT: u32 = 0x1000;
/// How the streaming arena is reserved (`apps/bunt-engine`'s pager, as the title's own).
const ARENA: (u32, u64) = (0x2000, 0x21);
const BLOCK: usize = 64 << 10;
const SMALL: usize = 4 << 10;
const IN_BLOCK: usize = BLOCK / SMALL;

/// What the title asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Pages of 2 MiB, committed by the same call.
    Large,
    /// Pages of 2 MiB, committed later or as they are used (the write-combined heap).
    LargeLater,
    /// Pages of 64 KiB, committed by the same call.
    Middle,
    /// Addresses for physical pages. No memory.
    Places,
    /// Ordinary pages.
    Small,
    /// The streaming arena: reserved, committed by 64 KiB.
    Arena,
    /// Physical pages.
    Physical,
}

const KINDS: usize = 7;
const NAMES: [&str; KINDS] = [
    "2 MiB pages",
    "2 MiB pages, committed as used",
    "64 KiB pages",
    "places for physical pages",
    "ordinary pages",
    "the streaming arena",
    "physical pages",
];

impl Asked {
    /// From the arguments of `XMemVirtualAlloc` as the title gave them. `on_demand`: the layer
    /// commits this one as it is used.
    pub fn of(kind: u32, flags: u64, on_demand: bool) -> Self {
        let now = kind & MEM_COMMIT != 0 && !on_demand;
        match (kind & PAGES_2M != 0, kind & PAGES_64K_BIT != 0) {
            (true, false) if now => Self::Large,
            (true, false) => Self::LargeLater,
            (true, true) if now => Self::Middle,
            (true, true) => Self::Places,
            _ if (kind, flags) == ARENA => Self::Arena,
            _ => Self::Small,
        }
    }
}

/// What `BUNT_PAGES_64K` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Wish {
    /// Anything that is not an off: the sample is taken.
    count: bool,
    heaps: bool,
    arena: bool,
    sections: bool,
}

impl Wish {
    fn parse(value: Option<&str>) -> Self {
        let mut wish = Self::default();
        for word in value.unwrap_or_default().split(',') {
            match word.trim().to_ascii_lowercase().as_str() {
                "1" | "on" | "true" => {
                    wish = Self {
                        count: true,
                        heaps: true,
                        arena: true,
                        sections: true,
                    }
                }
                "heaps" => wish.heaps = true,
                "arena" => wish.arena = true,
                "sections" => wish.sections = true,
                "count" => wish.count = true,
                _ => {}
            }
        }
        wish.count |= wish.heaps || wish.arena || wish.sections;
        wish
    }

    fn has(self, asked: Asked) -> bool {
        match asked {
            Asked::Large | Asked::Middle => self.heaps,
            Asked::Arena => self.arena,
            Asked::Physical => self.sections,
            Asked::LargeLater | Asked::Places | Asked::Small => false,
        }
    }
}

fn wish() -> Wish {
    static WISH: OnceLock<Wish> = OnceLock::new();
    *WISH.get_or_init(|| Wish::parse(std::env::var("BUNT_PAGES_64K").ok().as_deref()))
}

/// Calls, bytes, bytes made in pages of 64 KiB, calls refused with them.
static COUNTS: [[AtomicU64; 4]; KINDS] = [const { [const { AtomicU64::new(0) }; 4] }; KINDS];
/// The ranges the title was given, for the sample.
static RANGES: Mutex<Vec<(usize, usize, Asked)>> = Mutex::new(Vec::new());

/// Makes memory of `size` bytes by `make`, which takes the bits to add to its call: those for pages
/// of 64 KiB first where they are wished for, and none where they are not or the host refuses.
/// `watched`: the host is to tell its writes.
pub fn make(
    asked: Asked,
    size: usize,
    watched: bool,
    make: impl Fn(u32) -> *mut c_void,
) -> *mut c_void {
    let larger = wish().has(asked)
        && size > 0
        && size.is_multiple_of(BLOCK)
        && (!watched || watched_works())
        && match asked {
            Asked::Physical => sections_work(),
            Asked::Arena => later_works(),
            _ => true,
        };
    let bits = if asked == Asked::Physical {
        SEC_64K_PAGES
    } else {
        MEM_64K_PAGES
    };
    try_larger(asked, size, larger.then_some(bits), make)
}

/// Memory the layer made for the title by a way of its own, in small pages.
pub fn made_small(asked: Asked, size: usize) {
    try_larger(asked, size, None, |_| std::ptr::null_mut());
}

fn try_larger(
    asked: Asked,
    size: usize,
    bits: Option<u32>,
    make: impl Fn(u32) -> *mut c_void,
) -> *mut c_void {
    let counts = &COUNTS[asked as usize];
    counts[0].fetch_add(1, Relaxed);
    counts[1].fetch_add(size as u64, Relaxed);
    if let Some(bits) = bits {
        let at = make(bits);
        if !at.is_null() {
            counts[2].fetch_add(size as u64, Relaxed);
            return at;
        }
        let error = std::io::Error::last_os_error();
        if counts[3].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                size, %error,
                "title memory: {} could not be made in pages of 64 KiB (BUNT_PAGES_64K), made in small ones",
                NAMES[asked as usize]
            );
        }
    }
    make(0)
}

/// The title was given `[at, at + len)`.
pub fn given(at: usize, len: usize, asked: Asked) {
    if at == 0 || len == 0 || !wish().count {
        return;
    }
    let mut ranges = RANGES.lock().unwrap_or_else(|e| e.into_inner());
    // What lay there before was given back.
    ranges.retain(|&(from, n, _)| from >= at + len || from + n <= at);
    ranges.push((at, len, asked));
}

/// Does the host tell one written page of memory in pages of 64 KiB from its neighbours? Every copy
/// of title memory rests on that (`crate::watch`).
fn watched_works() -> bool {
    static WORKS: OnceLock<bool> = OnceLock::new();
    *WORKS.get_or_init(|| match try_watched(MEM_64K_PAGES) {
        Ok(true) => true,
        Ok(false) => {
            tracing::warn!(
                "title memory: this system does not tell the written small pages of 64 KiB pages apart: small pages stay"
            );
            false
        }
        Err(error) => {
            tracing::info!(%error, "title memory: no pages of 64 KiB with their writes told on this system");
            false
        }
    })
}

/// Memory with its writes told, made with `bits` on top: whether single written pages are told.
fn try_watched(bits: u32) -> std::io::Result<bool> {
    use windows_sys::Win32::System::Memory::{
        GetWriteWatch, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc2, VirtualFree,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const MEM_WRITE_WATCH: u32 = 0x20_0000;
    // SAFETY: memory of this function's own, and a list as long as `n` says.
    unsafe {
        let at = VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null(),
            2 * BLOCK,
            MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH | bits,
            PAGE_READWRITE,
            std::ptr::null_mut(),
            0,
        )
        .cast::<u8>();
        if at.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let ask = || {
            let mut list = [std::ptr::null_mut::<c_void>(); 2 * IN_BLOCK];
            let (mut n, mut grain) = (list.len(), 0);
            let failed = GetWriteWatch(
                1,
                at.cast(),
                2 * BLOCK,
                list.as_mut_ptr(),
                &mut n,
                &mut grain,
            ) != 0;
            let told = list[..n].iter().map(|&p| p as usize).collect();
            (!failed).then_some((grain as usize, told))
        };
        at.write_volatile(1);
        at.add(BLOCK).write_volatile(1);
        let first = ask();
        at.add(5 * SMALL + 12).write_volatile(1);
        let second = ask();
        let third = ask();
        VirtualFree(at.cast(), 0, MEM_RELEASE);
        Ok(tells_pages_apart(at as usize, [first, second, third]))
    }
}

/// Does the host commit memory in pages of 64 KiB that was only reserved, a block and a small page at a
/// time, and take it back and give it again? The streaming arena lives so ([`crate::pager`]).
fn later_works() -> bool {
    static WORKS: OnceLock<bool> = OnceLock::new();
    *WORKS.get_or_init(|| {
        let worked = try_later(MEM_64K_PAGES);
        if let Err(what) = &worked {
            let error = std::io::Error::last_os_error();
            tracing::warn!(%error, "title memory: the streaming arena stays in small pages, a try with 64 KiB failed: {what}");
        }
        worked.is_ok()
    })
}

/// Memory reserved with `bits` on top, and what the arena does with it.
fn try_later(bits: u32) -> Result<(), &'static str> {
    use windows_sys::Win32::System::Memory::{
        MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualAlloc2,
        VirtualFree,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    const MEM_WRITE_WATCH: u32 = 0x20_0000;
    // SAFETY: memory of this function's own, touched only where it was just committed.
    unsafe {
        let at = VirtualAlloc2(
            GetCurrentProcess(),
            std::ptr::null(),
            3 * BLOCK,
            MEM_RESERVE | MEM_WRITE_WATCH | bits,
            PAGE_READWRITE,
            std::ptr::null_mut(),
            0,
        )
        .cast::<u8>();
        if at.is_null() {
            return Err("not reserved");
        }
        let commit = |from: usize, len: usize| {
            let there =
                !VirtualAlloc(at.add(from).cast(), len, MEM_COMMIT, PAGE_READWRITE).is_null();
            there && {
                at.add(from + len - 1).write_volatile(1);
                at.add(from).read_volatile() == 0
            }
        };
        let result = if !commit(BLOCK, BLOCK) {
            Err("no block committed")
        } else if VirtualFree(at.add(BLOCK).cast(), BLOCK, MEM_DECOMMIT) == 0 {
            Err("no block taken back")
        } else if !commit(BLOCK, BLOCK) {
            Err("no block given again")
        } else if !commit(2 * BLOCK + SMALL, SMALL) {
            Err("no small page committed")
        } else {
            Ok(())
        };
        VirtualFree(at.cast(), 0, MEM_RELEASE);
        result
    }
}

/// Three answers of the host's: after the first touch of two blocks, after one write to the sixth
/// small page of the first, and after none. Right if the second names that page alone.
fn tells_pages_apart(at: usize, answers: [Option<(usize, Vec<usize>)>; 3]) -> bool {
    let [Some((_, first)), Some((grain, second)), Some((_, third))] = answers else {
        return false;
    };
    !first.is_empty() && grain == SMALL && second == [at + 5 * SMALL] && third.is_empty()
}

/// Does the host put a view of a section in pages of 64 KiB into a part of a placeholder, and take it
/// away again? The title's physical pages are mapped so (`bunt_hle`'s xmem).
fn sections_work() -> bool {
    static WORKS: OnceLock<bool> = OnceLock::new();
    *WORKS.get_or_init(|| {
        let worked = try_section(SEC_64K_PAGES);
        if let Err(what) = &worked {
            let error = std::io::Error::last_os_error();
            tracing::warn!(%error, "title memory: physical pages stay small, a try with 64 KiB failed: {what}");
        }
        worked.is_ok()
    })
}

/// A section made with `bits` on top, and what this layer does with views of one.
fn try_section(bits: u32) -> Result<(), &'static str> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, MEM_PRESERVE_PLACEHOLDER, MEM_RELEASE, MEM_REPLACE_PLACEHOLDER,
        MEM_RESERVE, MEM_RESERVE_PLACEHOLDER, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile3,
        PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, SEC_COMMIT, UnmapViewOfFile2, VirtualAlloc2,
        VirtualFree, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: a section and addresses of this function's own, all given back at its end.
    unsafe {
        let me = GetCurrentProcess();
        let section = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            std::ptr::null(),
            PAGE_READWRITE | SEC_COMMIT | bits,
            0,
            4 * BLOCK as u32,
            std::ptr::null(),
        );
        if section.is_null() {
            return Err("no such section");
        }
        let place = VirtualAlloc2(
            me,
            std::ptr::null(),
            4 * BLOCK,
            MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
            PAGE_NOACCESS,
            std::ptr::null_mut(),
            0,
        )
        .cast::<u8>();
        let result = (|| {
            if place.is_null() {
                return Err("no placeholder");
            }
            // One block, and not the first, of both.
            let at = place.add(BLOCK);
            if VirtualFree(at.cast(), BLOCK, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER) == 0 {
                return Err("the placeholder was not split");
            }
            let view = MapViewOfFile3(
                section,
                me,
                at.cast(),
                2 * BLOCK as u64,
                BLOCK,
                MEM_REPLACE_PLACEHOLDER,
                PAGE_READWRITE,
                std::ptr::null_mut(),
                0,
            );
            if view.Value != at.cast() {
                return Err("no view in the placeholder");
            }
            at.write_volatile(7);
            let mut old = 0;
            // As the guard of a copy does (`crate::watch`).
            let guarded = VirtualProtect(at.cast(), BLOCK, PAGE_READONLY, &mut old) != 0
                && VirtualProtect(at.cast(), BLOCK, PAGE_READWRITE, &mut old) != 0
                && at.read_volatile() == 7;
            let gone = UnmapViewOfFile2(
                me,
                MEMORY_MAPPED_VIEW_ADDRESS { Value: at.cast() },
                MEM_PRESERVE_PLACEHOLDER,
            ) != 0;
            match (guarded, gone) {
                (true, true) => Ok(()),
                (false, _) => Err("the view could not be guarded"),
                (_, false) => Err("the view did not go"),
            }
        })();
        if !place.is_null() {
            for at in [0, BLOCK, 2 * BLOCK] {
                VirtualFree(place.add(at).cast(), 0, MEM_RELEASE);
            }
        }
        CloseHandle(section);
        result
    }
}

/// Once a second of frames: twice a run, the line of what the title asked for; with the variable
/// set, what of it is in memory as well.
pub(crate) fn second() {
    static START: OnceLock<Instant> = OnceLock::new();
    static SAID: AtomicU64 = AtomicU64::new(0);
    const WHEN: [u64; 2] = [60, 300];
    let said = SAID.load(Relaxed);
    let Some(&when) = WHEN.get(said as usize) else {
        return;
    };
    if START.get_or_init(Instant::now).elapsed() < Duration::from_secs(when)
        || SAID
            .compare_exchange(said, said + 1, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let counts = std::array::from_fn(|k| std::array::from_fn(|i| COUNTS[k][i].load(Relaxed)));
    tracing::info!(
        "title memory by the pages asked for, {when} s in: {}",
        words(&counts)
    );
    if wish().count {
        // The system walks page tables for each question: not on a thread a frame waits for.
        let _ = std::thread::Builder::new()
            .name("BUNT title pages".into())
            .spawn(move || {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                // SAFETY: this thread's own priority.
                unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
                let ranges = RANGES.lock().unwrap_or_else(|e| e.into_inner()).clone();
                tracing::info!(
                    "title memory in use, {when} s in (a sample): {}",
                    sample(&ranges)
                );
            });
    }
}

/// The counts of every kind that was asked for at all.
fn words(counts: &[[u64; 4]; KINDS]) -> String {
    let parts: Vec<String> = counts
        .iter()
        .zip(NAMES)
        .filter(|(c, _)| c[0] > 0)
        .map(|(&[calls, bytes, larger, refused], name)| {
            let mut text = format!("{name}: {calls} calls, {} MiB", bytes >> 20);
            if larger > 0 {
                text += &format!(", {} of it given in pages of 64 KiB", larger >> 20);
            }
            if refused > 0 {
                text += &format!(", {refused} calls refused with them");
            }
            text
        })
        .collect();
    if parts.is_empty() {
        "nothing yet".to_owned()
    } else {
        parts.join("; ")
    }
}

/// Of the blocks of 64 KiB looked at: small pages in memory, blocks with any, blocks with all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Held {
    pages: u64,
    touched: u64,
    whole: u64,
}

impl Held {
    /// `there`: whether each small page is in memory, block after block.
    fn count(&mut self, there: &[bool]) {
        for block in there.chunks(IN_BLOCK) {
            let n = block.iter().filter(|&&t| t).count() as u64;
            self.pages += n;
            self.touched += u64::from(n > 0);
            self.whole += u64::from(n as usize == IN_BLOCK);
        }
    }

    /// What pages of 64 KiB would bring into memory on top, in bytes.
    fn more(self) -> u64 {
        self.touched * BLOCK as u64 - self.pages * SMALL as u64
    }
}

/// What of `ranges` is in memory, from at most 256 stretches of 2 MiB of each kind.
fn sample(ranges: &[(usize, usize, Asked)]) -> String {
    const STRETCH: usize = 2 << 20;
    const MOST: usize = 256;
    let mut parts = Vec::new();
    for kind in [
        Asked::Large,
        Asked::LargeLater,
        Asked::Middle,
        Asked::Places,
        Asked::Small,
        Asked::Arena,
    ] {
        let mine: Vec<(usize, usize)> = ranges
            .iter()
            .filter(|r| r.2 == kind)
            .map(|&(at, len, _)| (at.next_multiple_of(BLOCK), at + len))
            .collect();
        let all: usize = mine
            .iter()
            .map(|(a, e)| e.saturating_sub(*a).div_ceil(STRETCH))
            .sum();
        if all == 0 {
            continue;
        }
        let step = all.div_ceil(MOST);
        let mut held = Held::default();
        let stretches = mine
            .iter()
            .flat_map(|&(a, e)| (a..e).step_by(STRETCH).map(move |s| (s, e)));
        for (i, (from, end)) in stretches.step_by(step).enumerate() {
            held.count(&in_memory(from, (end - from).min(STRETCH) / SMALL));
            if i % 16 == 15 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let mib = |bytes: u64| bytes * step as u64 >> 20;
        parts.push(format!(
            "{}: {} MiB in memory, {} % of the 64 KiB blocks in use are there whole, {} MiB more if all were",
            NAMES[kind as usize],
            mib(held.pages * SMALL as u64),
            held.whole * 100 / held.touched.max(1),
            mib(held.more())
        ));
    }
    parts.join("; ")
}

/// Whether each of the `n` small pages from `at` is in memory.
fn in_memory(at: usize, n: usize) -> Vec<bool> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut list: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = (0..n)
        .map(|i| PSAPI_WORKING_SET_EX_INFORMATION {
            VirtualAddress: (at + i * SMALL) as *mut c_void,
            ..Default::default()
        })
        .collect();
    // SAFETY: as many entries as the size says. Addresses without memory are answered as not there.
    let answered = n > 0
        && unsafe {
            K32QueryWorkingSetEx(
                GetCurrentProcess(),
                list.as_mut_ptr().cast(),
                std::mem::size_of_val(list.as_slice()) as u32,
            )
        } != 0;
    list.iter()
        // SAFETY: both forms of the answer are plain bits.
        .map(|e| answered && unsafe { e.VirtualAttributes.Flags } & 1 != 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_s_requests_are_told_apart_by_their_bits() {
        for (kind, flags, on_demand, asked) in [
            (0x2000_3000, 0x183, false, Asked::Large),
            (0x2000_3000, 0x283, true, Asked::LargeLater),
            (0x2000_2000, 0x3, false, Asked::LargeLater),
            (0x2040_3000, 0x3, false, Asked::Middle),
            (0x2040_2000, 0x23, false, Asked::Places),
            (0x2000, 0x21, false, Asked::Arena),
            (0x2000, 0x23, false, Asked::Small),
            (0x3000, 0x21, false, Asked::Small),
        ] {
            assert_eq!(
                Asked::of(kind, flags, on_demand),
                asked,
                "{kind:#x} {flags:#x}"
            );
        }
    }

    #[test]
    fn nothing_is_wished_for_unless_named() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("heap")] {
            assert_eq!(Wish::parse(off), Wish::default(), "{off:?}");
        }
        let all = Wish {
            count: true,
            heaps: true,
            arena: true,
            sections: true,
        };
        assert_eq!(Wish::parse(Some("1")), all);
        assert_eq!(Wish::parse(Some("heaps, arena,sections")), all);
        assert_eq!(
            Wish::parse(Some("count")),
            Wish {
                count: true,
                ..Wish::default()
            }
        );
        let heaps = Wish::parse(Some(" Heaps "));
        assert!(heaps.has(Asked::Large) && heaps.has(Asked::Middle) && heaps.count);
        assert!(!heaps.has(Asked::Arena) && !heaps.has(Asked::Physical));
        for never in [Asked::LargeLater, Asked::Places, Asked::Small] {
            assert!(!all.has(never), "{never:?}");
        }
    }

    #[test]
    fn memory_is_made_as_ever_where_the_host_refuses() {
        let asked = std::cell::RefCell::new(Vec::new());
        let host = |takes: bool| {
            let asked = &asked;
            move |bits: u32| {
                asked.borrow_mut().push(bits);
                if bits != 0 && !takes {
                    std::ptr::null_mut()
                } else {
                    0x10_0000 as *mut c_void
                }
            }
        };
        let before: [u64; 4] =
            std::array::from_fn(|i| COUNTS[Asked::Middle as usize][i].load(Relaxed));
        assert!(!try_larger(Asked::Middle, 3 << 20, Some(MEM_64K_PAGES), host(false)).is_null());
        assert_eq!(asked.take(), [MEM_64K_PAGES, 0]);
        assert!(!try_larger(Asked::Middle, 5 << 20, Some(MEM_64K_PAGES), host(true)).is_null());
        assert_eq!(asked.take(), [MEM_64K_PAGES]);
        assert!(!try_larger(Asked::Middle, 7 << 20, None, host(true)).is_null());
        assert_eq!(asked.take(), [0]);
        let after: [u64; 4] =
            std::array::from_fn(|i| COUNTS[Asked::Middle as usize][i].load(Relaxed));
        assert_eq!(
            std::array::from_fn(|i| after[i] - before[i]),
            [3, 15 << 20, 5 << 20, 1]
        );
    }

    #[test]
    fn a_host_that_tells_whole_blocks_is_not_trusted_with_copies() {
        let at = 0x7_0000;
        let touched = Some((SMALL, vec![at, at + BLOCK]));
        let sixth = Some((SMALL, vec![at + 5 * SMALL]));
        let none = Some((SMALL, vec![]));
        assert!(tells_pages_apart(
            at,
            [touched.clone(), sixth.clone(), none.clone()]
        ));
        for wrong in [
            [touched.clone(), Some((BLOCK, vec![at])), none.clone()],
            [
                touched.clone(),
                Some((SMALL, (0..IN_BLOCK).map(|i| at + i * SMALL).collect())),
                none.clone(),
            ],
            [touched.clone(), sixth.clone(), sixth.clone()],
            [touched.clone(), none.clone(), none.clone()],
            [touched, None, none.clone()],
            [none.clone(), sixth, none],
        ] {
            assert!(!tells_pages_apart(at, wrong.clone()), "{wrong:?}");
        }
    }

    #[test]
    fn a_block_used_in_part_costs_the_rest_of_it() {
        let mut held = Held::default();
        let mut there = vec![false; 4 * IN_BLOCK];
        there[..IN_BLOCK].fill(true);
        there[IN_BLOCK] = true;
        there[3 * IN_BLOCK + 2..3 * IN_BLOCK + 4].fill(true);
        held.count(&there);
        assert_eq!(
            held,
            Held {
                pages: 19,
                touched: 3,
                whole: 1
            }
        );
        assert_eq!(held.more(), (15 + 14) * 4096);
    }

    #[test]
    fn the_counts_name_only_what_was_asked_for() {
        let mut counts = [[0; 4]; KINDS];
        assert_eq!(words(&counts), "nothing yet");
        counts[Asked::Large as usize] = [3, 1800 << 20, 1768 << 20, 1];
        counts[Asked::Places as usize] = [2, 4 << 30, 0, 0];
        assert_eq!(
            words(&counts),
            "2 MiB pages: 3 calls, 1800 MiB, 1768 of it given in pages of 64 KiB, 1 calls refused with them; \
             places for physical pages: 2 calls, 4096 MiB"
        );
    }

    #[test]
    fn the_sample_sees_what_was_written_and_no_more() {
        use windows_sys::Win32::System::Memory::{
            MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree,
        };
        let len = 4 << 20;
        // SAFETY: memory of this test, given back at its end.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), len, MEM_RESERVE, PAGE_READWRITE).cast::<u8>();
            assert!(!at.is_null());
            // A whole block, and one page of another.
            for (from, n) in [(0, BLOCK), (3 * BLOCK, SMALL)] {
                assert!(
                    !VirtualAlloc(at.add(from).cast(), n, MEM_COMMIT, PAGE_READWRITE).is_null()
                );
                (0..n)
                    .step_by(SMALL)
                    .for_each(|p| at.add(from + p).write_volatile(1));
            }
            let mut held = Held::default();
            held.count(&in_memory(at as usize, len / SMALL));
            assert_eq!(
                held,
                Held {
                    pages: 17,
                    touched: 2,
                    whole: 1
                }
            );
            let said = sample(&[
                (at as usize, len, Asked::Large),
                (0x1000_0000_0000, 0, Asked::Small),
            ]);
            assert_eq!(
                said,
                "2 MiB pages: 0 MiB in memory, 50 % of the 64 KiB blocks in use are there whole, 0 MiB more if all were"
            );
            VirtualFree(at.cast(), 0, MEM_RELEASE);
        }
    }

    /// The tries themselves are right: with small pages, which every system has, both succeed.
    #[test]
    fn the_tries_pass_with_ordinary_pages() {
        assert!(try_watched(0).unwrap());
        assert_eq!(try_section(0), Ok(()));
        assert_eq!(try_later(0), Ok(()));
    }

    /// What this system does with pages of 64 KiB, whatever it is, is found out without harm.
    #[test]
    fn the_tries_end_on_any_system() {
        let (watched, sections, later) = (watched_works(), sections_work(), later_works());
        println!(
            "64 KiB pages: writes told {watched}, sections {sections}, committed later {later}"
        );
    }
}
