//! Threads whose registers lead nowhere, looked at by the crash reporter and
//! by the dump at a stall, and the walk of [`jaxe_core::unwind`] held to
//! `RtlVirtualUnwind`.

use super::*;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_RUNTIME_FUNCTION_ENTRY, RtlAddFunctionTable, RtlLookupFunctionEntry, RtlVirtualUnwind,
    UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc,
    VirtualProtect,
};

#[repr(C, align(16))]
struct Aligned(CONTEXT);

/// Where the planted function begins and reads its first parameter.
const BEGIN: usize = 0x100;
const READS: usize = BEGIN + 4;

/// A function whose record says it sets up `rbp` as its frame register. It
/// waits until what its first parameter points to is not zero. `frame` is
/// the code that sets `rbp`.
fn planted(frame: [u8; 3]) -> usize {
    // SAFETY: a page of ours that stays, and an entry in it for its code.
    unsafe {
        let page = VirtualAlloc(
            null_mut(),
            4096,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_EXECUTE_READWRITE,
        );
        assert!(!page.is_null());
        let page = page.cast::<u8>();
        let put = |at: usize, bytes: &[u8]| page.add(at).copy_from(bytes.as_ptr(), bytes.len());
        // RUNTIME_FUNCTION, then the record: the frame register set by byte
        // 4, `rbp` pushed by byte 1.
        for (i, word) in [BEGIN as u32, BEGIN as u32 + 14, 0x20]
            .into_iter()
            .enumerate()
        {
            put(i * 4, &word.to_le_bytes());
        }
        put(0x20, &[1, 4, 2, 5, 4, 0x03, 1, 0x50]);
        put(BEGIN, &[0x55]);
        put(BEGIN + 1, &frame);
        // again: mov eax, [rcx]; test eax, eax; jz again; pop rbp; ret
        put(READS, &[0x8B, 0x01, 0x85, 0xC0, 0x74, 0xFA, 0x5D, 0xC3]);
        assert!(RtlAddFunctionTable(page.cast(), 1, page as u64));
        page as usize
    }
}

/// mov rbp, rsp: as the record says.
const HONEST: [u8; 3] = [0x48, 0x89, 0xE5];
/// mov rbp, rdx: the second parameter.
const GIVEN: [u8; 3] = [0x48, 0x89, 0xD5];

type Planted = unsafe extern "system" fn(*const AtomicU32, u64) -> u32;

fn call(page: usize, go: *const AtomicU32, rbp: u64) -> u32 {
    // SAFETY: the code above, which keeps to the calling convention.
    unsafe { std::mem::transmute::<usize, Planted>(page + BEGIN)(go, rbp) }
}

/// Set in a process of a test's own.
const INNER: &str = "JAXE_TEST_UNWIND_APART";

/// Runs `inner` of the test `name` in a process of its own, for a minute at
/// the most: how that one ended, and what it said.
fn apart(name: &str, inner: impl FnOnce()) -> Option<(Option<i32>, String)> {
    use std::io::Read;
    if std::env::var_os(INNER).is_some() {
        // (Its threads wait for each other, and who waits for it can be gone.)
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(30));
            std::process::exit(9);
        });
        inner();
        return None;
    }
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "--nocapture",
            &format!("crash::unwind_tests::{name}"),
        ])
        .env(INNER, "1")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut told = child.stderr.take().unwrap();
    let said = std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = told.read_to_end(&mut said);
        String::from_utf8_lossy(&said).into_owned()
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let mut end = None;
    while end.is_none() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
        end = child.try_wait().unwrap();
    }
    let _ = child.kill();
    let _ = child.wait();
    Some((end.and_then(|end| end.code()), said.join().unwrap()))
}

