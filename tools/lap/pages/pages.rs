// SPDX-License-Identifier: GPL-3.0-or-later
//! What memory costs on this PC right now, by the kind of pages it comes in. No game, no
//! administrator, no setting changed, nothing written to a disk. About a minute and a half.
//!
//!     rustc --edition 2024 -O tools/lap/pages/pages.rs -o pages.exe
//!     .\pages.exe > pages-before-restart.txt      then again after a restart
//!
//! Run it from the same shell, in the same way, as a lap: it also prints what it was given at its
//! own start. Close the game first, it wants 6 GiB of free memory (`pages.exe 1` takes 1 GiB).
//!
//! `--image FILE`, as often as wanted, looks at a program file as well: the title's own code is a
//! DLL that the engine writes beside its cache (`jaxe-image-....dll`). Windows keeps the pages of
//! such a file in memory from one start to the next, the same ones each time, so what they cost
//! here is what they cost in the game. The file is only mapped, nothing of it runs.
//!
//! How to read it. A processor of AMD's joins neighbouring 4 KiB pages in its address cache (TLB)
//! if they are neighbours in physical memory too. No program may look at physical addresses, so
//! this one measures it: `addresses only` reads one line of each of N pages in random order. All
//! those lines fit the caches of the core, so what rises with N is the cost of finding the address.
//! If plain memory costs as much as memory in 64 KiB pages, its pages are neighbours; if it costs
//! more, they are scattered. Plain memory is measured before anything asks for larger pages, and
//! once more at the end, as such a request can make Windows put its memory in order.
#![allow(non_snake_case, non_camel_case_types)]
#![cfg(all(windows, target_arch = "x86_64"))]

use std::arch::x86_64::{__cpuid, _mm_pause};
use std::ffi::c_void;
use std::hint::black_box;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut, read_volatile, write_volatile};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};

type HANDLE = *mut c_void;
type BOOL = i32;

const MIB: usize = 1 << 20;
const GIB: usize = 1 << 30;
const PAGE: usize = 4096;

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_RELEASE: u32 = 0x8000;
const MEM_WRITE_WATCH: u32 = 0x20_0000;
const MEM_LARGE_PAGES: u32 = 0x2000_0000;
/// `winnt.h`: a hint, no privilege, pages that Windows may still move and write out.
const MEM_64K_PAGES: u32 = 0x2040_0000;
const SEC_COMMIT: u32 = 0x800_0000;
const SEC_64K_PAGES: u32 = 0x8_0000;
const PAGE_READONLY: u32 = 2;
const PAGE_READWRITE: u32 = 4;
const FILE_MAP_WRITE: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct WorkingSetEx {
    address: *mut c_void,
    flags: usize,
}

#[repr(C)]
struct MemoryStatus {
    length: u32,
    load: u32,
    total: u64,
    available: u64,
    commit_limit: u64,
    commit_free: u64,
    virt: u64,
    virt_free: u64,
    extended: u64,
}

#[repr(C)]
struct TokenPrivileges {
    count: u32,
    luid: [u32; 2],
    attributes: u32,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> BOOL;
    fn VirtualProtect(at: *mut c_void, size: usize, new: u32, old: *mut u32) -> BOOL;
    fn GetWriteWatch(
        flags: u32,
        at: *mut c_void,
        size: usize,
        pages: *mut *mut c_void,
        count: *mut usize,
        granularity: *mut u32,
    ) -> u32;
    fn GetLargePageMinimum() -> usize;
    fn CreateFileMappingW(
        file: HANDLE,
        security: *const c_void,
        protect: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> HANDLE;
    fn MapViewOfFile(map: HANDLE, access: u32, high: u32, low: u32, size: usize) -> *mut c_void;
    fn UnmapViewOfFile(at: *const c_void) -> BOOL;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn GetCurrentProcess() -> HANDLE;
    fn GetCurrentThread() -> HANDLE;
    fn GetPriorityClass(p: HANDLE) -> u32;
    fn SetThreadPriority(t: HANDLE, priority: i32) -> BOOL;
    fn SetThreadAffinityMask(t: HANDLE, mask: usize) -> usize;
    fn GetProcessAffinityMask(p: HANDLE, process: *mut usize, system: *mut usize) -> BOOL;
    fn IsProcessInJob(p: HANDLE, job: HANDLE, result: *mut BOOL) -> BOOL;
    fn QueryInformationJobObject(
        job: HANDLE,
        class: i32,
        out: *mut c_void,
        size: u32,
        got: *mut u32,
    ) -> BOOL;
    fn GetProcessMitigationPolicy(p: HANDLE, policy: i32, out: *mut c_void, size: usize) -> BOOL;
    fn GetProcessInformation(p: HANDLE, class: i32, out: *mut c_void, size: u32) -> BOOL;
    fn GlobalMemoryStatusEx(out: *mut MemoryStatus) -> BOOL;
    fn QueryPerformanceCounter(out: *mut i64) -> BOOL;
    fn QueryPerformanceFrequency(out: *mut i64) -> BOOL;
    fn GetTickCount64() -> u64;
    fn GetLastError() -> u32;
    fn GetModuleHandleA(name: *const u8) -> HANDLE;
    fn GetProcAddress(module: HANDLE, name: *const u8) -> *const c_void;
    fn CreateEventW(security: *const c_void, manual: BOOL, state: BOOL, name: *const u16)
    -> HANDLE;
    fn SetEvent(h: HANDLE) -> BOOL;
    fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32;
    fn LoadLibraryExW(name: *const u16, file: HANDLE, flags: u32) -> HANDLE;
    fn FreeLibrary(module: HANDLE) -> BOOL;
    fn K32QueryWorkingSetEx(p: HANDLE, out: *mut WorkingSetEx, size: u32) -> BOOL;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcessToken(p: HANDLE, access: u32, token: *mut HANDLE) -> BOOL;
    fn LookupPrivilegeValueA(system: *const u8, name: *const u8, luid: *mut [u32; 2]) -> BOOL;
    fn AdjustTokenPrivileges(
        token: HANDLE,
        none: BOOL,
        new: *const TokenPrivileges,
        size: u32,
        old: *mut c_void,
        got: *mut u32,
    ) -> BOOL;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn RtlGetVersion(out: *mut u32) -> i32;
    fn NtQuerySystemInformation(class: u32, out: *mut c_void, size: u32, got: *mut u32) -> i32;
    fn NtQueryTimerResolution(longest: *mut u32, shortest: *mut u32, now: *mut u32) -> i32;
    fn NtQueryVirtualMemory(
        p: HANDLE,
        at: *const c_void,
        class: i32,
        out: *mut c_void,
        size: usize,
        got: *mut usize,
    ) -> i32;
}

/// Seconds of Windows' own clock.
fn now() -> f64 {
    static mut HZ: i64 = 0;
    let mut t = 0;
    // SAFETY: plain reads of the clock; the rate is set once, before any thread starts.
    unsafe {
        if HZ == 0 {
            QueryPerformanceFrequency(&raw mut HZ);
        }
        QueryPerformanceCounter(&mut t);
        t as f64 / HZ as f64
    }
}

/// The middle of some goes, each of them in seconds.
fn middle(goes: usize, mut go: impl FnMut() -> f64) -> f64 {
    let mut all: Vec<f64> = (0..goes).map(|_| go()).collect();
    all.sort_by(f64::total_cmp);
    all[goes / 2]
}

// ---- memory of each kind ----

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Plain,
    PlainManyThreads,
    Watched,
    Section,
    Pages64,
    Pages64Watched,
    Pages64Later,
    Section64,
    Large,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Plain => "plain",
            Kind::PlainManyThreads => "plain, first touched by 8 threads at once",
            Kind::Watched => "plain, writes watched (as the game's here)",
            Kind::Section => "section, 4 KiB",
            Kind::Pages64 => "64 KiB pages asked for",
            Kind::Pages64Watched => "64 KiB pages asked for, writes watched",
            Kind::Pages64Later => {
                "64 KiB pages asked for, writes watched, committed by 64 KiB later"
            }
            Kind::Section64 => "section, 64 KiB pages asked for",
            Kind::Large => "2 MiB pages",
        }
    }
}

