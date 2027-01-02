use super::*;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};

#[test]
fn it_looks_only_when_asked_and_not_all_the_time() {
    assert_eq!([None, Some("0"), Some(""), Some("off"), Some("4"), Some("201")].map(asked), [None; 6]);
    assert_eq!([Some("1"), Some(" on "), Some("5"), Some("200")].map(asked), [Some(30), Some(30), Some(5), Some(200)]);
}

/// The time of this process's threads, by Windows' count. (The engine's own is not asked for under
/// Wine.)
fn times(ids: &[u32]) -> Vec<(u32, u64)> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    ids.iter()
        .map(|&id| {
            let mut t = [FILETIME::default(); 4];
            let [made, ended, kernel, user] = &mut t;
            // SAFETY: a thread of the test's that lives, and room for what is written.
            unsafe {
                let thread = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id);
                assert_ne!(GetThreadTimes(thread, made, ended, kernel, user), 0);
                CloseHandle(thread);
            }
            (id, ticks(t[2]) + ticks(t[3]))
        })
        .collect()
}

static STOP: AtomicBool = AtomicBool::new(false);
static TURNS: AtomicU64 = AtomicU64::new(0);

#[inline(never)]
fn burns() {
    while !STOP.load(SeqCst) {
        for _ in 0..1000 {
            std::hint::spin_loop();
        }
        TURNS.fetch_add(1, SeqCst);
    }
}

#[inline(never)]
fn burns_more() {
    while !STOP.load(SeqCst) {
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(2) {
            TURNS.fetch_add(1, SeqCst);
        }
        std::thread::sleep(Duration::from_millis(6));
    }
}

/// Two threads at work, one of them a part of the time, and one that waits: the time is Windows'
/// count, and it lies with the function that burns it.
#[test]
fn the_time_of_a_thread_goes_to_the_function_it_burns_in() {
    let (say, ids) = std::sync::mpsc::channel();
    let (hold, held) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|s| {
        let mut thread = |name: &str, run: Box<dyn FnOnce() + Send>| {
            let say = say.clone();
            std::thread::Builder::new()
                .name(name.into())
                .spawn_scoped(s, move || {
                    // SAFETY: a plain query.
                    say.send(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }).unwrap();
                    run();
                })
                .unwrap();
            ids.recv().unwrap()
        };
        let ids = [
            thread("burns-1", Box::new(burns)),
            thread("part-1", Box::new(burns_more)),
            thread("waits-1", Box::new(move || drop(held.recv()))),
        ];
        // The module that holds this test stands for the title's image.
        let exe = {
            use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
            // SAFETY: this program's own, which stays.
            unsafe { GetModuleHandleW(std::ptr::null()) as usize }
        };
        let mut samples = Samples::new([exe, 1 << 30]);
        let first = times(&ids);
        samples.second(&first);
        samples.busy = ids.to_vec();
        let (mut ran, mut last) = (Duration::ZERO, first.clone());
        for _ in 0..3 {
            let begun = Instant::now();
            while begun.elapsed() < Duration::from_millis(600) {
                samples.look();
                std::thread::sleep(Duration::from_millis(4));
            }
            ran += begun.elapsed();
            last = times(&ids);
            samples.second(&last);
        }
        STOP.store(true, SeqCst);
        drop(hold);
        let in_us = |i: usize| (last[i].1 - first[i].1) as f64 / 10.0;
        let kind = |name: &str| samples.by_kind.get(name).map_or(0.0, |k| k.us);
        assert!(in_us(0) > 100_000.0, "nothing burned in {ran:?}");
        let total = kind("burns-") + kind("part-");
        // (On a busy machine a thread is hardly seen in one second or another.)
        assert!((total + samples.unseen - in_us(0) - in_us(1) - in_us(2)).abs() < 1.0, "{total} {} {last:?}", samples.unseen);
        assert!(kind("burns-") > 0.5 * in_us(0), "{} of {}", kind("burns-"), in_us(0));
        assert!(!samples.by_kind.contains_key("waits-"), "one that waits is not at work");
        let of = |f: fn()| begin(f as usize as u64);
        let whole = |f: fn()| samples.title.get(&of(f)).copied().unwrap_or(0.0);
        assert!(whole(burns) > 0.95 * kind("burns-"), "{} of {}", whole(burns), kind("burns-"));
        assert!(whole(burns_more) >= 0.9 * kind("part-"), "{} of {}", whole(burns_more), kind("part-"));
        // (Without optimization its loop is made of calls: not all of the time is in itself.)
        assert!(samples.places.iter().any(|((at, _), by)| *at == of(burns) && by.contains_key("burns-")));
        let placed: f64 = samples.places.values().flat_map(|by| by.values()).sum();
        assert!((placed - total).abs() < 1.0, "{placed} of {total}");
        let lines = samples.report(10, ran);
        println!("{}", lines.join("\n"));
        assert!(lines[0].starts_with(&format!("{:.1} ms a frame on all threads, ", total / 1e4)), "{}", lines[0]);
        assert!(lines[1].starts_with("kind \"burns-\": ") && lines[1].contains(", 1 threads: title "), "{}", lines[1]);
        assert!(lines.iter().any(|l| l.starts_with("with all it calls title+0x")));
    });
}