/// A fault the title's own handler takes, in a function whose `rbp` is no
/// frame: it is reported, and the title goes on.
#[test]
fn a_fault_that_is_taken_is_reported_without_another_where_the_frame_register_leads_nowhere() {
    static GO: AtomicU32 = AtomicU32::new(7);
    static AT: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn takes(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system's.
        let (record, context) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
        if record.ExceptionAddress as usize != AT.load(SeqCst) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        context.Rcx = GO.as_ptr() as u64;
        -1
    }
    let inner = || {
        report_crashes().unwrap();
        // SAFETY: asked after the reporter, as a title's is.
        assert!(!unsafe { AddVectoredExceptionHandler(0, Some(takes)) }.is_null());
        for (code, rbp) in [
            (HONEST, 0),
            (GIVEN, 0),
            (GIVEN, u64::MAX - 7),
            (GIVEN, 1 << 62),
        ] {
            let page = planted(code);
            AT.store(page + READS, SeqCst);
            assert_eq!(call(page, std::ptr::null(), rbp), 7);
        }
    };
    let name =
        "a_fault_that_is_taken_is_reported_without_another_where_the_frame_register_leads_nowhere";
    if let Some((end, said)) = apart(name, inner) {
        assert_eq!(
            end,
            Some(0),
            "the title did not get past its report:\n{said}"
        );
        assert_eq!(said.matches("first-chance exception").count(), 4, "{said}");
        // The honest one has its callers, the others have none to give.
        assert_eq!(said.matches("  #1 ").count(), 1, "{said}");
    }
}

/// The dump at a stall, with a thread in a function whose `rbp` is no frame:
/// every thread is told, and it goes on.
#[test]
fn a_thread_whose_frame_register_leads_nowhere_does_not_end_the_dump_at_a_stall() {
    let inner = || {
        for (code, rbp) in [(HONEST, 0u64), (GIVEN, 0), (GIVEN, u64::MAX - 7)] {
            let go = AtomicU32::new(0);
            let page = planted(code);
            std::thread::scope(|s| {
                let title = s.spawn(|| call(page, &go, rbp));
                std::thread::sleep(std::time::Duration::from_millis(200));
                crate::dump_stacks();
                go.store(9, SeqCst);
                assert_eq!(title.join().unwrap(), 9);
            });
        }
    };
    let name = "a_thread_whose_frame_register_leads_nowhere_does_not_end_the_dump_at_a_stall";
    if let Some((end, said)) = apart(name, inner) {
        assert_eq!(end, Some(0), "the dump ended the title:\n{said}");
        assert_eq!(said.matches("jaxe: stacks of").count(), 3, "{said}");
    }
}

/// A function that ends with its page, in the middle of what could be an
/// epilog, and nothing behind it: the walk does not look there.
#[test]
fn nothing_is_read_behind_a_function_that_is_the_last_of_its_code() {
    // SAFETY: two pages of ours that stay, the second out of reach, and an
    // entry for the function that ends the first.
    let page = unsafe {
        let two = VirtualAlloc(
            null_mut(),
            8192,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_EXECUTE_READWRITE,
        );
        let at = |at: usize| two.cast::<u8>().add(at);
        for (i, word) in [0xF00u32, 0x1000, 0x20].into_iter().enumerate() {
            at(i * 4).cast::<u32>().write(word);
        }
        // push rbx; sub rsp, 0x20 .. add rsp, 0x20; pop rbx
        at(0x20).copy_from([1u8, 5, 2, 0, 5, 0x32, 1, 0x30].as_ptr(), 8);
        at(0xF00).write_bytes(0x90, 0x100);
        at(0xFFB).copy_from([0x48u8, 0x83, 0xC4, 0x20, 0x5B].as_ptr(), 5);
        let mut old = 0;
        assert_ne!(
            VirtualProtect(at(4096).cast(), 4096, PAGE_NOACCESS, &mut old),
            0
        );
        assert!(RtlAddFunctionTable(two.cast(), 1, two as u64));
        two as u64
    };
    let stack: [u64; 16] = std::array::from_fn(|i| i as u64);
    let low = stack.as_ptr() as u64;
    let word = |at: u64| {
        let i = at.checked_sub(low)? / 8;
        stack.get(i as usize).copied()
    };
    for (pc, caller) in [(0xF80, 5), (0xFFB, 5), (0xFFF, 5)] {
        let mut r = Registers {
            rip: page + pc,
            of: [0; 16],
        };
        r.of[4] = low;
        // SAFETY: the entry above.
        assert!(unsafe { up(&mut r, entry, word) }, "{pc:#x}");
        assert_eq!(r.rip, caller, "{pc:#x}");
    }
}