struct Memory {
    at: *mut u8,
    size: usize,
    section: HANDLE,
    touch_ns: f64,
}

type VirtualAlloc2Fn = unsafe extern "system" fn(
    HANDLE,
    *mut c_void,
    usize,
    u32,
    u32,
    *mut c_void,
    u32,
) -> *mut c_void;

fn virtual_alloc2() -> Option<VirtualAlloc2Fn> {
    // SAFETY: the documented signature of a function of kernelbase.dll, which every program has.
    unsafe {
        let f = GetProcAddress(
            GetModuleHandleA(c"kernelbase.dll".as_ptr().cast()),
            c"VirtualAlloc2".as_ptr().cast(),
        );
        (!f.is_null()).then(|| std::mem::transmute::<*const c_void, VirtualAlloc2Fn>(f))
    }
}

impl Memory {
    fn new(kind: Kind, size: usize) -> Result<Self, String> {
        let both = MEM_RESERVE | MEM_COMMIT;
        let mut section = null_mut();
        // SAFETY: fresh memory of this process, checked below.
        let at = unsafe {
            match kind {
                Kind::Plain | Kind::PlainManyThreads => {
                    VirtualAlloc(null_mut(), size, both, PAGE_READWRITE)
                }
                Kind::Watched => {
                    VirtualAlloc(null_mut(), size, both | MEM_WRITE_WATCH, PAGE_READWRITE)
                }
                Kind::Large => {
                    VirtualAlloc(null_mut(), size, both | MEM_LARGE_PAGES, PAGE_READWRITE)
                }
                Kind::Pages64 | Kind::Pages64Watched | Kind::Pages64Later => {
                    let Some(f) = virtual_alloc2() else {
                        return Err("no VirtualAlloc2 here".into());
                    };
                    let watch = if kind == Kind::Pages64 {
                        0
                    } else {
                        MEM_WRITE_WATCH
                    };
                    let how = if kind == Kind::Pages64Later {
                        MEM_RESERVE
                    } else {
                        both
                    };
                    let at = f(
                        GetCurrentProcess(),
                        null_mut(),
                        size,
                        how | MEM_64K_PAGES | watch,
                        PAGE_READWRITE,
                        null_mut(),
                        0,
                    );
                    if kind == Kind::Pages64Later && !at.is_null() {
                        for block in (0..size).step_by(65536) {
                            if VirtualAlloc(at.add(block), 65536, MEM_COMMIT, PAGE_READWRITE)
                                .is_null()
                            {
                                return Err(format!(
                                    "reserved, but a commit failed, error {}",
                                    GetLastError()
                                ));
                            }
                        }
                    }
                    at
                }
                Kind::Section | Kind::Section64 => {
                    let more = if kind == Kind::Section64 {
                        SEC_64K_PAGES
                    } else {
                        0
                    };
                    section = CreateFileMappingW(
                        usize::MAX as HANDLE,
                        null(),
                        PAGE_READWRITE | SEC_COMMIT | more,
                        (size >> 32) as u32,
                        size as u32,
                        null(),
                    );
                    if section.is_null() {
                        null_mut()
                    } else {
                        MapViewOfFile(section, FILE_MAP_WRITE, 0, 0, size)
                    }
                }
            }
        };
        if at.is_null() {
            // SAFETY: reads this thread's last error.
            let e = unsafe { GetLastError() };
            if !section.is_null() {
                // SAFETY: made above.
                unsafe { CloseHandle(section) };
            }
            return Err(format!("Windows says no, error {e}"));
        }
        let mut m = Memory {
            at: at.cast(),
            size,
            section,
            touch_ns: 0.0,
        };
        let t = now();
        if kind == Kind::PlainManyThreads {
            let (next, at, pages) = (AtomicUsize::new(0), m.at as usize, size / PAGE);
            std::thread::scope(|s| {
                for _ in 0..8 {
                    s.spawn(|| {
                        loop {
                            let i = next.fetch_add(1, SeqCst);
                            if i >= pages {
                                return;
                            }
                            // SAFETY: inside the memory made above, each page by one thread.
                            unsafe { write_volatile((at + i * PAGE) as *mut u64, 0) };
                        }
                    });
                }
            });
        } else {
            for page in 0..size / PAGE {
                // SAFETY: inside the memory made above.
                unsafe { write_volatile(m.at.add(page * PAGE).cast::<u64>(), 0) };
            }
        }
        m.touch_ns = (now() - t) * 1e9 / (size / PAGE) as f64;
        Ok(m)
    }

