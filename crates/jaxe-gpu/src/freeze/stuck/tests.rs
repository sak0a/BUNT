use super::*;
use crate::memcalls::{Call, call};
use crate::titlewaits::{Kind, waits};
use std::sync::atomic::AtomicU32;
use std::time::Instant;

fn me() -> u32 {
    // SAFETY: a plain query.
    unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
}

#[test]
fn it_looks_only_for_a_number_of_milliseconds() {
    for value in [None, Some(""), Some("0"), Some("1"), Some("101"), Some("on"), Some("-8")] {
        assert_eq!(asked(value), None, "{value:?}");
    }
    assert_eq!([Some("2"), Some(" 8 "), Some("100")].map(asked), [Some(2_000), Some(8_000), Some(100_000)]);
}

/// The same wait goes on while Windows has not put the thread on a processor since, and one that
/// runs is read again now and then.
#[test]
fn a_place_is_read_again_only_where_it_can_be_another() {
    let awake = Awake { at: 0, thread: 7, number: 3, since: 500 };
    let last = Stuck { thread: 7, awake: 500, state: State::KernelLock, switches: 40, looks: 3, ..Stuck::default() };
    let seen = |state, switches| Some(system::Thread { id: 7, state, switches, ..system::Thread::default() });
    assert!(goes_on(&last, seen(State::KernelLock, 40), &awake));
    assert!(!goes_on(&last, seen(State::KernelLock, 41), &awake), "it ran meanwhile");
    assert!(!goes_on(&last, seen(State::Running, 40), &awake));
    assert!(!goes_on(&last, None, &awake), "nobody knows");
    assert!(!goes_on(&last, seen(State::KernelLock, 40), &Awake { since: 900, ..awake }), "another run");
    let runs = |looks| Stuck { state: State::Running, looks, ..last.clone() };
    let again: Vec<_> = (1..=9).filter(|&n| !goes_on(&runs(n), seen(State::Running, 77), &awake)).collect();
    assert_eq!(again, [RUNS]);
}

#[test]
fn looks_that_come_late_do_not_make_a_stand_longer() {
    let under = |thread, us| Under { thread, call: Call::Decommit, us, bytes: 4096 };
    let mut s = Stuck { thread: 7, from: 1_000, to: 1_000, us: LOOK_US, looks: 1, ..Stuck::default() };
    let mut beside = Beside { memory: Some(under(9, 300)), locks: [0, (5 << 32) | 9, 0, 0], faults: [10, 1] };
    s.again(2_000, &beside);
    // Its own call and its own lock hold nothing up.
    beside = Beside { memory: Some(under(7, 9_000)), locks: [(1 << 32) | 7, 0, 0, 0], faults: [5, 0] };
    s.again(52_000, &beside);
    assert_eq!((s.us, s.looks, s.to), (LOOK_US + 1_000 + APART_US, 3, 52_000));
    assert_eq!((s.memory, s.memory_looks, s.lock, s.lock_looks), (Some(under(9, 300)), 1, Some((1, 9)), 1));
    assert_eq!(s.faults, [15, 1]);
}

/// A worker that waits at one place again and again has one line for it, and what it ran is told
/// last. Another place, another reason, another thread and another run each have their own.
#[test]
fn waits_at_one_place_are_told_together() {
    let at = |thread, awake, state, reason, us, frames: &[u64]| Stuck {
        thread,
        awake,
        from: awake + 8_000,
        to: awake + 9_000,
        us,
        looks: 2,
        state,
        reason,
        frames: frames.to_vec(),
        memory: Some(Under { thread: 9, call: Call::Protect, us, bytes: 0 }),
        memory_looks: 1,
        ..Stuck::default()
    };
    let lock = State::KernelLock;
    let all = [
        at(7, 100, State::Running, 0, 9_000, &[1, 2]),
        at(7, 100, lock, 28, 2_000, &[5, 6, 7, 8]),
        at(7, 100, State::Running, 32, 9_000, &[3, 4]),
        at(7, 100, lock, 28, 3_000, &[5, 6, 7, 9]),
        at(7, 100, lock, 18, 1_000, &[5, 6, 7, 8]),
        at(8, 100, lock, 28, 4_000, &[5, 6, 7, 8]),
        at(7, 40_000, lock, 28, 1_500, &[5, 6, 7, 8]),
        at(7, 100, lock, 28, 500, &[6, 6, 7, 8]),
    ];
    let told: Vec<_> = places(&all).iter().map(|p| (p.thread, p.awake, p.state, p.us, p.looks, p.memory_looks)).collect();
    assert_eq!(
        told,
        [
            (7, 100, lock, 5_000, 4, 2),
            (8, 100, lock, 4_000, 2, 1),
            (7, 40_000, lock, 1_500, 2, 1),
            (7, 100, lock, 1_000, 2, 1),
            (7, 100, lock, 500, 2, 1),
            (7, 100, State::Running, 18_000, 4, 2),
        ]
    );
    // Of the calls for memory the longest.
    assert_eq!(places(&all)[0].memory.unwrap().us, 3_000);
}

