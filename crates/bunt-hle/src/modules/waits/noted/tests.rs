use super::*;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, SetLastError, WAIT_FAILED, WAIT_OBJECT_0};

/// What the title gets back is what Windows gave: results, last errors and locks, each through the
/// function it is bound to, in a process where waits are noted.
#[test]
fn the_title_gets_what_windows_gives() {
    const HERE: &str = "modules::waits::noted::tests::the_title_gets_what_windows_gives";
    if std::env::var_os("BUNT_TEST_NOTED").is_none() {
        for (trace, bound) in [("22", true), ("1", false), ("0", false)] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture", HERE])
                .envs([("BUNT_TEST_NOTED", if bound { "1" } else { "0" }), ("BUNT_LOG", "info"), ("BUNT_FRAME_TRACE", trace)])
                .output()
                .unwrap();
            assert!(out.status.success(), "{trace}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        }
        return;
    }
    bunt_core::logging::init();
    let module = super::super::module();
    let bound = |name: &str| module.exports.iter().any(|e| e.name == name);
    let wanted = std::env::var("BUNT_TEST_NOTED").unwrap() == "1";
    // Without the switch the title keeps Windows' own.
    for name in ["WaitForSingleObject", "SetEvent", "ReleaseSemaphore", "EnterCriticalSection", "AcquireSRWLockShared", "WaitOnAddress"] {
        assert_eq!(bound(name), wanted, "{name}");
    }
    assert!(bound("Sleep"));
    if !wanted {
        return;
    }
    // SAFETY: objects of this test's own, used as their calls say.
    unsafe {
        let semaphore = host::CreateSemaphoreW(std::ptr::null(), 0, 2, std::ptr::null());
        assert_eq!(WaitForSingleObject(semaphore, 0), WAIT_TIMEOUT);
        assert_eq!(WaitForSingleObject(semaphore, 2), WAIT_TIMEOUT);
        let mut before = -1;
        assert_ne!(ReleaseSemaphore(semaphore, 2, &mut before), 0);
        assert_eq!(before, 0);
        assert_eq!(ReleaseSemaphore(semaphore, 1, &mut before), 0, "it has all it can");
        assert_eq!(WaitForSingleObjectEx(semaphore, 5, 0), WAIT_OBJECT_0);
        assert_eq!(WaitForMultipleObjects(1, &semaphore, 1, 5), WAIT_OBJECT_0);
        assert_eq!(WaitForMultipleObjectsEx(1, &semaphore, 1, 1, 0), WAIT_TIMEOUT);
        CloseHandle(semaphore);
        SetLastError(0);
        assert_eq!(WaitForSingleObject(semaphore, 5), WAIT_FAILED);
        assert_eq!(GetLastError(), windows_sys::Win32::Foundation::ERROR_INVALID_HANDLE);
        assert_eq!(SetEvent(semaphore), 0);
        assert_eq!(SleepEx(1, 0), 0);

        // Locks keep others out, each its own count.
        struct Locked {
            lock: std::cell::UnsafeCell<SRWLOCK>,
            section: std::cell::UnsafeCell<CRITICAL_SECTION>,
            counts: [std::cell::UnsafeCell<u32>; 2],
        }
        // SAFETY: each count is used under its lock.
        unsafe impl Sync for Locked {}
        let l = Locked { lock: Default::default(), section: Default::default(), counts: Default::default() };
        host::InitializeCriticalSection(l.section.get());
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let l = &l;
                    for _ in 0..5000 {
                        AcquireSRWLockExclusive(l.lock.get());
                        *l.counts[0].get() += 1;
                        host::ReleaseSRWLockExclusive(l.lock.get());
                        // (A section can be taken again by who has it.)
                        EnterCriticalSection(l.section.get());
                        EnterCriticalSection(l.section.get());
                        *l.counts[1].get() += 1;
                        host::LeaveCriticalSection(l.section.get());
                        host::LeaveCriticalSection(l.section.get());
                        AcquireSRWLockShared(l.lock.get());
                        assert!((*l.counts[0].get()) <= 20_000);
                        host::ReleaseSRWLockShared(l.lock.get());
                    }
                });
            }
        });
        assert_eq!(l.counts.map(|c| c.into_inner()), [20_000, 20_000]);

        // A condition and an address: up in time, and woken.
        let (mut at, mut free) = (CONDITION_VARIABLE::default(), SRWLOCK::default());
        AcquireSRWLockExclusive(&mut free);
        assert_eq!(SleepConditionVariableSRW(&mut at, &mut free, 2, 0), 0);
        host::ReleaseSRWLockExclusive(&mut free);
        WakeAllConditionVariable(&mut at);
        WakeConditionVariable(&mut at);
        let word = std::sync::atomic::AtomicU32::new(7);
        let was = 7u32;
        assert_eq!(WaitOnAddress((&raw const word).cast(), (&raw const was).cast(), 4, 2), 0);
        std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                word.store(8, std::sync::atomic::Ordering::Release);
                WakeByAddressAll((&raw const word).cast());
                WakeByAddressSingle((&raw const word).cast());
            });
            while word.load(std::sync::atomic::Ordering::Acquire) == 7 {
                WaitOnAddress((&raw const word).cast(), (&raw const was).cast(), 4, 20_000);
            }
        });
    }
}