    /// What Windows says about the pages: valid and large ones, and whether the range was made for 64 KiB pages.
    fn said(&self) -> String {
        let n = 4096.min(self.size / PAGE);
        let step = self.size / n;
        let mut pages: Vec<WorkingSetEx> =
            // SAFETY: inside this memory.
            (0..n).map(|i| WorkingSetEx { address: unsafe { self.at.add(i * step) }.cast(), flags: 0 }).collect();
        // SAFETY: as many entries as the size says; the region's answer is six words at most.
        unsafe {
            let asked = K32QueryWorkingSetEx(
                GetCurrentProcess(),
                pages.as_mut_ptr(),
                (n * size_of::<WorkingSetEx>()) as u32,
            );
            let mut region = [0u64; 8];
            let status = NtQueryVirtualMemory(
                GetCurrentProcess(),
                self.at.cast(),
                3,
                region.as_mut_ptr().cast(),
                48,
                null_mut(),
            );
            let count = |bit: u32| pages.iter().filter(|p| p.flags >> bit & 1 != 0).count();
            format!(
                "first touch {:.0} ns a page; of {n} pages looked at {} there, {} large (working set {}); region {}",
                self.touch_ns,
                count(0),
                count(22),
                if asked != 0 {
                    "answered"
                } else {
                    "did not answer"
                },
                if status >= 0 {
                    let bits = (region[1] >> 32) as u32;
                    format!(
                        "{bits:#x}{}",
                        if bits >> 7 & 1 != 0 {
                            " = made for 64 KiB pages"
                        } else {
                            ""
                        }
                    )
                } else {
                    format!("not told ({status:#x})")
                }
            )
        }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: made in `new`, freed once.
        unsafe {
            if self.section.is_null() {
                VirtualFree(self.at.cast(), 0, MEM_RELEASE);
            } else {
                UnmapViewOfFile(self.at.cast());
                CloseHandle(self.section);
            }
        }
    }
}

// ---- reads ----

const A: u64 = 6364136223846793005;
const C: u64 = 1442695040888963407;

/// One line of each of `pages` pages, in random order, each read after the one before: ns a read.
#[inline(never)]
unsafe fn pages_only(at: *const u8, pages: u64, reads: u64) -> f64 {
    let mut x = black_box(0x9E37_79B9_7F4A_7C15u64);
    let t = now();
    for _ in 0..reads {
        let page = (x >> 32) * pages >> 32;
        let line = page.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58;
        // SAFETY: the caller's memory has that many pages.
        let v = unsafe {
            read_volatile(
                at.add((page as usize) << 12 | (line as usize) << 6)
                    .cast::<u64>(),
            )
        };
        x = x.wrapping_mul(A).wrapping_add(C).wrapping_add(v);
    }
    black_box(x);
    (now() - t) * 1e9 / reads as f64
}

/// Any line of the memory, each read after the one before: ns a read.
#[inline(never)]
unsafe fn random_chain(at: *const u8, size: usize, reads: u64) -> f64 {
    let lines = (size / 64) as u64;
    let mut x = black_box(0x1234_5678_9ABC_DEF1u64);
    let t = now();
    for _ in 0..reads {
        let line = (x >> 32) * lines >> 32;
        // SAFETY: inside the caller's memory.
        let v = unsafe { read_volatile(at.add((line as usize) << 6).cast::<u64>()) };
        x = x.wrapping_mul(A).wrapping_add(C).wrapping_add(v);
    }
    black_box(x);
    (now() - t) * 1e9 / reads as f64
}

/// Any line of the memory, as many at a time as the core can: ns a read.
#[inline(never)]
unsafe fn random_free(at: *const u8, size: usize, reads: u64) -> f64 {
    let lines = (size / 64) as u64;
    let (mut x, mut sum) = (black_box(0x0FED_CBA9_8765_4321u64), 0u64);
    let t = now();
    for _ in 0..reads {
        let line = (x >> 32) * lines >> 32;
        // SAFETY: inside the caller's memory.
        sum =
            sum.wrapping_add(unsafe { read_volatile(at.add((line as usize) << 6).cast::<u64>()) });
        x = x.wrapping_mul(A).wrapping_add(C);
    }
    black_box((x, sum));
    (now() - t) * 1e9 / reads as f64
}

