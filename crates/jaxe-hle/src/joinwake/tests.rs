use super::*;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc};

/// The title's code as far as it is compared, and two pools with three and five workers. Where the
/// pools' workers have their events: `0x1000 * (pool + 1) + 4 * worker`.
fn image() -> usize {
    // SAFETY: address space of the test's own, never given back, written where it is committed.
    unsafe {
        let base = VirtualAlloc(std::ptr::null(), POOLS + 0x1000, MEM_RESERVE, PAGE_NOACCESS) as usize;
        assert_ne!(base, 0);
        let write = |at: usize, bytes: &[u8]| {
            let page = VirtualAlloc((base + at) as *const _, bytes.len(), MEM_COMMIT, PAGE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + at) as *mut u8, bytes.len());
        };
        write(CREATE_POOL, &CREATE_POOL_BYTES);
        write(QUEUE_EMPTY, &QUEUE_EMPTY_BYTES);
        write(WAKE_WORKERS, &WAKE_BYTES);
        write(WAIT_RESET, &WAIT_RESET_PROLOGUE);
        write(WAIT_END, &WAIT_END_BYTES);
        write(WAIT_END + WAIT_END_BYTES.len(), &WAIT_END_AFTER);
        for (i, n) in [3usize, 5].into_iter().enumerate() {
            let workers: Vec<[u64; 8]> = (0..n as u64).map(|k| [0, 0, k % 2, 0x1000 * (i as u64 + 1) + 4 * k, 0, 0, 0, 0]).collect();
            let queues = vec![0u8; 0x6008];
            let mut pool = [0u8; POOL_STRIDE];
            pool[..8].copy_from_slice(&(workers.leak().as_ptr() as usize).to_le_bytes());
            pool[8..0x10].copy_from_slice(&(queues.leak().as_ptr() as usize).to_le_bytes());
            pool[0x10..0x14].copy_from_slice(&(i as u32).to_le_bytes());
            pool[0x14..0x18].copy_from_slice(&(n as u32).to_le_bytes());
            write(POOLS + i * POOL_STRIDE, &pool);
        }
        base
    }
}

/// In processes of their own: who traces the frames is told of the workers without
/// `JAXE_JOIN_WAKE` too, and nothing is placed in the title for that. With neither, nothing is read.
#[test]
fn the_workers_are_known_to_the_trace_without_the_switch() {
    const TRACE: &str = "JAXE_FRAME_TRACE";
    const CHILD: &str = "JAXE_TEST_JOIN_WORKERS";
    if std::env::var_os(CHILD).is_none() {
        for trace in ["22", ""] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "joinwake::tests::the_workers_are_known_to_the_trace_without_the_switch", "--nocapture"])
                .envs([(CHILD, "1"), (TRACE, trace), ("JAXE_JOIN_WAKE", ""), ("JAXE_LOG", "info")])
                .output()
                .unwrap();
            assert!(out.status.success(), "{trace:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
        return;
    }
    jaxe_core::logging::init();
    let base = image();
    // SAFETY: the stand-in, whose code nobody runs.
    let head = || unsafe { std::slice::from_raw_parts((base + WAIT_RESET) as *const u8, 5) }.to_vec();
    // SAFETY: as above.
    unsafe { install(KNOWN_BLAKE3, base) };
    assert_eq!(head(), WAIT_RESET_PROLOGUE, "nothing is placed");
    assert!(mode() == Mode::Off);
    if std::env::var(TRACE).unwrap().is_empty() {
        assert_eq!(BASE.load(Relaxed), 0);
        return;
    }
    assert_eq!(pool(0), Some((3, 1, 0)));
    let known: Vec<_> = [0x1000, 0x1008, 0x2000, 0x2010, 0x100C, 0x3000, 0].map(worker_at).into();
    assert_eq!(known, [Some(0), Some(2), Some(100), Some(104), None, None, None]);
    // A pool that is not made yet has none.
    // SAFETY: the stand-in's own pool.
    unsafe { ((base + POOLS) as *mut usize).write(0) };
    assert_eq!([0x1000, 0x2010].map(worker_at), [None, Some(104)]);
}