/// The time a thread polls ahead of a wait (`BUNT_WAIT_SPIN_US`) is on its processor, and told
/// apart from the wait.
#[test]
fn polls_ahead_of_a_wait_are_counted_for_the_thread_that_waits() {
    const HERE: &str = "modules::waits::noted::tests::polls_ahead_of_a_wait_are_counted_for_the_thread_that_waits";
    if std::env::var_os("BUNT_TEST_NOTED").is_none() {
        for (trace, polls, told) in [("22", "200", "1"), ("22", "0", "0"), ("1", "200", "0")] {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "--nocapture", HERE])
                .envs([("BUNT_TEST_NOTED", told), ("BUNT_LOG", "info"), ("BUNT_FRAME_TRACE", trace), ("BUNT_WAIT_SPIN_US", polls)])
                .output()
                .unwrap();
            assert!(out.status.success(), "{trace} {polls}: {}", String::from_utf8_lossy(&out.stderr));
            assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        }
        return;
    }
    bunt_core::logging::init();
    bunt_gpu::titlewaits::wanted();
    let told = std::env::var("BUNT_TEST_NOTED").unwrap() == "1";
    // SAFETY: an event of this test's own.
    unsafe {
        let event = host::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
        // One that only asks does not poll.
        assert_eq!(WaitForSingleObject(event, 0), WAIT_TIMEOUT);
        assert_eq!(bunt_gpu::titlewaits::polls_ns(), 0);
        assert_eq!(WaitForSingleObject(event, 30), WAIT_TIMEOUT);
        let ns = bunt_gpu::titlewaits::polls_ns();
        assert!(if told { (200_000..20_000_000).contains(&ns) } else { ns == 0 }, "{ns}");
        // One that is over at once is hardly any.
        assert_ne!(SetEvent(event), 0);
        assert_eq!(WaitForSingleObject(event, 30), WAIT_OBJECT_0);
        assert!(bunt_gpu::titlewaits::polls_ns() - ns < 20_000_000);
        CloseHandle(event);
    }
}