/// One read in every page and a line, in order: ns a read.
#[inline(never)]
unsafe fn stride(at: *const u8, size: usize, reads: u64) -> f64 {
    let (mut off, mut sum) = (0usize, 0u64);
    let t = now();
    for _ in 0..reads {
        // SAFETY: inside the caller's memory.
        sum = sum.wrapping_add(unsafe { read_volatile(at.add(off).cast::<u64>()) });
        off += PAGE + 64;
        if off >= size {
            off &= 0xFC0;
        }
    }
    black_box(sum);
    (now() - t) * 1e9 / reads as f64
}

const COUNTS: [u64; 8] = [64, 1024, 2048, 4096, 6144, 8192, 12288, 16384];

fn measure(kind: Kind, sizes: &[usize]) -> Option<f64> {
    let most = *sizes.last().unwrap();
    let m = match Memory::new(kind, most) {
        Ok(m) => m,
        Err(why) if kind == Kind::Large && most > GIB => {
            println!("\n== {} ==\n   {} MiB: {why}", kind.name(), most / MIB);
            return measure(kind, &[256 * MIB, GIB]);
        }
        Err(why) => {
            println!("\n== {} ==\n   {why}", kind.name());
            return None;
        }
    };
    println!("\n== {} ==\n   {}", kind.name(), m.said());
    // Eight places of 64 MiB over the whole, so that one good or bad spot does not decide.
    let places: Vec<*const u8> = (0..8.min(most / (64 * MIB)))
        .map(|i| unsafe { m.at.add(most / 8 * i) as *const u8 })
        .collect();
    print!("   addresses only, ns a read, by pages:");
    let mut at8192 = 0.0;
    for n in COUNTS {
        // SAFETY: each place has 16,384 pages.
        let each: Vec<f64> = places
            .iter()
            .map(|&p| unsafe {
                pages_only(p, n, 50_000);
                middle(3, || pages_only(p, n, 200_000))
            })
            .collect();
        let mean = each.iter().sum::<f64>() / each.len() as f64;
        if n == 8192 {
            at8192 = mean;
        }
        print!("  {n}: {mean:.2}");
    }
    println!();
    for &size in sizes {
        // SAFETY: no longer than the memory.
        let (chain, free, steps) = unsafe {
            random_chain(m.at, size, 300_000);
            (
                middle(3, || random_chain(m.at, size, 800_000)),
                middle(3, || random_free(m.at, size, 4_000_000)),
                middle(3, || stride(m.at, size, 4_000_000)),
            )
        };
        println!(
            "   {:>5} MiB: random, one after another {chain:6.1} ns   random, many at once {free:5.2} ns   \
             every 4,160 bytes {steps:5.2} ns",
            size / MIB
        );
    }
    Some(at8192)
}

/// The free memory of this PC by gigabyte, in the order Windows hands it out: what 8,192 pages cost.
fn map(gib: usize) {
    let Ok(m) = Memory::new(Kind::Plain, gib * GIB) else {
        return println!("   not enough memory for the map");
    };
    print!(
        "   ns a read at 8,192 pages, by gigabyte in the order it was handed out ({:.0} ns a first touch):",
        m.touch_ns
    );
    for g in 0..gib {
        let mean = (0..4)
            // SAFETY: inside the memory.
            .map(|q| unsafe {
                let p = m.at.add(g * GIB + q * 256 * MIB);
                pages_only(p, 8192, 50_000);
                middle(3, || pages_only(p, 8192, 200_000))
            })
            .sum::<f64>()
            / 4.0;
        print!(" {mean:.2}");
    }
    println!();
}

/// Writes watched in 64 KiB pages: is a page still told apart from its neighbours?
fn watch_grain() {
    let Ok(m) = Memory::new(Kind::Pages64Watched, 2 * MIB) else {
        return println!("   64 KiB pages with watched writes: not to be had");
    };
    let (mut list, mut grain) = ([null_mut::<c_void>(); 600], 0u32);
    // SAFETY: the memory was made with its writes watched, and the list is as long as `n` says.
    unsafe {
        let mut n = list.len();
        GetWriteWatch(
            1,
            m.at.cast(),
            m.size,
            list.as_mut_ptr(),
            &mut n,
            &mut grain,
        );
        write_volatile(m.at.add(5 * PAGE + 12), 1);
        let mut n = list.len();
        let r = GetWriteWatch(
            1,
            m.at.cast(),
            m.size,
            list.as_mut_ptr(),
            &mut n,
            &mut grain,
        );
        println!(
            "   64 KiB pages with watched writes: one byte written, {n} page(s) told of {grain} bytes each (answer {r})"
        );
    }
}

/// The pages of a program file as Windows maps them for a process that runs it.
fn image(path: &std::ffi::OsStr) {
    use std::os::windows::ffi::OsStrExt;
    let name = std::path::Path::new(path)
        .file_name()
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned();
    println!("\n== program file {name} ==");
    let wide: Vec<u16> = path.encode_wide().chain(Some(0)).collect();
    // SAFETY: a path that ends in a 0. As an image to read resources from (0x20): mapped as for a
    // start, no code of it runs and nothing it needs is loaded.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), null_mut(), 0x20) };
    if module.is_null() {
        // SAFETY: reads this thread's last error.
        return println!("   Windows says no, error {}", unsafe { GetLastError() });
    }
    // The low bits say how it was mapped.
    let base = (module as usize & !0xFFFF) as *const u8;
    // SAFETY: the headers of a mapped image, then pages inside its size.
    unsafe {
        let pe = base.add(read_volatile(base.add(0x3C).cast::<u32>()) as usize);
        let size = read_volatile(pe.add(0x50).cast::<u32>()) as usize;
        let t = now();
        for at in (0..size).step_by(PAGE) {
            black_box(read_volatile(base.add(at)));
        }
        let first = (now() - t) * 1e9 / (size / PAGE) as f64;
        println!(
            "   {} MiB mapped at {:#x}, first touch {first:.0} ns a page (some 50,000 and more: read from the disk; \
             under 1,000: kept in memory since an earlier start)",
            size / MIB,
            base as usize
        );
        for n in [64u64, 2048, 4096, 8192, 16384] {
            if n as usize * PAGE > size {
                break;
            }
            print!("   addresses only, ns a read, {n} pages, at every 32 MiB:");
            for at in (0..=size - n as usize * PAGE).step_by(32 * MIB) {
                let p = base.add(at);
                pages_only(p, n, 50_000);
                print!(" {:.2}", middle(3, || pages_only(p, n, 200_000)));
            }
            println!();
        }
        FreeLibrary(module);
    }
}

