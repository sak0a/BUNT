use super::*;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn me() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[test]
fn every_call_stands_in_its_place_and_has_a_name_of_its_own() {
    let names: std::collections::HashSet<_> = NAMES.iter().collect();
    assert_eq!(names.len(), CALLS);
    assert!((0..CALLS as u32).all(|n| Call::from(n).is_some_and(|c| c as u32 == n && c.name() == NAMES[n as usize])));
    assert_eq!(Call::from(CALLS as u32), None);
}

/// Without the switch nothing is counted.
#[test]
fn nothing_is_counted_unless_asked() {
    assert!(!crate::titlewaits::on());
    assert!(call(Call::Commit, 4096).0.is_none());
    assert!(MINE.get() == u32::MAX && since_last().is_empty() && under_way(now_us()).is_none());
}

/// In a process of its own: what each thread's calls came to in a frame, with the longest, and the
/// one that is under way.
#[test]
fn calls_are_counted_for_their_thread_once_a_frame() {
    let told = [("BUNT_FRAME_TRACE", "22"), ("BUNT_LOG", "info"), ("NO_COLOR", "1")];
    if let Some(log) = crate::host::test_card::apart_log(&told) {
        let lines: Vec<_> = log.lines().filter(|l| l.contains("frame memory frame=7")).collect();
        assert_eq!(lines.len(), 2, "{log}");
        assert!(lines[0].contains("thread=\"it_gives_back\" n=2 ms=") && lines[0].contains("calls=\"decommit 1 "), "{log}");
        assert!(lines[0].contains(" 64.0 ") && lines[0].contains(", protect 1 "), "{log}");
        // What took next to nothing is told in one.
        assert!(lines[1].contains("thread=\"others\" n=13 ") && lines[1].contains("commit 12 0.0"), "{log}");
        return;
    }
    bunt_core::logging::init();
    assert!(crate::titlewaits::wanted());
    let ms = Duration::from_millis;
    // (Nobody waits for good, should this test fail.)
    let until = |done: &dyn Fn() -> bool| {
        let end = Instant::now() + ms(20_000);
        while !done() && Instant::now() < end {
            std::thread::sleep(ms(1));
        }
    };
    let (mut came, found) = (Vec::new(), AtomicBool::new(false));
    std::thread::scope(|s| {
        let gives_back = s.spawn(|| {
            {
                let _outer = call(Call::Decommit, 64 << 20);
                // (Part of it.)
                drop(call(Call::Query, 0));
                std::thread::sleep(ms(20));
                until(&|| found.load(Relaxed));
            }
            let _short = call(Call::Protect, 4096);
            std::thread::sleep(ms(2));
            me()
        });
        until(&|| under_way(now_us()).is_some_and(|u| u.us >= 5_000));
        let seen = under_way(now_us());
        found.store(true, Relaxed);
        let other = gives_back.join().unwrap();
        let seen = seen.expect("the one under way");
        assert_eq!((seen.call, seen.bytes), (Call::Decommit, 64 << 20));
        assert_eq!(seen.thread, other);
        assert_eq!(under_way(now_us()), None);
        // Of its own the error of the call it stood around stays.
        use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
        for _ in 0..12 {
            let _one = call(Call::Commit, 65536);
        }
        let last = call(Call::Release, 4096);
        // SAFETY: this thread's own state.
        unsafe { SetLastError(1234) };
        drop(last);
        // SAFETY: as above.
        assert_eq!(unsafe { GetLastError() }, 1234);
        came = since_last();
        let of = |thread: u32| -> Vec<(Call, u64, u64)> { came.iter().filter(|c| c.thread == thread).map(|c| (c.call, c.n, c.bytes)).collect() };
        assert_eq!(of(other), [(Call::Decommit, 1, 64 << 20), (Call::Protect, 1, 4096)]);
        assert_eq!(of(me()), [(Call::Commit, 12, 12 * 65536), (Call::Release, 1, 4096)]);
        let long = came.iter().find(|c| c.call == Call::Decommit).unwrap();
        assert!(long.ns >= 20_000_000 && long.longest_ns == long.ns, "{long:?}");
        // A frame later there is only what came since.
        drop(call(Call::Commit, 1));
        let next = since_last();
        assert_eq!(next.iter().map(|c| (c.call, c.n, c.bytes)).collect::<Vec<_>>(), [(Call::Commit, 1, 1)]);
        assert!(next[0].longest_ns < 20_000_000 && since_last().is_empty());
        // (Of the others one thread took next to nothing.)
        came.iter_mut().filter(|c| c.thread == me()).for_each(|c| c.ns = 100);
        log(&came, 7, |thread| if thread == other { "it_gives_back".into() } else { "another".into() });
    });
    bunt_core::logging::flush();
}