/// The whole way, in a process of its own: a worker that stands at a lock nobody notes is found with
/// its place, what is done for memory meanwhile and who has the write watch's lock. One that sleeps
/// as its waits say is not looked at, nor one that is no worker.
#[test]
fn a_worker_that_gets_nowhere_is_found_where_it_stands() {
    let told = [("JAXE_FRAME_TRACE", "22"), ("JAXE_FRAME_STUCK", "8"), ("JAXE_LOG", "info"), ("NO_COLOR", "1")];
    if let Some(log) = crate::host::test_card::apart_log(&told) {
        let lines: Vec<_> = log.lines().filter(|l| l.contains("frame stuck frame=7")).collect();
        assert_eq!(lines.len(), 1, "{log}");
        let has = |what: &str| assert!(lines[0].contains(what), "{what}: {log}");
        for what in [
            "thread=\"the_worker\" worker=0.3 at_ms=", " inside=Nt", " memory=\"decommit ", " 64.0 another\" ",
            " lock=\"guards_lock another\" ", " title=\"0x", " stack=\"ntdll", " < title+0x",
        ] {
            has(what);
        }
        return;
    }
    jaxe_core::logging::init();
    assert!(crate::titlewaits::wanted());
    // SAFETY: this program's own image, its headers as Windows mapped them.
    unsafe {
        let base = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) as usize;
        let headers = base + ((base + 0x3C) as *const u32).read() as usize;
        crate::titlewaits::title_at(base, ((headers + 0x50) as *const u32).read_unaligned() as usize);
    }
    crate::titlewaits::job_workers_by(|event| match event {
        0x7700 => Some(3),
        0x7704 => Some(104),
        _ => None,
    });
    let ms = |n| std::thread::sleep(Duration::from_millis(n));
    static NOBODY_NOTES: Mutex<u32> = Mutex::new(0);
    let ids: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
    // It slept, and was woken for a job.
    let slept = |event: usize| {
        let _sleeps = waits(Kind::Object, event);
        ms(5);
    };
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let up = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        let taken_by_me = NOBODY_NOTES.lock().unwrap();
        s.spawn(|| {
            slept(0x7700);
            ids[0].store(me(), Relaxed);
            *NOBODY_NOTES.lock().unwrap() += 1;
            // Its job is done: it sleeps again.
            let _sleeps = waits(Kind::Object, 0x7700);
            ms(100);
        });
        s.spawn(|| {
            slept(0x7704);
            ids[1].store(me(), Relaxed);
            let _waits = waits(Kind::Condition, 0);
            ms(200);
        });
        s.spawn(|| {
            slept(0x7708);
            ids[2].store(me(), Relaxed);
            ms(200);
        });
        crate::watch::with_lock(0, &|| {
            let _call = call(Call::Decommit, 64 << 20);
            let until = Instant::now() + Duration::from_secs(20);
            while !taken(0, u64::MAX).iter().any(|s| s.looks >= 20) && Instant::now() < until {
                ms(5);
            }
            *up.lock().unwrap() = awake().iter().map(|a| (a.number, a.thread)).collect();
        });
        drop(taken_by_me);
        ms(30);
        before = taken(0, u64::MAX);
        ms(50);
        after = taken(0, u64::MAX);
    });
    let id = |n: usize| ids[n].load(Relaxed);
    assert_eq!(up.into_inner().unwrap(), [(3, id(0))], "the other one waits, and says so");
    assert!(before.iter().all(|s| s.thread == id(0)), "{before:?}");
    let found = before.iter().find(|s| s.looks >= 20).expect("the one that stood");
    assert_eq!(found.number, 3);
    assert!(found.from - found.awake >= 8_000, "{found:?}");
    assert!(inside(found).is_some_and(|call| call.starts_with("NtWait")), "{found:?} {:?}", inside(found));
    let memory = found.memory.expect("a call for memory");
    assert_eq!((memory.thread, memory.call, memory.bytes), (me(), Call::Decommit, 64 << 20));
    assert!(memory.us >= 15_000 && found.memory_looks >= 15, "{found:?}");
    assert_eq!(found.lock, Some((0, me())));
    // Since it sleeps nobody looks.
    assert_eq!(before, after);
    assert_eq!(known(), 2);
    // Only what lies in the frame.
    assert!(taken(0, found.awake).is_empty() && taken(found.from, found.to).len() == before.len());
    let long: Vec<_> = before.iter().filter(|s| s.looks >= 20).cloned().collect();
    log(&long, 7, found.from, |thread| if thread == id(0) { "the_worker".into() } else { "another".into() });
    jaxe_core::logging::flush();
}