/// The time is shared out by where the thread was at work, and by nothing else: looks that found
/// it waiting take nothing away, and one never seen at work is told apart.
#[test]
fn looks_that_found_a_thread_waiting_take_nothing_away() {
    let mut samples = Samples::new([0x1000, 0x1000]);
    let seen = |at| Seen { at, within: None, title: vec![at] };
    samples.second(&[(1, 0), (2, 0), (3, 500_000)]);
    samples.kinds.insert(1, "a".into());
    samples.seen.insert(1, vec![seen(0x1100), seen(0x1100), seen(0x1100), seen(0x1200)]);
    samples.second(&[(1, 400_000), (2, 100_000), (3, 510_000), (4, 900_000)]);
    assert_eq!(samples.busy, [1, 2], "(one that is new has no second behind it)");
    assert_eq!(samples.title, HashMap::from([(0x1100, 30_000.0), (0x1200, 10_000.0)]));
    assert_eq!(samples.unseen, 11_000.0);
    // A number that another thread has now starts with no kind and no time.
    samples.second(&[(2, 100_000)]);
    assert!(samples.kinds.is_empty() && samples.busy.is_empty());
    let lines = samples.report(4, Duration::from_secs(2));
    assert_eq!(lines[0], "10.0 ms a frame on all threads, 2.8 more of threads never seen at work; 0 looks, 4 frames, 2 s");
    assert_eq!(lines[1], "kind \"a\": 10.00 ms, 1 threads: title 10.00");
    assert!(lines[2].starts_with("in functions others wrote anew: task ends 0.000, "), "{}", lines[2]);
    assert_eq!(lines[3], "in title+0x100: 7.500 ms, \"a\" 7.500");
    assert_eq!(lines[6], "with all it calls title+0x200: 2.500 ms");
    // The next table begins with nothing.
    samples.again([0x1000, 0x1000]);
    assert!(samples.report(4, Duration::from_secs(2))[0].starts_with("0.0 ms a frame on all threads, 0.0 more"));
}

/// What is too small for the table is told for the functions that other ports wrote anew.
#[test]
fn a_function_others_wrote_anew_is_told_however_little_it_takes() {
    let image = 0x7000_0000;
    let mut samples = Samples::new([image, 0x900_0000]);
    let seen = |at: usize| Seen { at: (image + at) as u64, within: None, title: Vec::new() };
    samples.second(&[(1, 0), (2, 0)]);
    samples.kinds.extend([(1, "a".into()), (2, "b".into())]);
    // Two places in the loop at a start, which is no function's first byte; and 60 functions that take more.
    samples.seen.insert(1, vec![seen(0x4E5_4020), seen(0x4E5_4020), seen(0x54C_03E0)]);
    samples.seen.insert(2, (0..60).map(|n| seen(0x100_0000 + 0x40 * n)).collect());
    samples.second(&[(1, 30_000), (2, 6_000_000)]);
    let lines = samples.report(10, Duration::from_secs(2));
    let also = lines.iter().find(|l| l.starts_with("in functions others")).unwrap();
    assert!(also.contains(": task ends 0.000, task starts 0.200, ") && also.contains(", balls 0.100, "), "{also}");
    assert!(!lines.iter().any(|l| l.starts_with("in title+0x54c03e0")), "the table ends above it");
}

#[test]
fn a_wait_is_told_from_work_by_the_call_it_stands_in() {
    for call in ["NtWaitForSingleObject", "NtWaitForAlertByThreadId", "NtDelayExecution", "NtRemoveIoCompletionEx",
        "NtUserMsgWaitForMultipleObjectsEx", "NtWaitForWorkViaWorkerFactory", "NtSignalAndWaitForSingleObject"] {
        assert!(waits(call), "{call}");
    }
    for call in ["NtYieldExecution", "NtSetEvent", "NtReleaseSemaphore", "NtFreeVirtualMemory", "NtGdiDdDDISubmitCommand"] {
        assert!(!waits(call), "{call}");
    }
}