/// Each call of the title's that waits is noted as its kind, with the thread that ended it by the
/// title's call for that. In a process where waits are noted.
#[test]
fn each_wait_of_the_titles_is_noted_with_who_ended_it() {
    const HERE: &str = "modules::waits::noted::tests::each_wait_of_the_titles_is_noted_with_who_ended_it";
    if std::env::var_os("BUNT_TEST_NOTED").is_none() {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture", HERE])
            .envs([("BUNT_TEST_NOTED", "1"), ("BUNT_LOG", "info"), ("BUNT_FRAME_TRACE", "22")])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).contains("1 passed"));
        return;
    }
    bunt_core::logging::init();
    assert!(bunt_gpu::titlewaits::wanted());
    // SAFETY: objects of this test's own, alive until all its threads are through.
    let (event, semaphore) = unsafe {
        (
            host::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) as usize,
            host::CreateSemaphoreW(std::ptr::null(), 0, 9, std::ptr::null()) as usize,
        )
    };
    let word = std::sync::atomic::AtomicU32::new(0);
    let words = &raw const word as usize;
    let (condition, lock) = (Box::into_raw(Box::new(CONDITION_VARIABLE::default())) as usize, Box::into_raw(Box::new(SRWLOCK::default())) as usize);
    let section = Box::into_raw(Box::new(CRITICAL_SECTION::default())) as usize;
    // SAFETY: made just now.
    unsafe { host::InitializeCriticalSection(section as *mut _) };
    const LONG: u32 = 20_000;
    static ZERO: u32 = 0;
    // SAFETY (of all below): the objects above, used as each call says.
    let cases: Vec<(Kind, bool, Box<dyn Fn() + Sync>, Box<dyn Fn() + Sync>)> = vec![
        (
            Kind::Object,
            true,
            Box::new(move || assert_eq!(WaitForSingleObject(event as HANDLE, LONG), WAIT_OBJECT_0)),
            Box::new(move || assert_ne!(SetEvent(event as HANDLE), 0)),
        ),
        (
            Kind::Object,
            true,
            Box::new(move || assert_eq!(WaitForSingleObjectEx(semaphore as HANDLE, LONG, 0), WAIT_OBJECT_0)),
            Box::new(move || assert_ne!(ReleaseSemaphore(semaphore as HANDLE, 1, std::ptr::null_mut()), 0)),
        ),
        (
            Kind::Objects,
            true,
            Box::new(move || assert_eq!(WaitForMultipleObjects(1, &(event as HANDLE), 0, LONG), WAIT_OBJECT_0)),
            Box::new(move || assert_ne!(SetEvent(event as HANDLE), 0)),
        ),
        // Of several, who ended it is not told.
        (
            Kind::Objects,
            false,
            Box::new(move || {
                let both = [event as HANDLE, semaphore as HANDLE];
                assert_eq!(WaitForMultipleObjectsEx(2, both.as_ptr(), 0, LONG, 0), WAIT_OBJECT_0)
            }),
            Box::new(move || assert_ne!(SetEvent(event as HANDLE), 0)),
        ),
        (
            Kind::Condition,
            true,
            Box::new(move || unsafe {
                AcquireSRWLockExclusive(lock as *mut _);
                SleepConditionVariableSRW(condition as *mut _, lock as *mut _, LONG, 0);
                host::ReleaseSRWLockExclusive(lock as *mut _);
            }),
            Box::new(move || WakeConditionVariable(condition as *mut _)),
        ),
        (
            Kind::Condition,
            true,
            Box::new(move || unsafe {
                EnterCriticalSection(section as *mut _);
                SleepConditionVariableCS(condition as *mut _, section as *mut _, LONG);
                host::LeaveCriticalSection(section as *mut _);
            }),
            Box::new(move || WakeAllConditionVariable(condition as *mut _)),
        ),
        (
            Kind::Address,
            true,
            Box::new(move || assert_ne!(WaitOnAddress(words as *const _, (&raw const ZERO).cast(), 4, LONG), 0)),
            Box::new(move || WakeByAddressSingle(words as *const _)),
        ),
        (
            Kind::Address,
            true,
            Box::new(move || assert_ne!(WaitOnAddress(words as *const _, (&raw const ZERO).cast(), 4, LONG), 0)),
            Box::new(move || WakeByAddressAll(words as *const _)),
        ),
    ];
    let me = || unsafe { host::GetCurrentThreadId() };
    // The other thread is there, and has stood for longer than what is kept is.
    let there = std::sync::atomic::AtomicBool::new(false);
    let stands = || {
        while !there.swap(false, std::sync::atomic::Ordering::AcqRel) {
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    for (i, (kind, named, waits, ends)) in cases.iter().enumerate() {
        std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                there.store(true, std::sync::atomic::Ordering::Release);
                waits();
                me()
            });
            stands();
            ends();
            let kept = bunt_gpu::titlewaits::long_ones(waiter.join().unwrap());
            assert_eq!(kept, [(*kind, if *named { me() } else { 0 })], "case {i}");
        });
    }
    // Two wait and one release wakes one of them. The other's time runs out later, and nobody
    // ended that.
    std::thread::scope(|s| {
        let both = [(); 2].map(|()| {
            let waiter = s.spawn(|| {
                there.store(true, std::sync::atomic::Ordering::Release);
                (WaitForSingleObject(semaphore as HANDLE, 1000), me())
            });
            stands();
            waiter
        });
        assert_ne!(ReleaseSemaphore(semaphore as HANDLE, 1, std::ptr::null_mut()), 0);
        let mut ended = both.map(|w| {
            let (result, thread) = w.join().unwrap();
            (result, bunt_gpu::titlewaits::long_ones(thread))
        });
        ended.sort_by_key(|e| e.0);
        assert_eq!(ended, [(WAIT_OBJECT_0, vec![(Kind::Object, me())]), (WAIT_TIMEOUT, vec![(Kind::Object, 0)])]);
    });
    // Locks that are taken: how long, not whose.
    for (kind, take, take_there, give) in [
        (
            Kind::CriticalSection,
            (|at| unsafe { host::EnterCriticalSection(at as *mut _) }) as fn(usize),
            (|at| unsafe {
                EnterCriticalSection(at as *mut _);
                host::LeaveCriticalSection(at as *mut _)
            }) as fn(usize),
            (|at| unsafe { host::LeaveCriticalSection(at as *mut _) }) as fn(usize),
        ),
        (
            Kind::Lock,
            |at| unsafe { host::AcquireSRWLockExclusive(at as *mut _) },
            |at| unsafe {
                AcquireSRWLockExclusive(at as *mut _);
                host::ReleaseSRWLockExclusive(at as *mut _)
            },
            |at| unsafe { host::ReleaseSRWLockExclusive(at as *mut _) },
        ),
        (
            Kind::Lock,
            |at| unsafe { host::AcquireSRWLockExclusive(at as *mut _) },
            |at| unsafe {
                AcquireSRWLockShared(at as *mut _);
                host::ReleaseSRWLockShared(at as *mut _)
            },
            |at| unsafe { host::ReleaseSRWLockExclusive(at as *mut _) },
        ),
    ] {
        let at = if kind == Kind::Lock { lock } else { section };
        take(at);
        std::thread::scope(|s| {
            let waiter = s.spawn(|| {
                there.store(true, std::sync::atomic::Ordering::Release);
                take_there(at);
                me()
            });
            stands();
            give(at);
            assert_eq!(bunt_gpu::titlewaits::long_ones(waiter.join().unwrap()), [(kind, 0)]);
        });
    }
    // The title's `Sleep`, and where its places are counted from.
    let sleeper = std::thread::spawn(|| {
        super::super::Sleep(5);
        // SAFETY: a plain query.
        unsafe { host::GetCurrentThreadId() }
    });
    assert_eq!(bunt_gpu::titlewaits::long_ones(sleeper.join().unwrap()), [(Kind::Sleep, 0)]);
    crate::runtime::set_image_size(0x7000_0000, 0x1000);
    assert_eq!(bunt_gpu::titlewaits::title(), [0, 0], "another image than the title's");
    crate::runtime::set_main_image(0x1_4000_0000);
    crate::runtime::set_image_size(0x1_4000_0000, 0x0C00_0000);
    assert_eq!(bunt_gpu::titlewaits::title(), [0x1_4000_0000, 0x0C00_0000]);
    // One that is free is not noted, nor is a question.
    assert_eq!(WaitForSingleObject(event as HANDLE, 0), WAIT_TIMEOUT);
    EnterCriticalSection(section as *mut _);
    assert!(bunt_gpu::titlewaits::long_ones(me()).is_empty());
}