type MapViewOfFile3Fn = unsafe extern "system" fn(
    HANDLE,
    HANDLE,
    *mut c_void,
    u64,
    usize,
    u32,
    u32,
    *mut c_void,
    u32,
) -> *mut c_void;

/// Which of the engine's own calls Windows takes together with 64 KiB pages: yes, or Windows' error.
fn taken() {
    const RESERVE_PLACEHOLDER: u32 = 0x4_0000;
    const REPLACE_PLACEHOLDER: u32 = 0x4000;
    const PRESERVE_PLACEHOLDER: u32 = 2;
    const DECOMMIT: u32 = 0x4000;
    const SEC_RESERVE: u32 = 0x400_0000;
    const NOACCESS: u32 = 1;
    let Some(alloc2) = virtual_alloc2() else {
        return;
    };
    let size = 2 * MIB;
    let say = |what: &str, ok: bool| {
        // SAFETY: reads this thread's last error.
        println!(
            "   {what}: {}",
            if ok {
                "yes".into()
            } else {
                format!("no, error {}", unsafe { GetLastError() })
            }
        );
    };
    // SAFETY: memory of this process, made here and freed here; the structures have the documented shapes.
    unsafe {
        let map3: Option<MapViewOfFile3Fn> = {
            let f = GetProcAddress(
                GetModuleHandleA(c"kernelbase.dll".as_ptr().cast()),
                c"MapViewOfFile3".as_ptr().cast(),
            );
            (!f.is_null()).then(|| std::mem::transmute::<*const c_void, MapViewOfFile3Fn>(f))
        };
        let me = GetCurrentProcess();
        // MEM_ADDRESS_REQUIREMENTS and the MEM_EXTENDED_PARAMETER that names it.
        let mut place = [4 * GIB, (1 << 40) - 1, 0];
        let mut extra = [1usize, place.as_mut_ptr() as usize];
        let watched = alloc2(
            me,
            null_mut(),
            size,
            MEM_RESERVE | MEM_COMMIT | MEM_64K_PAGES | MEM_WRITE_WATCH,
            PAGE_READWRITE,
            extra.as_mut_ptr().cast(),
            1,
        );
        say(
            "made at once, writes watched, between 4 GiB and 1 TiB",
            !watched.is_null(),
        );
        let reserved = alloc2(
            me,
            null_mut(),
            size,
            MEM_RESERVE | MEM_64K_PAGES | MEM_WRITE_WATCH,
            PAGE_READWRITE,
            extra.as_mut_ptr().cast(),
            1,
        );
        say("reserved only, writes watched", !reserved.is_null());
        if !reserved.is_null() {
            let at = reserved.cast::<u8>();
            say(
                "  then 64 KiB of it committed",
                !VirtualAlloc(at.cast(), 65536, MEM_COMMIT, PAGE_READWRITE).is_null(),
            );
            say(
                "  the same, 64 KiB pages named",
                !VirtualAlloc(
                    at.add(65536).cast(),
                    65536,
                    MEM_COMMIT | MEM_64K_PAGES,
                    PAGE_READWRITE,
                )
                .is_null(),
            );
            say(
                "  then 4 KiB of it committed",
                !VirtualAlloc(at.add(2 * 65536).cast(), PAGE, MEM_COMMIT, PAGE_READWRITE).is_null(),
            );
            say(
                "  4 KiB of a committed 64 given back",
                VirtualFree(at.add(PAGE).cast(), PAGE, DECOMMIT) != 0,
            );
            say("  4 KiB of a committed 64 protected", {
                let mut old = 0;
                VirtualProtect(at.add(65536 + PAGE).cast(), PAGE, PAGE_READONLY, &mut old) != 0
            });
        }
        let hole = alloc2(
            me,
            null_mut(),
            size,
            MEM_RESERVE | RESERVE_PLACEHOLDER,
            NOACCESS,
            extra.as_mut_ptr().cast(),
            1,
        );
        say("a placeholder, small pages (as now)", !hole.is_null());
        for (name, kind) in [("committed", SEC_COMMIT), ("reserved", SEC_RESERVE)] {
            let section = CreateFileMappingW(
                usize::MAX as HANDLE,
                null(),
                PAGE_READWRITE | kind | SEC_64K_PAGES,
                0,
                size as u32,
                null(),
            );
            say(
                &format!("a section of 64 KiB pages, {name}"),
                !section.is_null(),
            );
            if let (false, false, Some(map3)) = (section.is_null(), hole.is_null(), map3) {
                let at = if kind == SEC_COMMIT {
                    hole.cast::<u8>()
                } else {
                    hole.cast::<u8>().add(65536)
                };
                VirtualFree(at.cast(), 65536, MEM_RELEASE | PRESERVE_PLACEHOLDER);
                let view = map3(
                    section,
                    me,
                    at.cast(),
                    65536,
                    65536,
                    REPLACE_PLACEHOLDER,
                    PAGE_READWRITE,
                    null_mut(),
                    0,
                );
                say("  64 KiB of it put into the placeholder", !view.is_null());
                if !view.is_null() && kind == SEC_RESERVE {
                    say(
                        "  and committed there",
                        !VirtualAlloc(view, 65536, MEM_COMMIT, PAGE_READWRITE).is_null(),
                    );
                }
            }
        }
        // What is left goes with the process.
    }
}