/// The dump at a stall while a thread adds functions of its own to the
/// table that every lookup asks, and takes them away, under one lock. A thread
/// that is held with that lock is let go before anything is looked up.
#[test]
fn a_thread_that_owns_the_lock_of_the_lookup_does_not_stop_the_dump_at_a_stall() {
    use std::sync::atomic::AtomicBool;
    use windows_sys::Win32::System::Diagnostics::Debug::RtlDeleteFunctionTable;
    static STOP: AtomicBool = AtomicBool::new(false);
    static TABLE: AtomicUsize = AtomicUsize::new(0);
    extern "system" fn adds_and_takes() {
        let table = TABLE.load(SeqCst) as *const IMAGE_RUNTIME_FUNCTION_ENTRY;
        while !STOP.load(SeqCst) {
            // SAFETY: a table of ours, of a page that stays.
            unsafe {
                assert!(RtlAddFunctionTable(table, 1, table as u64));
                assert!(RtlDeleteFunctionTable(table));
            }
        }
    }
    let inner = || {
        let page = planted(HONEST);
        // SAFETY: the page of ours. Its own entry stays, and beside it there
        // is room for another function, and for a table that names it.
        let table = unsafe {
            let at = |at: usize| (page + at) as *mut u8;
            // sub rsp, 28h; call rcx; add rsp, 28h; ret
            let code = [
                0x48, 0x83, 0xEC, 0x28, 0xFF, 0xD1, 0x48, 0x83, 0xC4, 0x28, 0xC3,
            ];
            at(0x200).copy_from(code.as_ptr(), code.len());
            at(0x40).copy_from([1u8, 4, 1, 0, 4, 0x42].as_ptr(), 6);
            for (i, word) in [0x200u32, 0x20B, 0x40, 0x300, 0x310, 0x40]
                .into_iter()
                .enumerate()
            {
                at(0x60 + i * 4).cast::<u32>().write(word);
            }
            assert!(RtlAddFunctionTable(at(0x60).cast(), 1, page as u64));
            page + 0x6C
        };
        // The second entry is added and taken by the thread, which stands in
        // the first: to find its callers the table itself is asked.
        TABLE.store(table, SeqCst);
        eprintln!("returns to {:#x}", page + 0x206);
        let through: extern "system" fn(extern "system" fn()) =
            // SAFETY: the code above.
            unsafe { std::mem::transmute(page + 0x200) };
        std::thread::scope(|s| {
            s.spawn(|| through(adds_and_takes));
            for _ in 0..60 {
                crate::dump_stacks();
            }
            STOP.store(true, SeqCst);
        });
    };
    let name = "a_thread_that_owns_the_lock_of_the_lookup_does_not_stop_the_dump_at_a_stall";
    if let Some((end, said)) = apart(name, inner) {
        let dumps = said.matches("jaxe: stacks of").count();
        assert_eq!(
            (end, dumps),
            (Some(0), 60),
            "{}",
            &said[said.len().saturating_sub(2000)..]
        );
        // It was seen in the function whose entry only the table has.
        let at = said
            .split("returns to ")
            .nth(1)
            .unwrap()
            .lines()
            .next()
            .unwrap();
        assert!(said.matches(at).count() > 30, "{at}");
    }
}

