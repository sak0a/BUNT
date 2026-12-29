//! A thread that ran and ended before `main`, as an overlay's or a scanner's
//! may, and then threads of ours at its address.
//!
//! mimalloc 3.3.2 knows the main thread by its address alone
//! (`_mi_is_main_thread`, `init.c`) and takes the thread that attaches the
//! process for it. It frees that thread's heap at its end and does not forget
//! the address, so the next thread there is given the freed heap and crashes
//! at its first allocation (a read at 0x18; microsoft/mimalloc#1287, mended in
//! 3.4.0).

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Barrier;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
    fn Thread32First(all: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(all: *mut c_void, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> *mut c_void;
    fn ResumeThread(thread: *mut c_void) -> u32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CreateRemoteThread(
        process: *mut c_void,
        security: *const c_void,
        stack: usize,
        start: unsafe extern "system" fn(u32),
        parameter: usize,
        flags: u32,
        id: *mut u32,
    ) -> *mut c_void;
    /// At the same address in every process of a session.
    fn Sleep(ms: u32);
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationThread(
        thread: *mut c_void,
        class: u32,
        told: *mut [usize; 6],
        size: u32,
        written: *mut u32,
    ) -> i32;
}

/// `THREADENTRY32`.
#[repr(C)]
#[derive(Default)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    process: u32,
    priorities: [i32; 2],
    flags: u32,
}

/// This thread's address (its TEB), by which mimalloc tells threads apart.
fn address() -> usize {
    let at: usize;
    // SAFETY: the TEB's own address, at a fixed place in it.
    unsafe {
        std::arch::asm!("mov {}, gs:[0x30]", out(reg) at, options(nostack, readonly, preserves_flags));
    }
    at
}

/// mimalloc's MSVC build, the one that ships, is told by the loader of the
/// process's start and of each thread's end. Its mingw build has that only
/// from 3.4.0 on; without this the test would pass there with any version.
#[cfg(target_env = "gnu")]
#[used]
#[unsafe(link_section = ".CRT$XLB")]
static TOLD: extern "system" fn(usize, u32, usize) = {
    unsafe extern "C" {
        fn mi_process_init();
        fn mi_thread_done();
    }
    extern "system" fn told(_: usize, reason: u32, _: usize) {
        // SAFETY: both may be called at any time and more than once.
        unsafe {
            match reason {
                1 => mi_process_init(),
                3 => mi_thread_done(),
                _ => {}
            }
        }
    }
    told
};

const CHILD: &str = "JAXE_TEST_THREAD_BEFORE_MAIN";

/// The child's part: threads that allocate until one has had `gone`.
fn take_the_address(gone: usize) {
    // Windows gives addresses in turn, from pieces with room for 256.
    const THREADS: usize = 320;
    const { assert!(THREADS > 256) };
    for _ in 0..8 {
        let gate = Barrier::new(THREADS);
        let met = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..THREADS)
                .map(|n| {
                    let gate = &gate;
                    scope.spawn(move || {
                        let blocks: Vec<_> = (1..64).map(|i| vec![n as u8; i * 40]).collect();
                        gate.wait();
                        assert!(blocks.iter().flatten().all(|&b| b == n as u8));
                        address() == gone
                    })
                })
                .collect();
            threads.into_iter().any(|t| t.join().unwrap())
        });
        if met {
            println!("a thread had the address");
            return;
        }
    }
    println!("no thread had the address");
}

/// This binary again, stopped before it runs and given a short thread first.
/// `first` false: the same without that thread.
fn child(first: bool) -> (bool, String) {
    let name = format!(
        "{}::a_thread_may_get_the_address_of_one_that_ended_before_main",
        module_path!().split_once("::").unwrap().1
    );
    const CREATE_SUSPENDED: u32 = 4;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        .creation_flags(CREATE_SUSPENDED)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // SAFETY: plain calls with places of the sizes given; each handle is
    // checked and closed by its owner.
    let gone = unsafe {
        let own = |h: *mut c_void| {
            assert!(
                !h.is_null() && h as isize != -1,
                "{}",
                std::io::Error::last_os_error()
            );
            OwnedHandle::from_raw_handle(h)
        };
        let all = own(CreateToolhelp32Snapshot(4, 0));
        let mut entry = ThreadEntry {
            size: size_of::<ThreadEntry>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(all.as_raw_handle(), &mut entry);
        while more != 0 && entry.process != child.id() {
            more = Thread32Next(all.as_raw_handle(), &mut entry);
        }
        assert_ne!(more, 0, "the child has no thread");
        let main = own(OpenThread(2, 0, entry.id));
        let mut told = [0usize; 6];
        if first {
            // A thread that sleeps for a moment and ends.
            let short = own(CreateRemoteThread(
                child.as_raw_handle(),
                std::ptr::null(),
                0,
                Sleep,
                300,
                0,
                std::ptr::null_mut(),
            ));
            // `THREAD_BASIC_INFORMATION`: the TEB's address is its second word.
            while told[1] == 0 && WaitForSingleObject(short.as_raw_handle(), 1) != 0 {
                let size = size_of_val(&told) as u32;
                let short = short.as_raw_handle();
                let r = NtQueryInformationThread(short, 0, &mut told, size, std::ptr::null_mut());
                assert_eq!(r, 0);
            }
            assert_ne!(told[1], 0, "the short thread's address");
            assert_eq!(WaitForSingleObject(short.as_raw_handle(), 60_000), 0);
        }
        assert_eq!(ResumeThread(main.as_raw_handle()), 1);
        told[1]
    };
    // The child may be gone already.
    let _ = write!(child.stdin.take().unwrap(), "{gone}");
    let out = child.wait_with_output().unwrap();
    let said = format!(
        "{}\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success() && said.contains("1 passed"), said)
}

#[test]
fn a_thread_may_get_the_address_of_one_that_ended_before_main() {
    if std::env::var_os(CHILD).is_some() {
        let mut told = String::new();
        std::io::stdin().read_to_string(&mut told).unwrap();
        take_the_address(told.trim().parse().unwrap());
        return;
    }
    let (ok, said) = child(false);
    assert!(ok, "without such a thread: {said}");
    let (ok, said) = child(true);
    assert!(ok, "{said}");
    assert!(said.contains("a thread had the address"), "{said}");
}