/// What is left of a 64 KiB page when one of its 4 KiB pages was protected, and then put back.
fn split() {
    let Ok(m) = Memory::new(Kind::Pages64, 64 * MIB) else {
        return;
    };
    // SAFETY: inside the memory made above.
    let cost = || unsafe {
        pages_only(m.at, 16384, 50_000);
        middle(5, || pages_only(m.at, 16384, 200_000))
    };
    let whole = cost();
    let turn = |from: usize, len: usize, new: u32| {
        for at in (0..m.size).step_by(65536) {
            let mut old = 0;
            // SAFETY: a part of a block inside the memory.
            unsafe { VirtualProtect(m.at.add(at + from).cast(), len, new, &mut old) };
        }
    };
    turn(0, 65536, PAGE_READONLY);
    let closed = cost();
    turn(0, 65536, PAGE_READWRITE);
    let opened = cost();
    turn(3 * PAGE, PAGE, PAGE_READONLY);
    let cut = cost();
    turn(3 * PAGE, PAGE, PAGE_READWRITE);
    println!(
        "   64 KiB pages, 16,384 small ones read: new {whole:.2} ns; whole blocks protected {closed:.2}, \
         opened again {opened:.2}; one small page in sixteen protected {cut:.2}, opened again {:.2}",
        cost()
    );
}

/// What asking for the written pages does to the cost of reading them: it takes the marks of the
/// written ones away, and neighbours can only be joined while their marks are the same.
fn after_asking(kind: Kind) {
    let Ok(m) = Memory::new(kind, 64 * MIB) else {
        return;
    };
    // SAFETY: inside the memory made above.
    let cost = || unsafe {
        pages_only(m.at, 16384, 50_000);
        middle(5, || pages_only(m.at, 16384, 200_000))
    };
    let mut list = vec![null_mut::<c_void>(); m.size / PAGE];
    let mut ask = || {
        let (mut n, mut grain) = (list.len(), 0);
        // SAFETY: memory made with its writes watched, and a list as long as `n` says.
        unsafe {
            GetWriteWatch(
                1,
                m.at.cast(),
                m.size,
                list.as_mut_ptr(),
                &mut n,
                &mut grain,
            )
        };
        n
    };
    let new = cost();
    let told = ask();
    let asked = cost();
    for page in (0..m.size / PAGE).step_by(4) {
        // SAFETY: inside the memory.
        unsafe { write_volatile(m.at.add(page * PAGE + 8), 1) };
    }
    let written = cost();
    let again = ask();
    println!(
        "   {}: new {new:.2} ns; {told} pages told of, then {asked:.2}; one in four written again {written:.2}; \
         {again} told of, then {:.2}",
        kind.name(),
        cost()
    );
}

// ---- what else a process can get at its start ----

fn core_ghz() -> f64 {
    let n = 60_000_000u64;
    let s = middle(3, || {
        let t = now();
        // SAFETY: counts a register down; four multiplications that wait for one another a turn, of three cycles each.
        unsafe {
            std::arch::asm!(
                "2:", "imul {a}, {a}", "imul {a}, {a}", "imul {a}, {a}", "imul {a}, {a}", "sub {n}, 4", "jnz 2b",
                a = inout(reg) 3u64 => _, n = inout(reg) n => _, options(nomem, nostack)
            );
        }
        now() - t
    });
    3.0 * n as f64 / s / 1e9
}

/// Can a read go ahead of a write whose place is not known yet? A process can be told not to (SSBD), and then all its
/// code is slower. In cycles: about 20 if it can, about 40 if it cannot.
fn store_bypass(ghz: f64) -> f64 {
    let mut room = vec![0u64; 1024];
    let n = 20_000_000u64;
    let p = room.as_mut_ptr();
    let s = middle(3, || {
        let t = now();
        // SAFETY: writes the first word of `room` and reads its word 512, both inside.
        unsafe {
            std::arch::asm!(
                "2:",
                // the write's place, known only six multiplications after the turn began
                "lea {a}, [{v} + 1]",
                "imul {a}, {a}, 3", "imul {a}, {a}, 5", "imul {a}, {a}, 7", "imul {a}, {a}, 3", "imul {a}, {a}, 5", "imul {a}, {a}, 7",
                "and {a}, 0",
                "mov qword ptr [{p} + {a}], {n}",
                // four reads, each after the one before
                "mov {v}, qword ptr [{p} + {v} + 4096]", "mov {v}, qword ptr [{p} + {v} + 4160]",
                "mov {v}, qword ptr [{p} + {v} + 4224]", "mov {v}, qword ptr [{p} + {v} + 4288]",
                "dec {n}", "jnz 2b",
                a = out(reg) _, v = inout(reg) 0u64 => _, n = inout(reg) n => _, p = in(reg) p,
                options(nostack)
            );
        }
        now() - t
    });
    black_box(&room);
    s * 1e9 * ghz / n as f64
}

fn indirect_call(ghz: f64) -> f64 {
    #[inline(never)]
    fn f<const N: u64>(x: u64) -> u64 {
        x ^ N
    }
    let table: [fn(u64) -> u64; 8] = [
        f::<1>, f::<2>, f::<3>, f::<4>, f::<5>, f::<6>, f::<7>, f::<8>,
    ];
    let order: Vec<usize> = (0..64u64)
        .map(|i| (i.wrapping_mul(A) >> 61) as usize)
        .collect();
    let n = 20_000_000usize;
    let s = middle(3, || {
        let (t, mut x) = (now(), 1u64);
        for i in 0..n {
            x = black_box(table[order[i & 63]])(x);
        }
        black_box(x);
        now() - t
    });
    s * 1e9 * ghz / n as f64
}