/// A stack that ends where nothing is mapped: what is inside of it to its
/// last word is read, and nothing past it.
#[test]
fn the_walk_reads_to_the_stacks_last_word_and_no_further() {
    let page = planted(HONEST) as u64;
    // SAFETY: two pages of ours, the second out of reach.
    let end = unsafe {
        let two = VirtualAlloc(null_mut(), 8192, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
        let second = two.cast::<u8>().add(4096);
        let mut old = 0;
        assert_ne!(
            VirtualProtect(second.cast(), 4096, PAGE_NOACCESS, &mut old),
            0
        );
        // The words before the end: a saved `rbp`, and a return address
        // into the function again.
        second.cast::<u64>().sub(2).write(0);
        second.cast::<u64>().sub(1).write(page + BEGIN as u64 + 6);
        second as usize
    };
    let of = |rbp: u64| {
        // SAFETY: a zeroed CONTEXT is one.
        let mut context = Aligned(unsafe { std::mem::zeroed() });
        (context.0.Rip, context.0.Rsp, context.0.Rbp) = (page + 0x106, end as u64 - 64, rbp);
        let mut frames = Vec::with_capacity(MAX_FRAMES);
        unwind_into(&context.0, end - 4096, end, &mut frames);
        frames.len()
    };
    let end = end as u64;
    // The two last words: the function's caller, whose `rbp` is 0.
    assert_eq!(of(end - 16), 2);
    // The return address is past the end, all of it or half, and the frame.
    for rbp in [
        end - 8,
        end - 12,
        end - 4,
        end,
        end + 8,
        0,
        u64::MAX,
        u64::MAX - 7,
    ] {
        assert_eq!(of(rbp), 1, "rbp {rbp:#x}");
    }
    // Below the stack is not the stack's either.
    assert_eq!(of(end - 4096 - 16), 1);
}

/// Every function of the modules loaded here, stopped at its first and its
/// last instructions, with registers that lead into a made-up stack: the walk
/// comes to the same caller and the same registers as `RtlVirtualUnwind`, but
/// for the registers in records of version 2, and under Wine for the ends of
/// some functions (see below).
#[test]
fn a_function_is_left_as_windows_leaves_it() {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    const WORDS: usize = 1 << 19;
    // Each word is another, and none leads anywhere.
    let stack: Vec<u64> = (0..WORDS as u64)
        .map(|i| 0x7000_0000_0000_0000 | i << 8)
        .collect();
    let (low, high) = (
        stack.as_ptr() as u64,
        stack.as_ptr() as u64 + WORDS as u64 * 8,
    );
    let word = |at: u64| {
        (low..=high - 8).contains(&at).then(|| {
            // SAFETY: inside of it.
            unsafe { (at as *const u64).read_unaligned() }
        })
    };
    let (mut functions, mut places, mut outside) = (0u64, 0u64, 0u64);
    // What differs and may: under Wine, and on Windows, there with how many
    // of them one of the two left as they were.
    let (mut ends_apart, mut registers, mut left) = (0u64, 0u64, 0u64);
    // SAFETY: plain lookups by names.
    let wine = unsafe {
        let ntdll = GetModuleHandleW(windows_sys::w!("ntdll.dll"));
        GetProcAddress(ntdll, windows_sys::s!("wine_get_version")).is_some()
    };
    for module in [
        std::ptr::null(),
        windows_sys::w!("ntdll.dll"),
        windows_sys::w!("kernelbase.dll"),
        windows_sys::w!("kernel32.dll"),
        windows_sys::w!("ucrtbase.dll"),
        windows_sys::w!("user32.dll"),
    ] {
        // SAFETY: loaded modules stay; what is read of them is their headers
        // and their table of functions, as the loader reads them.
        let (image, table) = unsafe {
            let image = GetModuleHandleW(module) as usize;
            if image == 0 {
                continue;
            }
            let half = |at: usize| ((image + at) as *const u32).read_unaligned() as usize;
            let optional = half(0x3c) + 0x18;
            let (at, size) = (half(optional + 112 + 3 * 8), half(optional + 116 + 3 * 8));
            let table = (image + at) as *const IMAGE_RUNTIME_FUNCTION_ENTRY;
            (image as u64, std::slice::from_raw_parts(table, size / 12))
        };
        for function in table {
            if function.EndAddress <= function.BeginAddress {
                continue;
            }
            functions += 1;
            let begin = image + u64::from(function.BeginAddress);
            let len = (function.EndAddress - function.BeginAddress) as usize;
            // SAFETY: the function's code, and its record.
            let (code, [version, prolog, frame], codes) = unsafe {
                let info = function.Anonymous.UnwindData;
                let head = (image + u64::from(info & !1)) as *const [u8; 4];
                let head = if info & 1 == 0 { *head } else { [1, 0, 0, 0] };
                (
                    std::slice::from_raw_parts(begin as *const u8, len),
                    [head[0] & 7, head[1], head[3]],
                    std::slice::from_raw_parts(
                        (image + u64::from(info & !1) + 4) as *const [u8; 2],
                        usize::from(head[2]),
                    ),
                )
            };
            // (Some of Wine's own have a prolog without a length that yet
            // does something, and are in it as long as they are at its begin.)
            if codes.first().is_some_and(|[at, _]| *at > prolog) {
                continue;
            }
            // What the function takes of the stack after its frame register
            // is set, if it has one.
            let (mut after, mut i) = (0u64, 0);
            while let Some(&[_, op]) = codes.get(i) {
                let half = |i: usize| u64::from(u16::from_le_bytes(codes[i]));
                let (room, slots) = match (op & 15, op >> 4) {
                    (0, _) => (8, 1),
                    (1, 0) => (half(i + 1) * 8, 2),
                    (1, _) => (half(i + 1) | half(i + 2) << 16, 3),
                    (2, n) => (u64::from(n) * 8 + 8, 1),
                    (3, _) => break,
                    (5 | 7 | 9, _) => (0, 3),
                    (10, _) => (0, 1),
                    _ => (0, 2),
                };
                (after, i) = (after + room, i + slots);
            }
            let all: Vec<u64> = iced_x86::Decoder::with_ip(64, code, begin, 0)
                .iter()
                .map(|i| i.ip())
                .collect();
            // (The frame register where it is in a run of the function, and
            // then anywhere, to see which of the two is gone by.)
            let ends = all
                .iter()
                .enumerate()
                .filter(|(i, _)| *i < 20 || i + 12 >= all.len());
            for ((i, &pc), astray) in ends.flat_map(|at| [(at, false), (at, true)]) {
                let mut r = Registers {
                    rip: pc,
                    of: std::array::from_fn(|i| low + (WORDS as u64 / 4 + i as u64 * 0x111) * 8),
                };
                if frame & 15 != 0 && !astray {
                    r.of[usize::from(frame & 15)] = r.of[4] + after + u64::from(frame >> 4) * 16;
                }
                // SAFETY: a zeroed CONTEXT is one.
                let mut context = Aligned(unsafe { std::mem::zeroed() });
                let c = &mut context.0;
                c.Rip = pc;
                // SAFETY: the sixteen registers follow each other in it.
                unsafe { (&raw mut c.Rax).cast::<[u64; 16]>().write(r.of) };
                let start = r.of;
                let mut base = 0;
                // SAFETY: as in the reporter. What it reads was in the stack
                // for ours, which is asked first.
                unsafe {
                    let found = RtlLookupFunctionEntry(pc, &mut base, null_mut());
                    if found.is_null() {
                        continue;
                    }
                    if !up(&mut r, entry, word) {
                        outside += 1;
                        continue;
                    }
                    let (mut data, mut frame) = (null_mut(), 0);
                    RtlVirtualUnwind(
                        UNW_FLAG_NHANDLER,
                        base,
                        pc,
                        found,
                        c,
                        &mut data,
                        &mut frame,
                        null_mut(),
                    );
                }
                places += 1;
                // SAFETY: as above.
                let theirs = Registers {
                    rip: c.Rip,
                    of: unsafe { (&raw const c.Rax).cast::<[u64; 16]>().read() },
                };
                if theirs == r {
                    continue;
                }
                // A record of version 2 names its epilogs. In those of
                // `ntdll` Windows takes other registers from the stack than
                // ours, which goes by the code. The caller is the same, and
                // where it stood.
                if !wine && version == 2 && theirs.rip == r.rip && theirs.of[4] == r.of[4] {
                    registers += 1;
                    let apart = (0..16).filter(|&i| theirs.of[i] != r.of[i]);
                    left += u64::from(
                        apart
                            .into_iter()
                            .all(|i| [theirs.of[i], r.of[i]].contains(&start[i])),
                    );
                    continue;
                }
                // Wine does not take a jump out of the function for the end
                // of an epilog, whose room and registers it then gives back a
                // second time. Windows does.
                let jump = all[i..]
                    .iter()
                    .map(|at| &code[(at - begin) as usize..])
                    .skip_while(|code| {
                        astray
                            && matches!(
                                code,
                                [0x48, 0x81 | 0x83, 0xC4, ..] | [0x48 | 0x49, 0x8D, ..]
                            )
                    })
                    .find(|code| {
                        !matches!(code, [0x58..=0x5F, ..] | [0x40..=0x4F, 0x58..=0x5F, ..])
                    })
                    .is_some_and(|code| {
                        matches!(code, [0xE9 | 0xEB, ..] | [0x48..=0x4F, 0xFF, ..])
                    });
                if wine && jump {
                    ends_apart += 1;
                    continue;
                }
                panic!(
                    "{} {:#x} (function {:#x} to {:#x})\n ours {r:#x?}\n theirs {theirs:#x?}\n code {:02x?}",
                    locate(pc as usize),
                    pc - image,
                    function.BeginAddress,
                    function.EndAddress,
                    &code[(pc - begin) as usize..code.len().min((pc - begin) as usize + 24)],
                );
            }
        }
    }
    println!(
        "{functions} functions, {places} places, {outside} outside. Differ: {ends_apart} ends (Wine), \
         {registers} in registers alone (version 2), {left} of those because one of the two left them as they were"
    );
    assert!(places > 10_000 && outside < places / 50 && ends_apart < places / 100);
    assert!(registers < places / 1000);
}