/// Nanoseconds a turn of `go`, over at least 50 ms.
fn for_a_while(mut go: impl FnMut()) -> f64 {
    let (start, mut turns) = (now(), 0u64);
    loop {
        for _ in 0..256 {
            go();
        }
        turns += 256;
        let s = now() - start;
        if s > 0.05 {
            return s * 1e9 / turns as f64;
        }
    }
}

fn system_call() -> f64 {
    middle(3, || {
        for_a_while(|| {
            let (mut a, mut b) = (0, 0);
            // SAFETY: asks about this process.
            unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut a, &mut b) };
        })
    })
}

/// Two threads on two cores that wake each other in turn: microseconds there and back.
fn wake(other: usize) -> f64 {
    static OVER: AtomicU32 = AtomicU32::new(0);
    // SAFETY: two events of this process, closed after the other thread has ended.
    unsafe {
        let (a, b) = (
            CreateEventW(null(), 0, 0, null()) as usize,
            CreateEventW(null(), 0, 0, null()) as usize,
        );
        let t = std::thread::spawn(move || {
            SetThreadAffinityMask(GetCurrentThread(), other);
            SetThreadPriority(GetCurrentThread(), 2);
            loop {
                WaitForSingleObject(a as HANDLE, u32::MAX);
                if OVER.load(SeqCst) != 0 {
                    return;
                }
                SetEvent(b as HANDLE);
            }
        });
        let ns = middle(3, || {
            for_a_while(|| {
                SetEvent(a as HANDLE);
                WaitForSingleObject(b as HANDLE, u32::MAX);
            })
        });
        OVER.store(1, SeqCst);
        SetEvent(a as HANDLE);
        let _ = t.join();
        CloseHandle(a as HANDLE);
        CloseHandle(b as HANDLE);
        ns / 1e3
    }
}

/// Two threads that hand a word to and fro without Windows: nanoseconds there and back.
fn hand_over(other: usize) -> f64 {
    static WORD: AtomicU32 = AtomicU32::new(0);
    let n = 1_000_000u32;
    WORD.store(0, SeqCst);
    let t = std::thread::spawn(move || {
        // SAFETY: this thread's own affinity.
        unsafe { SetThreadAffinityMask(GetCurrentThread(), other) };
        // SAFETY: as above.
        unsafe { SetThreadPriority(GetCurrentThread(), 2) };
        for i in 0..n {
            while WORD.load(SeqCst) != 2 * i + 1 {
                _mm_pause();
            }
            WORD.store(2 * i + 2, SeqCst);
        }
    });
    let start = now();
    for i in 0..n {
        WORD.store(2 * i + 1, SeqCst);
        while WORD.load(SeqCst) != 2 * i + 2 {
            _mm_pause();
        }
    }
    let s = now() - start;
    let _ = t.join();
    s * 1e9 / n as f64
}

fn given_at_start() {
    // SAFETY: each call asks about this process or the system and gets room of the size it is told.
    unsafe {
        let me = GetCurrentProcess();
        let (mut mine, mut all, mut job) = (0, 0, 0);
        GetProcessAffinityMask(me, &mut mine, &mut all);
        IsProcessInJob(me, null_mut(), &mut job);
        let mut rate = [0u32; 2];
        let rated = job != 0
            && QueryInformationJobObject(null_mut(), 15, rate.as_mut_ptr().cast(), 8, null_mut())
                != 0;
        let mut memory = 0u32;
        GetProcessInformation(me, 0, (&raw mut memory).cast(), 4);
        let mut power = [1u32, 0, 0];
        GetProcessInformation(me, 4, power.as_mut_ptr().cast(), 12);
        let (mut long, mut short, mut tick) = (0, 0, 0);
        NtQueryTimerResolution(&mut long, &mut short, &mut tick);
        println!(
            "process: priority class {:#x} (0x20 is normal), processors {mine:#x} of {all:#x}, in a job {}{}, memory priority \
             {memory} (5 is normal), power throttling {:#x}/{:#x}, timer {:.2} ms",
            GetPriorityClass(me),
            job != 0,
            if rated {
                format!(" (processor rate flags {:#x}, value {})", rate[0], rate[1])
            } else {
                String::new()
            },
            power[1],
            power[2],
            tick as f64 / 1e4
        );
        print!("process: mitigations that are not 0, by Windows' number:");
        for policy in 0..24 {
            let mut v = [0u32; 2];
            let size = if policy == 0 { 8 } else { 4 };
            if GetProcessMitigationPolicy(me, policy, v.as_mut_ptr().cast(), size) != 0
                && v != [0, 0]
            {
                print!(
                    " {policy}={:#x}{}",
                    v[0],
                    if policy == 0 {
                        format!("/{:#x}", v[1])
                    } else {
                        String::new()
                    }
                );
            }
        }
        println!("   (14: 0x4 or 0x8 would hold reads back behind writes; 15: shadow stacks)");
        let mut code = [8u32, 0];
        let hvci = NtQuerySystemInformation(103, code.as_mut_ptr().cast(), 8, null_mut());
        let mut speculation = [0u32; 2];
        let spec = NtQuerySystemInformation(201, speculation.as_mut_ptr().cast(), 4, null_mut());
        println!(
            "system: code integrity {}, memory integrity {}, speculation control {}",
            if hvci >= 0 {
                format!("{:#x}", code[1])
            } else {
                format!("not told ({hvci:#x})")
            },
            if hvci >= 0 && code[1] & 0x400 != 0 {
                "on"
            } else {
                "off or not told"
            },
            if spec >= 0 {
                format!("{:#x}", speculation[0])
            } else {
                format!("not told ({spec:#x})")
            }
        );
    }
}

/// Whether this account has the right to large pages already. Nothing is granted: a right that is not there stays away.
fn large_pages_allowed() -> bool {
    // SAFETY: this process's own token, and a structure of the documented shape.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), 0x28, &mut token) == 0 {
            return false;
        }
        let mut new = TokenPrivileges {
            count: 1,
            luid: [0; 2],
            attributes: 2,
        };
        let found = LookupPrivilegeValueA(
            null(),
            c"SeLockMemoryPrivilege".as_ptr().cast(),
            &mut new.luid,
        ) != 0;
        let done = found
            && AdjustTokenPrivileges(token, 0, &new, 0, null_mut(), null_mut()) != 0
            && GetLastError() == 0;
        CloseHandle(token);
        done
    }
}

fn main() {
    let started = now();
    // SAFETY: structures of the documented sizes; this thread's own place and priority.
    let free = unsafe {
        let mut version = [0u32; 71];
        version[0] = 284;
        RtlGetVersion(version.as_mut_ptr());
        let mut m: MemoryStatus = zeroed();
        m.length = size_of::<MemoryStatus>() as u32;
        GlobalMemoryStatusEx(&mut m);
        let name: String = (0x8000_0002u32..=0x8000_0004)
            .flat_map(|leaf| {
                let r = __cpuid(leaf);
                [r.eax, r.ebx, r.ecx, r.edx]
                    .into_iter()
                    .flat_map(u32::to_le_bytes)
            })
            .filter(|&b| b != 0)
            .map(char::from)
            .collect();
        println!(
            "pages 1: Windows {}.{} build {}, up {:.1} h, {}, {} MiB of memory, {} free, commit {} of {} free",
            version[1],
            version[2],
            version[3],
            GetTickCount64() as f64 / 3.6e6,
            name.trim(),
            m.total >> 20,
            m.available >> 20,
            m.commit_free >> 20,
            m.commit_limit >> 20
        );
        m.available.min(m.commit_free) as usize
    };
    given_at_start();
    let (mut mine, mut all) = (0usize, 0usize);
    // SAFETY: as above.
    unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut mine, &mut all) };
    let places: Vec<usize> = (0..usize::BITS)
        .map(|i| 1 << i)
        .filter(|b| mine & b != 0)
        .collect();
    // Two different cores, where a core's two processors stand side by side.
    let middle = places.len() / 2 & !1;
    let (here, there) = (places[middle], places[(middle + 2) % places.len()]);
    // SAFETY: this thread's own place and priority, as long as the program runs.
    unsafe {
        SetThreadAffinityMask(GetCurrentThread(), here);
        SetThreadPriority(GetCurrentThread(), 2);
    }
    let ghz = core_ghz();
    println!(
        "core: {ghz:.2} GHz; a read past a write of unknown place {:.1} cycles; an indirect call {:.1} cycles; a call into \
         Windows {:.0} ns; waking a thread there and back {:.1} us; a word there and back {:.0} ns",
        store_bypass(ghz),
        indirect_call(ghz),
        system_call(),
        wake(there),
        hand_over(there)
    );

    let (mut most, mut images) = (4usize, Vec::new());
    let mut words = std::env::args_os().skip(1);
    while let Some(word) = words.next() {
        if word == "--image" {
            images.extend(words.next());
        } else if let Some(n) = word.to_str().and_then(|a| a.parse().ok()) {
            most = n;
        } else {
            return println!("pages.exe [GiB, 1 to 8] [--image FILE]...");
        }
    }
    let most = most.clamp(1, 8);
    let most = if free < (most + 2) * GIB { 1 } else { most };
    let sizes: Vec<usize> = [256 * MIB, GIB, 4 * GIB]
        .into_iter()
        .filter(|&s| s <= most * GIB)
        .collect();
    let map_gib = (free / GIB).saturating_sub(4).min(14);
    for path in &images {
        image(path);
    }
    println!("\nmap of the free memory, before anything asks for larger pages");
    map(map_gib.max(1));
    let first = measure(Kind::Plain, &sizes);
    measure(Kind::PlainManyThreads, &sizes);
    measure(Kind::Watched, &sizes);
    measure(Kind::Section, &sizes);
    let whole = measure(Kind::Pages64, &sizes);
    measure(Kind::Pages64Watched, &sizes);
    measure(Kind::Pages64Later, &sizes);
    measure(Kind::Section64, &sizes);
    println!("\nwhat becomes of 64 KiB pages");
    watch_grain();
    split();
    after_asking(Kind::Watched);
    after_asking(Kind::Pages64Watched);
    println!("\nwhich calls Windows takes with 64 KiB pages");
    taken();
    let large = if large_pages_allowed() && unsafe { GetLargePageMinimum() } == 2 * MIB {
        measure(Kind::Large, &sizes)
    } else {
        println!(
            "\n== {} ==\n   this account has no right to them, and none was asked for",
            Kind::Large.name()
        );
        None
    };
    println!("\nplain once more, after the larger pages");
    let last = measure(Kind::Plain, &sizes);
    map(map_gib.max(1));
    let said = |v: Option<f64>| v.map_or("-".into(), |v| format!("{v:.2}"));
    println!(
        "\nat 8,192 pages: plain {} ns, 64 KiB {}, 2 MiB {}, plain at the end {}.  {:.0} s",
        said(first),
        said(whole),
        said(large),
        said(last),
        now() - started
    );
}
